fn shade(f:Fx)->vec4f {
    let d=length((f.pixel-f.origin)/f.zoom);
    let brightness=(.14+.91*exp(-d*d*.000008))*pow(1.-f.phase,2.);
    return vec4f(vec3f(.59,.45,.29)*brightness,f.strength);
}