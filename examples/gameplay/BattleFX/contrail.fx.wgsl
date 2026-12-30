// Adjacent quads share transverse coverage. Taper from the current tip.
fn shade(f:Fx)->vec4f {
    let s = (f.index+f.uv.x)/max(f.count,1.0);
    let y = abs(f.local.y);
    let grain = fx_noise(f.world*.18+vec2f(f.age*.025));
    let band = sin(s*17.0+f.tick*.3)*.15+0.85;
    let radius = .43+grain*.20-.34*s;
    let filament = 1.0-smoothstep(radius*.12,radius*.59,y);
    let halo = exp(-y*y*4.9);
    let rgb = mix(f.p.xyz,vec3f(1.),filament*.77);
    let alpha = (filament+.48*halo)*(1.0-smoothstep(.02,1.,s))*band;
    return vec4f(rgb,alpha*f.strength);
}
