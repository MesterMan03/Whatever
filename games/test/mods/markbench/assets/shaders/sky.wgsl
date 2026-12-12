struct Camera {
    vp: mat4x4<f32>,
    eye: vec3<f32>,
}
@group(0) @binding(0) var<uniform> camera: Camera;

struct Vertex {
    @builtin(position) clip: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) normal: vec3<f32>,
}

@vertex
fn vs_main(@location(0) p: vec3<f32>, @location(2) n: vec3<f32>) -> Vertex {
    return Vertex(camera.vp * vec4f(p, 1), p, n);
}

@fragment
fn fs_main(v: Vertex) -> @location(0) vec4<f32> {
    let view = normalize(camera.eye - v.world);
    let p = v.world.xy / 80.0;
    let cell = p*95.0;
    let h = fract(sin(dot(floor(cell),vec2f(41.37,17.13)))*4381.81);
    let jitter = fract(vec2f(83.41,23.18)*h)*0.68+0.16;
    let star = max(0.0,1.0-6.0*length(fract(cell)-jitter))*pow(h,14.0);
    let dust = p.y-0.25*p.x+0.09*sin(8.0*p.x+3.0*sin(p.y*6.0));
    let haze = exp(-7.0*abs(dust))*(0.6+0.3*sin(p.x*21.0+sin(p.y*31.0)));
    let dusk = vec3f(0.003,0.006,0.024)+vec3f(0.03,0.074,0.16)*haze;
    let halo = exp(-6.0*length(cross(view,camera.eye/length(camera.eye))));
    return vec4f(dusk + vec3f(0.34,0.074,0.01)*halo + vec3f(0.75,0.9,1)*star,1);
}
