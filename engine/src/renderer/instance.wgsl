// Appended only to mesh and sprite shaders that opt in. Keep the CPU fallback entry point
// in the mod so the same shader also works in a player without instancing.
fn whatever_rotate(q: vec4f, v: vec3f) -> vec3f {
    return v + 2.0 * cross(q.xyz, cross(q.xyz, v) + q.w * v);
}

@vertex
fn vs_instanced(local: VertexInput, @location(4) rotation: vec4f,
                @location(5) origin: vec3f, @location(6) scale: vec3f/*atlas_parameter*/) -> VertexOutput {
    var world = local;
    /*atlas_uv*/
    world.position = origin + whatever_rotate(rotation, local.position * scale);
    world.normal = vec3f(0.0);
    if all(scale != vec3f(0.0)) {
        let n = whatever_rotate(rotation, local.normal / scale);
        let len2 = dot(n,n);
        if len2 > 0.0 && len2 < 3.4028234e38 {
            world.normal = n * inverseSqrt(len2);
        }
    }
    return mesh_vertex(world);
}
