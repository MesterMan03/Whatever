// whatever:instanced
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
    let p = normalize(v.world);
    let edge = 1.0 - saturate(dot(view,p));
    let wave = sin(6.0*p.x+3.0*sin(4.0*p.z))+0.55*sin(11.0*p.z+8.0*p.y);
    let bands = sin(38.0*p.y+5.0*wave+1.3*sin(78.0*p.y+wave*8.0));
    let amber = mix(vec3f(1,0.15,0.018),vec3f(1,0.82,0.32),0.49+0.29*bands+0.14*wave);
    return vec4f(amber+vec3f(1.0,0.86,0.62)*pow(edge,2.0),1);
}
