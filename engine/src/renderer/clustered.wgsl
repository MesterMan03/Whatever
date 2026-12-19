// Shared by shaders opting in with "// whatever:clustered" near the top.
// Binding zero retains the 416-byte ambient/directional/legacy light uniform.
struct WeLocalLight {
    position: vec3f,
    range: f32,
    color: vec3f,
    intensity: f32,
    direction: vec3f,
    outerCos: f32,
    params: vec4f, // innerCos, first shadow layer + 1, texel slope, reserved
}
struct WeGrid {
    viewport: vec4f, // physical origin and size, including a docked Studio view
    dimensions: vec4u, // columns, rows, word stride, diagnostics
    invW: vec4f, // last row of inverse view-projection
    masks: array<u32>,
}
@group(2) @binding(1) var<storage, read> weGrid: WeGrid;
@group(2) @binding(2) var<storage, read> weLights: array<WeLocalLight>;
@group(2) @binding(4) var weShadowMaps: texture_depth_2d_array;
@group(2) @binding(5) var weShadowSampler: sampler_comparison;
@group(2) @binding(6) var<uniform> weShadowViews: array<mat4x4f,8>;

// Keep face order in sync with shadows.rs. Projection through the actual
// light view also handles the different up axes on the top and bottom faces.
fn weShadowFace(ray: vec3f) -> u32 {
    let a = abs(ray);
    if (a.x >= max(a.y,a.z)) { return select(0u,1u,ray.x < 0.); }
    if (a.y >= a.z) { return select(2u,3u,ray.y < 0.); }
    return select(4u,5u,ray.z < 0.);
}

// Direct-light visibility for a world-space receiver with a unit normal.
// Explicit level comparison is valid inside the nonuniform cluster loop.
fn weShadow(lamp: WeLocalLight, p: vec3f, n: vec3f) -> f32 {
    if (lamp.params.y < 1.) { return 1.; }
    var index = u32(lamp.params.y) - 1u;
    let ray = p - lamp.position;
    if (lamp.outerCos < 0.) { index += weShadowFace(ray); }
    let offset = lamp.params.z * length(ray) * .65;
    let h = weShadowViews[index] * vec4f(p + n * offset, 1.);
    if (h.w <= 0.) { return 1.; }
    let q = h.xyz / h.w;
    if (q.z <= 0. || q.z >= 1. || any(abs(q.xy) > vec2f(1.))) { return 1.; }
    let uv = q.xy * vec2f(.5, -.5) + .5;
    let d = .55 / vec2f(textureDimensions(weShadowMaps));
    let layer = i32(index);
    return .25 * (
        textureSampleCompareLevel(weShadowMaps,weShadowSampler,uv+d,layer,q.z)
        + textureSampleCompareLevel(weShadowMaps,weShadowSampler,uv-d,layer,q.z)
        + textureSampleCompareLevel(weShadowMaps,weShadowSampler,uv+vec2f(d.x,-d.y),layer,q.z)
        + textureSampleCompareLevel(weShadowMaps,weShadowSampler,uv+vec2f(-d.x,d.y),layer,q.z));
}

// The fourth scalar of each directional light holds the one-based map
// index. The basis length recovers the world-unit texel size for bias.
fn weSunShadow(face:f32, p:vec3f, n:vec3f) -> f32 {
    if (face < 1. || face > 8.) { return 1.; }
    let index = u32(face)-1u;
    let vp = weShadowViews[index];
    let pixel = 1./vec2f(textureDimensions(weShadowMaps));
    let worldTexel = pixel.x*2./max(1.e-8,length(vec3f(vp[0].x,vp[1].x,vp[2].x)));
    let q = (vp * vec4f(p + n * (.68 * worldTexel), 1.)).xyz;
    if (q.z <= 0. || q.z >= 1. || any(abs(q.xy) > vec2f(1.))) { return 1.; }
    let uv = q.xy * vec2f(.5, -.5) + .5;
    let d = .77 * pixel;
    let layer = i32(index);
    let z = q.z-.24*pixel.x;
    let visibility = .25 * (
        textureSampleCompareLevel(weShadowMaps,weShadowSampler,uv+d,layer,z)
        + textureSampleCompareLevel(weShadowMaps,weShadowSampler,uv-d,layer,z)
        + textureSampleCompareLevel(weShadowMaps,weShadowSampler,uv+vec2f(d.x,-d.y),layer,z)
        + textureSampleCompareLevel(weShadowMaps,weShadowSampler,uv+vec2f(-d.x,d.y),layer,z));
    let bounds = max(max(abs(q.x),abs(q.y)),abs(2.*q.z-1.));
    return mix(visibility,1.,smoothstep(.94,1.,bounds));
}

struct WeIterator {
    tile: u32,
    slice: u32,
    groups: u32,
    base: u32,
    bits: u32,
}
const WE_END: u32 = 0xffffffffu;
fn weNearby(fragment: vec4f) -> WeIterator {
    let uv = (fragment.xy - weGrid.viewport.xy) / weGrid.viewport.zw;
    let dims = weGrid.dimensions.xy;
    let tile = min(vec2u(max(uv,vec2f(0.)) * vec2f(dims)), dims-vec2u(1));
    // Some native shader paths expose clip W here instead of its reciprocal.
    // NDC depth is consistent on both. Reconstruct the same W the CPU sliced.
    let ndc = vec4f(uv * vec2f(2., -2.) + vec2f(-1., 1.), fragment.z, 1.);
    let invW = max(dot(ndc, weGrid.invW), 1.e-10);
    let z = u32(clamp(16. - 4. * log2(invW), 0., 63.));
    let stride = weGrid.dimensions.z;
    let a = (tile.y*dims.x+tile.x)*stride;
    let b = (dims.x*dims.y+z)*stride;
    let groups = weGrid.masks[a] & weGrid.masks[b];
    return WeIterator(a+1u, b+1u, groups, 0u, 0u);
}
fn weNext(it: ptr<function, WeIterator>) -> u32 {
    while ((*it).bits == 0u) {
        if ((*it).groups == 0u) { return WE_END; }
        let word = firstTrailingBit((*it).groups);
        (*it).groups &= (*it).groups - 1u;
        (*it).base = word * 32u;
        (*it).bits = weGrid.masks[(*it).tile+word] & weGrid.masks[(*it).slice+word];
    }
    let bit = firstTrailingBit((*it).bits);
    (*it).bits &= (*it).bits - 1u;
    return (*it).base + bit;
}
fn weCone(light: WeLocalLight, toLightUnit: vec3f) -> f32 {
    if (light.outerCos < 0.) { return 1.; }
    let c = dot(-toLightUnit, light.direction);
    return smoothstep(light.outerCos, max(light.params.x,light.outerCos+.000001), c);
}
fn weDebugLights() -> bool { return (weGrid.dimensions.w & 1u) != 0u; }
fn weLightHeatmap(fragment: vec4f) -> vec3f {
    var it = weNearby(fragment);
    var n = 0u;
    while (weNext(&it) != WE_END) { n += 1u; }
    let t = clamp(log2(f32(n)+1.)*.2, 0., 1.);
    let cool = mix(vec3f(.005,.007,.026),vec3f(.02,.59,.65),min(t*2.,1.));
    let warm = mix(vec3f(1.,.71,.04),vec3f(1.,.035,.04),smoothstep(.72,1.,t));
    return mix(cool,warm,smoothstep(.35,.68,t));
}

// Six RGB lobes and free-space distances at each probe, ordered +X -X +Y -Y +Z -Z.
// Values are square-root encoded in the range [0,16]. The probe lattice
// covers the axis-aligned volume, with X as the fastest varying dimension.
struct WeVolume {
    minimumGain: vec4f,
    invStep: vec4f,
    dims: vec4u,
    data: array<u32>,
}
@group(2) @binding(3) var<storage, read> weVolume: WeVolume;

fn weHasBake() -> bool {return weVolume.dims.w != 0u;}
fn weLobe(index:u32) -> vec3f {
    let v=unpack4x8unorm(weVolume.data[index]).xyz*4.;
    return v*v;
}

fn weReach(index:u32,distance:f32) -> f32 {
    let reach=weVolume.data[index] >> 24u;
    if(reach==255u){return 1.;}
    // Avoid a discontinuous pop as the sample moves along a wall.
    let fraction=f32(reach)/255.;
    return 1.-smoothstep(fraction-.04,fraction+.001,distance);
}

fn weBakedIrradiance(position:vec3f,normal:vec3f) -> vec3f {
    if(!weHasBake()){return vec3f(0.);}
    let dims=weVolume.dims.xyz;
    let last=dims-vec3u(1);
    let at=(position-weVolume.minimumGain.xyz)*weVolume.invStep.xyz;
    if(any(at<vec3f(0.))||any(at>vec3f(last))){return vec3f(0.);}
    // Bias off the receiving surface to prefer probes on its lit side.
    let p=clamp(at+normal*.065,vec3f(0.),vec3f(last));
    let cell=min(vec3u(p),last-vec3u(1));
    let blend=p-vec3f(cell);
    let w=normal*normal;
    let axis=vec3u(0,2,4)+select(vec3u(0),vec3u(1),normal<vec3f(0.));
    // The full unaccelerated payload is also accepted by offline previews.
    // Skip only cells whose eight corners are black on every contributing axis.
    let index=cell.x+dims.x*(cell.y+dims.y*cell.z);
    var flags=127u;
    if(weVolume.dims.w==2u){
        let first=dims.x*dims.y*dims.z*6u;
        let word=weVolume.data[first+(index>>2u)];
        flags=(word>>((index&3u)*8u))&127u;
        let bits=select(vec3u(0),vec3u(1)<<axis,w>vec3f(0.));
        if((flags&(bits.x|bits.y|bits.z))==0u){return vec3f(0.);}
    }
    let flatAxis=select(select(axis.z,axis.y,w.y>0.),axis.x,w.x>0.);
    let aligned=dot(sign(w),vec3f(1.))==1.;
    var total=0.;
    var sum=vec3f(0.);
    for(var i=0u;i<8u;i++){
        let step=vec3u(i,i>>1u,i>>2u)&vec3u(1);
        let q=cell+step;
        let delta=abs(blend-vec3f(step));
        let base=(q.x+dims.x*(q.y+dims.y*q.z))*6u;
        var open=1.;
        if((flags&64u)!=0u){
            open=weReach(base+step.x,delta.x)*weReach(base+2u+step.y,delta.y)*weReach(base+4u+step.z,delta.z);
        }
        let weight=(1.-delta.x)*(1.-delta.y)*(1.-delta.z)*open;
        var light=vec3f(0.);
        if(aligned){
            light=weLobe(base+flatAxis)*dot(w,vec3f(1.));
        }else{
            light=w.x*weLobe(base+axis.x)+w.y*weLobe(base+axis.y)+w.z*weLobe(base+axis.z);
        }
        total+=weight;
        sum+=light*weight;
    }
    return sum*(weVolume.minimumGain.w/max(total,.001));
}
