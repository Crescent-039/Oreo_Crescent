// Slots 0..63 are the native woodland and ground cover. Named families
// are one-based like the map IDs. One park page holds four forms per family.
fn park_family(stamp:f32)->u32 {
    return u32(max(0.,stamp-60.)) / 4u;
}

fn evergreen_species(f:u32)->bool {
    return f==6u || f==7u || f==12u || f==14u || f==16u;
}

fn specimen_span(f:u32)->f32 {
    if f==12u {return 76.;}
    if f==4u || f==5u {return 98.;}
    if f==9u || f==11u || f==16u {return 105.;}
    return 113.;
}

// Share the same debris silhouettes as native trees, but keep the
// shortened wood inside the mature plant's reach. A cycad is mostly frond.
fn fragment_scale(f:u32, form:u32)->vec2f {
    if f==12u {return vec2f(0.66,vec4f(0.29,0.23,0.43,0.28)[form]);}
    if f==16u {return vec2f(0.72,vec4f(0.84,0.78,0.90,0.58)[form]);}
    if f==6u && form==2u {return vec2f(0.72,0.68);}
    return vec2f(1.);
}

// Prefer groups in the same soil and elevation band, with occasional
// volunteers. Vegetation cover and exclusion tests still precede this choice.
fn woodland_species(old:f32, edge:bool, habit:f32, k:vec3f, n:vec3f, stand:f32, roll:f32)->f32 {
    let climate=geo.climate.z;
    let pick=min(3.,floor(roll*4.));
    let place=0.5+stand;
    var f=0u;
    if edge && climate==4. && n.z<0.73 {
        f=select(12u,16u,place>0.50);
    } else if edge && climate!=1. && n.z<0.83 {
        f=select(8u,9u,habit>0.53);
    } else if old>=16. {
        if place<0.39 || climate==1. {f=6u;}
        else if place>0.72 && climate==4. {f=14u;}
        else if place>0.65 && climate==0. {f=select(10u,11u,k.z>0.21);}
        else {f=7u;}
    } else if climate==1. {
        f=13u;
    } else if climate==2. || climate==3. {
        f=select(14u,15u,place>0.50);
    } else if old>=12. {
        f=select(2u,13u,place>0.40);
    } else if place<0.33 {
        f=select(1u,15u,habit<0.29);
    } else if place>0.66 {
        f=select(3u,4u,habit<0.60);
    } else {
        f=select(1u,5u,place>0.55 && k.y<0.51);
    }
    return 60.+f32(f)*4.+pick;
}

// Base pigment at mid-exposure. Split colour from the leaf-lighting data
// so the same geometry can pass through bud, full leaf, copper and snow.
fn garden_pigment(f:u32, form:u32, hue:f32, sun:f32)->vec3f {
    var tones=vec4u(0x53751du,0x596c1bu,0x34712bu,0x295619u);
    switch f {
        case 2u: {tones=vec4u(0x60832bu,0x4b731fu,0x437432u,0x25612eu);}
        case 3u: {tones=vec4u(0x92a928u,0x799128u,0xb58525u,0x819e22u);}
        case 4u: {tones=vec4u(0x61751bu,0x51711bu,0x336823u,0xb28826u);}
        case 5u: {tones=vec4u(0x4e791fu,0x60802bu,0x467220u,0x3d662fu);}
        case 6u: {tones=vec4u(0x194d3au,0x326964u,0x536b34u,0x153e30u);}
        case 7u: {tones=vec4u(0x345733u,0x4b5e2eu,0x22503cu,0x284e34u);}
        case 8u: {tones=vec4u(0x889d26u,0x739020u,0x779326u,0xa98927u);}
        case 9u: {tones=vec4u(0x789522u,0x87a433u,0x4d7816u,0x93a02du);}
        case 10u: {tones=vec4u(0xb4681bu,0xa34c17u,0xb58b20u,0x964315u);}
        case 11u: {tones=vec4u(0xbb4919u,0xba691au,0xa82c12u,0x952f0du);}
        case 12u: {tones=vec4u(0x467f26u,0x7f9d26u,0x2f632au,0x426f22u);}
        case 13u: {tones=vec4u(0x67842fu,0x788f36u,0x638840u,0x819641u);}
        case 14u: {tones=vec4u(0x315637u,0x3d662eu,0x335c44u,0x4d672eu);}
        case 15u: {tones=vec4u(0x466627u,0x555e21u,0x6a731eu,0x3d5425u);}
        case 16u: {tones=vec4u(0x326638u,0x49802eu,0x346b35u,0x56782fu);}
        default: {}
    }
    let word=tones[form];
    let color=vec3f((vec3u(word)>>vec3u(16u,8u,0u))&vec3u(255u))/255.;
    let leaf=color*mix(vec3f(0.86,0.93,0.96),vec3f(1.15,1.09,0.98),hue);
    if evergreen_species(f) {return leaf*(1.-geo.sky.w*0.10+geo.drift.w*0.058);}
    let autumn=geo.sky.z;
    let spring=geo.drift.w;
    let winter=geo.sky.w;
    let copper=mix(vec3f(0.64,0.22,0.045),vec3f(0.83,0.58,0.12),hue);
    let gold=f==8u || f==9u || f==13u;
    let turning=select(copper,vec3f(0.72,0.53,0.10),gold);
    let red=f==10u || f==11u;
    // The named autumn display is also available on a fixed summer map.
    // Where the map runs a year, the deciduous needles start green.
    let fresh=select(leaf,vec3f(0.36,0.51,0.18),red && geo.options.w>0.);
    let summer=mix(fresh,vec3f(0.48,0.63,0.18),spring*(0.31+0.39*sun));
    return mix(summer,select(turning,leaf,red),saturate(autumn*(0.78+0.48*hue)+winter*0.72));
}

fn flower_cluster(form:u32, sun:f32, petals:f32)->vec3f {
    var tint=vec3f(0.98,0.053,0.094);
    if form==1u {tint=vec3f(1.,0.41,0.66);}
    if form==2u {tint=vec3f(0.99,0.97,0.86);}
    if form==3u {tint=vec3f(0.69,0.25,0.94);}
    return tint*(0.64+0.57*sun)+vec3f(0.19,0.16,0.11)*smoothstep(0.60,0.92,petals*sun);
}
