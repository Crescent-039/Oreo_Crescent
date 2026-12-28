// These are short optical effects. The field, outlet and contact history
// remain authoritative even when the quality control is turned down.
fn motion_quality()->f32 {
    return geo.look.y*geo.finish.w;
}

fn river_silt(deep:f32, bed:vec4f)->f32 {
    let mud=geo.air.y*geo.climate.y;
    let rim=1.-smoothstep(0.08,0.92,deep);
    // Suspended fines gather on the inside of a bend in heavy rain.
    return motion_quality()*mud*(0.16+0.68*rim)*(0.49+0.48*bed.y);
}

fn sun_pool(bed:vec2f, p:vec2f, ripple:vec2f, flow:vec2f, t:f32)->f32 {
    let q=bed*vec2f(0.31,0.39)+geo.drift.xy+0.14*ripple;
    let a=sea_tex(q+vec2f(0.051,-0.058)*t,0.72);
    let b=sea_tex(q.yx*1.56+vec2f(-0.029,0.047)*t-0.056*flow.yx+0.09*a.gr,0.91);
    let net=abs((a.rg-0.5)+(b.gr-0.5)*0.83);
    let focus=1.-smoothstep(0.004,0.062,min(net.x,net.y));
    let refract=smoothstep(0.19,0.85,a.b+0.32*b.b);
    return focus*refract*(0.36+0.64*smoothstep(0.41,0.68,p.x+p.y*0.24));
}

// Small patches of glassy shore ice survive in slow pockets first. Leave
// the centre navigable and let the wake and splash layers break the cover.
fn winter_edge(b:vec4f,deep:f32)->f32 {
    if geo.climate.x<0.38 || deep>0.77 {return 0.;}
    let cold=smoothstep(0.38,0.94,max(geo.climate.x,geo.sky.w*0.91));
    let shelf=0.92+cold*0.45+0.57*(b.z-0.5)+0.88*(b.y-0.5)+0.49*(b.w-0.5);
    let ice=1.-smoothstep(shelf*0.26,shelf,-b.x);
    return motion_quality()*ice*cold*(1.-0.27*abs(geo.sea.x))*(1.-smoothstep(0.34,0.77,deep));
}

fn river_ice(base:vec3f,p:vec2f,b:vec4f,flow:vec2f,cover:f32,t:f32)->vec3f {
    if cover<0.004 {return base;}
    let wiggle=sea_tex(p/5.23+geo.drift.yx,0.77);
    let fine=smoothstep(0.33,0.82,camera.zoom)*smoothstep(0.,0.56,geo.look.w);
    let leads=smoothstep(0.14,0.89,-b.x);
    let drift=leads*(vec2f(0.024*sin(t*0.66),0.035*cos(t*0.43))+flow*0.058*sin(t*0.77));
    let q=(p-drift+0.074*(wiggle.rg-0.5))*vec2f(1.38,1.66)+geo.drift.xy;
    var first=4.;
    var second=4.;
    var fx=0.4;
    // Two nearest stable ice nuclei give a dark lead and a narrow lit rim.
    for (var y=-1;y<=1;y++){
        for (var x=-1;x<=1;x++){
            let o=vec2f(f32(x),f32(y));
            let n=geo_grain(floor(q)+o);
            let diff=fract(q)-o-0.23-0.54*n.xy;
            let d=dot(diff,diff);
            if d<first {second=first; first=d; fx=n.z;}
            else {second=min(second,d);}
        }
    }
    let gap=sqrt(second)-sqrt(first);
    let thickness=mix(0.004,0.087,leads)*(0.77+0.48*fx);
    let plate=smoothstep(thickness,thickness+0.048,gap);
    let rim=1.-smoothstep(0.,0.082,abs(gap-thickness-0.043));
    let intact=smoothstep(0.11,0.52,cover+0.28*wiggle.b-0.26*leads*fx);
    let glass=mix(vec3f(0.29,0.50,0.56),vec3f(0.75,0.88,0.92),0.16+0.29*fx+0.40*wiggle.b);
    let flake=geo_grain(floor(p*20.)).x;
    let color=glass+0.24*fine*(flake-0.5)+0.19*rim;
    let under=base*(1.-0.43*(1.-plate)*fine*intact);
    return mix(under,color,saturate(cover*1.57)*intact*mix(0.76,plate,fine));
}

fn river_wake(base:vec3f,p:vec2f,t:f32,flow:vec2f,energy:f32,n:vec4f)->vec3f {
    if energy<=0.003 {return base;}
    // Shear changes sign on opposite sides of the obstruction.
    let curl=(n.rg-0.5)*0.39+vec2f(-flow.y,flow.x)*0.14;
    let foam=river_swirl(p*2.72+curl,t*1.53,flow+curl);
    let aeration=smoothstep(0.24,0.67,0.63*foam.g+0.36*foam.b-0.24*foam.a+0.24*n.b);
    let ripple=sin((p.x+p.y)*3.+(curl.x+curl.y)*3.72-t*4.6);
    let flecks=smoothstep(0.38,0.82,foam.b*0.44+n.g*0.78+0.16*ripple);
    return mix(base,vec3f(0.79,0.89,0.84),energy*aeration*(0.31+0.68*flecks));
}
