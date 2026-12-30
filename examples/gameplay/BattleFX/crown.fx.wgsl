// Buoyant core, rolling cap and incandescent pockets fading into smoke.
fn lobe(p:vec2f,t:f32)->f32 {
    let q = p + vec2f(0.05*t,0.62*t);
    let whorl = vec2f(fx_noise(q*3.3),fx_noise(q*5.2+vec2f(4.7)))-vec2f(0.5);
    let b = q + 0.31*whorl;
    let coarse = fx_noise(b*4.8);
    let cells = fx_noise(b*9.6+vec2f(0.12*t));
    let fine = fx_noise(b*20.0+0.15*whorl);
    return 0.54*coarse+0.25*cells+0.14*fine+0.07*fx_noise(b*38.3);
}
fn shade(f:Fx)->vec4f {
    let t = f.phase;
    let v = f.local;
    let p = v+vec2f(4.8*f.seed,0);
    let n = lobe(p,t);
    let r = length(v*vec2f(1,1.16));
    let edge = r+0.65*(0.5-n);
    let body = (1.0-smoothstep(0.55,0.81,edge))*(1.0-smoothstep(0.89,1.0,r));
    let m = lobe(p-vec2f(0.025,0.043),t);
    let lit = clamp(0.51+2.85*(n-m)-0.34*v.y-0.16*v.x,0.03,1.0);
    let rolling = vec3f(0.115,0.086,0.082)+vec3f(0.53,0.46,0.39)*lit;
    let heat = clamp(1.11 - t*1.85 + n*1.31 + 0.23*v.y - 0.68*r,0.0,1.5);
    let ember = mix(vec3f(0.75,0.098,0.008),vec3f(1.25,0.53,0.06),smoothstep(0.3,0.8,heat));
    let blaze = mix(ember,vec3f(1.46,1.29,0.86),smoothstep(0.8,1.31,heat));
    let color = mix(rolling*f.light,blaze,smoothstep(0.18,0.75,heat));
    return vec4f(color,body*f.strength);
}
