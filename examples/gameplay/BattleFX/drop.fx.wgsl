// A curved droplet with a trailing wake, refracted core and sun glint.
fn shade(f:Fx)->vec4f {
    let p = f.local;
    let height = p.y - 0.08;
    let taper = 0.67 + 0.2*height;
    let v = vec2f(p.x/taper,height*1.14);
    let r = length(v);
    let film = 1.0-smoothstep(0.51,0.89,r);
    let rim = fx_ring(r,0.56,0.21);
    let sparkle = exp(-8.0*dot(v+vec2f(0.16,0.31),v+vec2f(0.16,0.31)));
    let back = fx_scene(f.pixel-2.0*f.zoom*v).rgb;
    let body = mix(back, f.p.xyz, 0.47)+vec3f(rim*0.24+sparkle*0.66);
    return vec4f(body,film*f.strength);
}