// Pressure and condensation. Use a flattened quad for a wave on the ground.
fn shade(f: Fx) -> vec4f {
    let v = f.local;
    let a = f.phase;
    let n = fx_noise(v*14.0-vec2f(a*1.2,a));
    let reach = 0.03+0.90*(1.0-pow(1.0-a,max(0.1,f.p.w)));
    let r = length(v);
    let d = r + (n-0.5)*0.022;
    let edge = fx_ring(d,reach,0.012+0.024*a);
    let ridge = fx_ring(d,reach-0.035,0.008);
    let skirt = fx_ring(d,reach-0.095,0.075);
    let z = sqrt(max(0.0,reach*reach-r*r));
    let shell = smoothstep(0.0,0.039,reach-r) * (1.0-0.86*z/max(reach,0.04));
    let crest = edge*0.67 + ridge*0.32 + skirt*(0.12+0.24*n);
    let lens = clamp(f.q.x,0.0,1.0);
    let pressure = shell*(0.29+0.06*n)+0.27*edge+0.15*ridge+0.1*skirt*n;
    let weight = mix(crest,pressure,lens);
    let offset = v*(8.0*edge-3.0*skirt+2.0*shell)*f.zoom*f.strength;
    let back = fx_scene(f.pixel-offset).rgb;
    let tint = mix(back, f.p.xyz,clamp(weight*f.strength,0.0,0.91));
    return vec4f(tint,(1.0-smoothstep(0.46,1.0,a))*(1.0-smoothstep(0.94,1.0,r)));
}
