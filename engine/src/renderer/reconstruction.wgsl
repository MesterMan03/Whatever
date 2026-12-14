// All inputs are resolved, linear scene colour. The UI is composited afterwards.
struct View {
    previous_from_current: mat4x4f,
    pixel: vec2f,
    sharpness: f32,
    scale: f32,
}
@group(0) @binding(0) var current: texture_2d<f32>;
@group(0) @binding(1) var linear_sampler: sampler;
@group(0) @binding(2) var<uniform> view: View;
@group(0) @binding(3) var previous: texture_2d<f32>;
@group(0) @binding(4) var depth: texture_depth_2d;
@group(0) @binding(5) var analysis: texture_2d<f32>;
@group(0) @binding(6) var motion: texture_2d<f32>;

struct Vertex {
    @builtin(position) clip: vec4f,
    @location(0) uv: vec2f,
}
@vertex
fn triangle(@builtin(vertex_index) n: u32) -> Vertex {
    let uv = vec2f(f32((n << 1u) & 2u), f32(n & 2u));
    return Vertex(vec4f(uv * vec2f(2., -2.) + vec2f(-1., 1.), 0., 1.), uv);
}

fn read_now(uv: vec2f) -> vec3f {
    return textureSampleLevel(current, linear_sampler, uv, 0.).rgb;
}
fn read_before(uv: vec2f) -> vec3f {
    return textureSampleLevel(previous, linear_sampler, uv, 0.).rgb;
}
fn luma(c: vec3f) -> f32 {
    return dot(c, vec3f(.2126, .7152, .0722));
}

// Collapse the two positive lobes of each Catmull-Rom axis into one
// bilinear tap. Discard the four small corner products and renormalize.
@fragment
fn reconstruct(v: Vertex) -> @location(0) vec4f {
    if (view.scale == 1.) {
        return textureLoad(current, vec2i(v.clip.xy), 0);
    }
    let texel = v.uv / view.pixel;
    let centre = floor(texel - .5) + .5;
    let t = texel - centre;
    let left = -.5 * t * (1.-t) * (1.-t);
    let right = -.5 * t * t * (1.-t);
    let span = 1. - left - right;
    let pivot = (centre + (.5*t + 2.*t*t - 1.5*t*t*t)/span) * view.pixel;
    let base = read_now(pivot);
    let west = read_now(vec2f((centre.x-1.)*view.pixel.x, pivot.y));
    let east = read_now(vec2f((centre.x+2.)*view.pixel.x, pivot.y));
    let north = read_now(vec2f(pivot.x, (centre.y-1.)*view.pixel.y));
    let south = read_now(vec2f(pivot.x, (centre.y+2.)*view.pixel.y));
    let negative = (west*left.x + east*right.x)*span.y
                 + (north*left.y + south*right.y)*span.x;
    let cubic = (base * span.x*span.y + negative) / (1. - (1.-span.x)*(1.-span.y));
    // Guard both very dark detail and bright edges against coloured halos.
    let low = min(base, min(min(west, east), min(north, south)));
    let high = max(base, max(max(west, east), max(north, south)));
    let detail = base - .25*(west+east+north+south);
    let strength = .32*view.sharpness / (1. + 4.*luma(high-low));
    let margin = min(.012*(high-low), vec3f(.002));
    return vec4f(clamp(cubic + detail*strength, max(low-margin, vec3f(0.)), high+margin), 1.);
}

// Prefilter to quarter resolution for matching. Camera motion comes from
// depth in the current real frame, including perspective and parallax.
// The same depth sample is legal at sample zero on a multisampled view.
@fragment
fn analyse(v: Vertex) -> @location(0) vec4f {
    let uv = v.uv;
    let px = min(vec2i(uv/view.pixel), vec2i(textureDimensions(depth))-1);
    let z = textureLoad(depth, px, 0);
    let prior = view.previous_from_current * vec4f(uv*vec2f(2.,-2.)+vec2f(-1.,1.), z, 1.);
    let prior_uv = prior.xy/max(prior.w, .0001)*vec2f(.5,-.5)+.5;
    let travel = select(vec2f(0.), (uv-prior_uv)/view.pixel,
                        prior.w > 0. && all(abs(uv-prior_uv) < vec2f(.32)));
    let a = view.pixel;
    let b = vec2f(-a.x,a.y);
    let before = .25*(read_before(uv+a)+read_before(uv-a)+read_before(uv+b)+read_before(uv-b));
    let after = .25*(read_now(uv+a)+read_now(uv-a)+read_now(uv+b)+read_now(uv-b));
    return vec4f(sqrt(max(vec2f(0.), vec2f(luma(before), luma(after)))), travel);
}

fn field(uv: vec2f) -> vec4f {
    return textureSampleLevel(analysis, linear_sampler, uv, 0.);
}
struct Patch {
    centre: f32,
    ring: vec4f,
}
fn neighbourhood(uv: vec2f, channel: u32) -> Patch {
    let d = 4.*view.pixel;
    let u = vec2f(d.x,0.);
    let w = vec2f(0.,d.y);
    return Patch(field(uv)[channel],
        vec4f(field(uv+u)[channel], field(uv-u)[channel], field(uv+w)[channel], field(uv-w)[channel]));
}
fn difference(a: Patch, b: Patch) -> f32 {
    return .4*abs(a.centre-b.centre) + .15*dot(abs(a.ring-b.ring),vec4f(1.));
}

// Estimate motion in both directions. Each displacement is expressed as
// previous -> current in source pixels, including the backward search.
// A regularizer keeps untextured areas attached to the camera prediction.
fn search(uv: vec2f, channel: u32, prediction: vec2f) -> vec2f {
    let source = neighbourhood(uv, channel);
    let dest = 1u-channel;
    let delta = select(view.pixel,-view.pixel,channel==1u);
    var best = prediction;
    var error = difference(source, neighbourhood(uv+prediction*delta,dest));
    if (error <= .012) { return best; }
    let still = difference(source,neighbourhood(uv,dest))+.003;
    if (still < error) {
        best = vec2f(0.);
        error = still;
    }
    // Seed independent motion along long silhouettes before refining.
    // Test the same radius in each direction so the search is symmetric.
    var axis = vec2f(4.,0.);
    for (var i=0; i<4; i++) {
        for (var r=1; r<=8; r++) {
            let trial = axis*f32(r);
            let cost = difference(source, neighbourhood(uv+trial*delta,dest))
                     + .00048*length(trial-prediction);
            if (cost < error) {
                best = trial;
                error = cost;
            }
        }
        axis = vec2f(-axis.y,axis.x);
    }
    var step = 8.;
    for (var level=0; level<4; level++) {
        if (error <= .006) { break; }
        let base = best;
        var axis = vec2f(step,0.);
        for (var i=0; i<4; i++) {
            let trial = base+axis;
            let cost = difference(source, neighbourhood(uv+trial*delta,dest))
                     + .00048*length(trial-prediction);
            if (cost < error) {
                best = trial;
                error = cost;
            }
            axis = vec2f(-axis.y,axis.x);
        }
        step *= .5;
    }
    return best;
}
@fragment
fn estimate(v: Vertex) -> @location(0) vec4f {
    let motion_hint = field(v.uv).zw;
    // Reprojection is subpixel accurate on the static scene. Block
    // matching on a rotating view aliases at railings, print and steps.
    // Follow the measured camera field through a pan instead.
    if (length(motion_hint) > .25) {
        let middle = field(v.uv + .5*view.pixel*motion_hint).zw;
        return vec4f(middle,middle);
    }
    return vec4f(search(v.uv,0u,motion_hint),search(v.uv,1u,motion_hint));
}

fn velocity(uv: vec2f) -> vec4f {
    return textureSampleLevel(motion,linear_sampler,uv,0.);
}
// Evaluate a real midpoint. Refine both velocities at the estimated
// endpoints. Suppress the older sample where motion disagrees or newly
// uncovered content has no valid history.
@fragment
fn interpolate(v: Vertex) -> @location(0) vec4f {
    let half_pixel = .5*view.pixel;
    let seed = velocity(v.uv);
    let f = velocity(v.uv - half_pixel*seed.xy).xy;
    let b = velocity(v.uv + half_pixel*seed.zw).zw;
    let mismatch = smoothstep(1., 6., length(f-b));
    let camera = field(v.uv).zw;
    let offset = half_pixel*select(mix(.5*(f+b),b,mismatch),seed.xy,length(camera)>.25);
    let a = v.uv-offset;
    let z = v.uv+offset;
    let older = read_before(a);
    let newer = read_now(z);
    let changed = smoothstep(.042,.27,luma(abs(older-newer)));
    var trust = .5*(1.-max(changed,mismatch));
    if (any(abs(a-.5)>vec2f(.5))) { trust=0.; }
    if (any(abs(z-.5)>vec2f(.5))) { trust=1.; }
    return vec4f(mix(newer,older,trust),1.);
}
