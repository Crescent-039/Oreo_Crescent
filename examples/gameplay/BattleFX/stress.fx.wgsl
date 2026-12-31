// This coating is clipped against the moving object's visible silhouette.
fn shade(f:Fx)->vec4f {
    let p = f.pixel;
    let dx = vec2f(1.75*f.zoom,0.);
    let dy = dx.yx;
    let rim = 1.-fx_target(f,p+dx)*fx_target(f,p-dx)*fx_target(f,p+dy)*fx_target(f,p-dy);
    let base = fx_scene(p);
    let bar = (.57+.43*sin(f.tick*.39+f.world.y*.21));
    let hot = fx_noise(f.uv*34.+vec2f(f.seed*73.,f.phase*1.8));
    let wear = smoothstep(.46,.75,hot);
    let rgb = base.rgb*.73+f.p.xyz*(.18+.46*wear+.74*rim)*(.5+.5*bar);
    return vec4f(rgb,max(.32*wear+.32,.90*rim)*base.a*f.strength);
}
