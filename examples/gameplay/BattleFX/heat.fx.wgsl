// Full battlefield pass. f.origin stays attached to the world point.
fn shade(f:Fx)->vec4f {
    let t = f.phase;
    let p = (f.pixel-f.origin)/f.zoom;
    let d = length(p);
    let a = 1.0-smoothstep(.02,1.,t);
    let hot = exp(-d*d*0.000011);
    let thin = fx_ring(d,17.0+470.0*t,.08*d+13.);
    let v = vec2f(0.7*sin(31.*t),cos(46.*t))*a*a;
    let uv = vec2f(p.x*0.035,p.y*.016+3.6*t);
    let q = vec2f(fx_noise(uv),fx_noise(uv*1.34+vec2f(12.4,t)))-vec2f(.5);
    let inner = smoothstep(0.0,0.082,1.0-max(abs(f.local.x),abs(f.local.y)));
    let shift = (v*2.35+q*hot*8.0 + p*thin*0.028)*f.strength*f.zoom*inner;
    let base = fx_scene(f.pixel+shift);
    let cr = fx_scene(f.pixel+shift*1.115);
    let cb = fx_scene(f.pixel+shift*0.91);
    let flash = (.22+.78*hot)*fx_ring(t,.077,.098);
    let rgb = vec3f(cr.r,base.g,cb.b)+vec3f(.0);
    return vec4f(rgb,min(cr.a,min(cb.a,base.a))*max(a,thin));
}
