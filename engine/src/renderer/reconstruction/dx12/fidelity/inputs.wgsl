// Input motion is current pixel -> previous pixel, in normalized UV units.
// Camera matrices exclude the subpixel jitter. WGPU texture space is Y down.
struct Camera {
    current: mat4x4f,
    previous: mat4x4f,
    reproject: mat4x4f,
    texel: vec2f,
    jitter: vec2f,
}
@group(0) @binding(0) var<uniform> camera: Camera;
@group(0) @binding(1) var depth: texture_depth_2d;
@group(0) @binding(2) var scene: texture_2d<f32>;

fn closest(pixel: vec2i) -> f32 {
    return textureLoad(depth, pixel, 0);
}

fn velocity(previous: vec4f, uv: vec2f) -> vec2f {
    if (previous.w <= 0.00001) { return vec2f(0.0); }
    return clamp(previous.xy * vec2f(0.5,-0.5) / previous.w + vec2f(0.5) - uv,
                 vec2f(-1.0), vec2f(1.0));
}

@vertex
fn screen(@builtin(vertex_index) n: u32) -> @builtin(position) vec4f {
    let v = vec2f(f32((n << 1u) & 2u), f32(n & 2u));
    return vec4f(v * 2.0 - 1.0, 0.0, 1.0);
}

struct Inputs {
    @location(0) velocity: vec2f,
    @location(1) depth: f32,
    @location(2) reactive: f32,
    @location(3) color: vec4f,
}

struct Geometry {
    @location(0) velocity: vec2f,
    @location(1) depth: f32,
}
fn camera_motion(p:vec4f) -> Geometry {
    let pixel = vec2i(p.xy);
    let z = closest(pixel);
    let uv = p.xy * camera.texel - camera.jitter;
    let clip = vec4f(uv * vec2f(2.0,-2.0) + vec2f(-1.0,1.0), z, 1.0);
    return Geometry(velocity(camera.reproject * clip, uv), z);
}
@fragment
fn background(@builtin(position) p: vec4f) -> Inputs {
    let v = camera_motion(p);
    return Inputs(v.velocity, v.depth, 0., vec4f(textureLoad(scene, vec2i(p.xy), 0).rgb, 1.0));
}
@fragment
fn geometry(@builtin(position) p: vec4f) -> Geometry {
    return camera_motion(p);
}

struct Pose {
    @location(0) point: vec3f,
    @location(1) old: vec3f,
    @location(2) x: vec4f,
    @location(3) y: vec4f,
    @location(4) z: vec4f,
    @location(5) oldX: vec4f,
    @location(6) oldY: vec4f,
    @location(7) oldZ: vec4f,
    @location(8) mask: f32,
}
struct Clip {
    @builtin(position) p: vec4f,
    @location(0) before: vec4f,
    @location(1) @interpolate(flat) mask: f32,
}

@vertex
fn mesh(i: Pose) -> Clip {
    let p = vec4f(i.point, 1.0);
    let old = vec4f(i.old, 1.0);
    let now = camera.current * vec4f(dot(i.x,p),dot(i.y,p),dot(i.z,p),1.0);
    let before = camera.previous * vec4f(dot(i.oldX,old),dot(i.oldY,old),dot(i.oldZ,old),1.0);
    let shift = vec4f(camera.jitter * vec2f(2.,-2.) * now.w, 0.0, 0.0);
    return Clip(now + shift, before, i.mask);
}

struct Correction {
    @location(0) velocity: vec2f,
    @location(2) reactive: f32,
}

fn geometry_velocity(i: Clip) -> vec2f {
    let z = closest(vec2i(i.p.xy));
    // Preserve foreground occlusion and tolerate MSAA subsample offsets.
    let epsilon = min(0.0003, 0.000002 + 0.65 * fwidth(i.p.z));
    if (i.p.z > z + epsilon || (i.mask == 0.0 && i.p.z < z - epsilon)) { discard; }
    let uv = i.p.xy * camera.texel - camera.jitter;
    return velocity(i.before, uv);
}
@fragment
fn surface(i: Clip) -> Correction {
    return Correction(geometry_velocity(i), i.mask);
}
@fragment
fn moved(i: Clip) -> @location(0) vec2f {
    return geometry_velocity(i);
}
