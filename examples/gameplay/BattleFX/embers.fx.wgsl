fn shade(f:Fx)->vec4f {
    let p = f.local;
    let r = length(p);
    let v = f.world*0.085;
    let n = fx_noise(v*1.9);
    let cracks = abs(fx_noise(v*0.46+n*vec2f(0.5))-0.49);
    let hot = exp(-cracks*44.0);
    let heat = (0.45+0.55*fx_noise(v+vec2f(f.age*0.076)))*hot;
    let burn = vec3f(0.11,0.07,0.053)+n*vec3f(0.11,0.095,0.085);
    let incandescent = vec3f(1.5,0.86,0.04)*heat*(1.0-f.phase);
    return vec4f(burn+incandescent,(1.0-smoothstep(0.15,0.89+0.1*n,r))*f.strength);
}
