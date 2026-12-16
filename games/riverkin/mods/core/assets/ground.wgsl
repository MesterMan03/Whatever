struct CameraUniform {
    view_proj: mat4x4<f32>,
}

@group(0) @binding(0)
var<uniform> camera: CameraUniform;

struct VertexInput {
    @location(0) position:   vec3<f32>,
    @location(1) tex_coords: vec2<f32>,
    @location(2) normal:     vec3<f32>,
}

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) tex_coords: vec2<f32>,
    @location(1) phase: f32,
}

@vertex
fn vs_main(in: VertexInput) -> VertexOutput {
    var out: VertexOutput;
    // The map stays on the XZ plane. Its unused height carries the current.
    out.clip_position = camera.view_proj * vec4<f32>(in.position.x, 0.0, in.position.z, 1.0);
    out.phase = -in.position.y;
    out.tex_coords = in.tex_coords;
    return out;
}

@group(1) @binding(0)
var t_diffuse: texture_2d<f32>;
@group(1) @binding(1)
var s_diffuse: sampler;

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    let uv = (in.tex_coords - 0.5) * (3600.0 / 1048.0) + 0.5;
    let land = textureSample(t_diffuse, s_diffuse, clamp(uv,vec2f(0.0),vec2f(1.0)));
    let edge = max(abs(uv.x - 0.5), abs(uv.y - 0.5));
    let color = mix(land, vec4f(0.018,0.214,0.262,1.0),smoothstep(0.486,0.499,edge));
    let water = smoothstep(0.06, 0.17, color.b - color.r);
    let ripples = sin(uv.x * 510.0 + 2.0 * in.phase) + sin(uv.x * 200.0 + uv.y * 2700.0 - 4.0 * in.phase);
    let crest = smoothstep(1.70, 2.0, ripples);
    return vec4<f32>(color.rgb + water * crest * vec3<f32>(0.035, 0.095, 0.075), 1.0);
}
