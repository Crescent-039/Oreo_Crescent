// Spatially uneven column with a travelling hot front, dark cores optional.
fn shade(f: Fx) -> vec4f {
    let x = f.local.x;
    let h = f.uv.y;
    let path = select(h,1.0-h,f.q.x>0.0);
    let head = f.phase*2.1;
    let hit = smoothstep(path-0.08,path+0.08,head);
    let tail = 1.0 - smoothstep(path+0.53,path+1.13,head);
    let n = fx_noise(vec2f(18.0*x,4.0*path-3.5*head+f.seed));
    let w = x/(0.76+0.35*n+0.18*sin(h*13.0+2.0*f.tick));
    let core = exp(-w*w*295.0);
    let glow = exp(-w*w*9.0);
    let filaments = pow(max(0.0,n),5.0)*exp(-18.0*w*w);
    let face = fx_ring(path,head-0.11,0.14);
    let rim = fx_ring(abs(w),0.11,0.04);
    let red = select(vec3f(1),vec3f(0.015,0.0,0.018),f.q.y>0.0);
    let rgb = mix(f.p.xyz*(0.8+1.1*n+rim),red,core)+face*0.42;
    return vec4f(rgb,clamp(core+glow*0.72+filaments*6.0+rim,0.0,1.0)*hit*tail*f.strength);
}
