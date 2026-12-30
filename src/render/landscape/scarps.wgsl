// A ground TMP can extend into a face and a rock TMP can include grass.
// Use the projected field for colour *and* the surface light receiver.
// strength is zero off cliffs, including on maps with only flat rock art.
struct RockProfile {
    weight:f32,
    strength:f32,
    front:f32,
    toe:f32,
    projection:f32,
}

fn has_horizon()->bool {
    // Optional scarps are appended after the ordinary planes. Layer five
    // may contain the scarp itself when solar shadows are switched off.
    let controls=select(textureNumLayers(geo_field),u32(geo.strata.y),geo.geology.x>0.);
    return controls>=6u && geo.motion.w!=5.;
}

// Physical profile 1 on a ROCK. It is not connected to any real drop.
const OUTCROP_PROFILE:u32=2u | (1u<<3u);

fn rock_profile(bits:u32, absolute:vec2f, warp:vec2f)->RockProfile {
    let kind=bits&7u;
    let native=select(0.,1.,kind==2u);
    if geo.motion.w<=0. || bits==OUTCROP_PROFILE || (kind!=1u && kind!=2u) {
        return RockProfile(native,0.,0.,0.,0.);
    }
    let dims=vec2f(textureDimensions(geo_field));
    let uv=clamp(absolute,vec2f(0.5),dims-0.5)/dims;
    let field=textureSampleLevel(geo_field,geo_sampler,uv,i32(geo.motion.w),0.);
    let strength=smoothstep(0.,0.72,field.b);
    if max(field.r,field.g)<=0.01 {
        return RockProfile(native*(1.-strength),strength,0.,0.,0.);
    }
    // Undulate the lithological contact rather than blurring the final
    // picture. Its location is independent of zoom, camera and weather.
    let world=vec2f(absolute.x-absolute.y,(absolute.x+absolute.y)*0.5);
    let pieces=textureSampleLevel(wind,geo_sampler,world*vec2f(0.29,0.17)+geo.drift.xy,0.86);
    let fleck=geo_grain(floor(absolute*15.6)).r-0.5;
    let cut=clamp(0.90*warp.x+0.53*warp.y+0.32*(pieces.b-0.5)
        +0.253*(pieces.a-0.36)+0.091*fleck,-0.37,0.37);
    let front=smoothstep(0.118,0.62,field.r+cut*min(1.,3.*field.r));
    let rim=smoothstep(0.19,0.81,field.g+cut*min(1.,2.4*field.g));
    // A receding lip reveals intermittent stone through the turf.
    // Keep a continuous core on the drop facing the camera.
    let bare=smoothstep(0.16,0.79,pieces.g+0.55*warp.y+0.28*(pieces.r-0.5));
    let wall=max(front,rim*(0.65+0.35*bare));
    let toe=saturate(field.a/max(field.r,1./255.));
    // The wide apron only reassigns material. Replace the exact ramp
    // height for point lights on the narrower overlap of actual faces.
    let projection=smoothstep(0.015,0.35,max(field.r,field.g));
    return RockProfile(mix(native,wall,strength),strength,front,toe,projection);
}

// Projected strata replace the input tile's luminance inside a scarp.
// The face is a mix of dry facets, recessed bedding and a damper toe.
fn rock_facet(p:vec2f, rock:RockProfile, rise:vec2f, warp:vec2f, stone:vec4f)->vec3f {
    let world=vec2f(p.x-p.y,(p.x+p.y)*0.5);
    let wall=world+vec2f(0.28*warp.y,warp.x*0.56+warp.y*0.23);
    let slab=sea_tex(wall*vec2f(0.285,0.094)+geo.drift.xy,0.87);
    // Smaller, offset joints interrupt the long fissures in biotope.
    // A narrow sunlit side and a dark base keep wide shelves readable.
    let chips=sea_tex(wall*vec2f(0.72,0.45)+warp*0.22-geo.drift.yx,1.42);
    let split=1.-smoothstep(0.018,0.215,chips.a);
    let facet=1.-smoothstep(0.015,0.23,abs(chips.a-0.37));
    let grit=surface_grain(world*vec2f(24.,22.))-0.5;
    let grain=smoothstep(0.32,1.06,camera.zoom);
    let lips=0.15*(1.-rock.toe)-0.116*rock.toe;
    let side=clamp((rise.x-rise.y)*0.92,-1.,1.);
    let key=geo.scars.zw;
    let sun=dot(vec2f(side,0.47),key)*inverseSqrt(0.83+dot(key,key));
    let broken=0.64*(chips.g-0.5)+0.36*(chips.b-0.5)+0.23*grit;
    let flake=(0.114*facet-0.172*split)*(0.45+0.85*stone.a);
    let tone=0.411+0.30*(stone.a-0.5)+0.37*(slab.r-0.5)+0.17*(slab.b-0.5)
        +0.122*sun*geo.sun.z+rock.front*lips+grain*(broken+flake);
    return vec3f(1.045,1.,0.923)*clamp(tone,0.069,0.84);
}
