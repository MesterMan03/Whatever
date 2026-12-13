// The scene is linear when sampled from an sRGB render target. Native UI is
// drawn after this pass. Sampling stays inside a docked Studio viewport.
struct WePostUniform {
    rect: vec4f,
    invSize: vec2f,
    pad: vec2f,
    params: array<vec4f, 2>,
}
@group(0) @binding(0) var weScene: texture_2d<f32>;
@group(0) @binding(1) var weLinear: sampler;
@group(0) @binding(2) var<uniform> wePost: WePostUniform;
fn wePixel() -> vec2f { return 1. / wePost.rect.zw; }
fn weSample(uv:vec2f) -> vec3f {
    let point = wePost.rect.xy+clamp(uv*wePost.rect.zw,vec2f(.5),wePost.rect.zw-.5);
    return textureSampleLevel(weScene,weLinear,point*wePost.invSize,0.).rgb;
}
@vertex
fn weCameraVertex(@builtin(vertex_index) i:u32) -> @builtin(position) vec4f {
    let p = vec2f(f32((i<<1u)&2u),f32(i&2u));
    return vec4f(p*2.-1.,0.,1.);
}
@fragment
fn weCameraFragment(@builtin(position) p:vec4f) -> @location(0) vec4f {
    let uv=(p.xy-wePost.rect.xy)*wePixel();
    return vec4f(camera_main(uv,weSample(uv)),1.);
}
