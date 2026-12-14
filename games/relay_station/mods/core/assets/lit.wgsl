// whatever:instanced
// whatever:clustered
// whatever:frustum-cull
struct CameraUniform {
    view_proj: mat4x4<f32>,
    position: vec3<f32>,
    _pad: f32,
}

@group(0) @binding(0) var<uniform> camera: CameraUniform;

struct DirectionalLight {
    direction: vec3<f32>,
    _pad0: f32,
    color: vec3<f32>,
    intensity: f32,
}

struct PointLight {
    position: vec3<f32>,
    range: f32,
    color: vec3<f32>,
    intensity: f32,
}

struct LightingUniform {
    ambient_color: vec3<f32>,
    ambient_intensity: f32,
    dir_light_count: u32,
    point_light_count: u32,
    _pad: vec2<u32>,
    dir_lights: array<DirectionalLight, 4>,
    point_lights: array<PointLight, 8>,
}

@group(2) @binding(0) var<uniform> lighting: LightingUniform;

struct VertexInput {
    @location(3) color: vec4<f32>,
    @location(0) position:   vec3<f32>,
    @location(1) tex_coords: vec2<f32>,
    @location(2) normal:     vec3<f32>,
}

struct VertexOutput {
    @location(3) color: vec4<f32>,
    @builtin(position) clip_position: vec4<f32>,
    @location(0)       tex_coords:    vec2<f32>,
    @location(1)       world_pos:     vec3<f32>,
    @location(2)       world_normal:  vec3<f32>,
}

@vertex
fn vs_main(in: VertexInput) -> VertexOutput {
    return mesh_vertex(in);
}

fn mesh_vertex(in: VertexInput) -> VertexOutput {
    var out: VertexOutput;
    out.color = in.color;
    out.clip_position = camera.view_proj * vec4<f32>(in.position, 1.0);
    out.tex_coords   = in.tex_coords;
    out.world_pos    = in.position;
    out.world_normal = in.normal;
    return out;
}

@group(1) @binding(0) var t_diffuse: texture_2d<f32>;
@group(1) @binding(1) var s_diffuse: sampler;

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    let base = textureSample(t_diffuse, s_diffuse, in.tex_coords) * in.color;
    if (in.tex_coords.y > 1.5) {return base;}
    let N = normalize(in.world_normal);
    let V = normalize(camera.position - in.world_pos);

    let irradiance = lighting.ambient_color * lighting.ambient_intensity + weBakedIrradiance(in.world_pos, N);
    var color = irradiance * base.rgb;

    for (var i = 0u; i < lighting.dir_light_count; i++) {
        let L = normalize(lighting.dir_lights[i].direction);
        let H = normalize(L + V);
        let light = lighting.dir_lights[i].color * lighting.dir_lights[i].intensity;
        color += light * (max(dot(N, L), 0.0) * base.rgb + pow(max(dot(N, H), 0.0), 32.0) * 0.12);
    }

    if (weDebugLights()) {return vec4f(weLightHeatmap(in.clip_position),1.);}
    var local = weNearby(in.clip_position);
    loop {
        let index = weNext(&local);
        if (index == WE_END) { break; }
        let lamp = weLights[index];
        let to_l = lamp.position - in.world_pos;
        let d2 = dot(to_l, to_l);
        if (d2 >= lamp.range * lamp.range) { continue; }
        let L = to_l * inverseSqrt(max(d2, 1.e-8));
        let H = normalize(L + V);
        let fade = saturate(1.0 - sqrt(d2) / lamp.range);
        let light = lamp.color * lamp.intensity * fade * fade * weCone(lamp, L) * weShadow(lamp, in.world_pos, N);
        color += light * (max(dot(N, L), 0.0) * base.rgb + pow(max(dot(N, H), 0.0), 32.0) * 0.12);
    }

    
    if (in.world_pos.y < 0.012) {
       var ao=1.;
       for(var i=0u;i<4u;i++){
          let x=array<f32,4>(-3.13,-1.36,0.88,3.21)[i];
          let p=in.world_pos.xz-vec2f(x,select(0.,-.96,i==3u));
          ao *= smoothstep(.44,1.25,length(p))*.83+.17;
       }
       color *= ao;
    }
    return vec4<f32>(color,base.a);
}
