struct Vertex {
    @builtin(position) pos: vec4f,
    @location(0) color: vec3f,
}
@vertex fn vs_main(@builtin(vertex_index) v: u32, @builtin(instance_index) pressed: u32) -> Vertex {
    var xy = array<vec2f, 3>(vec2f(0, 0.8), vec2f(-0.65, -0.75), vec2f(0.65, -0.75));
    return Vertex(vec4f(xy[v], 0, 1), select(vec3f(0.12, 0.62, 1), vec3f(1, 0.35, 0.05), pressed != 0u));
}
@fragment fn fs_main(vertex: Vertex) -> @location(0) vec4f {
    return vec4f(vertex.color, 1);
}
