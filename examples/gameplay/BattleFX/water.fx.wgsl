// An outward travelling bore followed by a broken train of wavelets.
fn shade(f:Fx)->vec4f{
    let p = f.local;
    let r = max(0.002,length(p));
    let n = p/r;
    let t = f.phase;
    let shape = fx_terrain(f.pixel);
    let q = f.world*vec2f(.029,.054);
    let eddy = fx_noise(q*0.41+t*n*0.96);
    let chop = fx_noise(q*1.28+t*vec2f(1.2,-2.0));
    let fleck = fx_noise(q*4.47-vec2f(1.7,0.57)*t);
    let front = .08+.86*(1.0-pow(1.0-t,1.47));
    let s = r-front+(eddy-.5)*.068+(chop-.5)*.031;
    let curl = fx_ring(s,.006,.041+.018*eddy);
    let angle = 86.0*s+2.4*eddy+1.8*chop+4.0*t;
    let wake = fx_ring(s,-.132,.147);
    let breaker = smoothstep(.36,.7,.42*chop+.27*eddy+.31*fleck);
    let ripple = (sin(angle)+sin(1.93*angle+fleck*1.21)*.37)*wake;
    let frothed = curl*(.45+.96*breaker)+.49*wake*breaker*max(.0,ripple);
    let displaced = n*(ripple*3.1+curl*9.5-3.8*fx_ring(s,-.055,.035));
    let bg = fx_scene(f.pixel+displaced*vec2f(1,.54)*f.zoom);
    let trough = fx_ring(s,-.058,.06)+.35*max(0.,-ripple);
    let caustic = .62*max(.0,ripple)*(.3+.7*chop);
    let light = vec3f(.86,.97,1.0)*(.55-.24*n.y-.13*n.x+.26*fleck);
    let rgb = bg.rgb*(1.-.41*trough)+vec3f(.0,.48,.68)*(caustic+.49*curl)+light*frothed;
    let wet = select(.70,mix(.17,1.,shape.x),shape.z>.5);
    let alpha = clamp(.83*wake+1.4*curl+trough,.0,1.)*(1.0-smoothstep(.89,1.,r))*wet*bg.a;
    return vec4f(rgb,alpha*f.strength);
}
