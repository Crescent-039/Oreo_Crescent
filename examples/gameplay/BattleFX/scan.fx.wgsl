// Per-sprite coating from final visible coverage, including turret and hull.
fn shade(f: Fx) -> vec4f {
    let v = f.local;
    let stepSize = 1.7 * max(0.85,f.zoom);
    let d = vec2f(stepSize,0);
    let surround = fx_target(f,f.pixel+d.xy)*fx_target(f,f.pixel-d.xy)
                  *fx_target(f,f.pixel+d.yx)*fx_target(f,f.pixel-d.yx);
    let n = fx_noise(floor(v*22.0)+vec2f(f.seed*87.0));
    let height = 0.5 - v.y*0.9 + (n-0.5)*0.14;
    let k = 1.4*smoothstep(0.0,0.78,f.phase);
    let line = fx_ring(height,k,0.055);
    let fill = 1.0-smoothstep(k-0.15,k+0.07,height);
    let base = fx_scene(f.pixel).rgb;
    let stripes = 0.5 + 0.5*cos(2.05*f.pixel.y-0.88*f.age);
    let lit = dot(base,vec3f(0.26,0.6,0.14));
    let rim = (1.0-surround)*1.35;
    let coated = f.p.xyz*(0.18+0.8*lit+0.11*stripes+rim);
    let rgb = coated + vec3f(1.0,0.88,0.69)*line;
    return vec4f(rgb,(0.84*fill+line)*f.strength);
}
