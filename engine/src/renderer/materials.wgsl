// Opt-in array material contract. Layer order is declared by the .wmat asset.
@group(1) @binding(0) var weSurfaces: texture_2d_array<f32>;
@group(1) @binding(1) var weSurfaceSampler: sampler;
@group(1) @binding(2) var weAuxiliary: texture_2d<f32>;
@group(1) @binding(3) var<uniform> weMaterials: array<vec4f, 256>;

fn weLayer(channel: f32) -> u32 {
    return u32(round(clamp(channel, 0., 1.) * 255.));
}
