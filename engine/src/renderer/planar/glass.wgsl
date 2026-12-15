// Available to material shaders marked // whatever:planar-reflection.
// The texture contains linear scene colour on transparent black, with the
// projection used when it was LAST rendered. Group 1 remains the material.
struct WeGlassCamera {
    projection: mat4x4f,
    // Activation range, availability, texel width, texel height.
    settings: vec4f,
}
@group(3) @binding(0) var weGlassColour: texture_2d<f32>;
@group(3) @binding(1) var weGlassSampler: sampler;
@group(3) @binding(2) var<uniform> weGlassCamera: WeGlassCamera;

fn wePlanarGlass(base: vec4f, p: vec3f, normal: vec3f, eye: vec3f, roughness: f32, strength: f32) -> vec4f {
    let settings = weGlassCamera.settings;
    if settings.y <= 0. || strength <= 0. { return base; }
    let to_eye = eye - p;
    let distance = length(to_eye);
    if distance >= settings.x || distance <= 0.0001 { return base; }
    let clip = weGlassCamera.projection * vec4f(p, 1.);
    if clip.w <= 0. { return base; }
    // The asymmetric projection already reverses horizontal handedness.
    let uv = vec2f(.5) + vec2f(.5,-.5) * (clip.xy / clip.w);
    let border = min(uv, 1.-uv);
    if any(border <= vec2f(0.)) { return base; }

    let r = clamp(roughness,0.,1.);
    let radius = (r*1.7 + r*r*2.7) * settings.zw;
    let a = vec2f(radius.x, radius.y*.36);
    let b = vec2f(-radius.x*.36, radius.y);
    var reflected = textureSampleLevel(weGlassColour,weGlassSampler,uv+a,0.);
    if r > 0.025 {
        reflected = .25 * (reflected
            + textureSampleLevel(weGlassColour,weGlassSampler,uv-a,0.)
            + textureSampleLevel(weGlassColour,weGlassSampler,uv+b,0.)
            + textureSampleLevel(weGlassColour,weGlassSampler,uv-b,0.));
    }
    let cosine = saturate(abs(dot(normalize(normal), to_eye / distance)));
    let fresnel = .04 + (.96 - r*.55) * pow(1.-cosine,5.);
    let falloff = 1.-smoothstep(.48*settings.x,settings.x,distance);
    let edge = smoothstep(0.,.025,min(border.x,border.y));
    let mask = falloff * edge * saturate(strength*fresnel) * (1.-base.a);
    // Keep the material's tint, rim and specular contribution intact.
    // The attachment contains filtered premultiplied coverage. Blend once
    // and convert back to straight alpha for the regular material pipeline.
    let opacity = base.a + reflected.a * mask;
    if opacity <= 0.00001 { return base; }
    return vec4f((base.rgb*base.a + reflected.rgb*mask)/opacity,opacity);
}
