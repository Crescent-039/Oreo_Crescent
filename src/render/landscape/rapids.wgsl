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
// Share the broad cover with reflections. The plate and crack textures
// are only evaluated in the colour pass, never on the reflected ray.
fn winter_edge(b:vec4f,deep:f32,speed:f32,wake_energy:f32,soft_bank:bool,snowpack:f32)->f32 {
    if !soft_bank || snowpack<0.38 || deep>0.77 {return 0.;}
    let cold=smoothstep(0.38,0.94,max(snowpack,geo.sky.w*0.91));
    let shelf=max(0.18,1.13+cold*0.51+1.17*(b.z-0.5)+1.57*(b.y-0.5)+0.89*(b.w-0.5));
    let ice=1.-smoothstep(shelf*0.26,shelf,-b.x);
    let shelf_ice=motion_quality()*ice*cold*(1.-0.27*abs(geo.sea.x))*(1.-smoothstep(0.34,0.77,deep));
    let cover=shelf_ice*(1.-0.62*saturate(speed+wake_energy));
    return select(0.,cover,cover>=0.004);
}

fn river_ice(base:vec3f,p:vec2f,b:vec4f,flow:vec2f,cover:f32,t:f32)->vec3f {
    if cover<=0. {return base;}
    let wiggle=sea_tex(p/5.23+geo.drift.yx,0.77);
    let fine=smoothstep(0.18,0.55,view_detail());
    let leads=smoothstep(0.14,0.89,-b.x);
    let drift=leads*(vec2f(0.024*sin(t*0.66),0.035*cos(t*0.43))+flow*0.058*sin(t*0.77));
    // The fast current opens the glass at irregular intervals. Inside
    // the shelf, snow-dusted plates join without a black tile outline.
    let lumps=sea_tex(p/13.12-geo.drift.yx,1.04);
    let grit=sea_tex(p*0.79+geo.drift.xy,0.53);
    let c=p-drift+0.14*(wiggle.rg-0.5)+0.057*(grit.rg-0.5);
    let q=mat2x2f(vec2f(1.17,0.48),vec2f(-0.57,1.43))*c+geo.drift.xy;
    var first=4.;
    var second=4.;
    var fx=0.4;
    // Two nearest stable ice nuclei give a dark lead and a narrow lit rim.
    if fine>0. {
        for (var y=-1;y<=1;y++){
            for (var x=-1;x<=1;x++){
                let o=vec2f(f32(x),f32(y));
                let n=geo_grain(floor(q)+o);
                let diff=fract(q)-o-0.10-0.80*n.xy;
                let d=dot(diff,diff);
                if d<first {second=first; first=d; fx=n.z;}
                else {second=min(second,d);}
            }
        }
    }
    fx=mix(0.4,fx,fine);
    let gap=sqrt(second)-sqrt(first);
    let breach=smoothstep(0.39,0.76,0.47*lumps.b+0.25*grit.b+0.46*leads+0.25*fx);
    let thickness=mix(0.001,0.118,leads*breach)*(0.77+0.48*fx);
    let plate=smoothstep(thickness,thickness+0.048,gap);
    let rim=1.-smoothstep(0.,0.082,abs(gap-thickness-0.043));
    let intact=smoothstep(0.046,0.34,cover+0.28*(wiggle.b-0.26)+0.31*(lumps.g-0.33)
        -0.59*leads*fx+0.19*(grit.g-0.5));
    let glass=mix(vec3f(0.29,0.50,0.56),vec3f(0.75,0.88,0.92),0.16+0.29*fx+0.40*wiggle.b);
    let flake=geo_grain(floor(p*20.)).x;
    let snow=smoothstep(0.34,0.81,0.95-leads+0.51*(grit.g-0.5)+0.29*(lumps.b-0.5));
    let color=mix(glass,vec3f(0.90,0.94,0.98),snow*0.76)+0.17*fine*(flake-0.5)+0.17*rim*fine;
    let under=base*(1.-0.14*(1.-plate)*fine*intact*breach);
    let sheet=mix(0.78,plate,fine*mix(0.085,0.96,breach*leads));
    return mix(under,color,saturate(cover*2.11)*intact*sheet);
}

fn river_wake(base:vec3f,p:vec2f,t:f32,flow:vec2f,energy:f32,n:vec4f)->vec3f {
    if energy<=0.019 {return base;}
    // Opposed return currents from the upload field rotate the same
    // advected ridge texture in opposite senses behind a bridge pier.
    let motion=smoothstep(0.11,0.54,view_detail());
    let spin=vec2f(-flow.y,flow.x);
    let curl=(n.rg-0.5)*(0.18+0.29*energy)+spin*((n.b-0.5)*0.65);
    var foam=n;
    if motion>0. {
        let churn=river_swirl(p*2.72+curl,t*1.53,flow+curl);
        foam=mix(n,churn,motion);
    }
    let aeration=smoothstep(0.24,0.67,0.63*foam.g+0.36*foam.b-0.24*foam.a+0.24*n.b);
    let ribs=1.-smoothstep(0.009,0.21,abs(foam.a-0.17+0.09*(n.g-0.5)));
    let flecks=smoothstep(0.32,0.79,foam.b*0.46+n.g*0.69+0.22*ribs);
    let trough=base*(1.-0.27*energy*(1.-aeration));
    let bright=vec3f(0.79,0.917,0.886)*(0.87+0.13*geo.sun.z);
    return mix(trough,bright,energy*aeration*(0.35+0.65*flecks));
}
