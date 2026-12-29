// @oreo {"title":{"zh":"极夜失联","en":"Polar blackout"},"color":true,"parameters":[{"id":"veil","zh":"冰雾浓度","en":"Spindrift","range":[0,1],"default":0.43,"step":0.01},{"id":"power","zh":"断电进度","en":"Power loss","range":[0,1],"default":0,"step":0.01},{"id":"pulse","zh":"信号干扰","en":"Signal loss","range":[0,1],"default":0,"step":0.01},{"id":"vignette","zh":"边缘压暗","en":"Lens falloff","range":[0,1],"default":0.38,"step":0.01}]}
// A photographed field over the existing simulation. Wind is fixed to the
// ground. Only interference and the lens roll-off belong to the receiver.
fn icehash(p: vec2f) -> f32 {
    var v = fract(p.xyx * vec3f(0.1031,0.1030,0.0973));
    v += dot(v, v.yzx + vec3f(33.33));
    return fract((v.x + v.y)*v.z);
}

fn icefield(p: vec2f) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let h = f*f*(3.0-2.0*f);
    let a = mix(icehash(i),icehash(i+vec2f(1,0)),h.x);
    let b = mix(icehash(i+vec2f(0,1)),icehash(i+vec2f(1,1)),h.x);
    return mix(a,b,h.y);
}

@fragment
fn main(input: VeraPixel) -> @location(0) vec4f {
    let px = input.position.xy;
    let src = vera_sample_color(px);
    let world = vera_world_at(px);
    let visible = vera_visibility(world);
    if visible == 0.0 || all(input.args == vec4f(0.0)) { return src; }
    let uv = (px - frame.viewport.xy)/frame.viewport.zw;
    let time = input.params.w;
    var rgb = src.rgb;

    // As the front of the outage crosses the field, extinguish the
    // magenta pool cast by relay lamps while preserving neutral snow.
    if input.args.y > 0.0 {
        let violet = smoothstep(0.013,0.085,min(rgb.b-rgb.g,(rgb.r-rgb.g)*2.8));
        let off = smoothstep(-0.06,0.06,1.22*input.args.y - uv.x - uv.y*0.1 - 0.06);
        let dusk = dot(rgb,vec3f(0.18,0.73,0.09))*vec3f(0.63,0.79,0.99);
        rgb = mix(rgb,dusk*0.42,off*violet);
    }

    if input.args.x>0.0 {
        let wind = vec2f(0.89,0.46);
        let p = vec2f(dot(world,wind),dot(world,vec2f(-wind.y,wind.x)));
        let gust = icefield(p*vec2f(0.0022,0.0054)-time*vec2f(0.29,0.026));
        let stria = icefield(p*vec2f(0.006,0.039)+vec2f(-time*1.49,gust*1.7));
        let edge = icefield(p*vec2f(0.014,0.118)+vec2f(-time*3.1,gust*2.1));
        let amount = (0.035 + 0.245*smoothstep(0.26,0.87,gust)*(0.28+stria+edge*0.21))*input.args.x;
        rgb = mix(rgb,vera_filter_color(vec3f(0.57,0.74,0.91)),amount);
    }
    if input.args.z > 0.0 {
        let band = vec2f(floor(px.y*0.047),floor(time*24.0));
        let broken = icehash(band);
        let fringe = input.args.z*(0.7+smoothstep(0.68,0.92,broken)*7.2);
        let off = vec2f(fringe,0.);
        let displaced = vec3f(vera_sample_color(px+off).r,src.g,vera_sample_color(px-off).b);
        let noise = icehash(floor(px*0.68)+band.y);
        let line = 0.5+0.5*cos(px.y*2.02+time*15.0);
        rgb = mix(rgb, displaced, input.args.z*0.69);
        rgb += vera_filter_color(vec3f(0.31,0.056,0.52)) * input.args.z *
            (0.045 + line*0.14 + noise*noise*0.32 + pow(broken,12.)*0.4);
    }
    let radius = (uv-0.5)*vec2f(1.25,1.);
    rgb *= 1.0-input.args.w*0.84*smoothstep(0.04,0.66,dot(radius,radius));
    return vec4f(mix(src.rgb,rgb,visible),src.a);
}
