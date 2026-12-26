use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::Arc;

use egui::mutex::RwLock;
use egui_wgpu::wgpu;
use glam::{Mat4, Vec3};
use wgpu::util::DeviceExt;

use crate::loader::{AlphaMode, FilterMode, MeshData, TextureImage, Vertex, WrapMode};

const MSAA_SAMPLE_COUNT: u32 = 4;
const TARGET_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

type SamplerKey = (WrapMode, WrapMode, FilterMode, FilterMode);

#[repr(C)]
#[derive(Copy, Clone, bytemuck::Pod, bytemuck::Zeroable)]
struct SceneUniforms {
    mvp: [[f32; 4]; 4],
    key_light_dir: [f32; 4],
    fill_light_dir: [f32; 4],
}

#[repr(C)]
#[derive(Copy, Clone, bytemuck::Pod, bytemuck::Zeroable)]
struct MaterialUniforms {
    params: [f32; 4],
    emissive: [f32; 4],
}

struct GpuPrimitive {
    vertex_buffer: wgpu::Buffer,
    index_buffer: wgpu::Buffer,
    index_count: u32,
    material_bind_group: wgpu::BindGroup,
    double_sided: bool,
    is_blend: bool,
}

pub(crate) struct GpuRenderer {
    device: wgpu::Device,
    queue: wgpu::Queue,
    egui_renderer: Arc<RwLock<egui_wgpu::Renderer>>,
    width_px: u32,
    height_px: u32,
    msaa_color_view: wgpu::TextureView,
    resolve_color_view: wgpu::TextureView,
    depth_view: wgpu::TextureView,
    texture_id: egui::TextureId,
    opaque_cull_pipeline: wgpu::RenderPipeline,
    opaque_double_pipeline: wgpu::RenderPipeline,
    blend_cull_pipeline: wgpu::RenderPipeline,
    blend_double_pipeline: wgpu::RenderPipeline,
    scene_buffer: wgpu::Buffer,
    scene_bind_group: wgpu::BindGroup,
    material_bind_group_layout: wgpu::BindGroupLayout,
    fallback_texture_view: wgpu::TextureView,
    samplers: HashMap<SamplerKey, wgpu::Sampler>,
    primitives: Vec<GpuPrimitive>,
    clear_color: wgpu::Color,
    // Gizmo estático: grid en el plano base (ajustado a la base del modelo) + ejes X/Y/Z.
    gizmo_pipeline: wgpu::RenderPipeline,
    gizmo_bind_group: wgpu::BindGroup,
    gizmo_vertex_buffer: wgpu::Buffer,
    gizmo_index_buffer: wgpu::Buffer,
    gizmo_index_count: u32,
    gizmo_y: f32,
    gizmo_dark_bg: bool,
    show_grid: bool,
}

impl Drop for GpuRenderer {
    fn drop(&mut self) {
        self.egui_renderer.write().free_texture(&self.texture_id);
    }
}

fn to_wgpu_address_mode(mode: WrapMode) -> wgpu::AddressMode {
    match mode {
        WrapMode::ClampToEdge => wgpu::AddressMode::ClampToEdge,
        WrapMode::MirroredRepeat => wgpu::AddressMode::MirrorRepeat,
        WrapMode::Repeat => wgpu::AddressMode::Repeat,
    }
}

fn to_wgpu_filter_mode(mode: FilterMode) -> wgpu::FilterMode {
    match mode {
        FilterMode::Linear => wgpu::FilterMode::Linear,
        FilterMode::Nearest => wgpu::FilterMode::Nearest,
    }
}

/// Validates RGBA8 buffer bounds and downsamples the image if either dimension exceeds `max_dim`.
fn fit_texture_to_limit(img: &TextureImage, max_dim: u32) -> Option<Cow<'_, TextureImage>> {
    if img.width == 0 || img.height == 0 || max_dim == 0 {
        return None;
    }
    let expected_bytes = (img.width as usize)
        .checked_mul(img.height as usize)?
        .checked_mul(4)?;
    if img.pixels.len() < expected_bytes {
        return None;
    }

    if img.width <= max_dim && img.height <= max_dim {
        return Some(Cow::Borrowed(img));
    }

    let scale = (max_dim as f64 / img.width as f64).min(max_dim as f64 / img.height as f64);
    let dst_w = ((img.width as f64 * scale).floor() as u32).clamp(1, max_dim);
    let dst_h = ((img.height as f64 * scale).floor() as u32).clamp(1, max_dim);

    let mut dst_pixels = vec![0u8; (dst_w as usize) * (dst_h as usize) * 4];
    for dy in 0..dst_h {
        let sy = ((dy as u64 * img.height as u64) / dst_h as u64) as usize;
        for dx in 0..dst_w {
            let sx = ((dx as u64 * img.width as u64) / dst_w as u64) as usize;
            let src_idx = (sy * img.width as usize + sx) * 4;
            let dst_idx = (dy as usize * dst_w as usize + dx as usize) * 4;
            dst_pixels[dst_idx..dst_idx + 4].copy_from_slice(&img.pixels[src_idx..src_idx + 4]);
        }
    }

    Some(Cow::Owned(TextureImage {
        width: dst_w,
        height: dst_h,
        pixels: dst_pixels,
    }))
}

fn create_rgba8_texture_view(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    label: &str,
    img: &TextureImage,
) -> Option<wgpu::TextureView> {
    let max_dim = device.limits().max_texture_dimension_2d;
    let fitted = fit_texture_to_limit(img, max_dim)?;
    let byte_len = (fitted.width as usize) * (fitted.height as usize) * 4;

    let size = wgpu::Extent3d {
        width: fitted.width,
        height: fitted.height,
        depth_or_array_layers: 1,
    };
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8UnormSrgb,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    queue.write_texture(
        tex.as_image_copy(),
        &fitted.pixels[..byte_len],
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(4 * size.width),
            rows_per_image: None,
        },
        size,
    );
    Some(tex.create_view(&wgpu::TextureViewDescriptor::default()))
}

fn create_offscreen_attachments(
    device: &wgpu::Device,
    width_px: u32,
    height_px: u32,
) -> (wgpu::TextureView, wgpu::TextureView, wgpu::TextureView) {
    let size = wgpu::Extent3d {
        width: width_px.max(1),
        height: height_px.max(1),
        depth_or_array_layers: 1,
    };

    let msaa_color = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("3D Offscreen MSAA Color"),
        size,
        mip_level_count: 1,
        sample_count: MSAA_SAMPLE_COUNT,
        dimension: wgpu::TextureDimension::D2,
        format: TARGET_FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });

    let resolve_color = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("3D Offscreen Resolve Color"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: TARGET_FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });

    let depth = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("3D Offscreen MSAA Depth"),
        size,
        mip_level_count: 1,
        sample_count: MSAA_SAMPLE_COUNT,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Depth32Float,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });

    (
        msaa_color.create_view(&wgpu::TextureViewDescriptor::default()),
        resolve_color.create_view(&wgpu::TextureViewDescriptor::default()),
        depth.create_view(&wgpu::TextureViewDescriptor::default()),
    )
}

fn create_pipeline(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    shader: &wgpu::ShaderModule,
    cull_mode: Option<wgpu::Face>,
    is_blend: bool,
    label: &str,
) -> wgpu::RenderPipeline {
    let blend = if is_blend {
        Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING)
    } else {
        None
    };

    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(label),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some("vs_main"),
            compilation_options: Default::default(),
            buffers: &[wgpu::VertexBufferLayout {
                array_stride: std::mem::size_of::<Vertex>() as wgpu::BufferAddress,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &[
                    wgpu::VertexAttribute {
                        format: wgpu::VertexFormat::Float32x3,
                        offset: 0,
                        shader_location: 0,
                    },
                    wgpu::VertexAttribute {
                        format: wgpu::VertexFormat::Float32x3,
                        offset: 12,
                        shader_location: 1,
                    },
                    wgpu::VertexAttribute {
                        format: wgpu::VertexFormat::Float32x4,
                        offset: 24,
                        shader_location: 2,
                    },
                    wgpu::VertexAttribute {
                        format: wgpu::VertexFormat::Float32x2,
                        offset: 40,
                        shader_location: 3,
                    },
                ],
            }],
        },
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some("fs_main"),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format: TARGET_FORMAT,
                blend,
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            cull_mode,
            ..Default::default()
        },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: wgpu::TextureFormat::Depth32Float,
            depth_write_enabled: Some(!is_blend),
            depth_compare: Some(wgpu::CompareFunction::LessEqual),
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState::default(),
        }),
        multisample: wgpu::MultisampleState {
            count: MSAA_SAMPLE_COUNT,
            mask: !0,
            alpha_to_coverage_enabled: false,
        },
        multiview_mask: None,
        cache: None,
    })
}


/// Vértice del gizmo (mismo layout que Vertex del loader).
#[repr(C)]
#[derive(Copy, Clone, bytemuck::Pod, bytemuck::Zeroable)]
struct GizmoVertex {
    position: [f32; 3],
    normal: [f32; 3],
    color: [f32; 4],
    tex_coord: [f32; 2],
}

fn gv(p: [f32; 3], c: [f32; 4]) -> GizmoVertex {
    GizmoVertex { position: p, normal: [0.0; 3], color: c, tex_coord: [0.0; 2] }
}

fn srgb_to_linear_f32(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn is_dark_color(c: wgpu::Color) -> bool {
    let luma = 0.2126 * c.r + 0.7152 * c.g + 0.0722 * c.b;
    c.a <= 0.01 || luma < 0.5
}

/// Grid en el plano base (`base_y`, ajustado al mínimo Y normalizado del modelo)
/// + ejes: X rojo, Y verde, Z azul. Los colores se pasan en espacio lineal.
fn build_gizmo(base_y: f32, dark_bg: bool) -> (Vec<GizmoVertex>, Vec<u32>) {
    let grid_srgb = if dark_bg { 0.30_f32 } else { 0.78_f32 };
    let grid_lin = srgb_to_linear_f32(grid_srgb);
    let grid_c = [grid_lin, grid_lin, grid_lin, 1.0];
    let mut v = Vec::new();
    let mut idx = Vec::new();
    let line = |v: &mut Vec<GizmoVertex>, idx: &mut Vec<u32>, a: [f32; 3], b: [f32; 3], c: [f32; 4]| {
        let n = v.len() as u32;
        v.push(gv(a, c));
        v.push(gv(b, c));
        idx.extend_from_slice(&[n, n + 1]);
    };
    // Grid: líneas paralelas a X y a Z, de -1 a 1 en pasos de 0.25.
    for step in 0..=8 {
        let t = -1.0_f32 + step as f32 * 0.25_f32;
        line(&mut v, &mut idx, [t, base_y, -1.0], [t, base_y, 1.0], grid_c);
        line(&mut v, &mut idx, [-1.0, base_y, t], [1.0, base_y, t], grid_c);
    }
    // Ejes sobre el plano base + eje vertical Y.
    let axis_top = (base_y + 1.2).max(1.0);
    line(&mut v, &mut idx, [-1.0, base_y, 0.0], [1.0, base_y, 0.0], [0.75, 0.04, 0.04, 1.0]); // X rojo
    line(&mut v, &mut idx, [0.0, base_y, -1.0], [0.0, base_y, 1.0], [0.04, 0.14, 0.80, 1.0]); // Z azul
    line(&mut v, &mut idx, [0.0, base_y, 0.0], [0.0, axis_top, 0.0], [0.04, 0.55, 0.08, 1.0]); // Y verde
    (v, idx)
}

fn compute_mesh_min_y(mesh: &MeshData) -> f32 {
    let mut min_y = f32::INFINITY;
    for prim in &mesh.primitives {
        for v in &prim.vertices {
            if v.position[1].is_finite() {
                min_y = min_y.min(v.position[1]);
            }
        }
    }
    if min_y.is_finite() {
        min_y.clamp(-1.0, 1.0)
    } else {
        -1.0
    }
}

fn create_gizmo_pipeline(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    shader: &wgpu::ShaderModule,
) -> wgpu::RenderPipeline {
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("3D Gizmo Pipeline (Lines)"),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some("vs_main"),
            compilation_options: Default::default(),
            buffers: &[wgpu::VertexBufferLayout {
                array_stride: std::mem::size_of::<GizmoVertex>() as wgpu::BufferAddress,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &[
                    wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x3, offset: 0, shader_location: 0 },
                    wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x3, offset: 12, shader_location: 1 },
                    wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x4, offset: 24, shader_location: 2 },
                    wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x2, offset: 40, shader_location: 3 },
                ],
            }],
        },
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some("fs_main"),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format: TARGET_FORMAT,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::LineList,
            cull_mode: None,
            ..Default::default()
        },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: wgpu::TextureFormat::Depth32Float,
            depth_write_enabled: Some(true),
            depth_compare: Some(wgpu::CompareFunction::LessEqual),
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState::default(),
        }),
        multisample: wgpu::MultisampleState { count: MSAA_SAMPLE_COUNT, mask: !0, alpha_to_coverage_enabled: false },
        multiview_mask: None,
        cache: None,
    })
}

impl GpuRenderer {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        render_state: &egui_wgpu::RenderState,
        width_px: u32,
        height_px: u32,
        clear_color: wgpu::Color,
    ) -> Self {
        let device = render_state.device.clone();
        let queue = render_state.queue.clone();
        let egui_renderer = render_state.renderer.clone();

        let max_dim = device.limits().max_texture_dimension_2d;
        let width_px = width_px.clamp(1, max_dim);
        let height_px = height_px.clamp(1, max_dim);

        let (msaa_color_view, resolve_color_view, depth_view) =
            create_offscreen_attachments(&device, width_px, height_px);

        let texture_id = egui_renderer.write().register_native_texture(
            &device,
            &resolve_color_view,
            wgpu::FilterMode::Linear,
        );

        let scene_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("3D Scene Uniform Buffer"),
            size: std::mem::size_of::<SceneUniforms>() as wgpu::BufferAddress,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let scene_bind_group_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("Scene Bind Group Layout"),
                entries: &[wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                }],
            });

        let scene_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Scene Bind Group"),
            layout: &scene_bind_group_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: scene_buffer.as_entire_binding(),
            }],
        });

        let material_bind_group_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("Material Bind Group Layout"),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 1,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 2,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Uniform,
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                        count: None,
                    },
                ],
            });

        let fallback_texture_view = create_rgba8_texture_view(
            &device,
            &queue,
            "Fallback 1x1 White",
            &TextureImage {
                width: 1,
                height: 1,
                pixels: vec![255, 255, 255, 255],
            },
        )
        .expect("1x1 fallback texture is always valid");

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("3D Model Shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shader.wgsl").into()),
        });

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("3D Pipeline Layout"),
            bind_group_layouts: &[
                Some(&scene_bind_group_layout),
                Some(&material_bind_group_layout),
            ],
            ..Default::default()
        });

        let opaque_cull_pipeline = create_pipeline(
            &device,
            &pipeline_layout,
            &shader,
            Some(wgpu::Face::Back),
            false,
            "3D Pipeline (Opaque Back-Culled)",
        );
        let opaque_double_pipeline = create_pipeline(
            &device,
            &pipeline_layout,
            &shader,
            None,
            false,
            "3D Pipeline (Opaque Double-Sided)",
        );
        let blend_cull_pipeline = create_pipeline(
            &device,
            &pipeline_layout,
            &shader,
            Some(wgpu::Face::Back),
            true,
            "3D Pipeline (Blend Back-Culled)",
        );
        let blend_double_pipeline = create_pipeline(
            &device,
            &pipeline_layout,
            &shader,
            None,
            true,
            "3D Pipeline (Blend Double-Sided)",
        );

        // Gizmo: geometría + pipeline de líneas + bind group unlit con textura blanca.
        let gizmo_y = -1.0_f32;
        let gizmo_dark_bg = is_dark_color(clear_color);
        let (gizmo_verts, gizmo_idxs) = build_gizmo(gizmo_y, gizmo_dark_bg);
        let gizmo_vertex_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Gizmo Vertex Buffer"),
            contents: bytemuck::cast_slice(&gizmo_verts),
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        });
        let gizmo_index_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Gizmo Index Buffer"),
            contents: bytemuck::cast_slice(&gizmo_idxs),
            usage: wgpu::BufferUsages::INDEX,
        });
        let gizmo_pipeline = create_gizmo_pipeline(&device, &pipeline_layout, &shader);
        let gizmo_mat = MaterialUniforms { params: [-1.0, 1.0, 1.0, 0.0], emissive: [0.0; 4] };
        let gizmo_mat_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Gizmo Material Uniform"),
            contents: bytemuck::bytes_of(&gizmo_mat),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let gizmo_sampler = device.create_sampler(&wgpu::SamplerDescriptor::default());
        let gizmo_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Gizmo Material Bind Group"),
            layout: &material_bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&fallback_texture_view) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&gizmo_sampler) },
                wgpu::BindGroupEntry { binding: 2, resource: gizmo_mat_buffer.as_entire_binding() },
            ],
        });

        Self {
            device,
            queue,
            egui_renderer,
            width_px,
            height_px,
            msaa_color_view,
            resolve_color_view,
            depth_view,
            texture_id,
            opaque_cull_pipeline,
            opaque_double_pipeline,
            blend_cull_pipeline,
            blend_double_pipeline,
            scene_buffer,
            scene_bind_group,
            material_bind_group_layout,
            fallback_texture_view,
            samplers: HashMap::new(),
            primitives: Vec::new(),
            clear_color,
            gizmo_pipeline,
            gizmo_bind_group,
            gizmo_vertex_buffer,
            gizmo_index_buffer,
            gizmo_index_count: gizmo_idxs.len() as u32,
            gizmo_y,
            gizmo_dark_bg,
            show_grid: true,
        }
    }

    pub fn texture_id(&self) -> egui::TextureId {
        self.texture_id
    }

    /// Resize offscreen attachments if physical pixel dimensions changed.
    /// Returns `true` if textures were recreated.
    pub fn resize(&mut self, width_px: u32, height_px: u32) -> bool {
        let max_dim = self.device.limits().max_texture_dimension_2d;
        let width_px = width_px.clamp(1, max_dim);
        let height_px = height_px.clamp(1, max_dim);

        if width_px == self.width_px && height_px == self.height_px {
            return false;
        }

        let (msaa_view, resolve_view, depth_view) =
            create_offscreen_attachments(&self.device, width_px, height_px);

        self.egui_renderer
            .write()
            .update_egui_texture_from_wgpu_texture(
                &self.device,
                &resolve_view,
                wgpu::FilterMode::Linear,
                self.texture_id,
            );

        self.width_px = width_px;
        self.height_px = height_px;
        self.msaa_color_view = msaa_view;
        self.resolve_color_view = resolve_view;
        self.depth_view = depth_view;
        true
    }

    fn rebuild_gizmo_if_needed(&mut self, base_y: f32, dark_bg: bool) {
        if (self.gizmo_y - base_y).abs() <= 1e-4 && self.gizmo_dark_bg == dark_bg {
            return;
        }
        let (gizmo_verts, _) = build_gizmo(base_y, dark_bg);
        self.queue
            .write_buffer(&self.gizmo_vertex_buffer, 0, bytemuck::cast_slice(&gizmo_verts));
        self.gizmo_y = base_y;
        self.gizmo_dark_bg = dark_bg;
    }

    pub fn set_clear_color(&mut self, color: wgpu::Color) {
        self.clear_color = color;
        let dark_bg = is_dark_color(color);
        self.rebuild_gizmo_if_needed(self.gizmo_y, dark_bg);
    }

    pub fn set_show_grid(&mut self, show: bool) {
        self.show_grid = show;
    }

    pub fn clear_mesh(&mut self) {
        self.primitives.clear();
        self.rebuild_gizmo_if_needed(-1.0, self.gizmo_dark_bg);
    }

    fn sampler_for(&mut self, key: SamplerKey) -> &wgpu::Sampler {
        let device = &self.device;
        self.samplers.entry(key).or_insert_with(|| {
            let (wrap_u, wrap_v, mag_filter, min_filter) = key;
            device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("Model Base Color Sampler"),
                address_mode_u: to_wgpu_address_mode(wrap_u),
                address_mode_v: to_wgpu_address_mode(wrap_v),
                address_mode_w: wgpu::AddressMode::Repeat,
                mag_filter: to_wgpu_filter_mode(mag_filter),
                min_filter: to_wgpu_filter_mode(min_filter),
                mipmap_filter: wgpu::MipmapFilterMode::Linear,
                ..Default::default()
            })
        })
    }

    pub fn upload_mesh(&mut self, mesh: &MeshData) {
        use wgpu::util::DeviceExt;

        let gpu_textures: Vec<Option<wgpu::TextureView>> = mesh
            .textures
            .iter()
            .enumerate()
            .map(|(idx, img)| {
                create_rgba8_texture_view(
                    &self.device,
                    &self.queue,
                    &format!("GLB Base Color Texture {idx}"),
                    img,
                )
            })
            .collect();

        // Ensure all required wrap/filter sampler combinations exist up front
        for prim in &mesh.primitives {
            let _ = self.sampler_for((prim.wrap_u, prim.wrap_v, prim.mag_filter, prim.min_filter));
        }

        let mut gpu_primitives = Vec::with_capacity(mesh.primitives.len());

        for prim in &mesh.primitives {
            let Ok(vert_limit) = u32::try_from(prim.vertices.len()) else {
                continue;
            };
            if vert_limit == 0 {
                continue;
            }

            let valid_indices: Vec<u32> = prim
                .indices
                .chunks_exact(3)
                .filter(|tri| tri[0] < vert_limit && tri[1] < vert_limit && tri[2] < vert_limit)
                .flatten()
                .copied()
                .collect();

            let Ok(index_count) = u32::try_from(valid_indices.len()) else {
                continue;
            };
            if index_count == 0 {
                continue;
            }

            let vertex_buffer = self
                .device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("GLB Primitive Vertex Buffer"),
                    contents: bytemuck::cast_slice(&prim.vertices),
                    usage: wgpu::BufferUsages::VERTEX,
                });

            let index_buffer = self
                .device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("GLB Primitive Index Buffer"),
                    contents: bytemuck::cast_slice(&valid_indices),
                    usage: wgpu::BufferUsages::INDEX,
                });

            let (cutoff, force_opaque, is_blend) = match prim.alpha_mode {
                AlphaMode::Opaque => (-1.0, 1.0, false),
                AlphaMode::Mask(c) => {
                    let safe_c = if c.is_finite() {
                        c.clamp(0.0, 1.0)
                    } else {
                        0.5
                    };
                    (safe_c, 1.0, false)
                }
                AlphaMode::Blend => (-1.0, 0.0, true),
            };

            let unlit = if prim.unlit { 1.0 } else { 0.0 };
            let sanitize_em = |v: f32| if v.is_finite() { v.max(0.0) } else { 0.0 };
            let mat_uniform = MaterialUniforms {
                params: [cutoff, force_opaque, unlit, 0.0],
                emissive: [
                    sanitize_em(prim.emissive_factor[0]),
                    sanitize_em(prim.emissive_factor[1]),
                    sanitize_em(prim.emissive_factor[2]),
                    0.0,
                ],
            };
            let mat_buffer = self
                .device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("GLB Material Uniform Buffer"),
                    contents: bytemuck::bytes_of(&mat_uniform),
                    usage: wgpu::BufferUsages::UNIFORM,
                });

            let tex_view = prim
                .base_color_texture
                .and_then(|idx| gpu_textures.get(idx))
                .and_then(Option::as_ref)
                .unwrap_or(&self.fallback_texture_view);

            let sampler =
                &self.samplers[&(prim.wrap_u, prim.wrap_v, prim.mag_filter, prim.min_filter)];

            let material_bind_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("GLB Material Bind Group"),
                layout: &self.material_bind_group_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(tex_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::Sampler(sampler),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: mat_buffer.as_entire_binding(),
                    },
                ],
            });

            gpu_primitives.push(GpuPrimitive {
                vertex_buffer,
                index_buffer,
                index_count,
                material_bind_group,
                double_sided: prim.double_sided,
                is_blend,
            });
        }

        // Draw opaque & alpha-masked primitives first (depth writes enabled),
        // followed by alpha-blended translucent primitives (depth writes disabled).
        gpu_primitives.sort_by_key(|p| p.is_blend);

        self.primitives = gpu_primitives;
        let min_y = compute_mesh_min_y(mesh);
        self.rebuild_gizmo_if_needed(min_y, self.gizmo_dark_bg);
    }

    pub fn render(&self, mvp: &Mat4, key_light_dir: Vec3, fill_light_dir: Vec3) {
        let uniforms = SceneUniforms {
            mvp: mvp.to_cols_array_2d(),
            key_light_dir: [key_light_dir.x, key_light_dir.y, key_light_dir.z, 0.0],
            fill_light_dir: [fill_light_dir.x, fill_light_dir.y, fill_light_dir.z, 0.0],
        };
        self.queue
            .write_buffer(&self.scene_buffer, 0, bytemuck::bytes_of(&uniforms));

        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("3D Offscreen Encoder"),
            });

        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("3D Offscreen Pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.msaa_color_view,
                    resolve_target: Some(&self.resolve_color_view),
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(self.clear_color),
                        store: wgpu::StoreOp::Discard,
                    },
                    depth_slice: None,
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Discard,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });

            if self.show_grid {
                pass.set_bind_group(0, &self.scene_bind_group, &[]);
                pass.set_pipeline(&self.gizmo_pipeline);
                pass.set_bind_group(1, &self.gizmo_bind_group, &[]);
                pass.set_vertex_buffer(0, self.gizmo_vertex_buffer.slice(..));
                pass.set_index_buffer(self.gizmo_index_buffer.slice(..), wgpu::IndexFormat::Uint32);
                pass.draw_indexed(0..self.gizmo_index_count, 0, 0..1);
            }

            if !self.primitives.is_empty() {
                pass.set_bind_group(0, &self.scene_bind_group, &[]);

                for prim in &self.primitives {
                    let pipeline = match (prim.is_blend, prim.double_sided) {
                        (false, false) => &self.opaque_cull_pipeline,
                        (false, true) => &self.opaque_double_pipeline,
                        (true, false) => &self.blend_cull_pipeline,
                        (true, true) => &self.blend_double_pipeline,
                    };
                    pass.set_pipeline(pipeline);
                    pass.set_bind_group(1, &prim.material_bind_group, &[]);
                    pass.set_vertex_buffer(0, prim.vertex_buffer.slice(..));
                    pass.set_index_buffer(prim.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
                    pass.draw_indexed(0..prim.index_count, 0, 0..1);
                }
            }
        }

        self.queue.submit(std::iter::once(encoder.finish()));
    }
}

fn sanitize_channel(c: f64) -> f64 {
    if c.is_finite() {
        c.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

pub(crate) fn premultiply_rgba_f64(rgba: [f64; 4]) -> wgpu::Color {
    let a = sanitize_channel(rgba[3]);
    wgpu::Color {
        r: sanitize_channel(rgba[0]) * a,
        g: sanitize_channel(rgba[1]) * a,
        b: sanitize_channel(rgba[2]) * a,
        a,
    }
}

pub(crate) fn color32_to_wgpu(color: egui::Color32) -> wgpu::Color {
    let [r, g, b, a] = color.to_array();
    wgpu::Color {
        r: f64::from(r) / 255.0,
        g: f64::from(g) / 255.0,
        b: f64::from(b) / 255.0,
        a: f64::from(a) / 255.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_premultiply_color_nan_and_out_of_bounds() {
        let color = premultiply_rgba_f64([f64::NAN, f64::INFINITY, -2.0, f64::NAN]);
        assert!(color.r.is_finite() && color.r == 0.0);
        assert!(color.g.is_finite() && color.g == 0.0);
        assert!(color.b.is_finite() && color.b == 0.0);
        assert!(color.a.is_finite() && color.a == 0.0);

        let c32 = color32_to_wgpu(egui::Color32::from_rgba_unmultiplied(255, 128, 0, 128));
        assert!(c32.r <= c32.a + 1e-6);
    }

    #[test]
    fn test_fit_texture_to_limit_downsamples_and_validates() {
        let bad = TextureImage {
            width: 4,
            height: 4,
            pixels: vec![255; 8], // too short
        };
        assert!(fit_texture_to_limit(&bad, 64).is_none());

        let oversized = TextureImage {
            width: 16,
            height: 8,
            pixels: vec![128; 16 * 8 * 4],
        };
        let fitted = fit_texture_to_limit(&oversized, 4).expect("should downsample");
        assert_eq!(fitted.width, 4);
        assert_eq!(fitted.height, 2);
        assert_eq!(fitted.pixels.len(), 4 * 2 * 4);
    }
}
