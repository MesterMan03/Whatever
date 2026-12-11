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
    let blue = mix(vec3f(0.002,0.035,0.13),vec3f(0.0,0.78,1.0),saturate(-r.y+0.4));
    let strip = smoothstep(0.87,0.92,sin(r.y*7.0+r.z*2.0));
    return vec4f(blue + vec3f(0.2,0.92,1.0)*(strip*0.52+rim) + vec3f(key),1);
}
