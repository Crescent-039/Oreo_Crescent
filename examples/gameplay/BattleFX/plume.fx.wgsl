// Analytic puff. A soft ragged silhouette, rising lobes and self-shadow.
fn cloudShape(p: vec2f, t: f32, n: f32) -> f32 {
    let v = p*vec2f(1.0,1.05) + vec2f(13.3*n,0.27*t+33.0*n);
    let bend = fx_noise(v*2.5);
    let q = v + vec2f(bend*0.26,-0.23*bend);
    let fold = fx_noise(q*5.0-vec2f(0.05*t,0.3*t));
    let ridge = 1.0-abs(2.0*fx_noise(q*9.5+vec2f(0.08*t,0.05*t))-1.0);
    return 0.51*bend+0.32*fold+0.115*ridge+0.055*fx_noise(q*23.0);
}
fn shade(f:Fx)->vec4f {
    let t = f.phase;
    let p = f.local;
    let density = cloudShape(p,t,f.seed);
    let r = length(p+vec2f(0,0.08));
    let hull = 0.69+(density-0.5)*0.56;
    let alpha = (1.0-smoothstep(hull-0.36,hull+0.125,r))*(0.39+0.44*density);
    let shadow = cloudShape(p-vec2f(0.04,0.065),t,f.seed);
    let light = clamp(0.54+1.9*(density-shadow)-0.37*p.y-0.24*p.x,0.04,1.15);
    let body = f.p.xyz*(0.35+0.93*light)*f.light;
    let flash = fx_ring(t,0.52+0.12*f.seed,0.022) * max(0.0,1.0-r);
    let rgb = body + vec3f(0.34,0.51,1.0)*flash*f.q.y;
    return vec4f(rgb,alpha*f.strength*(1.0-smoothstep(0.85,1.0,r)));
}
