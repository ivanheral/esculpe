struct SceneUniforms {
    mvp: mat4x4<f32>,
    key_light_dir: vec4<f32>,
    fill_light_dir: vec4<f32>,
};

struct MaterialUniforms {
    // .x = alpha cutoff threshold (< 0.0 disables alpha masking)
    // .y = 1.0 if surface output alpha must be forced to 1.0 (OPAQUE / MASK), 0.0 for BLEND
    // .z = 1.0 if material is unlit (KHR_materials_unlit), 0.0 for studio shading
    params: vec4<f32>,
    // .xyz = linear RGB emissive factor
    emissive: vec4<f32>,
};

@group(0) @binding(0)
var<uniform> scene: SceneUniforms;

@group(1) @binding(0)
var base_color_texture: texture_2d<f32>;
@group(1) @binding(1)
var base_color_sampler: sampler;
@group(1) @binding(2)
var<uniform> material: MaterialUniforms;

struct VertexInput {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) color: vec4<f32>,
    @location(3) tex_coord: vec2<f32>,
};

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) normal: vec3<f32>,
    @location(1) color: vec4<f32>,
    @location(2) tex_coord: vec2<f32>,
};

fn gamma_from_linear_rgb(rgb: vec3<f32>) -> vec3<f32> {
    let clamped = max(rgb, vec3<f32>(0.0));
    let cutoff = clamped < vec3<f32>(0.0031308);
    let lower = clamped * vec3<f32>(12.92);
    let higher = vec3<f32>(1.055) * pow(clamped, vec3<f32>(1.0 / 2.4)) - vec3<f32>(0.055);
    return select(higher, lower, cutoff);
}

@vertex
fn vs_main(in: VertexInput) -> VertexOutput {
    var out: VertexOutput;
    out.normal = in.normal;
    out.color = in.color;
    out.tex_coord = in.tex_coord;
    out.clip_position = scene.mvp * vec4<f32>(in.position, 1.0);
    return out;
}

@fragment
fn fs_main(in: VertexOutput, @builtin(front_facing) front_facing: bool) -> @location(0) vec4<f32> {
    // Sample base color texture in uniform control flow (1x1 white fallback if untextured)
    let tex_sample = textureSample(base_color_texture, base_color_sampler, in.tex_coord);
    let base = in.color * tex_sample;

    if material.params.x >= 0.0 && base.a < material.params.x {
        discard;
    }

    let out_alpha = select(clamp(base.a, 0.0, 1.0), 1.0, material.params.y > 0.5);

    var lighting: f32 = 1.0;
    if material.params.z < 0.5 {
        let normal_len = length(in.normal);
        if normal_len > 0.001 {
            var n = in.normal / normal_len;
            if !front_facing {
                n = -n;
            }
            let key_diff = max(dot(n, normalize(scene.key_light_dir.xyz)), 0.0);
            let fill_diff = max(dot(n, normalize(scene.fill_light_dir.xyz)), 0.0);
            lighting = clamp(0.28 + 0.57 * key_diff + 0.15 * fill_diff, 0.0, 1.0);
        }
    }

    let linear_lit = base.rgb * lighting + material.emissive.xyz;
    let gamma_rgb = clamp(gamma_from_linear_rgb(linear_lit), vec3<f32>(0.0), vec3<f32>(1.0));

    // Output premultiplied sRGB gamma to match egui's native texture compositor
    return vec4<f32>(gamma_rgb * out_alpha, out_alpha);
}
