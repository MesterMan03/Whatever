// Single-sample material for meshes that use ordinary vertex paint and
// glTF base colour. No light lists, shadow taps, depth prepass or effects.
struct WeCamera { vp: mat4x4f }
@group(0) @binding(0) var<uniform> camera: WeCamera;
@group(1) @binding(0) var paint: texture_2d<f32>;
@group(1) @binding(1) var paint_sampler: sampler;
struct VertexInput {
    @location(0) position:vec3f,
    @location(1) tex_coords:vec2f,
    @location(2) normal:vec3f,
    @location(3) color:vec4f,
}
struct VertexOutput {
    @builtin(position) clip:vec4f,
    @location(0) uv:vec2f,
    @location(1) tint:vec4f,
}
fn mesh_vertex(v:VertexInput) -> VertexOutput {
    let key = max(0.,dot(v.normal,vec3f(-.51,.79,.34)));
    let lit = v.color.rgb * (.49+.66*key);
    return VertexOutput(camera.vp * vec4f(v.position,1.),v.tex_coords,vec4f(lit,v.color.a));
}
@vertex
fn vs_main(v:VertexInput) -> VertexOutput { return mesh_vertex(v); }
@fragment
fn fs_main(v:VertexOutput) -> @location(0) vec4f {
    let surface = textureSample(paint,paint_sampler,v.uv)*v.tint;
    if surface.a < .25 { discard; }
    return vec4f(surface.rgb,1.);
}
