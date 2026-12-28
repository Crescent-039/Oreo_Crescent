// Geodesic drainage is encoded in the final two channels of the physical
// plane. Advect two patches out of phase so texture stretch never accumulates.
fn river_swirl(p:vec2f,time:f32)->vec4f{
    let uv=clamp(p/vec2f(textureDimensions(geo_field)),vec2f(0.0005),vec2f(0.9995));
    let flow=(textureSampleLevel(geo_field,geo_sampler,uv,3,0.).ba*255.-128.)/118.;
    let stamp=p/8.75+geo.drift.xy;
    let speed=flow*geo.sea.x*0.32;
    let a=fract(time*0.36);
    let b=fract(a+0.5);
    let p1=sea_tex(stamp-speed*a,0.45);
    let p2=sea_tex(stamp-speed*b,0.45);
    return mix(p2,p1,1.-abs(a*2.-1.));
}

// Rotate a school through a smooth orbit. A travelling spine bends the tail,
// and paired fins taper just behind the shoulder. All coordinates belong to
// the bed; foam and reflections will be drawn over these silhouettes.
fn fish_shape(q:vec2f,stroke:f32)->f32{
    let s=q.x;
    let a=abs(q.y+0.104*sin(5.9*s+stroke)*smoothstep(0.1,1.,-s));
    let body=length(vec2f((s-0.11)*1.76,a*6.95/(1.+0.46*s)));
    let fin=max(abs(s-0.16+a*0.83)*8.,a*3.74);
    let tail=max(abs(s+0.66-a*0.45)*6.,a*5.43);
    let joint=length(vec2f((s+0.43)*4.2,a*17.0));
    return 1.-smoothstep(0.76,1.19,min(min(body,joint),min(fin,tail)));
}

fn river_fish(p:vec2f,deep:f32,level:f32,t:f32)->f32{
    let world=vec2f(p.x-p.y,(p.x+p.y)*0.91);
    let cell=world/11.2+geo.drift.xy;
    let id=geo_grain(floor(cell));
    if id.x>level*0.69 || deep<0.22 {return 0.;}
    let large=id.y<0.17;
    let size=select(0.59,1.92,large);
    let spin=t*select(0.205,0.127,large)*(0.72+id.z*0.51)+id.y*6.28;
    let rot=vec2f(cos(spin),sin(spin));
    let at=(fract(cell)-0.5)*11.2;
    let q=vec2f(dot(at,vec2f(-rot.y,rot.x)),dot(at,rot)-2.56)/size;
    if dot(q,q)>select(6.5,1.2,large) {return 0.;}
    let stroke=9.0*spin+t*2.37;
    var school=fish_shape(q,stroke);
    if !large {
        for(var k=1;k<6;k++){
            let variation=geo_grain(vec2f(f32(k),id.y*49.+1.));
            let off=(variation.xy-0.5)*2.89+0.097*vec2f(sin(stroke),cos(stroke));
            school=max(school,fish_shape((q+off)*(1.09+variation.z*0.41),stroke+variation.x*5.));
        }
    }
    return school*smoothstep(0.23,0.68,deep)*(1.-smoothstep(4.6,5.5,max(abs(at.x),abs(at.y))));
}

fn water_contact(p:vec2f,noise:f32)->f32{
    var power=0.;
    for(var i=0u;i<u32(geo.options.z);i++){
        let splash=geo.splashes[i];
        let r=distance(p,splash.xy);
        if r>3.4 {continue;}
        let a=splash.z;
        let x=r-(0.16+2.96*sqrt(a))+(noise-0.5)*0.125;
        let crest=exp(-x*x*58.)+0.56*exp(-pow(abs(x+0.31),2.)*92.);
        power=max(power,crest*splash.w*splash.w);
    }
    return power;
}

fn rain_rings(p:vec2f,t:f32)->f32{
    let site=p*1.31+geo.drift.xy;
    let seed=geo_grain(floor(site));
    let tick=fract(t*1.25+seed.x);
    let r=length(fract(site)-vec2f(0.50)+0.24*(seed.yz-0.5));
    return (1.-smoothstep(0.008,0.057,abs(r-0.31*tick)))*(1.-tick)
        *smoothstep(0.,0.18,geo.air.y-seed.z*0.92);
}
