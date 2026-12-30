// Branches share a seeded trunk. Birth, bright return stroke, dark afterimage.
fn jag(h:f32,seed:f32) -> f32 {
    let bend = (fx_noise(vec2f(h*6.3,seed))-0.5)*0.52;
    let crack = (fx_noise(vec2f(h*23.8,seed+0.31))-0.5)*0.22;
    let hair = fx_noise(vec2f(h*82.0,seed-4.3))-0.5;
    return (bend+crack+0.075*hair)*sin(h*3.14159);
}
fn fork(p:vec2f,h:f32,seed:f32,run:f32) -> f32 {
    let t = clamp((p.y-h)/0.31,0.0,1.0);
    let span = jag(h,seed) + t*run + jag(t,seed+8.4)*0.45;
    return fx_ring(p.x,span,0.007+0.011*(1.0-t))*step(h,p.y)*(1.0-smoothstep(0.69,1.0,t));
}
fn shade(f:Fx)->vec4f {
    let p = vec2f(f.local.x,f.uv.y);
    let t = f.phase;
    let seed = 35.0*f.seed;
    let d = abs(p.x-jag(p.y,seed));
    let forked = fork(p,0.22,seed,0.58)+fork(p,0.34,seed,-0.47)+fork(p,0.62,seed,0.41);
    let flash = 1.0 - smoothstep(0.17,0.27,t);
    let after = fx_ring(t,0.33,0.082);
    let returnStroke = fx_ring(t,0.54,0.09);
    let hot = max(flash,returnStroke);
    let core = exp(-d*d*2900.0);
    let glow = exp(-d*d*55.0);
    let body = (core+0.68*forked)*(hot+after);
    let arrival = smoothstep(p.y-0.12,p.y+0.1,t*13.0);
    let energy = clamp(body+glow*hot*0.69,0.0,1.0);
    let rgb = mix(f.p.xyz,vec3f(1.0),clamp(1.4*core+forked,0.0,1.0));
    return vec4f(mix(rgb,vec3f(0.035,0.025,0.08),after),energy*arrival*smoothstep(0.0,0.082,p.y)*(1.0-smoothstep(0.948,1.0,p.y)));
}
