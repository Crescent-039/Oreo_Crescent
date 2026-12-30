// A fan of separated, hot filaments around the line from muzzle to hit.
fn shade(f:Fx)->vec4f{
    let t=f.phase;
    let axis=f.uv.x;
    let along=sin(3.14159*axis);
    let n=fx_noise(vec2f(8.0*axis-f.age*0.11,15.0*f.seed));
    let radius=abs(f.local.y+0.24*along*(n-0.5));
    let ridge=exp(-radius*radius*97.0);
    let rays=exp(-radius*radius*5.6);
    let head=0.16+0.64*smoothstep(0.28,0.99,axis);
    let span=smoothstep(0.0,0.045,axis)*(1.0-smoothstep(0.94,1.0,axis));
    let bright=ridge+0.33*rays;
    let color=mix(f.p.xyz,vec3f(1.0,0.96,0.73),ridge*0.7);
    return vec4f(color,span*bright*head*f.strength*(1.0-t*0.75));
}