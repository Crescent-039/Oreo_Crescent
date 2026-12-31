// A bounded refractive lens. p.xyz tint, p.w refraction in pixels.
fn shade(f: Fx) -> vec4f {
    let v = f.local;
    let r = length(v);
    let disk = 1.0 - smoothstep(0.93,1.0,r);
    let z = sqrt(max(0.0,1.0-r*r));
    let age = f.age * 0.075;
    let swirl = fx_noise(v*4.0 + vec2f(0.5*age,age));
    let scan = fx_ring(r,fract(0.36*age),0.036);
    let caustic = fx_ring(r,0.82 + 0.024*sin(age*1.7+v.y*8.0),0.026);
    let band = sin(v.y*39.0 - z*12.0 + age + swirl*6.0);
    let arc = pow(max(0.0,band),12.0)*smoothstep(0.32,0.94,r);
    let twist = vec2f(-v.y,v.x)*(0.36*sin(age)+0.15*swirl);
    let d = (v + twist) * f.p.w*f.zoom*f.strength * (0.65*z+0.23*band+0.8*scan);
    let base = fx_scene(f.pixel+d).rgb;
    let split = vec3f(fx_scene(f.pixel+d*1.14).r,base.g,fx_scene(f.pixel+d*0.86).b);
    let light = max(0.0,dot(vec3f(v,z),normalize(vec3f(-0.48,-0.72,0.53))));
    let fresnel = pow(1.0-z,1.55);
    let energy = 0.15 + 0.30*swirl + 0.35*scan+0.72*caustic + arc + 1.7*fresnel;
    let rgb = split*vec3f(0.46,0.74,0.89)+f.p.xyz*energy + pow(light,20.0)*vec3f(0.6,0.88,1.0);
    return vec4f(rgb,disk);
}
