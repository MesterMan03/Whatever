// The native shader writes SDR bytes. Sampling the sRGB view matches the
// target's fixed-function conversion. This pass never filters a second time.
@group(0) @binding(0) var source: texture_2d<f32>;

@vertex
fn triangle(@builtin(vertex_index) n: u32) -> @builtin(position) vec4f {
    let xy = vec2f(f32((n << 1u) & 2u), f32(n & 2u));
    return vec4f(xy * 2.0 - 1.0, 0.0, 1.0);
}

@fragment
fn present(@builtin(position) pixel: vec4f) -> @location(0) vec4f {
    return vec4f(textureLoad(source, vec2i(pixel.xy), 0).rgb, 1.0);
}
