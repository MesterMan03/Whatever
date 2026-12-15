// Single scattering between the eye and the first visible surface.
// World distances are in metres. Only the screen camera runs these passes.
struct Lamp {
    position: vec3f, range: f32,
    color: vec3f, power: f32,
    axis: vec3f, outer: f32,
    inner: f32, shadow: f32, texel: f32, scattering: f32,
}
struct Region {
    lo: vec4f,
    hi: vec4f,
    tint: vec4f,
}
struct Frame {
    from_clip: mat4x4f,
    eye_time: vec4f,
    counts: vec4u, // lights, boxes, samples, pixels per axis
    lamps: array<Lamp, 24>,
    regions: array<Region, 8>,
}
@group(0) @binding(0) var<uniform> frame: Frame;
@group(0) @binding(1) var depth: texture_depth_2d;
@group(0) @binding(2) var field: texture_3d<f32>;
@group(0) @binding(3) var repeat_linear: sampler;
@group(0) @binding(4) var scattering_map: texture_2d<f32>;

@vertex
fn triangle(@builtin(vertex_index) n: u32) -> @builtin(position) vec4f {
    let v = vec2f(f32((n<<1u)&2u), f32(n&2u));
    return vec4f(v*2.-1.,0.,1.);
}

fn sample_pixel(q: vec2i) -> vec2i {
    let step = i32(frame.counts.w);
    return clamp(q*step+vec2i(step>>1),vec2i(0),vec2i(textureDimensions(depth))-1);
}
fn relative(p: vec2i) -> vec3f {
    let uv = (vec2f(p)+.5)/vec2f(textureDimensions(depth));
    let clip = vec4f(uv*vec2f(2.,-2.)+vec2f(-1.,1.),textureLoad(depth,p,0),1.);
    let at = frame.from_clip*clip;
    return at.xyz/max(1e-7,at.w);
}
fn vapour(point: vec3f) -> f32 {
    // Two different winds shear through each other. No camera-locked noise.
    let wind = frame.eye_time.w*vec3f(.132,.009,.054);
    let p = point-wind;
    let a = textureSampleLevel(field,repeat_linear,p*vec3f(.046,.124,.046),0.).r;
    let b = textureSampleLevel(field,repeat_linear,(p.zxy+wind.yzx*.53)*.146,0.).r;
    return smoothstep(.255,.747,.67*a+.33*b);
}

fn bank(r:Region, direction:vec3f, end:f32, offset:f32) -> f32 {
    let eye=frame.eye_time.xyz;
    let inv=select(vec3f(-1.),vec3f(1.),direction>=vec3f(0.))/max(abs(direction),vec3f(.000001));
    let p=(r.lo.xyz-eye)*inv;
    let q=(r.hi.xyz-eye)*inv;
    let enter=min(p,q);
    let leave=max(p,q);
    let a=max(max(enter.x,enter.y),max(0.,enter.z));
    let b=min(min(leave.x,leave.y),min(end,leave.z));
    if b<=a {return 0.;}
    let steps=min(frame.counts.z,3u+u32((b-a)*.96));
    let stride=(b-a)/f32(steps);
    var amount=0.;
    let extent=r.hi.xyz-r.lo.xyz;
    for (var k=0u;k<steps;k++){
        let at=eye+direction*(a+stride*(f32(k)+offset));
        let height=clamp((at.y-r.lo.y)/extent.y,0.,1.);
        let clearance=min(at.xz-r.lo.xz,r.hi.xz-at.xz);
        let fade=smoothstep(0.,min(2.8,min(extent.x,extent.z)*.22),min(clearance.x,clearance.y));
        let density=vapour(at);
        let air=(.054+2.9*density*density*density)*smoothstep(0.,.07,height)
               *(1.-smoothstep(.13+.3*density,.82+.18*density,height));
        amount+=fade*air;
    }
    return r.tint.a*amount*stride;
}

// Clip the ray to the *positive* cone before stepping. A bounding sphere
// alone wastes most samples on air outside narrow beams. Solving in the
// ray's nearest-point frame avoids cancellation near distant apertures.
fn cone_segment(l:Lamp,d:vec3f,radial:vec3f,interval:vec2f) -> vec2f {
    let v=dot(l.axis,d);
    let h=-dot(l.axis,radial);
    let k=l.outer*l.outer;
    let a=v*v-k;
    let b=v*h;
    let c=h*h-k*dot(radial,radial);
    var lo=interval.x;
    var hi=interval.y;
    if v>.00001 {lo=max(lo,-h/v);}
    else if v< -.00001 {hi=min(hi,-h/v);}
    else if h<=0. {lo=hi;}
    if abs(a)<.00001 {
        if b>.000001 {lo=max(lo,-c/(2.*b));}
        else if b< -.000001 {hi=min(hi,-c/(2.*b));}
        else if c<0. {lo=hi;}
    } else {
        let det=b*b-a*c;
        if det<0. {
            if a<0. {lo=hi;}
        } else {
            let root=sqrt(det);
            let near=(-b-root)/a;
            let far=(-b+root)/a;
            if a<0. {lo=max(lo,far); hi=min(hi,near);}
            else if v>0. {lo=max(lo,far);}
            else {hi=min(hi,near);}
        }
    }
    return vec2f(lo,hi);
}

fn shaft(l:Lamp,direction:vec3f,end:f32,offset:f32) -> vec3f {
    // Only march the part of the ray inside this source and in front of geometry.
    let delta=l.position-frame.eye_time.xyz;
    let t=dot(delta,direction);
    let radial=delta-direction*t;
    let perpendicular=dot(radial,radial);
    let radius2=l.range*l.range;
    let span2=radius2-perpendicular;
    if span2<=0. {return vec3f(0.);}
    let span=sqrt(span2);
    var segment=vec2f(max(-t,-span),min(end-t,span));
    let is_spot=l.outer>=0.;
    if is_spot {segment=cone_segment(l,direction,radial,segment);}
    let a=t+segment.x;
    let b=t+segment.y;
    if b<=a {return vec3f(0.);}
    let steps=min(frame.counts.z,4u+u32((b-a)*1.48));
    let stride=(b-a)/f32(steps);
    var sum=0.;
    for(var k=0u;k<steps;k++){
        let dist=a+stride*(f32(k)+mix(.5,offset,.18));
        let local=direction*dist-delta;
        let d2=dot(local,local);
        let inv=inverseSqrt(max(.0001,d2));
        var aperture=1.;
        if is_spot {
            let cosine=dot(l.axis,local)*inv;
            if cosine<=l.outer {continue;}
            aperture=smoothstep(l.outer,max(l.inner,l.outer+.0001),cosine);
        }
        let edge=max(0.,1.-d2/radius2);
        // Mild forward scattering, with a second broad lobe for side views.
        let phase=.74+.56*max(0.,(t-dist)*inv);
        let density=.36+vapour(l.position+local)*1.35;
        sum+=phase*aperture*density*edge*edge/(.56+d2);
    }
    // Analytic narrow lobe around the filament. It remains smooth even where
    // a coarse step would miss a small source, and fades at the depth plane.
    let halo=select(exp(-perpendicular*7.)*1.14*smoothstep(-.06,.22,end-t)*smoothstep(0.,.3,t),0.,is_spot);
    return l.color*l.power*l.scattering*(sum*stride+halo);
}

@fragment
fn integrate(@builtin(position) pixel:vec4f) -> @location(0) vec4f {
    let at=relative(sample_pixel(vec2i(pixel.xy)));
    let distance=length(at);
    let direction=at/max(distance,.00001);
    let end=min(distance,56.);
    // Interleaved static offsets suppress sample planes without temporal shimmer.
    let offset=.22+.56*fract(52.982*fract(dot(pixel.xy,vec2f(.06711056,.00583715))));
    var sky=vec3f(0.);
    var attenuation=0.;
    for(var i=0u;i<frame.counts.y;i++){
        let r=frame.regions[i];
        let optical=bank(r,direction,end,offset);
        attenuation+=optical;
        sky+=r.tint.rgb*optical;
    }
    let opacity=1.-exp(-min(attenuation,1.3));
    var light=vec3f(0.);
    for(var j=0u;j<frame.counts.x;j++){
        light+=shaft(frame.lamps[j],direction,end,offset);
    }
    return vec4f(sky*(opacity/max(attenuation,.00001))+light*(1.-opacity*.52),opacity);
}

@fragment
fn composite(@builtin(position) pixel:vec4f) -> @location(0) vec4f {
    // Reconstruct against depth before film grading. Do not scatter across
    // a silhouette, in particular the near hand, face or an opaque door.
    let centre=textureLoad(depth,vec2i(pixel.xy),0);
    let step=i32(frame.counts.w);
    let p=(pixel.xy-vec2f(f32(step>>1)+.5))/f32(step);
    let start=vec2i(floor(p));
    let f=fract(p);
    let last=vec2i(textureDimensions(scattering_map))-1;
    var total=vec4f(0.);
    var weights=0.;
    for(var n=0;n<4;n++){
        let ij=vec2i(n&1,n>>1);
        let q=clamp(start+ij,vec2i(0),last);
        let z=textureLoad(depth,sample_pixel(q),0);
        let w=select(1.-f,f,ij>vec2i(0));
        let diff=(centre-z)/(max(.0003,1.-centre)*.118);
        let weight=(w.x*w.y+.003)/(1.+diff*diff);
        total+=weight*textureLoad(scattering_map,q,0);
        weights+=weight;
    }
    return total/max(.068,weights);
}
