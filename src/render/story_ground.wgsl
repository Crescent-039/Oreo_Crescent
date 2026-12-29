
// Story workshop. A physical cell is two terrain triangles. Coordinates
// below are local to the authored guide, in cells, not screen pixels.
// The CPU emits no vertices for unseen or invalid cells. The shader
// draws into the live ground pass, before units, never into its cache.
struct GuideVertex {
    @builtin(position) clip: vec4f,
    @location(0) at: vec2f,
    @location(1) @interpolate(flat) extent: vec2f,
    @location(2) @interpolate(flat) ink: vec4f,
    @location(3) @interpolate(flat) knobs: vec4f,
    @location(4) @interpolate(flat) caps: u32,
};

@vertex
fn vs_guide(@builtin(vertex_index) i: u32, tile: Instance) -> GuideVertex {
    let corners = array<u32,6>(0u, 1u, 2u, 2u, 1u, 3u);
    let k = corners[i];
    let edge = vec2f(f32(k & 1u),f32(k >> 1u));
    let xy = tile.position + vec2f((edge.x-edge.y)*30.,(edge.x+edge.y)*15.+tile.fx_params[k]);
    let uv = (xy-camera.camera_pos) * camera.zoom / camera.screen_size;
    var o: GuideVertex;
    o.clip = vec4f(uv*vec2f(2.,-2.)+vec2f(-1.,1.),0.,1.);
    o.at = (tile.size-tile.uv_origin)+edge-0.5;
    o.extent = tile.uv_size-tile.uv_origin;
    o.ink = vec4f(tile.tint,tile.alpha_rotation.x);
    o.knobs = vec4f(tile.depth,tile.alpha_rotation.yzw);
    o.caps = tile.fx_flags;
    return o;
}

fn guide_band(d:f32, half_width:f32, aa:f32) -> f32 {
    return 1.-smoothstep(half_width-aa,half_width+aa,abs(d));
}

@fragment
fn fs_guide(g:GuideVertex) -> @location(0) vec4f {
    let p = g.at;
    let phase = g.knobs.y;
    let pulse = 0.5+0.5*cos(phase*6.2831853);
    let aa = clamp(0.45*length(fwidth(p)),0.007,0.074);
    let w = max(0.022,aa*0.89);
    var peak = 0.;
    var glow = 0.;
    var shade = 0.;
    var core = 0.;
    if g.knobs.x > 1.5 {
        // The chainage at each waypoint keeps chevrons in step through bends.
        let span = max(length(g.extent),0.001);
        let tangent = g.extent/span;
        let u = dot(p,tangent);
        let side = abs(dot(p,vec2f(-tangent.y,tangent.x)));
        let along = g.knobs.w + u;
        let leg = step(0.,u)*(1.-step(span,u));
        let dash = 1.-smoothstep(0.23-aa,0.23+aa,abs(fract(along*1.42)-0.5));
        let tip = (fract((along-phase*2.4)/2.4+0.5)-0.5)*2.4;
        let arrow = guide_band(tip+side*1.12,1.74*w,aa) * (1.-smoothstep(0.18,0.22+aa,side));
        let spine = guide_band(side,w,aa)*(0.28+0.64*dash)*smoothstep(0.18,0.32,abs(tip));
        let corner = length(p-g.extent);
        let end = select(0.064,0.245,(g.caps & 2u)!=0u);
        let hub = max(guide_band(corner-end,w,aa),guide_band(corner,1.4*w,aa));
        let dot0 = select(0.,guide_band(length(p)-0.115,w,aa),(g.caps & 1u)!=0u);
        peak = max(max(hub,dot0),max(arrow,spine)*leg);
        core = arrow*leg;
        glow = (0.16*exp(-side*9.)+0.26*exp(-abs(tip+side)*13.)*(1.-smoothstep(0.12,0.35,side)))*leg;
        shade = max(max(guide_band(corner-end,w*2.6,aa),guide_band(corner,w*3.,aa)),
            max(guide_band(side,w*2.5,aa)*(0.24+0.72*dash),
                guide_band(tip+side*1.12,3.5*w,aa)*(1.-smoothstep(0.2,0.26,side)))*leg);
    } else {
        let circle = g.knobs.x<0.5;
        let v = p - g.extent*0.5;
        let q = abs(v) - abs(g.extent)*0.5 - 0.5;
        let box_distance = min(max(q.x,q.y),0.)+length(max(q,vec2f(0.)));
        let r = g.knobs.z;
        let d = select(box_distance,length(p)-r,circle);
        let walk = select(select(v.y,v.x,q.y>q.x),atan2(p.y,p.x)*max(1.,round(r*1.52))/3.14159265,circle);
        let focus = select(max(-q.x,-q.y), min(abs(v.x),abs(v.y)),circle);
        let gate = 1.-smoothstep(0.36,0.43,focus);
        let dashed = 1.-smoothstep(0.30-aa,0.30+aa,abs(fract(walk+0.5)-0.5));
        let cut = max(gate,dashed);
        let rim = guide_band(d,w*1.15,aa)*cut;
        let lip = guide_band(d+0.105,w*0.65,aa)*gate;
        let interior = 1.-smoothstep(-aa,aa,d);
        let hatching = guide_band(fract((v.x+v.y)*1.15)-0.5,0.065,aa);
        core = max(lip,rim*gate);
        peak = max(lip,rim)*(0.76+0.20*pulse);
        glow = (0.095+0.14*pulse)*exp(-abs(d)*7.) +
             (0.039+0.035*pulse+0.036*hatching)*interior;
        shade = guide_band(d,w*2.8,aa)*cut;
    }
    let a = clamp(max(peak+glow,shade*0.60),0.,1.);
    let c = mix(g.ink.rgb*0.13,mix(g.ink.rgb,vec3f(1.),0.50*core),
                clamp((peak+glow)/max(a,0.001),0.,1.));
    return vec4f(c,a*g.ink.a);
}
