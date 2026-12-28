// Independent sparse RGBA8 plane for impact details. R = loose debris,
// G = cooling embers, B = glaze/oil, A = recent disruption of snow and water.
@group(2) @binding(11) var geo_debris:texture_2d<f32>;
@group(2) @binding(12) var geo_debris_pages:texture_2d<f32>;

struct Survey {
    mark:vec4f,
    cover:vec4f,
    normal:vec3f,
    lift:f32,
    water:f32,
    material_normal:vec3f,
    cut_face:f32,
    occlusion:f32,
};

// Height here is cosmetic, in world pixels. Both slopes use map axes,
// rotated into right, up and toward-camera only after differentiation.
fn earth_height(ink:vec4f,crater:f32) -> f32 {
    return crater*(4.9*ink.b-9.3*ink.a)-1.16*ink.r;
}

fn earth_normal(grad:vec2f) -> vec3f {
    let right=(grad.x-grad.y)*0.707107;
    let near=(grad.x+grad.y)*0.707107;
    return normalize(vec3f(-right,0.866025+near*0.5,0.5-near*0.866025));
}

// Albedo, material gradients and the light pass address the same grains.
fn material_warp(absolute:vec2f) -> vec2f {
    let seed=geo.drift.xy;
    return vec2f(textureSampleLevel(geo_material,geo_sampler,absolute/49.+seed,0,0.).a,
                 textureSampleLevel(geo_material,geo_sampler,absolute/39.-seed,1,0.).a)-0.5;
}
fn pit_fill(depth:f32,exposed:f32)->f32 {
    let level=smoothstep(0.43,0.95,geo.climate.y)*geo.scars.y*(1.-exposed)
            *(1.-smoothstep(0.49,0.89,geo.climate.x));
    return smoothstep(0.06,0.41,depth)*smoothstep(0.19,0.78,level+depth*0.61-0.32)
            *smoothstep(0.03,0.45,level)*geo.scars.x;
}

fn deposit(p:vec2f, kind:u32, ramp:u32, absolute:vec2f, d:vec2f) -> Survey {
    var pos=p*geo.climate.w;
    let hard=kind==3u || kind==6u;
    let wall=kind==2u;
    let climate=geo.climate.xy;
    let snow=climate.x;
    let sharp=geo.finish.x;
    let crater=geo.scars.x*select(1.,0.51,hard);
    var ink=vec4f(0.);
    var finish=vec4f(0.);
    var grad=vec2f(0.);
    var water=0.;
    var height=0.;
    var occlusion=0.;
    if kind!=5u && textureDimensions(geo_marks).x>1u {
        ink=geo_ink(pos);
        if !wall && crater>0. && ink.a+ink.b>0.009 {
            pos=pit_sample(pos,ink,crater);
            ink=geo_ink(pos);
        }
        if textureDimensions(geo_debris).x>1u {
            finish=geo_sparse(pos,geo_debris,geo_debris_pages);
        }
        // A vertical TMP face overlaps a second, horizontal tile. Only
        // smoke can cling to the exposed rock, never the floor of a hole.
        if wall {
            ink=vec4f(0.,ink.g*0.44,0.,0.);
            finish=vec4f(0.,finish.g*0.28,0.,0.);
        }
        if any(ink>vec4f(0.001)) {
            height=earth_height(ink,crater);
            // Negative depressions fill from the bottom. A new blast melts
            // through old snow and evaporates rain at the centre.
            // A vertical cliff cannot hold a pool.
            water=select(pit_fill(ink.a,finish.a),0.,wall);
            height=mix(height,-0.52,water);
            if sharp>0. {occlusion=lip_shadow(pos,height,crater,crater*ink.a)*(1.-water);}
            if sharp>0. && (ink.r+ink.b+ink.a)>0.001 {
                let u=vec2f(0.82,0.);
                let a=earth_height(geo_ink(pos+u.xy),crater)-earth_height(geo_ink(pos-u.xy),crater);
                let b=earth_height(geo_ink(pos+u.yx),crater)-earth_height(geo_ink(pos-u.yx),crater);
                grad=vec2f(a,b)*(geo.climate.w/(42.43*1.64))*(1.-0.97*water);
            }
        }
    }
    // An oblique key light, in map axes. Unlike a material normal this
    // should not catch small, unrelated grass bumps at the edge of the pit.
    let ray=solar_axis();
    let cut_face=clamp(dot(grad,ray)*3.2/max(length(ray),0.56),-1.,1.);
    if sharp>0. {
        // Seamless, prefiltered derivatives of the same four source layers,
        // including user DDS art. No derivative of a sprite boundary.
        let scale=geo.detail.y;
        let lod=max(0.,log2(1.12*scale/max(0.1,camera.zoom)));
        let rut=select(saturate(ink.r+ink.g*0.55),1.,kind==7u || kind==4u);
        var detail=textureSampleLevel(geo_material,geo_sampler,d,4,lod).xy;
        if hard || wall {
            detail=textureSampleLevel(geo_material,geo_sampler,d*1.47,5,lod+0.4).xy;
        } else if rut>0. {
            let dirt=textureSampleLevel(geo_material,geo_sampler,d.yx*1.13,4,lod).wz;
            detail=mix(detail,dirt,rut);
        }
        if snow>0. {
            let frost=textureSampleLevel(geo_material,geo_sampler,d*0.87,5,lod).zw;
            detail=mix(detail,frost,snow*0.82*(1.-finish.a));
        }
        let strength=select(select(0.32,0.18,hard),0.54,wall);
        grad+=(detail*2.-1.)*strength*(1.-water)*smoothstep(0.29,0.93,camera.zoom);
    }
    // The smooth height field already supplies static hillside shade.
    // Only point/segment lights need the grade of the physical ramp.
    let material_normal=earth_normal(grad);
    if ramp>0u {
        // Recover the authored grade from the same analytic TMP footprint
        // used to place the wheels. Contact depressions ride on top of it.
        let r=p-floor(p);
        switch ramp {
            case 1u: {grad.x+=0.41;}
            case 2u: {grad.y+=0.41;}
            case 3u: {grad.x-=0.41;}
            case 4u: {grad.y-=0.41;}
            case 5u,9u,13u: {grad+=vec2f(0.34);}
            case 6u,10u,14u: {grad+=vec2f(-0.34,0.34);}
            case 7u,11u,15u: {grad-=vec2f(0.34);}
            case 8u,12u,16u: {grad+=vec2f(0.34,-0.34);}
            default: {grad+=0.17*(1.-2.*r);}
        }
    }
    let lift=((p.x-absolute.x)+(p.y-absolute.y))*15.;
    return Survey(ink,finish,earth_normal(grad),lift+height*0.8660254,water,material_normal,cut_face,occlusion);
}

// Broken clods have a bright upper face, an irregular chip and a short
// contact shadow. Their locations survive a zoom change and a camera scroll.
fn chips(col:vec3f, pos:vec2f, weight:f32, stone:vec3f, hard:bool)->vec3f {
    if weight<0.025 || camera.zoom<0.37 {return col;}
    let g=mat2x2f(vec2f(4.1,1.9),vec2f(-1.9,4.1))*pos+geo.drift.xy*9.6;
    let random=geo_grain(floor(g));
    let jitter=geo_grain(floor(g)+vec2f(4.,23.));
    let local=fract(g)-0.5-(jitter.xy-0.5)*0.48;
    let size=0.054+random.y*0.158;
    let axis=normalize(vec2f(random.z-0.5,random.y-0.48)+vec2f(0.0007));
    let q=vec2f(dot(local,axis),dot(local,vec2f(-axis.y,axis.x))*(1.+0.59*jitter.z));
    let edge=max(abs(q.x)*0.96,abs(q.y)*1.12)+0.20*abs(q.x-q.y);
    let block=1.-smoothstep(size*0.68,size+0.09,edge);
    let shade=1.-smoothstep(size*0.48,size+0.14,length(local-vec2f(0.046,0.106)));
    let cover=smoothstep(0.,0.11,weight)*(1.-smoothstep(weight*0.75,weight*0.75+0.21,random.x));
    let clay=mix(stone,vec3f(0.46,0.308,0.175),select(0.57,0.03,hard));
    let fresh=clay*(0.65+0.57*random.z+0.21*sign(-0.45*local.x-local.y))*(1.-0.18*geo.climate.y);
    return mix(col*(1.-shade*cover*0.57),fresh,cover*block);
}

fn weathered_ground(base:vec3f,s:Survey,soil:vec3f,stone:vec3f,snow_col:vec3f,kind:u32,
    p:vec2f,snow:f32,rain:f32,grain:f32)->vec3f {
    let light=solar_normal();
    let up=vec3f(0.,0.8660254,0.5);
    let gain=dot(s.material_normal,light)-dot(up,light);
    let shadow=clamp(gain,-0.58,0.23);
    let contrast=geo.finish.x;
    let sun=1.+contrast*shadow*select(0.66,0.22,kind==2u);
    var col=base;
    let t=s.mark;
    let film=s.cover;
    if all(t<vec4f(0.001)) && all(film<vec4f(0.001)) {return col*sun;}
    let hard=kind==3u||kind==6u;
    let rock=hard||kind==2u;
    let weather=geo.scars.y;
    let crust=geo.scars.x;
    let worn=select(soil,stone,rock);
    let chips_mask=film.r*crust*(1.-0.97*smoothstep(0.025,0.32,t.a));
    let humidity=saturate(rain*weather);
    let frost=smoothstep(0.20,1.,snow)*weather*(1.-film.a);
    // Two bands: the edge crushes the turf before repeated passes reveal soil.
    let cut=smoothstep(0.06,0.96,t.r);
    let compact=mix(base*0.69,worn*(0.93-0.47*humidity),0.19+cut*0.78);
    col=mix(col,compact,saturate(t.r*1.46)*(1.-0.49*select(0.,1.,hard)));
    col=mix(col,soil*vec3f(0.56,0.51,0.46),t.r*humidity*(1.-select(0.,1.,rock))*0.60);
    let grain2=geo_grain(floor(p*24.51)).x;
    // The pale, overturned lip follows the actual depression. A directional
    // reveal of subsoil breaks the silhouette on the sun-facing inside wall.
    let grit=geo_grain(floor(p*10.65)).z;
    let aspect=s.cut_face;
    let pit=t.a*crust;
    let wall=smoothstep(0.015,0.32,pit);
    let ashes=saturate(t.g*(1.16+grain*0.43));
    let mottled=0.69+0.35*grain2+0.23*grit+0.22*grain;
    let earth=mix(worn,vec3f(0.54,0.37,0.21),select(0.41,0.03,rock));
    let soil_rim=earth*(0.92+aspect*0.55*contrast)*mottled;
    let rim=saturate(t.b*(1.05+0.77*grain2))*crust;
    let carbon=mix(worn,vec3f(0.16,0.134,0.117),0.61)*(0.83-0.14*humidity)*mottled;
    let ash=mix(earth,vec3f(0.143,0.121,0.11),0.86)*(0.95-0.19*humidity)*mottled;
    let side=saturate(0.36+contrast*aspect*0.93+0.33*grain+0.27*(grit-0.5))
        *(1.-smoothstep(0.31,0.91,pit));
    let cut_bank=mix(ash,soil_rim,side*0.73)*(1.+contrast*0.24*aspect);
    let hollow=contrast*saturate(pit*3.4+rim)*0.29*max(0.,-aspect);
    col=mix(col,carbon,ashes);
    col=mix(col,cut_bank,wall*0.96);
    col=mix(col,soil_rim,rim);
    let boundary=1.-smoothstep(0.08,0.36,pit);
    if rock && max(ashes,pit)>0.06 {
        let seams=sea_tex(p*0.365+geo.drift.xy,0.31).a;
        let crack=(1.-smoothstep(0.014,0.125,seams))*smoothstep(0.10,0.58,ashes+pit);
        col*=1.-crack*(0.25+0.54*boundary);
    }
    col*=1.-saturate(pit*0.058+t.g*0.044+hollow);
    col*=1.+contrast*shadow*saturate(pit*2.7+rim)*0.68;
    col=broken_lip(col,base,p,s,kind,snow,humidity,soil,stone,grain,grit);
    col=chips(col,p,chips_mask,stone,rock);
    // Dense, flat wreckage leaves angular blocks rather than a ring of
    // excavated soil. Scatter the larger blocks at a second spatial scale.
    let rubble=smoothstep(0.56,0.84,film.r)*(1.-smoothstep(0.005,0.08,t.a+t.b+film.b))
        *smoothstep(0.22,0.52,t.g)*crust;
    if rubble>0.01 {
        // Sample the stationary ridge distance on both sides of a break.
        // The upper lip catches the same oblique key as the chips. Stay
        // in world coordinates so neighbouring cells share each slab.
        let q=(p+geo.drift.xy)*0.31;
        let stonework=sea_tex(q,0.23);
        let joint=smoothstep(0.035,0.325,stonework.a);
        let bevel=joint-smoothstep(0.035,0.325,sea_tex(q+vec2f(0.009,0.0035),0.23).a);
        let concrete=mix(vec3f(0.23,0.21,0.19),vec3f(0.39,0.38,0.36),stonework.b);
        let slab=concrete*(0.71+0.48*grit+0.132*grain2)*(1.-0.39*humidity);
        let dusty=smoothstep(0.32,0.86,stonework.b+0.21*grain-0.18*ash.r);
        col=mix(col,slab,joint*rubble*(0.14+0.57*dusty));
        col*=1.+rubble*(0.55*contrast*bevel-0.58*(1.-joint));
        let broken=mix(vec3f(0.55,0.48,0.36),vec3f(0.39,0.39,0.42),grit);
        col=chips(col,p*0.47+vec2f(1.27,-4.31),rubble,broken,true);
    }
    // New impact or tread cuts into snow. Fresh snowfall gradually fills a
    // cold crater before it can obscure the much steeper illuminated rim.
    col=mix(col,snow_col*(0.94+0.055*grain2),saturate(frost*(0.38+0.48*pit+0.14*ashes)*(1.-0.62*rim))*(1.-cut));
    let glaze=saturate(film.b*(1.-frost));
    let shine=pow(saturate(dot(s.material_normal,normalize(vec3f(-0.24,0.73,0.79)))),19.);
    let oil=smoothstep(0.065,0.29,film.r)*(1.-smoothstep(0.025,0.18,t.a));
    let streaks=smoothstep(0.67,0.95,grain2+grain*0.22);
    let glint=mix(vec3f(0.21,0.28,0.37),vec3f(0.36,0.235,0.14),grit*oil);
    let tar=vec3f(0.054,0.056,0.079)+glint*(shine+0.36*streaks*humidity)*(0.54+grain2*0.63);
    col=mix(col,tar,glaze);
    if s.water>0.002 {
        // Light penetrates the shallow perimeter. Disturbed sediment and
        // the pitched banks remain visible below the broken sky reflection.
        let margin=smoothstep(0.025,0.3,s.water)*(1.-smoothstep(0.41,0.88,s.water));
        let deep=smoothstep(0.20,0.94,pit);
        let light=0.66+0.32*grain+0.14*grit+0.14*grain2+0.17*aspect;
        let mud=mix(col,worn*vec3f(0.68,0.74,0.81),0.27)*(1.-0.29*margin);
        let body=mix(vec3f(0.23,0.28,0.25),vec3f(0.112,0.201,0.218),deep)*light;
        let rim_light=smoothstep(0.34,0.93,grit*0.47+grain2*0.54+0.21*aspect);
        let pool=mix(mud,body,s.water*(0.48+0.38*deep));
        col=mix(col,pool,smoothstep(0.,0.31,s.water))
            +vec3f(0.126,0.168,0.169)*margin*rim_light;
    }
    let ember=saturate(film.g*(0.38+1.26*smoothstep(0.62,0.96,grain2)))*(1.-s.water);
    col+=vec3f(0.84,0.229,0.037)*ember*ember;
    return col*sun;
}
