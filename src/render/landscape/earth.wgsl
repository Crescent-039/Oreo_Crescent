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
    grains:vec4f,
    rock:f32,
    paving:f32,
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
fn pit_fill(depth:f32,exposed:f32,climate:vec2f)->f32 {
    let level=smoothstep(0.43,0.95,climate.y)*geo.scars.y*(1.-exposed)
            *(1.-smoothstep(0.49,0.89,climate.x));
    return smoothstep(0.06,0.41,depth)*smoothstep(0.19,0.78,level+depth*0.61-0.32)
            *smoothstep(0.03,0.45,level)*geo.scars.x;
}

// Surface layers and contact coordinates are independent. Only a resolved
// close-up needs the extra atlas. Never vary cached ground by viewport size.
fn grain_lod() -> f32 {
    let materials=select(textureNumLayers(geo_material),u32(geo.strata.z),geo.geology.x>0.);
    if materials<=6u {return 0.;}
    return smoothstep(0.30,0.77,geo.look.w)*smoothstep(1.,1.82,camera.zoom);
}

// Blend normal sources using continuous, projected masks. A transition
// between grass and a rough LAT must not switch normals at a tile boundary.
// Values are loam, rock, exposed fraction, and close-up contribution.
fn ground_layers(rough:f32, edges:vec4f, close:f32, cliff:f32, paving:f32) -> vec4f {
    let dist=(edges.rga*255.-128.)/32.;
    let trail=1.-smoothstep(0.11,0.43,edges.b);
    let loam=max(trail*geo.sea.w,1.-smoothstep(-0.46,1.16,dist.y));
    let stone=smoothstep(0.14,0.91,rough);
    let apron=smoothstep(0.,0.62,dist.z)*smoothstep(0.12,0.94,dist.x);
    let solid=mix(0.51+0.21*loam+0.34*stone,0.18,paving);
    let face=mix(solid,0.83,cliff);
    return vec4f(loam,stone,apron*face,close);
}

// Positive height moves the point sampled by an isometric ray equally
// along both map axes. Never shift a stamp, coastline, TMP, or depth test.
fn grain_offset(height:f32) -> f32 {
    return height*(0.8660254/30.)*(geo.detail.y/15.);
}

// XY slope, Z vertical world pixels, W loss of skylight and direct sun.
// The low-cost path takes one filtered sample. A single bounded correction
// follows the view ray on close-ups. Only recessed pixels need a sun probe.
fn ground_grains(d:vec2f, layers:vec4f, ink:vec4f, film:vec4f, water:f32, sunlit:bool, climate:vec2f) -> vec4f {
    let torn=geo.scars.x*saturate(ink.b*2.8+0.74*film.r+ink.a);
    let frost=climate.x*(1.-film.a);
    let packed=saturate(0.57*ink.r+0.94*film.b+water);
    let amplitude=layers.w*geo.finish.x*mix(layers.z,0.97,torn)
        *(1.-packed)*(1.-0.74*frost)*(1.-0.19*climate.y);
    if amplitude<=0. {return vec4f(0.);}
    let freq=clamp(geo.detail.y,0.67,1.64);
    let pitch=freq*0.0523;
    let uv=(d-geo.drift.xy)*(15.*pitch/geo.detail.y)+geo.drift.yx;
    let lod=max(0.,log2(1.16*freq/max(camera.zoom,0.1)));
    let texel=1./f32(textureDimensions(geo_material).x);
    let unit=42.4264*texel/pitch;
    var detail=textureSampleLevel(geo_material,geo_sampler,uv,6,lod);
    let near=smoothstep(1.38,2.36,camera.zoom)*smoothstep(0.54,0.88,geo.look.w);
    let z=clamp((detail.b*255.-128.)*(amplitude*unit/96.),-0.78,1.47);
    let shift=z*(0.8660254/30.)*pitch;
    if near>0. {
        let probe=textureSampleLevel(geo_material,geo_sampler,uv+shift,6,lod);
        detail=mix(detail,probe,near*0.78);
    }
    let slope=(detail.rg*255.-128.)*(amplitude/160.);
    let h=clamp((detail.b*255.-128.)*(amplitude*unit/96.),-0.78,1.47);
    var shade=detail.a*0.24;
    if sunlit && near>0. && detail.a>0.12 {
        let axis=solar_axis();
        let length_xy=max(0.45,length(axis));
        let ray=axis*(1.53*texel/length_xy);
        let summit=textureSampleLevel(geo_material,geo_sampler,uv+shift-ray,6,lod).b;
        let obstruction=(summit-detail.b)*(255./96.)-0.74/length_xy;
        shade+=0.19*near*geo.sun.z*smoothstep(0.12,0.48,detail.a)*smoothstep(-0.19,0.61,obstruction);
    }
    return vec4f(slope,mix(z,h,0.64),amplitude*shade);
}

// Grade and elevation for the light receiver, independent of Z testing.
fn contact_grade(p:vec2f, absolute:vec2f, ramp:u32)->vec3f {
    var grad=vec2f(0.);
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
    return vec3f(grad,lift);
}

// The road-end field is bilinear. Its last half-cell can fall on an
// adjoining plaza. Both materials must resolve that same transition.
fn paved_kind(kind:u32)->bool {
    return kind==3u || kind==6u;
}

// A free road end is partially unpaved. At the outer corners a single
// marked texel can have a bilinear weight of only 1/4. Resolve the bare
// shoulder before the last paved pixel, without softening through roads.
fn paving_weight(kind:u32, end:f32, dist:f32, warp:vec2f)->f32 {
    if !paved_kind(kind) {return 0.;}
    let shoulder=smoothstep(-0.58,-0.035,dist);
    let wear=end*(1.+0.44*warp.x+0.27*warp.y);
    return 1.-smoothstep(0.045,mix(0.43,0.113,shoulder),wear);
}

// Only paved surfaces need both projected controls for the dynamic
// basin pass. The static colour already owns them.
fn paving_at(kind:u32, uv:vec2f, warp:vec2f)->f32 {
    if !paved_kind(kind) {return 0.;}
    let edges=textureSampleLevel(geo_field,geo_sampler,uv,1,0.);
    let shape=textureSampleLevel(geo_field,geo_sampler,uv,2,0.);
    return paving_weight(kind,shape.b,(edges.g*255.-128.)/32.,warp);
}

// Cached colour already has these field samples. The receiver needs the
// projected grade only where overlapping TMPs give different elevations.
fn deposit(p:vec2f, kind:u32, ramp:u32, absolute:vec2f, d:vec2f,
           rock:RockProfile, warp:vec2f) -> Survey {
    var layers=vec4f(0.);
    var grade=contact_grade(p,absolute,ramp);
    let hard=paved_kind(kind);
    var paving=0.;
    let close=grain_lod();
    let dims=vec2f(textureDimensions(geo_field));
    let uv=clamp(absolute,vec2f(0.5),dims-0.5)/dims;
    var terrain=vec4f(0.);
    var edges=vec4f(0.);
    if close>0. || rock.projection>0. {terrain=textureSampleLevel(geo_field,geo_sampler,uv,0,0.);}
    if close>0. || hard {edges=textureSampleLevel(geo_field,geo_sampler,uv,1,0.);}
    if rock.projection>0. || hard {
        let shape=textureSampleLevel(geo_field,geo_sampler,uv,2,0.);
        if hard {
            paving=paving_weight(kind,shape.b,(edges.g*255.-128.)/32.,warp);
        } else {
            let rise=(vec2f(terrain.g,shape.r)*255.-128.)/84.;
            let slope=rise*mix(0.41,0.85,rock.weight);
            grade=mix(grade,vec3f(slope,(terrain.r*255.-128.)*15.),rock.projection);
        }
    }
    if close>0. {layers=ground_layers(terrain.b,edges,close,rock.weight,paving);}
    return survey_ground(p,kind,grade,d,layers,false,rock.weight,paving,geo_soil_at(p).yx);
}

fn survey_ground(p:vec2f, kind:u32, grade:vec3f, base_uv:vec2f,
                 layers:vec4f, sunlit:bool, cliff:f32, paving:f32, climate:vec2f) -> Survey {
    var pos=p*geo.climate.w;
    let snow=climate.x;
    let sharp=geo.finish.x;
    let crater=crater_depth(paving);
    var ink=vec4f(0.);
    var finish=vec4f(0.);
    var grad=vec2f(0.);
    var water=0.;
    var height=0.;
    var occlusion=0.;
    if kind!=5u && textureDimensions(geo_marks).x>1u {
        let contact=surface_contact(pos,geo_ink(pos),crater,cliff);
        pos=contact.pos;
        ink=contact.mark;
        finish=contact.cover;
        if any(ink>vec4f(0.001)) {
            height=earth_height(ink,crater);
            // Negative depressions fill from the bottom. A new blast melts
            // through old snow and evaporates rain at the centre.
            // A vertical cliff cannot hold a pool.
            water=pit_fill(ink.a,finish.a,climate);
            height=mix(height,-0.52,water);
            if sunlit && sharp>0. {occlusion=lip_shadow(pos,height,crater,crater*ink.a)*(1.-water);}
            if sharp>0. && (ink.r+ink.b+ink.a)>0.001 {
                let u=vec2f(0.82,0.);
                let a=earth_height(geo_ink(pos+u.xy),crater)-earth_height(geo_ink(pos-u.xy),crater);
                let b=earth_height(geo_ink(pos+u.yx),crater)-earth_height(geo_ink(pos-u.yx),crater);
                grad=vec2f(a,b)*(geo.climate.w/(42.43*1.64))*(1.-0.97*water)*(1.-cliff);
            }
        }
    }
    // An oblique key light, in map axes. Unlike a material normal this
    // should not catch small, unrelated grass bumps at the edge of the pit.
    let ray=solar_axis();
    let cut_face=clamp(dot(grad,ray)*3.2/max(length(ray),0.56),-1.,1.);
    var grains=vec4f(0.);
    if sharp>0. && camera.zoom>0.29 {
        // The second normal in each plane belongs to a different material.
        // Soil's albedo swaps the map axes, so its gradient swaps them too.
        let scale=geo.detail.y;
        let lod=max(0.,log2(1.12*scale/max(0.1,camera.zoom)));
        let trench=saturate(ink.r+ink.g*0.55+geo.scars.x*(ink.a+ink.b));
        let bare=select(trench,1.,kind==7u || kind==4u);
        let rut=max(bare,layers.x*layers.w);
        let rock=mix(layers.y*layers.w,1.,max(cliff,paving));
        if layers.w>0. {grains=ground_grains(base_uv,layers,ink,finish,water,sunlit,climate);}
        let d=base_uv+grain_offset(grains.z);
        var detail=vec2f(128./255.);
        if rock<1. {
            if rut<1. {detail=textureSampleLevel(geo_material,geo_sampler,d,4,lod).xy;}
            if rut>0. {
                let dirt=textureSampleLevel(geo_material,geo_sampler,d.yx*1.13,4,lod).wz;
                detail=mix(detail,dirt,rut);
            }
        }
        if rock>0. {
            let face=textureSampleLevel(geo_material,geo_sampler,d*1.47,5,lod+0.4).xy;
            detail=mix(detail,face,rock);
        }
        if snow>0. {
            let frost=textureSampleLevel(geo_material,geo_sampler,d*0.87,5,lod).zw;
            detail=mix(detail,frost,snow*0.82*(1.-finish.a));
        }
        let strength=mix(mix(0.32,0.18,paving),0.54,cliff);
        grad+=(detail*255.-128.)*(strength/127.)*(1.-water)*smoothstep(0.29,0.93,camera.zoom);
        grad+=grains.xy;
    }
    return Survey(ink,finish,earth_normal(grad+grade.xy),grade.z+(height+grains.z)*0.8660254,
                  water,earth_normal(grad),cut_face,occlusion,grains,cliff,paving);
}

// Broken clods have a bright upper face, an irregular chip and a short
// contact shadow. Their locations survive a zoom change and a camera scroll.
fn chips(col:vec3f, pos:vec2f, weight:f32, stone:vec3f, hard:f32, rain:f32)->vec3f {
    let fine=smoothstep(0.34,0.92,camera.zoom);
    if weight<0.012 || fine<=0. {return col;}
    let g=mat2x2f(vec2f(4.1,1.9),vec2f(-1.9,4.1))*pos+geo.drift.xy*9.6;
    let random=geo_grain(floor(g));
    let jitter=geo_grain(floor(g)+vec2f(4.,23.));
    let cell=fract(g)-0.5;
    let local=cell-(jitter.xy-0.5)*0.48;
    let inset=1.-smoothstep(0.404,0.50,max(abs(cell.x),abs(cell.y)));
    let size=0.054+random.y*0.158;
    let axis=normalize(vec2f(random.z-0.5,random.y-0.48)+vec2f(0.0007));
    let q=vec2f(dot(local,axis),dot(local,vec2f(-axis.y,axis.x))*(1.+0.59*jitter.z));
    let edge=max(abs(q.x)*0.96,abs(q.y)*1.12)+0.20*abs(q.x-q.y);
    let aa=clamp(0.067/camera.zoom,0.032,0.135);
    let block=1.-smoothstep(size-aa,size+aa,edge);
    // Rotate the sun into the same frame as the debris pattern.
    let ray=mat2x2f(vec2f(0.907,0.420),vec2f(-0.420,0.907))*solar_axis();
    let sun=ray*inverseSqrt(0.43+dot(ray,ray));
    let shade=1.-smoothstep(size*0.5,size+0.124,length(local-sun*0.116));
    let cover=inset*fine*smoothstep(0.012,0.11,weight)*(1.-smoothstep(weight*0.75,weight*0.75+0.21,random.x));
    let clay=mix(stone,vec3f(0.46,0.308,0.175),mix(0.57,0.03,hard));
    let facet=1.-2.*smoothstep(-aa,aa,dot(local,sun)+0.23*q.x);
    let fresh=clay*(0.65+0.57*random.z+0.26*facet*geo.sun.z)*(1.-0.18*rain);
    return mix(col*(1.-shade*cover*(0.18+0.37*geo.sun.z)),fresh,cover*block);
}

fn weathered_ground(base:vec3f,s:Survey,soil:vec3f,stone:vec3f,snow_col:vec3f,kind:u32,
    p:vec2f,snow:f32,rain:f32,grain:f32,rough:f32)->vec3f {
    let light=solar_normal();
    let up=vec3f(0.,0.8660254,0.5);
    let gain=dot(s.material_normal,light)-dot(up,light);
    let shadow=clamp(gain,-0.58,0.23);
    let contrast=geo.finish.x;
    let light_grain=clamp(0.134*s.grains.z-s.grains.w,-0.26,0.16);
    let sun=(1.+contrast*shadow*mix(0.66,0.22,s.rock))*(1.+light_grain);
    var col=base;
    let t=s.mark;
    let film=s.cover;
    if all(t<vec4f(0.001)) && all(film<vec4f(0.001)) {return col*sun;}
    let mineral=max(s.rock,s.paving);
    let rock=mineral>0.;
    let weather=geo.scars.y;
    let crust=geo.scars.x;
    let worn=mix(soil,stone,mineral);
    let chips_mask=film.r*crust*(1.-0.97*smoothstep(0.025,0.32,t.a));
    let humidity=saturate(rain*weather);
    let frost=smoothstep(0.20,1.,snow)*weather*(1.-film.a);
    // Two bands: the edge crushes the turf before repeated passes reveal soil.
    let cut=smoothstep(0.06,0.96,t.r);
    let compact=mix(base*0.69,worn*(0.93-0.47*humidity),0.19+cut*0.78);
    col=mix(col,compact,saturate(t.r*1.46)*(1.-0.49*s.paving));
    col=mix(col,soil*vec3f(0.56,0.51,0.46),t.r*humidity*(1.-mineral)*0.60);
    let resolved=smoothstep(0.47,1.36,camera.zoom);
    let grain2=mix(0.5,geo_grain(floor(p*24.51)).x,resolved);
    // The pale, overturned lip follows the actual depression. A directional
    // reveal of subsoil breaks the silhouette on the sun-facing inside wall.
    let grit=mix(0.5,geo_grain(floor(p*10.65)).z,smoothstep(0.27,0.82,camera.zoom));
    let aspect=s.cut_face;
    let pit=t.a*crust;
    let wall=smoothstep(0.015,0.32,pit);
    let ashes=saturate(t.g*(1.16+grain*0.43));
    let mottled=0.69+0.35*grain2+0.23*grit+0.22*grain;
    let earth=mix(worn,vec3f(0.54,0.37,0.21),mix(0.41,0.03,mineral));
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
        col*=1.-crack*mineral*(0.25+0.54*boundary);
    }
    col*=1.-saturate(pit*0.058+t.g*0.044+hollow);
    col*=1.+contrast*shadow*saturate(pit*2.7+rim)*0.68;
    col=broken_lip(col,base,p,s,kind,snow,humidity,soil,stone,grain,grit,rough);
    col=chips(col,p,chips_mask,stone,mineral,rain);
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
        col=chips(col,p*0.47+vec2f(1.27,-4.31),rubble,broken,1.,rain);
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
