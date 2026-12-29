// One read-only height field serves colour, point-light receivers and
// reflection. A slanted view into a hollow exposes more of the far wall.
// Do not modify the history, stencil, aging rules or deadlines here.
fn pit_sample(pos:vec2f, ink:vec4f, depth:f32)->vec2f {
    let active_pit=smoothstep(0.009,0.21,ink.a+ink.b);
    if depth<=0. || active_pit==0. {return pos;}
    let reach=geo.climate.w*(0.8660254/30.)*0.81*active_pit;
    var z=earth_height(ink,depth);
    // Damped fixed-point reprojection keeps a raised lip from oscillating
    // between both sides of a narrow crater at the grazing angle.
    for(var i=0;i<3;i++) {
        let s=geo_ink(pos+vec2f(z*reach));
        z=mix(z,earth_height(s,depth),0.56);
    }
    return pos+vec2f(z*reach);
}

fn lip_shadow(pos:vec2f, height:f32, gain:f32, pit:f32)->f32 {
    if gain<=0. || pit<0.012 {return 0.;}
    let dir=-solar_axis();
    let stride=max(length(dir),0.24);
    let ray=dir/stride;
    var horizon=0.;
    // Probe the sunward rim. The spread of the penumbra is proportional
    // to distance, and the deep floor receives residual skylight.
    for(var i=0;i<3;i++) {
        let d=vec3f(0.90,1.78,3.35)[i];
        let up=earth_height(geo_ink(pos+d*ray),gain)-height;
        let edge=d*(42.4264/geo.climate.w)*0.49/stride;
        horizon=max(horizon,smoothstep(edge-1.28,edge+2.24+d*0.52,up));
    }
    return horizon*geo.sun.z*smoothstep(0.012,0.39,pit);
}

fn broken_lip(rgb:vec3f, base:vec3f, p:vec2f, s:Survey, kind:u32, snow:f32, wet:f32,
              soil:vec3f,stone:vec3f,grain:f32,facet:f32)->vec3f{
    let amount=geo.scars.x;
    let floor_cut=s.mark.a*amount;
    let rim=s.mark.b*amount;
    if max(floor_cut,rim)<0.004 || kind==2u || kind==5u {return rgb;}
    let x=p+geo.drift.xy;
    let noise=sea_tex(x*0.38,0.29);
    let fine=smoothstep(0.52,1.32,camera.zoom);
    let grains=mix(vec3f(0.5),geo_grain(floor(x*23.49)),fine);
    let lip=smoothstep(0.021,0.47,rim*1.44+floor_cut*0.57)
        *(1.-smoothstep(0.27,0.84,floor_cut));
    let cut=smoothstep(0.054,0.81,floor_cut);
    let hard=kind==3u || kind==6u;
    let sand=kind==4u || geo.climate.z==2. || geo.climate.z==4.;
    let rough=textureLoad(geo_field,vec2i(floor(p)),0,0).b;
    let outcrop=rough>0.48 || geo.climate.z==3.;
    let energy=saturate(geo.finish.x*0.76+0.25);
    let light=1.+s.cut_face*0.49*energy+0.29*grain+0.29*(grains.x-0.5);
    var shoulder=soil*vec3f(1.23,1.13,1.03);
    var center=vec3f(0.134,0.112,0.087);
    var joint=0.;
    if hard || outcrop {
        let crack=1.-smoothstep(0.018,0.13,noise.a);
        let chip=smoothstep(0.27,0.77,noise.g+0.25*(facet-0.5));
        let shard=mix(0.53,1.28,chip)*(1.-crack*0.71);
        let rock=mix(vec3f(0.33,0.294,0.266),stone,0.69);
        shoulder=rock*shard;
        if hard {
            let cement=kind==6u;
            let aggregate=vec3f(0.14,0.145,0.155)+0.12*grains.y;
            shoulder=mix(aggregate,rock*1.32,select(0.19,0.85,cement))*shard;
            center=select(vec3f(0.082,0.079,0.083),vec3f(0.205,0.192,0.168),cement);
        }
        joint=crack;
    } else if sand {
        shoulder=mix(soil,vec3f(0.77,0.64,0.434),0.53)*(0.80+noise.g*0.44);
        center=vec3f(0.28,0.201,0.133);
    } else {
        // Torn strips of turf, with damp, newly exposed soil in gaps.
        let root=smoothstep(0.38,0.76,noise.b+0.21*grains.x);
        shoulder=mix(shoulder,mix(soil,base,0.69),root*0.76);
        shoulder*=1.-wet*0.39;
        center*=1.-wet*0.42;
    }
    let frost=snow*(0.43+0.57*s.cover.a);
    let crust=mix(vec3f(0.38,0.427,0.47),vec3f(0.848,0.899,0.956),noise.b);
    shoulder=mix(shoulder,crust,frost*(0.56+0.41*grains.y));
    let shape=geo_grain(floor(p*12.89)).x;
    let fragments=lip*(0.36+0.43*shape);
    var col=mix(rgb,shoulder*light,fragments);
    col=mix(col,center*(0.74+0.35*noise.b+0.17*grains.x),cut*0.48);
    // The shoulders shed aggregate onto the shallower shelf. Existing
    // depressions control the sediment line, including overlaps between
    // blasts. The snow, water and hot core still cover it downstream.
    let resolve=grain_lod()*amount*geo.finish.x*(1.-s.water)*(1.-frost)*(1.-s.cover.g);
    if resolve>0. {
        let steep=smoothstep(0.008,0.14,1.-dot(s.material_normal,vec3f(0.,0.8660254,0.5)));
        let spread=0.16*(noise.g-0.5)+0.09*(grains.z-0.5);
        let level=floor_cut+spread-0.077*s.grains.z;
        let exposed=smoothstep(0.031,0.158,floor_cut)*(1.-smoothstep(0.38,0.71,level));
        let seam=1.-smoothstep(0.021,0.109,abs(level-0.227));
        let face=clamp(0.85+0.33*s.cut_face+0.19*noise.b,0.5,1.26);
        let vein=select(soil*vec3f(1.12,0.99,0.85),stone*vec3f(0.92,0.86,0.79),hard || outcrop);
        let scarp=seam*steep*exposed*(1.-0.62*joint);
        col=mix(col,vein*face*(1.-0.27*wet),resolve*scarp*0.48);
        let settled=smoothstep(0.16,0.47,level)*(1.-smoothstep(0.61,0.92,level));
        let sediment=settled*(1.-0.88*steep)*smoothstep(0.18,0.73,noise.r+0.25*s.grains.w);
        let deposit_color=mix(center,vein,0.28+0.11*wet)*(0.80+0.24*facet-0.29*wet);
        col=mix(col,deposit_color,resolve*sediment*(0.32+0.24*wet));
    }
    // Contact shade protects small hollows from flattening at noon.
    return col*(1.-energy*(s.occlusion*0.33+joint*lip*0.20+cut*0.12));
}
