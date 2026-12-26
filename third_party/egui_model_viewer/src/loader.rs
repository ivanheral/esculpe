//! GLB / glTF model loading, bounded resource resolution, scene flattening, and mesh normalization.

use std::collections::{HashMap, HashSet};
use std::io::{Cursor, Read};
use std::path::{Component, Path, PathBuf};

use glam::{DVec3, Mat3, Mat4, Vec3};

use crate::error::ModelError;

const MAX_FILE_BYTES: u64 = 512 * 1024 * 1024;
const MAX_BUFFER_BYTES: usize = 512 * 1024 * 1024;
const MAX_TOTAL_VERTICES: usize = 10_000_000;
const MAX_TOTAL_INDICES: usize = 30_000_000;
const MAX_IMAGE_DIMENSION: u32 = 8192;
const MAX_IMAGE_ALLOC_BYTES: u64 = 256 * 1024 * 1024;

/// Vertex structure representing position, normal vector, RGBA color factor, and UV coordinates.
#[repr(C)]
#[derive(Copy, Clone, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Vertex {
    /// 3D position of the vertex in model coordinates.
    pub position: [f32; 3],
    /// Unit normal vector for lighting calculations.
    pub normal: [f32; 3],
    /// Linear RGBA color factor (material base color factor multiplied by vertex color).
    pub color: [f32; 4],
    /// 2D texture (UV) coordinates.
    pub tex_coord: [f32; 2],
}

/// RGBA8 image data ready to upload to the GPU.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextureImage {
    /// Width of the texture in pixels.
    pub width: u32,
    /// Height of the texture in pixels.
    pub height: u32,
    /// Raw RGBA8 pixel bytes (`width * height * 4`).
    pub pixels: Vec<u8>,
}

/// Axis-aligned bounding box of a model prior to viewport normalization.
#[derive(Debug, Copy, Clone, PartialEq, Default)]
pub struct ModelBounds {
    /// Minimum corner `[x, y, z]` in original model units.
    pub min: [f32; 3],
    /// Maximum corner `[x, y, z]` in original model units.
    pub max: [f32; 3],
    /// Extent `[width, height, depth]` in original model units.
    pub size: [f32; 3],
}

/// Alpha rendering mode defined by the glTF 2.0 material specification.
#[non_exhaustive]
#[derive(Debug, Copy, Clone, PartialEq, Default)]
pub enum AlphaMode {
    /// Alpha channel is ignored; the surface is rendered fully opaque (`alpha = 1.0`).
    #[default]
    Opaque,
    /// Fragments with `alpha < cutoff` are discarded; surviving fragments are opaque (`alpha = 1.0`).
    Mask(f32),
    /// Translucent alpha blending (`PREMULTIPLIED_ALPHA_BLENDING` with depth writes disabled).
    Blend,
}

/// Texture UV coordinate wrapping mode defined by a glTF sampler.
#[derive(Debug, Copy, Clone, PartialEq, Eq, Hash, Default)]
pub enum WrapMode {
    /// Clamp UVs to `[0.0, 1.0]`.
    ClampToEdge,
    /// Mirror UVs across integer boundaries.
    MirroredRepeat,
    /// Tile/repeat UVs across integer boundaries (glTF default).
    #[default]
    Repeat,
}

impl From<gltf::texture::WrappingMode> for WrapMode {
    fn from(mode: gltf::texture::WrappingMode) -> Self {
        match mode {
            gltf::texture::WrappingMode::ClampToEdge => Self::ClampToEdge,
            gltf::texture::WrappingMode::MirroredRepeat => Self::MirroredRepeat,
            gltf::texture::WrappingMode::Repeat => Self::Repeat,
        }
    }
}

/// Texture magnification / minification filtering mode defined by a glTF sampler.
#[derive(Debug, Copy, Clone, PartialEq, Eq, Hash, Default)]
pub enum FilterMode {
    /// Smooth bilinear texel interpolation (default).
    #[default]
    Linear,
    /// Crisp nearest-neighbor texel sampling (ideal for voxel and pixel-art models).
    Nearest,
}

impl From<gltf::texture::MagFilter> for FilterMode {
    fn from(filter: gltf::texture::MagFilter) -> Self {
        match filter {
            gltf::texture::MagFilter::Nearest => Self::Nearest,
            gltf::texture::MagFilter::Linear => Self::Linear,
        }
    }
}

impl From<gltf::texture::MinFilter> for FilterMode {
    fn from(filter: gltf::texture::MinFilter) -> Self {
        match filter {
            gltf::texture::MinFilter::Nearest
            | gltf::texture::MinFilter::NearestMipmapNearest
            | gltf::texture::MinFilter::NearestMipmapLinear => Self::Nearest,
            gltf::texture::MinFilter::Linear
            | gltf::texture::MinFilter::LinearMipmapNearest
            | gltf::texture::MinFilter::LinearMipmapLinear => Self::Linear,
        }
    }
}

/// A single renderable sub-mesh associated with one glTF material.
#[non_exhaustive]
#[derive(Debug, Clone)]
pub struct PrimitiveData {
    /// Vertices belonging to this primitive.
    pub vertices: Vec<Vertex>,
    /// Triangle index buffer (`len` is a multiple of 3).
    pub indices: Vec<u32>,
    /// Optional index into [`MeshData::textures`] for the base color texture.
    pub base_color_texture: Option<usize>,
    /// Horizontal (`S` / `U`) texture wrapping mode.
    pub wrap_u: WrapMode,
    /// Vertical (`T` / `V`) texture wrapping mode.
    pub wrap_v: WrapMode,
    /// Texture magnification filter.
    pub mag_filter: FilterMode,
    /// Texture minification filter.
    pub min_filter: FilterMode,
    /// Whether backface culling should be disabled (`material.doubleSided`).
    pub double_sided: bool,
    /// Material alpha rendering mode (`OPAQUE`, `MASK`, or `BLEND`).
    pub alpha_mode: AlphaMode,
    /// Linear RGB emissive factor (`material.emissiveFactor` scaled by `KHR_materials_emissive_strength`).
    pub emissive_factor: [f32; 3],
    /// Whether lighting should be bypassed (`KHR_materials_unlit`).
    pub unlit: bool,
}

impl PrimitiveData {
    /// Construct a new opaque, single-sided primitive with default material settings.
    pub fn new(vertices: Vec<Vertex>, indices: Vec<u32>) -> Self {
        Self {
            vertices,
            indices,
            base_color_texture: None,
            wrap_u: WrapMode::Repeat,
            wrap_v: WrapMode::Repeat,
            mag_filter: FilterMode::Linear,
            min_filter: FilterMode::Linear,
            double_sided: false,
            alpha_mode: AlphaMode::Opaque,
            emissive_factor: [0.0, 0.0, 0.0],
            unlit: false,
        }
    }
}

/// Extracted model geometry, materials/textures, and bounding metadata.
#[non_exhaustive]
#[derive(Debug, Clone)]
pub struct MeshData {
    /// Renderable primitives grouped by glTF primitive/material.
    pub primitives: Vec<PrimitiveData>,
    /// Deduplicated RGBA8 base color textures referenced by primitives.
    pub textures: Vec<TextureImage>,
    /// Original axis-aligned bounding box before centering and scaling to `[-1.0, 1.0]`.
    pub bounds: ModelBounds,
    /// Tight bounding-sphere radius around the origin after normalization (typically `1.0..=1.732`).
    pub bounding_radius: f32,
}

impl MeshData {
    /// Construct [`MeshData`] from pre-built primitives, textures, and original [`ModelBounds`],
    /// automatically computing [`Self::bounding_radius`] from vertex positions.
    pub fn new(
        primitives: Vec<PrimitiveData>,
        textures: Vec<TextureImage>,
        bounds: ModelBounds,
    ) -> Self {
        let bounding_radius = compute_bounding_radius(&primitives);
        Self {
            primitives,
            textures,
            bounds,
            bounding_radius,
        }
    }

    /// Total vertex count across all primitives.
    pub fn vertex_count(&self) -> usize {
        self.primitives.iter().map(|p| p.vertices.len()).sum()
    }

    /// Total triangle count across all primitives.
    pub fn triangle_count(&self) -> usize {
        self.primitives.iter().map(|p| p.indices.len() / 3).sum()
    }
}

/// Loads a GLB or glTF model from a file path, flattens its scene hierarchy, and normalizes
/// all geometry to fit within `[-1.0, 1.0]`.
///
/// External relative `.bin` / image URIs are confined strictly within the model's parent directory;
/// `file://` URIs, `..` traversal, special device files, and oversized resources are rejected.
///
/// # Errors
/// Returns [`ModelError`] if the file cannot be read, exceeds safety limits, contains no scenes,
/// or has no valid triangle geometry.
pub fn load_glb(path: impl AsRef<Path>) -> Result<MeshData, ModelError> {
    let path = path.as_ref();
    let bytes = read_regular_file_bounded(path, MAX_FILE_BYTES)?;
    let gltf = gltf::Gltf::from_slice(&bytes).map_err(|e| ModelError::Gltf(e.to_string()))?;
    let base_dir = path.parent().map(|p| {
        if p.as_os_str().is_empty() {
            Path::new(".")
        } else {
            p
        }
    });
    load_from_parsed_gltf(gltf, base_dir)
}

/// Loads a self-contained GLB (or embedded `data:` URI glTF) model from an in-memory byte slice,
/// flattens its scene hierarchy, and normalizes all geometry to fit within `[-1.0, 1.0]`.
///
/// # Errors
/// Returns [`ModelError`] if the byte slice is invalid, references external filesystem URIs,
/// exceeds resource limits, contains no scenes, or has no valid triangle geometry.
pub fn load_glb_bytes(bytes: impl AsRef<[u8]>) -> Result<MeshData, ModelError> {
    let slice = bytes.as_ref();
    if slice.len() > MAX_BUFFER_BYTES {
        return Err(ModelError::ResourceLimit(format!(
            "Model byte slice ({} bytes) exceeds {} MiB limit",
            slice.len(),
            MAX_BUFFER_BYTES / (1024 * 1024)
        )));
    }
    let gltf = gltf::Gltf::from_slice(slice).map_err(|e| ModelError::Gltf(e.to_string()))?;
    load_from_parsed_gltf(gltf, None)
}

fn read_regular_file_bounded(path: &Path, max_bytes: u64) -> Result<Vec<u8>, ModelError> {
    let meta = std::fs::metadata(path)
        .map_err(|e| ModelError::Gltf(format!("Failed to access '{}': {e}", path.display())))?;
    if !meta.is_file() {
        return Err(ModelError::Gltf(format!(
            "Path '{}' is not a regular file",
            path.display()
        )));
    }
    if meta.len() > max_bytes {
        return Err(ModelError::ResourceLimit(format!(
            "File '{}' ({} bytes) exceeds {} MiB limit",
            path.display(),
            meta.len(),
            max_bytes / (1024 * 1024)
        )));
    }

    let file = std::fs::File::open(path)
        .map_err(|e| ModelError::Gltf(format!("Failed to open '{}': {e}", path.display())))?;
    let capacity = usize::try_from(meta.len()).unwrap_or(0);
    let mut buf = Vec::with_capacity(capacity.min(16 * 1024 * 1024));
    file.take(max_bytes.saturating_add(1))
        .read_to_end(&mut buf)
        .map_err(|e| ModelError::Gltf(format!("Failed to read '{}': {e}", path.display())))?;

    if buf.len() as u64 > max_bytes {
        return Err(ModelError::ResourceLimit(format!(
            "File '{}' exceeded {} MiB limit while reading",
            path.display(),
            max_bytes / (1024 * 1024)
        )));
    }

    Ok(buf)
}

fn resolve_uri_bytes(
    uri: &str,
    canonical_base: &mut Option<PathBuf>,
    base_dir: Option<&Path>,
    max_bytes: usize,
) -> Result<Vec<u8>, ModelError> {
    let trimmed = uri.trim();

    if let Some(rest) = trimmed.strip_prefix("data:") {
        let (header, payload) = rest
            .split_once(',')
            .ok_or_else(|| ModelError::Gltf("Malformed data: URI (missing ',')".into()))?;

        let is_base64 = header
            .split(';')
            .any(|token| token.trim().eq_ignore_ascii_case("base64"));
        if !is_base64 {
            return Err(ModelError::Gltf(
                "Unsupported non-base64 data: URI in glTF resource".into(),
            ));
        }

        let clean_payload: Vec<u8> = payload
            .bytes()
            .filter(|b| !b.is_ascii_whitespace())
            .collect();
        let estimated_len = (clean_payload.len() / 4).saturating_mul(3);
        if estimated_len > max_bytes {
            return Err(ModelError::ResourceLimit(format!(
                "Embedded data: URI (~{estimated_len} bytes) exceeds {} MiB limit",
                max_bytes / (1024 * 1024)
            )));
        }

        let decoded = base64::decode(&clean_payload)
            .map_err(|e| ModelError::Gltf(format!("Invalid base64 in data: URI: {e}")))?;
        if decoded.len() > max_bytes {
            return Err(ModelError::ResourceLimit(format!(
                "Decoded data: URI ({} bytes) exceeds {} MiB limit",
                decoded.len(),
                max_bytes / (1024 * 1024)
            )));
        }
        return Ok(decoded);
    }

    // Reject URI schemes (file:, http:, https:, etc.) and Windows drive prefixes (C:).
    if let Some((prefix, _)) = trimmed.split_once(':')
        && !prefix.contains('/')
        && !prefix.contains('\\')
    {
        return Err(ModelError::Gltf(format!(
            "Unsupported or disallowed URI scheme '{prefix}:' in glTF resource"
        )));
    }

    let Some(base_dir) = base_dir else {
        return Err(ModelError::Gltf(
            "External file URIs are not supported when loading from in-memory bytes".into(),
        ));
    };

    let decoded = urlencoding::decode(trimmed)
        .map_err(|e| ModelError::Gltf(format!("Invalid percent-encoded UTF-8 in URI: {e}")))?;

    if decoded.is_empty()
        || decoded.contains('\0')
        || decoded.starts_with('/')
        || decoded.starts_with('\\')
        || decoded.contains('\\')
    {
        return Err(ModelError::Gltf(format!(
            "Disallowed relative resource URI '{decoded}'"
        )));
    }

    let rel_path = Path::new(decoded.as_ref());
    for comp in rel_path.components() {
        match comp {
            Component::Normal(_) | Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(ModelError::Gltf(format!(
                    "Path traversal is disallowed in glTF resource URI '{decoded}'"
                )));
            }
        }
    }

    let base_canon = match canonical_base {
        Some(b) => b.as_path(),
        None => {
            let resolved_base = std::fs::canonicalize(base_dir).map_err(|e| {
                ModelError::Gltf(format!(
                    "Failed to resolve model base directory '{}': {e}",
                    base_dir.display()
                ))
            })?;
            *canonical_base = Some(resolved_base);
            canonical_base.as_deref().expect("just initialized")
        }
    };

    let candidate = base_canon.join(rel_path);
    let resolved = std::fs::canonicalize(&candidate).map_err(|e| {
        ModelError::Gltf(format!(
            "Failed to resolve external glTF resource '{decoded}': {e}"
        ))
    })?;

    if !resolved.starts_with(base_canon) {
        return Err(ModelError::Gltf(format!(
            "External glTF resource '{decoded}' escapes model directory"
        )));
    }

    read_regular_file_bounded(&resolved, max_bytes as u64)
}

fn load_buffers(
    gltf: &mut gltf::Gltf,
    canonical_base: &mut Option<PathBuf>,
    base_dir: Option<&Path>,
) -> Result<Vec<Vec<u8>>, ModelError> {
    let mut blob = gltf.blob.take();
    let mut buffers = Vec::with_capacity(gltf.document.buffers().len());
    let mut total_bytes: usize = 0;

    for buffer in gltf.document.buffers() {
        let mut data = match buffer.source() {
            gltf::buffer::Source::Bin => blob.take().ok_or_else(|| {
                ModelError::Gltf("GLB binary buffer referenced, but BIN chunk is missing".into())
            })?,
            gltf::buffer::Source::Uri(uri) => {
                resolve_uri_bytes(uri, canonical_base, base_dir, MAX_BUFFER_BYTES)?
            }
        };

        if data.len() < buffer.length() {
            return Err(ModelError::Gltf(format!(
                "Buffer {} is truncated: expected at least {} bytes, got {}",
                buffer.index(),
                buffer.length(),
                data.len()
            )));
        }
        data.truncate(buffer.length());

        total_bytes = total_bytes
            .checked_add(data.len())
            .ok_or_else(|| ModelError::ResourceLimit("Total glTF buffer size overflowed".into()))?;
        if total_bytes > MAX_BUFFER_BYTES {
            return Err(ModelError::ResourceLimit(format!(
                "Total glTF buffer size ({total_bytes} bytes) exceeds {} MiB limit",
                MAX_BUFFER_BYTES / (1024 * 1024)
            )));
        }

        buffers.push(data);
    }

    Ok(buffers)
}

fn decode_texture_image(
    image: &gltf::Image<'_>,
    buffers: &[Vec<u8>],
    canonical_base: &mut Option<PathBuf>,
    base_dir: Option<&Path>,
) -> Result<TextureImage, ModelError> {
    let owned_bytes: Option<Vec<u8>>;
    let (encoded_slice, mime_type): (&[u8], Option<&str>) = match image.source() {
        gltf::image::Source::View { view, mime_type } => {
            let buf = buffers.get(view.buffer().index()).ok_or_else(|| {
                ModelError::Gltf(format!(
                    "Image {} references missing buffer {}",
                    image.index(),
                    view.buffer().index()
                ))
            })?;
            let end = view.offset().checked_add(view.length()).ok_or_else(|| {
                ModelError::Gltf(format!(
                    "Image {} bufferView offset overflow",
                    image.index()
                ))
            })?;
            let slice = buf.get(view.offset()..end).ok_or_else(|| {
                ModelError::Gltf(format!(
                    "Image {} bufferView ({}..{}) exceeds buffer length ({})",
                    image.index(),
                    view.offset(),
                    end,
                    buf.len()
                ))
            })?;
            (slice, Some(mime_type))
        }
        gltf::image::Source::Uri { uri, mime_type } => {
            let max_encoded = usize::try_from(MAX_IMAGE_ALLOC_BYTES).unwrap_or(usize::MAX);
            owned_bytes = Some(resolve_uri_bytes(
                uri,
                canonical_base,
                base_dir,
                max_encoded,
            )?);
            (owned_bytes.as_deref().expect("just populated"), mime_type)
        }
    };

    let mut reader = image::ImageReader::new(Cursor::new(encoded_slice));
    match mime_type {
        Some("image/png") => reader.set_format(image::ImageFormat::Png),
        Some("image/jpeg" | "image/jpg") => reader.set_format(image::ImageFormat::Jpeg),
        _ => {
            reader = reader.with_guessed_format().map_err(|e| {
                ModelError::Gltf(format!(
                    "Failed to detect format of image {}: {e}",
                    image.index()
                ))
            })?;
        }
    }

    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_IMAGE_DIMENSION);
    limits.max_image_height = Some(MAX_IMAGE_DIMENSION);
    limits.max_alloc = Some(MAX_IMAGE_ALLOC_BYTES);
    reader.limits(limits);

    let decoded = reader.decode().map_err(|e| match e {
        image::ImageError::Limits(limit_err) => ModelError::ResourceLimit(format!(
            "Texture image {} exceeded limits: {limit_err}",
            image.index()
        )),
        other => ModelError::Gltf(format!("Failed to decode image {}: {other}", image.index())),
    })?;

    let rgba = decoded.into_rgba8();
    Ok(TextureImage {
        width: rgba.width(),
        height: rgba.height(),
        pixels: rgba.into_raw(),
    })
}

fn validate_view_range(
    view: &gltf::buffer::View<'_>,
    buffers: &[Vec<u8>],
    offset: usize,
    count: usize,
    elem_size: usize,
    label: &str,
) -> Result<(), ModelError> {
    if count == 0 || elem_size == 0 {
        return Err(ModelError::Gltf(format!(
            "Accessor '{label}' has zero element count or size"
        )));
    }
    let buf = buffers.get(view.buffer().index()).ok_or_else(|| {
        ModelError::Gltf(format!(
            "Accessor '{label}' references missing buffer {}",
            view.buffer().index()
        ))
    })?;
    let view_end = view.offset().checked_add(view.length()).ok_or_else(|| {
        ModelError::Gltf(format!("BufferView for '{label}' overflowed byte range"))
    })?;
    if view_end > buf.len() {
        return Err(ModelError::Gltf(format!(
            "BufferView for '{label}' ({}..{}) exceeds buffer size ({})",
            view.offset(),
            view_end,
            buf.len()
        )));
    }

    let stride = view.stride().unwrap_or(elem_size);
    if stride < elem_size {
        return Err(ModelError::Gltf(format!(
            "BufferView stride ({stride}) for '{label}' is smaller than element size ({elem_size})"
        )));
    }

    let span = stride
        .checked_mul(count - 1)
        .and_then(|s| s.checked_add(elem_size))
        .and_then(|s| offset.checked_add(s))
        .ok_or_else(|| ModelError::Gltf(format!("Accessor '{label}' byte span overflowed")))?;

    if span > view.length() {
        return Err(ModelError::Gltf(format!(
            "Accessor '{label}' span ({span} bytes) exceeds bufferView length ({})",
            view.length()
        )));
    }

    Ok(())
}

/// Validates every invariant assumed by `gltf 1.4.1`'s `accessor::Iter` so corrupt files
/// always return `Err(ModelError::Gltf)` and can never panic inside `gltf`.
fn validate_accessor(
    accessor: &gltf::Accessor<'_>,
    buffers: &[Vec<u8>],
    allowed_types: &[gltf::accessor::DataType],
    allowed_dims: &[gltf::accessor::Dimensions],
    max_count: usize,
    label: &str,
) -> Result<(), ModelError> {
    if !allowed_types.contains(&accessor.data_type())
        || !allowed_dims.contains(&accessor.dimensions())
    {
        return Err(ModelError::Gltf(format!(
            "Accessor '{label}' has unsupported type {:?} / {:?}",
            accessor.data_type(),
            accessor.dimensions()
        )));
    }

    let count = accessor.count();
    if count == 0 {
        return Err(ModelError::Gltf(format!("Accessor '{label}' has count 0")));
    }
    if count > max_count {
        return Err(ModelError::ResourceLimit(format!(
            "Accessor '{label}' count ({count}) exceeds limit ({max_count})"
        )));
    }

    let elem_size = accessor.size();
    if let Some(view) = accessor.view() {
        validate_view_range(&view, buffers, accessor.offset(), count, elem_size, label)?;
    } else if accessor.sparse().is_none() {
        return Err(ModelError::Gltf(format!(
            "Accessor '{label}' has neither a bufferView nor sparse data"
        )));
    }

    if let Some(sparse) = accessor.sparse() {
        let sparse_count = sparse.count();
        if sparse_count == 0 || sparse_count > count {
            return Err(ModelError::Gltf(format!(
                "Sparse accessor '{label}' has invalid sparse count ({sparse_count} vs base {count})"
            )));
        }

        let indices = sparse.indices();
        let idx_size = indices.index_type().size();
        validate_view_range(
            &indices.view(),
            buffers,
            indices.offset(),
            sparse_count,
            idx_size,
            label,
        )?;

        let values = sparse.values();
        validate_view_range(
            &values.view(),
            buffers,
            values.offset(),
            sparse_count,
            elem_size,
            label,
        )?;
    }

    Ok(())
}

struct ExtractedPrimitive {
    data: PrimitiveData,
    needs_flat_normals: bool,
}

fn load_from_parsed_gltf(
    mut gltf: gltf::Gltf,
    base_dir: Option<&Path>,
) -> Result<MeshData, ModelError> {
    let mut canonical_base: Option<PathBuf> = None;
    let buffers = load_buffers(&mut gltf, &mut canonical_base, base_dir)?;
    let document = &gltf.document;

    let scene = document
        .default_scene()
        .or_else(|| document.scenes().next())
        .ok_or(ModelError::NoScenes)?;

    let mut extracted: Vec<ExtractedPrimitive> = Vec::new();
    let mut textures: Vec<TextureImage> = Vec::new();
    let mut image_to_tex_idx: HashMap<usize, usize> = HashMap::new();
    let mut visited_nodes: HashSet<usize> = HashSet::new();
    let mut total_vertices: usize = 0;
    let mut total_indices: usize = 0;

    // Iterative DFS stack prevents stack overflow on deeply nested or malformed cyclic graphs.
    let mut stack: Vec<(gltf::Node<'_>, Mat4)> = scene
        .nodes()
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .map(|n| (n, Mat4::IDENTITY))
        .collect();

    while let Some((node, parent_transform)) = stack.pop() {
        if !visited_nodes.insert(node.index()) {
            continue;
        }

        let local_transform = Mat4::from_cols_array_2d(&node.transform().matrix());
        let world_transform = parent_transform * local_transform;

        if let Some(mesh) = node.mesh() {
            let linear = Mat3::from_mat4(world_transform);
            let det = linear.determinant();
            let normal_matrix = if det.is_finite() && det.abs() > 1e-8 {
                linear.inverse().transpose()
            } else {
                Mat3::IDENTITY
            };
            let flip_winding = det < 0.0;

            for primitive in mesh.primitives() {
                if let Some(prim) = extract_primitive(
                    &primitive,
                    world_transform,
                    normal_matrix,
                    flip_winding,
                    &buffers,
                    &mut canonical_base,
                    base_dir,
                    &mut image_to_tex_idx,
                    &mut textures,
                    &mut total_vertices,
                    &mut total_indices,
                )? {
                    extracted.push(prim);
                }
            }
        }

        let children: Vec<_> = node.children().collect();
        for child in children.into_iter().rev() {
            stack.push((child, world_transform));
        }
    }

    if extracted.is_empty() {
        return Err(ModelError::EmptyMesh);
    }

    let mut primitives: Vec<PrimitiveData> = Vec::with_capacity(extracted.len());
    let mut flat_flags: Vec<bool> = Vec::with_capacity(extracted.len());
    for item in extracted {
        primitives.push(item.data);
        flat_flags.push(item.needs_flat_normals);
    }

    let bounds = normalize_primitives(&mut primitives);

    // Generate true per-face flat normals AFTER normalization (glTF 2.0 §3.7.2.1):
    // 1. Cross products operate on [-1, 1] coordinates so extreme model units never overflow.
    // 2. Shared vertices are duplicated per triangle so faceted meshes (like an 8-vertex cube)
    //    get crisp flat faces instead of averaged smooth normals.
    for (prim, &needs_flat) in primitives.iter_mut().zip(&flat_flags) {
        if needs_flat {
            total_vertices = total_vertices.saturating_sub(prim.vertices.len());
            expand_flat_normals(prim, &mut total_vertices)?;
        }
    }

    Ok(MeshData::new(primitives, textures, bounds))
}

#[allow(clippy::too_many_arguments)]
fn extract_primitive(
    primitive: &gltf::Primitive<'_>,
    world_transform: Mat4,
    normal_matrix: Mat3,
    flip_winding: bool,
    buffers: &[Vec<u8>],
    canonical_base: &mut Option<PathBuf>,
    base_dir: Option<&Path>,
    image_to_tex_idx: &mut HashMap<usize, usize>,
    textures: &mut Vec<TextureImage>,
    total_vertices: &mut usize,
    total_indices: &mut usize,
) -> Result<Option<ExtractedPrimitive>, ModelError> {
    use gltf::accessor::{DataType, Dimensions};

    let mode = primitive.mode();
    if !matches!(
        mode,
        gltf::mesh::Mode::Triangles
            | gltf::mesh::Mode::TriangleStrip
            | gltf::mesh::Mode::TriangleFan
    ) {
        return Ok(None);
    }

    let Some(pos_accessor) = primitive.get(&gltf::Semantic::Positions) else {
        return Ok(None);
    };
    validate_accessor(
        &pos_accessor,
        buffers,
        &[DataType::F32],
        &[Dimensions::Vec3],
        MAX_TOTAL_VERTICES,
        "POSITION",
    )?;

    if total_vertices.saturating_add(pos_accessor.count()) > MAX_TOTAL_VERTICES {
        return Err(ModelError::ResourceLimit(format!(
            "Model exceeds maximum vertex limit ({MAX_TOTAL_VERTICES})"
        )));
    }

    if let Some(idx_accessor) = primitive.indices() {
        validate_accessor(
            &idx_accessor,
            buffers,
            &[DataType::U8, DataType::U16, DataType::U32],
            &[Dimensions::Scalar],
            MAX_TOTAL_INDICES,
            "INDICES",
        )?;
    }

    if let Some(norm_accessor) = primitive.get(&gltf::Semantic::Normals) {
        validate_accessor(
            &norm_accessor,
            buffers,
            &[DataType::F32],
            &[Dimensions::Vec3],
            MAX_TOTAL_VERTICES,
            "NORMAL",
        )?;
    }

    if let Some(col_accessor) = primitive.get(&gltf::Semantic::Colors(0)) {
        validate_accessor(
            &col_accessor,
            buffers,
            &[DataType::U8, DataType::U16, DataType::F32],
            &[Dimensions::Vec3, Dimensions::Vec4],
            MAX_TOTAL_VERTICES,
            "COLOR_0",
        )?;
    }

    let material = primitive.material();
    let pbr = material.pbr_metallic_roughness();
    let base_factor = pbr.base_color_factor();

    let mut uv_set = 0u32;
    let mut wrap_u = WrapMode::Repeat;
    let mut wrap_v = WrapMode::Repeat;
    let mut mag_filter = FilterMode::Linear;
    let mut min_filter = FilterMode::Linear;

    let base_color_texture = if let Some(info) = pbr.base_color_texture() {
        uv_set = info.tex_coord();
        let sampler = info.texture().sampler();
        wrap_u = WrapMode::from(sampler.wrap_s());
        wrap_v = WrapMode::from(sampler.wrap_t());
        if let Some(mag) = sampler.mag_filter() {
            mag_filter = FilterMode::from(mag);
        }
        if let Some(min) = sampler.min_filter() {
            min_filter = FilterMode::from(min);
        }

        let image = info.texture().source();
        let img_idx = image.index();
        if let Some(&cached) = image_to_tex_idx.get(&img_idx) {
            Some(cached)
        } else {
            let decoded = decode_texture_image(&image, buffers, canonical_base, base_dir)?;
            let tex_idx = textures.len();
            textures.push(decoded);
            image_to_tex_idx.insert(img_idx, tex_idx);
            Some(tex_idx)
        }
    } else {
        None
    };

    if let Some(uv_accessor) = primitive.get(&gltf::Semantic::TexCoords(uv_set)) {
        validate_accessor(
            &uv_accessor,
            buffers,
            &[DataType::U8, DataType::U16, DataType::F32],
            &[Dimensions::Vec2],
            MAX_TOTAL_VERTICES,
            "TEXCOORD",
        )?;
    } else if uv_set != 0
        && let Some(uv0_accessor) = primitive.get(&gltf::Semantic::TexCoords(0))
    {
        validate_accessor(
            &uv0_accessor,
            buffers,
            &[DataType::U8, DataType::U16, DataType::F32],
            &[Dimensions::Vec2],
            MAX_TOTAL_VERTICES,
            "TEXCOORD_0",
        )?;
    }

    let reader = primitive.reader(|buffer| buffers.get(buffer.index()).map(Vec::as_slice));
    let Some(pos_iter) = reader.read_positions() else {
        return Ok(None);
    };
    let positions: Vec<[f32; 3]> = pos_iter.collect();
    if positions.is_empty() {
        return Ok(None);
    }

    let Ok(vertex_limit) = u32::try_from(positions.len()) else {
        return Err(ModelError::ResourceLimit(
            "Primitive vertex count exceeds u32::MAX".into(),
        ));
    };

    let raw_indices: Vec<u32> = match reader.read_indices() {
        Some(iter) => iter.into_u32().collect(),
        None => (0..vertex_limit).collect(),
    };

    let tri_estimate = match mode {
        gltf::mesh::Mode::Triangles => raw_indices.len(),
        gltf::mesh::Mode::TriangleStrip | gltf::mesh::Mode::TriangleFan => {
            raw_indices.len().saturating_sub(2).saturating_mul(3)
        }
        _ => 0,
    };
    if total_indices.saturating_add(tri_estimate) > MAX_TOTAL_INDICES {
        return Err(ModelError::ResourceLimit(format!(
            "Model exceeds maximum index limit ({MAX_TOTAL_INDICES})"
        )));
    }

    let mut indices = triangulate_indices(&raw_indices, mode, vertex_limit);
    if indices.is_empty() {
        return Ok(None);
    }

    if flip_winding {
        for tri in indices.chunks_exact_mut(3) {
            tri.swap(1, 2);
        }
    }

    let normals: Option<Vec<[f32; 3]>> = reader.read_normals().map(Iterator::collect);
    let tex_coords: Option<Vec<[f32; 2]>> = reader
        .read_tex_coords(uv_set)
        .or_else(|| {
            if uv_set != 0 {
                reader.read_tex_coords(0)
            } else {
                None
            }
        })
        .map(|tc| tc.into_f32().collect());
    let colors: Option<Vec<[f32; 4]>> = reader.read_colors(0).map(|c| c.into_rgba_f32().collect());

    let mut vertices = Vec::with_capacity(positions.len());
    let mut valid_pos = vec![false; positions.len()];

    for (i, &pos) in positions.iter().enumerate() {
        let raw_world = world_transform.transform_point3(Vec3::from_array(pos));
        let is_valid = raw_world.is_finite();
        valid_pos[i] = is_valid;
        let safe_pos = if is_valid { raw_world } else { Vec3::ZERO };

        let world_normal = normals
            .as_ref()
            .and_then(|n| n.get(i))
            .map(|&n| {
                let v = Vec3::from_array(n);
                if v.is_finite() {
                    (normal_matrix * v).normalize_or_zero().to_array()
                } else {
                    [0.0, 0.0, 0.0]
                }
            })
            .unwrap_or([0.0, 0.0, 0.0]);

        let raw_uv = tex_coords
            .as_ref()
            .and_then(|uvs| uvs.get(i))
            .copied()
            .unwrap_or([0.0, 0.0]);
        let uv = [sanitize_f32(raw_uv[0], 0.0), sanitize_f32(raw_uv[1], 0.0)];

        let vcol = colors
            .as_ref()
            .and_then(|cols| cols.get(i))
            .copied()
            .unwrap_or([1.0, 1.0, 1.0, 1.0]);

        let color = [
            sanitize_f32(base_factor[0] * vcol[0], 1.0),
            sanitize_f32(base_factor[1] * vcol[1], 1.0),
            sanitize_f32(base_factor[2] * vcol[2], 1.0),
            sanitize_f32(base_factor[3] * vcol[3], 1.0),
        ];

        vertices.push(Vertex {
            position: safe_pos.to_array(),
            normal: world_normal,
            color,
            tex_coord: uv,
        });
    }

    // Drop any triangle that references a non-finite vertex position.
    if valid_pos.iter().any(|&ok| !ok) {
        let mut filtered = Vec::with_capacity(indices.len());
        for tri in indices.chunks_exact(3) {
            if valid_pos[tri[0] as usize]
                && valid_pos[tri[1] as usize]
                && valid_pos[tri[2] as usize]
            {
                filtered.extend_from_slice(tri);
            }
        }
        indices = filtered;
    }

    if indices.is_empty() || u32::try_from(indices.len()).is_err() {
        return Ok(None);
    }

    *total_vertices = total_vertices.saturating_add(vertices.len());
    *total_indices = total_indices.saturating_add(indices.len());

    let alpha_mode = match material.alpha_mode() {
        gltf::material::AlphaMode::Opaque => AlphaMode::Opaque,
        gltf::material::AlphaMode::Mask => {
            let cutoff = sanitize_f32(material.alpha_cutoff().unwrap_or(0.5), 0.5).clamp(0.0, 1.0);
            AlphaMode::Mask(cutoff)
        }
        gltf::material::AlphaMode::Blend => AlphaMode::Blend,
    };

    let raw_emissive = material.emissive_factor();
    let strength = sanitize_f32(material.emissive_strength().unwrap_or(1.0), 1.0).clamp(0.0, 100.0);
    let emissive_factor = [
        sanitize_f32(raw_emissive[0] * strength, 0.0).max(0.0),
        sanitize_f32(raw_emissive[1] * strength, 0.0).max(0.0),
        sanitize_f32(raw_emissive[2] * strength, 0.0).max(0.0),
    ];

    Ok(Some(ExtractedPrimitive {
        data: PrimitiveData {
            vertices,
            indices,
            base_color_texture,
            wrap_u,
            wrap_v,
            mag_filter,
            min_filter,
            double_sided: material.double_sided(),
            alpha_mode,
            emissive_factor,
            unlit: material.unlit(),
        },
        needs_flat_normals: normals.is_none(),
    }))
}

fn expand_flat_normals(
    prim: &mut PrimitiveData,
    total_vertices: &mut usize,
) -> Result<(), ModelError> {
    let expanded_len = prim.indices.len();
    if total_vertices.saturating_add(expanded_len) > MAX_TOTAL_VERTICES {
        return Err(ModelError::ResourceLimit(format!(
            "Flat-normal vertex expansion ({expanded_len} vertices) exceeds limit ({MAX_TOTAL_VERTICES})"
        )));
    }
    let Ok(index_limit) = u32::try_from(expanded_len) else {
        return Err(ModelError::ResourceLimit(
            "Flat-normal expanded vertex count exceeds u32::MAX".into(),
        ));
    };

    let mut new_vertices = Vec::with_capacity(expanded_len);
    for tri in prim.indices.chunks_exact(3) {
        let (v0, v1, v2) = (
            prim.vertices[tri[0] as usize],
            prim.vertices[tri[1] as usize],
            prim.vertices[tri[2] as usize],
        );
        let p0 = Vec3::from_array(v0.position);
        let p1 = Vec3::from_array(v1.position);
        let p2 = Vec3::from_array(v2.position);
        let n = (p1 - p0)
            .cross(p2 - p0)
            .try_normalize()
            .unwrap_or(Vec3::Y)
            .to_array();

        new_vertices.push(Vertex { normal: n, ..v0 });
        new_vertices.push(Vertex { normal: n, ..v1 });
        new_vertices.push(Vertex { normal: n, ..v2 });
    }

    prim.vertices = new_vertices;
    prim.indices = (0..index_limit).collect();
    *total_vertices = total_vertices.saturating_add(expanded_len);
    Ok(())
}

fn compute_bounding_radius(primitives: &[PrimitiveData]) -> f32 {
    let mut max_sq: f32 = 0.0;
    for prim in primitives {
        for v in &prim.vertices {
            let p = Vec3::from_array(v.position);
            if p.is_finite() {
                max_sq = max_sq.max(p.length_squared());
            }
        }
    }
    let r = max_sq.sqrt();
    if r.is_finite() && r > 1e-4 { r } else { 1.0 }
}

fn sanitize_f32(val: f32, fallback: f32) -> f32 {
    if val.is_finite() { val } else { fallback }
}

fn triangulate_indices(raw: &[u32], mode: gltf::mesh::Mode, limit: u32) -> Vec<u32> {
    let mut out = Vec::new();

    match mode {
        gltf::mesh::Mode::Triangles => {
            out.reserve(raw.len());
            for tri in raw.chunks_exact(3) {
                if tri[0] < limit && tri[1] < limit && tri[2] < limit {
                    out.extend_from_slice(tri);
                }
            }
        }
        gltf::mesh::Mode::TriangleStrip => {
            if raw.len() >= 3 {
                out.reserve((raw.len() - 2) * 3);
                for i in 0..(raw.len() - 2) {
                    let (a, b, c) = if i % 2 == 0 {
                        (raw[i], raw[i + 1], raw[i + 2])
                    } else {
                        (raw[i + 1], raw[i], raw[i + 2])
                    };
                    if a < limit && b < limit && c < limit {
                        out.extend_from_slice(&[a, b, c]);
                    }
                }
            }
        }
        gltf::mesh::Mode::TriangleFan => {
            if raw.len() >= 3 {
                out.reserve((raw.len() - 2) * 3);
                let first = raw[0];
                for i in 1..(raw.len() - 1) {
                    let (b, c) = (raw[i], raw[i + 1]);
                    if first < limit && b < limit && c < limit {
                        out.extend_from_slice(&[first, b, c]);
                    }
                }
            }
        }
        _ => {}
    }

    out
}

/// Centers and uniformly scales all primitives in-place so their combined bounding box fits
/// within `[-1.0, 1.0]`, returning the original [`ModelBounds`].
///
/// Uses `f64` intermediate arithmetic so extreme finite `f32` coordinates cannot overflow,
/// and sanitizes any non-finite (`NaN`/`Inf`) vertex positions to `[0.0, 0.0, 0.0]`.
pub fn normalize_primitives(primitives: &mut [PrimitiveData]) -> ModelBounds {
    let mut min_pos = DVec3::splat(f64::INFINITY);
    let mut max_pos = DVec3::splat(f64::NEG_INFINITY);
    let mut any = false;

    for prim in primitives.iter() {
        for v in &prim.vertices {
            let p = Vec3::from_array(v.position);
            if p.is_finite() {
                let dp = p.as_dvec3();
                min_pos = min_pos.min(dp);
                max_pos = max_pos.max(dp);
                any = true;
            }
        }
    }

    if !any {
        for prim in primitives.iter_mut() {
            for v in &mut prim.vertices {
                v.position = [0.0; 3];
            }
        }
        return ModelBounds::default();
    }

    let center = (min_pos + max_pos) * 0.5;
    let size = max_pos - min_pos;
    let max_extent = size.x.max(size.y).max(size.z).max(1e-9);
    let scale = 2.0 / max_extent;

    for prim in primitives.iter_mut() {
        for v in &mut prim.vertices {
            let p = Vec3::from_array(v.position);
            if p.is_finite() {
                let norm = ((p.as_dvec3() - center) * scale).as_vec3();
                v.position = norm.to_array();
            } else {
                v.position = [0.0; 3];
            }
        }
    }

    ModelBounds {
        min: min_pos.as_vec3().to_array(),
        max: max_pos.as_vec3().to_array(),
        size: size.as_vec3().to_array(),
    }
}

/// Centers and scales a single slice of vertices in-place so that their bounding box fits
/// within `[-1.0, 1.0]`, returning the original [`ModelBounds`].
pub fn normalize_vertices(vertices: &mut [Vertex]) -> ModelBounds {
    if vertices.is_empty() {
        return ModelBounds::default();
    }

    let mut min_pos = DVec3::splat(f64::INFINITY);
    let mut max_pos = DVec3::splat(f64::NEG_INFINITY);
    let mut any = false;

    for v in vertices.iter() {
        let p = Vec3::from_array(v.position);
        if p.is_finite() {
            let dp = p.as_dvec3();
            min_pos = min_pos.min(dp);
            max_pos = max_pos.max(dp);
            any = true;
        }
    }

    if !any {
        for v in vertices.iter_mut() {
            v.position = [0.0; 3];
        }
        return ModelBounds::default();
    }

    let center = (min_pos + max_pos) * 0.5;
    let size = max_pos - min_pos;
    let max_extent = size.x.max(size.y).max(size.z).max(1e-9);
    let scale = 2.0 / max_extent;

    for v in vertices.iter_mut() {
        let p = Vec3::from_array(v.position);
        if p.is_finite() {
            let norm = ((p.as_dvec3() - center) * scale).as_vec3();
            v.position = norm.to_array();
        } else {
            v.position = [0.0; 3];
        }
    }

    ModelBounds {
        min: min_pos.as_vec3().to_array(),
        max: max_pos.as_vec3().to_array(),
        size: size.as_vec3().to_array(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_normalize_vertices() {
        let mut verts = vec![
            Vertex {
                position: [0.0, 0.0, 0.0],
                normal: [0.0, 1.0, 0.0],
                color: [1.0, 1.0, 1.0, 1.0],
                tex_coord: [0.0, 0.0],
            },
            Vertex {
                position: [10.0, 20.0, 10.0],
                normal: [0.0, 1.0, 0.0],
                color: [1.0, 1.0, 1.0, 1.0],
                tex_coord: [1.0, 1.0],
            },
        ];

        let bounds = normalize_vertices(&mut verts);
        assert_eq!(bounds.size, [10.0, 20.0, 10.0]);

        for v in &verts {
            for coord in v.position {
                assert!(
                    (-1.0001..=1.0001).contains(&coord),
                    "Coordinate {coord} out of [-1, 1] bounds"
                );
            }
        }
    }

    #[test]
    fn test_normalize_extreme_and_nan_vertices() {
        let mut verts = vec![
            Vertex {
                position: [-2.0e38, 0.0, 0.0],
                normal: [0.0, 1.0, 0.0],
                color: [1.0; 4],
                tex_coord: [0.0; 2],
            },
            Vertex {
                position: [2.0e38, 0.0, 0.0],
                normal: [0.0, 1.0, 0.0],
                color: [1.0; 4],
                tex_coord: [0.0; 2],
            },
            Vertex {
                position: [f32::NAN, f32::INFINITY, f32::NEG_INFINITY],
                normal: [0.0, 1.0, 0.0],
                color: [1.0; 4],
                tex_coord: [0.0; 2],
            },
        ];

        normalize_vertices(&mut verts);
        assert!((verts[0].position[0] - (-1.0)).abs() < 1e-5);
        assert!((verts[1].position[0] - 1.0).abs() < 1e-5);
        assert_eq!(verts[2].position, [0.0, 0.0, 0.0]);
    }

    #[test]
    fn test_normalize_multiple_primitives_preserves_relative_offset() {
        let mut prims = vec![
            PrimitiveData::new(
                vec![Vertex {
                    position: [-10.0, 0.0, 0.0],
                    normal: [0.0, 1.0, 0.0],
                    color: [1.0; 4],
                    tex_coord: [0.0; 2],
                }],
                vec![0, 0, 0],
            ),
            PrimitiveData::new(
                vec![Vertex {
                    position: [10.0, 0.0, 0.0],
                    normal: [0.0, 1.0, 0.0],
                    color: [1.0; 4],
                    tex_coord: [0.0; 2],
                }],
                vec![0, 0, 0],
            ),
        ];

        let bounds = normalize_primitives(&mut prims);
        assert_eq!(bounds.size, [20.0, 0.0, 0.0]);
        assert!((prims[0].vertices[0].position[0] - (-1.0)).abs() < 1e-5);
        assert!((prims[1].vertices[0].position[0] - 1.0).abs() < 1e-5);
    }

    #[test]
    fn test_cyclic_gltf_node_graph_does_not_hang_or_overflow() {
        let cyclic_gltf = br#"{
            "asset": { "version": "2.0" },
            "scene": 0,
            "scenes": [{ "nodes": [0] }],
            "nodes": [
                { "children": [1] },
                { "children": [0] }
            ]
        }"#;
        let result = load_glb_bytes(cyclic_gltf);
        assert!(matches!(result, Err(ModelError::EmptyMesh)));
    }

    #[test]
    fn test_embedded_data_uri_gltf_in_load_glb_bytes() {
        // 3 vertices (1 triangle) in f32 LE
        let positions: [[f32; 3]; 3] = [[0.0, 0.0, 0.0], [2.0, 0.0, 0.0], [0.0, 2.0, 0.0]];
        let raw_geom: &[u8] = bytemuck::cast_slice(&positions);
        let geom_b64 = base64::encode(raw_geom);

        // Minimal valid 1x1 RGBA PNG encoded via `image`
        let mut png_bytes = Vec::new();
        {
            let img = image::RgbaImage::from_pixel(1, 1, image::Rgba([64, 128, 255, 255]));
            img.write_to(&mut Cursor::new(&mut png_bytes), image::ImageFormat::Png)
                .expect("encode 1x1 png");
        }
        let png_b64 = base64::encode(&png_bytes);

        let gltf_json = format!(
            r#"{{
                "asset": {{ "version": "2.0" }},
                "extensionsUsed": ["KHR_materials_unlit", "KHR_materials_emissive_strength"],
                "scene": 0,
                "scenes": [{{ "nodes": [0] }}],
                "nodes": [{{ "mesh": 0 }}],
                "buffers": [{{
                    "uri": "data:application/octet-stream;base64,{geom_b64}",
                    "byteLength": {}
                }}],
                "bufferViews": [{{
                    "buffer": 0,
                    "byteOffset": 0,
                    "byteLength": {}
                }}],
                "accessors": [{{
                    "bufferView": 0,
                    "componentType": 5126,
                    "count": 3,
                    "type": "VEC3",
                    "min": [0.0, 0.0, 0.0],
                    "max": [2.0, 2.0, 0.0]
                }}],
                "images": [{{
                    "uri": "data:image/png;base64,{png_b64}"
                }}],
                "samplers": [{{
                    "magFilter": 9728,
                    "minFilter": 9728
                }}],
                "textures": [{{ "source": 0, "sampler": 0 }}],
                "materials": [{{
                    "pbrMetallicRoughness": {{
                        "baseColorTexture": {{ "index": 0 }}
                    }},
                    "emissiveFactor": [0.2, 0.4, 0.6],
                    "extensions": {{
                        "KHR_materials_unlit": {{}},
                        "KHR_materials_emissive_strength": {{ "emissiveStrength": 2.0 }}
                    }}
                }}],
                "meshes": [{{
                    "primitives": [{{
                        "attributes": {{ "POSITION": 0 }},
                        "material": 0
                    }}]
                }}]
            }}"#,
            raw_geom.len(),
            raw_geom.len()
        );

        let mesh = load_glb_bytes(gltf_json.as_bytes()).expect("embedded data: gltf should load");
        assert_eq!(mesh.primitives.len(), 1);
        assert_eq!(mesh.textures.len(), 1);
        assert_eq!(mesh.textures[0].pixels, vec![64, 128, 255, 255]);

        let prim = &mesh.primitives[0];
        assert_eq!(prim.mag_filter, FilterMode::Nearest);
        assert_eq!(prim.min_filter, FilterMode::Nearest);
        assert!(prim.unlit);
        assert!((prim.emissive_factor[0] - 0.4).abs() < 1e-5);
        assert!((prim.emissive_factor[1] - 0.8).abs() < 1e-5);
        assert!((prim.emissive_factor[2] - 1.2).abs() < 1e-5);
    }

    #[test]
    fn test_rejects_disallowed_uris_without_panicking() {
        let mut canon = None;
        let base = Some(Path::new("."));

        // 1. Disallowed file:// scheme
        assert!(resolve_uri_bytes("file:///etc/passwd", &mut canon, base, 1024).is_err());

        // 2. Parent directory traversal
        assert!(resolve_uri_bytes("../Cargo.toml", &mut canon, base, 1024).is_err());
        assert!(resolve_uri_bytes("%2e%2e/Cargo.toml", &mut canon, base, 1024).is_err());

        // 3. Invalid percent-encoded UTF-8 (upstream gltf 1.4.1 panicked via .unwrap() here!)
        assert!(resolve_uri_bytes("%FF%FE.bin", &mut canon, base, 1024).is_err());

        // 4. External URI when loading from memory slice
        assert!(resolve_uri_bytes("mesh.bin", &mut canon, None, 1024).is_err());
    }

    #[test]
    fn test_corrupt_accessors_return_err_instead_of_panicking() {
        // Upstream gltf 1.4.1 panics with `attempt to subtract with overflow` when count == 0
        // or when byteStride < element size or sparse.count == 0.
        let zero_count_gltf = br#"{
            "asset": { "version": "2.0" },
            "scene": 0,
            "scenes": [{ "nodes": [0] }],
            "nodes": [{ "mesh": 0 }],
            "buffers": [{
                "uri": "data:application/octet-stream;base64,AAAAAAAAAAAAAAAA",
                "byteLength": 12
            }],
            "bufferViews": [{ "buffer": 0, "byteOffset": 0, "byteLength": 12 }],
            "accessors": [{
                "bufferView": 0,
                "componentType": 5126,
                "count": 0,
                "type": "VEC3",
                "min": [0.0, 0.0, 0.0],
                "max": [0.0, 0.0, 0.0]
            }],
            "meshes": [{ "primitives": [{ "attributes": { "POSITION": 0 } }] }]
        }"#;
        assert!(gltf::Gltf::from_slice(zero_count_gltf).is_ok());
        assert!(load_glb_bytes(zero_count_gltf).is_err());

        // Truncated bufferView relative to accessor count
        let truncated_view_gltf = br#"{
            "asset": { "version": "2.0" },
            "scene": 0,
            "scenes": [{ "nodes": [0] }],
            "nodes": [{ "mesh": 0 }],
            "buffers": [{
                "uri": "data:application/octet-stream;base64,AAAAAAAAAAAAAAAA",
                "byteLength": 12
            }],
            "bufferViews": [{ "buffer": 0, "byteOffset": 0, "byteLength": 12 }],
            "accessors": [{
                "bufferView": 0,
                "componentType": 5126,
                "count": 10,
                "type": "VEC3",
                "min": [0.0, 0.0, 0.0],
                "max": [1.0, 1.0, 1.0]
            }],
            "meshes": [{ "primitives": [{ "attributes": { "POSITION": 0 } }] }]
        }"#;
        assert!(gltf::Gltf::from_slice(truncated_view_gltf).is_ok());
        assert!(load_glb_bytes(truncated_view_gltf).is_err());
    }

    #[test]
    fn test_flat_normals_unshare_vertices_on_8_vertex_cube() {
        // 8-vertex unit cube at huge 1e22 scale (also verifies post-normalization cross product!)
        let s = 1.0e22_f32;
        let cube_verts: [[f32; 3]; 8] = [
            [-s, -s, s],
            [s, -s, s],
            [s, s, s],
            [-s, s, s],
            [-s, -s, -s],
            [s, -s, -s],
            [s, s, -s],
            [-s, s, -s],
        ];
        let cube_indices: [u16; 36] = [
            0, 1, 2, 0, 2, 3, // +Z
            1, 5, 6, 1, 6, 2, // +X
            5, 4, 7, 5, 7, 6, // -Z
            4, 0, 3, 4, 3, 7, // -X
            3, 2, 6, 3, 6, 7, // +Y
            4, 5, 1, 4, 1, 0, // -Y
        ];

        let mut bin = Vec::new();
        bin.extend_from_slice(bytemuck::cast_slice(&cube_verts));
        let idx_offset = bin.len();
        bin.extend_from_slice(bytemuck::cast_slice(&cube_indices));
        let idx_len = cube_indices.len() * std::mem::size_of::<u16>();
        let b64 = base64::encode(&bin);

        let gltf_json = format!(
            r#"{{
                "asset": {{ "version": "2.0" }},
                "scene": 0,
                "scenes": [{{ "nodes": [0] }}],
                "nodes": [{{ "mesh": 0 }}],
                "buffers": [{{
                    "uri": "data:application/octet-stream;base64,{b64}",
                    "byteLength": {}
                }}],
                "bufferViews": [
                    {{ "buffer": 0, "byteOffset": 0, "byteLength": {idx_offset} }},
                    {{ "buffer": 0, "byteOffset": {idx_offset}, "byteLength": {idx_len} }}
                ],
                "accessors": [
                    {{
                        "bufferView": 0,
                        "componentType": 5126,
                        "count": 8,
                        "type": "VEC3",
                        "min": [-1.0e22, -1.0e22, -1.0e22],
                        "max": [1.0e22, 1.0e22, 1.0e22]
                    }},
                    {{ "bufferView": 1, "componentType": 5123, "count": 36, "type": "SCALAR" }}
                ],
                "meshes": [{{
                    "primitives": [{{
                        "attributes": {{ "POSITION": 0 }},
                        "indices": 1
                    }}]
                }}]
            }}"#,
            bin.len()
        );

        let mesh = load_glb_bytes(gltf_json.as_bytes()).expect("8-vertex cube should load");
        let prim = &mesh.primitives[0];
        assert_eq!(prim.vertices.len(), 36, "vertices unshared per triangle");
        assert!((mesh.bounding_radius - 3.0_f32.sqrt()).abs() < 1e-4);

        // Every face normal on an axis-aligned cube must have two 0 components and one ±1 component!
        for v in &prim.vertices {
            let n = Vec3::from_array(v.normal);
            assert!((n.length() - 1.0).abs() < 1e-5);
            let max_axis = n.abs().max_element();
            assert!(
                (max_axis - 1.0).abs() < 1e-5,
                "Expected crisp axis-aligned flat normal, got {n:?}"
            );
        }
    }

    #[test]
    fn test_load_nonexistent_file() {
        let result = load_glb("non_existent_file_path_xyz.glb");
        assert!(matches!(result, Err(ModelError::Gltf(_))));
    }

    #[test]
    fn test_load_invalid_bytes() {
        let result = load_glb_bytes(b"not a valid glb file");
        assert!(matches!(result, Err(ModelError::Gltf(_))));
    }

    #[test]
    fn test_load_demo_glb_file_and_bytes() {
        let demo_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/demo.glb");
        if !demo_path.exists() {
            return;
        }

        let from_file = load_glb(&demo_path).expect("demo.glb should load from path");
        let raw_bytes = std::fs::read(&demo_path).expect("demo.glb should read");
        let from_bytes = load_glb_bytes(&raw_bytes).expect("demo.glb should load from bytes");

        assert!(!from_file.primitives.is_empty());
        assert_eq!(from_file.vertex_count(), from_bytes.vertex_count());
        assert_eq!(from_file.triangle_count(), from_bytes.triangle_count());
        assert_eq!(from_file.textures.len(), from_bytes.textures.len());
    }
}
