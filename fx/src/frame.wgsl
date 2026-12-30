// The host appends the artist's functions and a fixed entry point.
// Pixel coordinates are absolute in the battlefield composition.
struct PrFrame {
    size: vec4f,        // target pixels, tick, sRGB conversion
    clip: vec4f,        // left, top, right, bottom (exclusive)
    camera: vec4f,      // projected origin, zoom, available terrain
    light: vec4f,       // scene tint, quality
};
struct PrFog { origin: vec2f, enabled: u32, fog_strength: u32 };
@group(0) @binding(0) var<uniform> pr_frame: PrFrame;
@group(0) @binding(1) var pr_scene: texture_2d<f32>;
@group(0) @binding(2) var pr_linear: sampler;
@group(0) @binding(3) var pr_depth: texture_depth_2d;
@group(0) @binding(4) var pr_owners: texture_2d<u32>;
@group(0) @binding(5) var pr_fog: texture_2d<f32>;
@group(0) @binding(6) var<uniform> pr_fog_params: PrFog;
@group(0) @binding(7) var pr_terrain: texture_2d<f32>;
@group(1) @binding(0) var pr_art: texture_2d<f32>;

struct Fx {
    pixel: vec2f, uv: vec2f, local: vec2f, world: vec2f,
    origin: vec2f, destination: vec2f, center: vec2f, halfSize: vec2f,
    age: f32, duration: f32, phase: f32, strength: f32,
    index: f32, count: f32, seed: f32, tick: f32,
    p: vec4f, q: vec4f, zoom: f32, light: vec3f,
    quality: f32, atlas: vec2f, frames: f32, frame: f32,
    owner: u32, screen: vec2f, angle: f32, altitude: f32,
};

struct PrIn {
    @location(0) area: vec4f,
    @location(1) rotation: vec4f,
    @location(2) ends: vec4f,
    @location(3) time: vec4f,
    @location(4) p: vec4f,
    @location(5) q: vec4f,
    @location(6) art: vec4f,
    @location(7) identity: vec4f,
    @location(8) extra: vec2f,
};
struct PrPixel {
    @builtin(position) pos: vec4f,
    @location(0) local: vec2f,
    @location(1) @interpolate(flat) area: vec4f,
    @location(2) @interpolate(flat) rotation: vec4f,
    @location(3) @interpolate(flat) ends: vec4f,
    @location(4) @interpolate(flat) time: vec4f,
    @location(5) @interpolate(flat) p: vec4f,
    @location(6) @interpolate(flat) q: vec4f,
    @location(7) @interpolate(flat) art: vec4f,
    @location(8) @interpolate(flat) identity: vec4f,
    @location(9) @interpolate(flat) extra: vec2f,
};
@vertex
fn pr_vertex(@builtin(vertex_index) vertex: u32, inst: PrIn) -> PrPixel {
    let vertices = array<vec2f, 6>(vec2f(-1,-1), vec2f(1,-1), vec2f(-1,1),
                                   vec2f(-1,1), vec2f(1,-1), vec2f(1,1));
    let local = vertices[vertex];
    let d = local * inst.area.zw;
    let cs = inst.rotation.xy;
    let pixel = inst.area.xy + d.x * cs + d.y * vec2f(-cs.y, cs.x);
    let ndc = (pixel/pr_frame.size.xy - vec2f(0.5))*vec2f(2,-2);
    return PrPixel(vec4f(ndc,0,1),local,inst.area,inst.rotation,inst.ends,inst.time,
                   inst.p,inst.q,inst.art,inst.identity,inst.extra);
}

fn pr_limit(p: vec2f) -> vec2f {
    let lo = pr_frame.clip.xy + vec2f(0.5);
    let hi = pr_frame.clip.zw - vec2f(0.5);
    return clamp(select(lo,p,abs(p)<vec2f(1e7)),lo,hi);
}
fn fx_world(p: vec2f) -> vec2f {
    let delta = select(0.015625,0.0,pr_frame.camera.z==1.0);
    return pr_frame.camera.xy + (pr_limit(p)-vec2f(delta))/pr_frame.camera.z;
}
fn fx_visibility(p: vec2f) -> f32 {
    if pr_fog_params.enabled == 0u { return 1.0; }
    let at = vec2i(floor(fx_world(p) - pr_fog_params.origin));
    if any(at < vec2i(0)) || any(at >= vec2i(textureDimensions(pr_fog))) { return 0.0; }
    return smoothstep(10.0,64.0,textureLoad(pr_fog,at,0).r*255.0);
}
fn pr_encode(v: vec3f) -> vec3f {
    return select(1.055*pow(max(v,vec3f(0)),vec3f(1.0/2.4))-vec3f(0.055),12.92*v,v<=vec3f(0.0031308));
}
fn pr_decode(v: vec3f) -> vec3f {
    return select(pow((v+vec3f(0.055))/1.055,vec3f(2.4)),v/12.92,v<=vec3f(0.04045));
}
fn fx_scene(p: vec2f) -> vec4f {
    let s = textureSampleLevel(pr_scene,pr_linear,pr_limit(p)/pr_frame.size.xy,0.0);
    let rgb = select(s.rgb,pr_encode(s.rgb),pr_frame.size.w>0.5);
    return vec4f(rgb,1)*fx_visibility(p);
}
fn fx_depth(p: vec2f) -> f32 {
    if fx_visibility(p)<0.999 { return 1.0; }
    return textureLoad(pr_depth, vec2i(pr_limit(p)), 0);
}
fn fx_soft(p: vec2f, z: f32, softness: f32) -> f32 {
    return smoothstep(0.0,max(abs(softness),0.000001),fx_depth(p)-z);
}
fn pr_id(p: vec2f) -> u32 {
    if fx_visibility(p)<0.999 { return 0u; }
    return textureLoad(pr_owners,vec2i(pr_limit(p)),0).r;
}
fn fx_object(p: vec2f) -> f32 {
    return select(0.0,1.0,pr_id(p)!=0u);
}
fn fx_target(f: Fx, p: vec2f) -> f32 {
    return select(0.0,1.0,f.owner!=0u && pr_id(p)==f.owner);
}
// x water, y elevation, z coverage. Zero coverage means no material data.
fn fx_terrain(p: vec2f) -> vec3f {
    if pr_frame.camera.w<0.5 || fx_visibility(p)<0.999 { return vec3f(0); }
    let t = textureLoad(pr_terrain,vec2i(pr_limit(p)),0);
    return vec3f(t.r,round(t.b*255.0)-128.0,t.a);
}
fn fx_frame(f: Fx, uv: vec2f, index: f32) -> vec4f {
    let n = clamp(floor(index),0.0,max(0.0,f.frames-1.0));
    let grid = max(f.atlas,vec2f(1));
    let tile = vec2f(n%grid.x,floor(n/grid.x));
    let inset = 0.5*grid/vec2f(textureDimensions(pr_art));
    let at = (tile + clamp(uv,inset,vec2f(1)-inset))/grid;
    return textureSampleLevel(pr_art,pr_linear,at,0.0);
}
fn fx_image(f: Fx, uv: vec2f) -> vec4f {
    return fx_frame(f,uv,f.frame*max(0.0,f.frames-1.0)+0.5);
}
// Linearly interpolate neighbouring slices of a PNG volume atlas.
fn fx_volume(f: Fx, uvw: vec3f) -> vec4f {
    let z = clamp(uvw.z,0.0,1.0)*max(0.0,f.frames-1.0);
    return mix(fx_frame(f,uvw.xy,z),fx_frame(f,uvw.xy,z+1.0),fract(z));
}
fn fx_hash(p: vec2f) -> f32 {
    var a = fract(vec3f(p.xyx)*vec3f(0.1031,0.1030,0.0973));
    a += dot(a,a.yzx+vec3f(33.33));
    return fract((a.x+a.y)*a.z);
}
fn fx_noise(p: vec2f) -> f32 {
    let i = floor(p);
    let w = fract(p);
    let u = w*w*(vec2f(3)-2.0*w);
    return mix(mix(fx_hash(i),fx_hash(i+vec2f(1,0)),u.x),
               mix(fx_hash(i+vec2f(0,1)),fx_hash(i+vec2f(1)),u.x),u.y);
}
fn fx_ring(r: f32, center: f32, width: f32) -> f32 {
    let d = (r-center)/max(abs(width),0.0001);
    return exp(-d*d);
}
