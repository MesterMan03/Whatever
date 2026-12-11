// whatever:instanced-opaque
struct Camera {
    vp: mat4x4<f32>,
    eye: vec3<f32>,
}
@group(0) @binding(0) var<uniform> camera: Camera;

struct VertexInput {
    @location(0) position: vec3f,
    @location(2) normal: vec3f,
}

struct VertexOutput {
    @builtin(position) clip: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) normal: vec3<f32>,
}

@vertex
fn vs_main(in: VertexInput) -> VertexOutput {
    return mesh_vertex(in);
}

fn mesh_vertex(in: VertexInput) -> VertexOutput {
    return VertexOutput(camera.vp * vec4f(in.position, 1), in.position, in.normal);
}

@fragment
fn fs_main(v: VertexOutput) -> @location(0) vec4<f32> {
    let view = normalize(camera.eye - v.world);
    let n = normalize(v.normal);
    let rim = pow(1.0 - saturate(dot(n,view)), 3.0);
    let r = reflect(-view,n);
    let key = pow(saturate(dot(r,normalize(vec3f(-0.5,0.7,0.4)))), 48.0);
    let band = smoothstep(0.74, 0.79, sin(9.0*r.y+2.0*r.x));
    let shine = 0.19 + 0.48*saturate(n.y+0.2) + 0.6*band + 0.8*rim;
    let gold = vec3f(1,0.44,0.105) * shine;
    return vec4f(gold + vec3f(1,0.89,0.68)*(key+0.22*band),1);
}
