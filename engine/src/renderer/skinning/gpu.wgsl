// Match the existing 48-byte position / UV / normal / colour vertex format.
// vec4 chunks keep the same stride in WGSL, HLSL and host buffers.
struct Vertex {
    position_u: vec4f,
    v_normal: vec4f,
    color: vec4f,
}
struct Source {
    base: Vertex,
    joints: vec4u,
    weights: vec4f,
}
struct Bone {
    x: vec4f,
    y: vec4f,
    z: vec4f,
    nx: vec4f,
    ny: vec4f,
    nz: vec4f,
}
@group(0) @binding(0) var<storage, read> source: array<Source>;
@group(0) @binding(1) var<storage, read> palette: array<Bone>;
@group(0) @binding(2) var<storage, read_write> vertices: array<Vertex>;

@compute @workgroup_size(64)
fn deform(@builtin(global_invocation_id) id: vec3u) {
    let index = id.x;
    if index >= arrayLength(&vertices) { return; }
    let row = source[index];
    let p = vec4f(row.base.position_u.xyz, 1.0);
    let n = row.base.v_normal.yzw;
    var position = vec3f(0.0);
    var normal = vec3f(0.0);
    for (var k = 0u; k < 4u; k++) {
        let w = row.weights[k];
        if w > 0.0 {
            let b = palette[row.joints[k]];
            position += vec3f(dot(b.x, p), dot(b.y, p), dot(b.z, p)) * w;
            normal += vec3f(dot(b.nx.xyz, n), dot(b.ny.xyz, n), dot(b.nz.xyz, n)) * w;
        }
    }
    let length2 = dot(normal, normal);
    let unit = select(vec3f(0.0), normal * inverseSqrt(length2), length2 > 0.0);
    vertices[index] = Vertex(vec4f(position, row.base.position_u.w),
                             vec4f(row.base.v_normal.x, unit), row.base.color);
}
