// Opaque mesh depth. The non-instanced draw already holds world positions.
// Instanced draws use the same local scale, quaternion and translation as
// the standard Whatever mesh vertex stage.
@group(0) @binding(0) var<uniform> light_view: mat4x4f;

@vertex
fn world_position(@location(0) position: vec3f) -> @builtin(position) vec4f {
    return light_view * vec4f(position, 1.);
}

@vertex
fn local_position(@location(0) position: vec3f,
                  @location(4) rotation: vec4f,
                  @location(5) translation: vec3f,
                  @location(6) scale: vec3f) -> @builtin(position) vec4f {
    let v = position * scale;
    let world = translation + v + 2. * cross(rotation.xyz, cross(rotation.xyz, v) + rotation.w * v);
    return light_view * vec4f(world, 1.);
}
