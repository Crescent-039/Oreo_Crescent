// Single-frame screen-space reflection. Record only what the player can
// actually see. No stale history when scrolling, losing sight, or pausing.
@group(3) @binding(1) var mirror_color:texture_2d<f32>;
@group(3) @binding(2) var mirror_depth:texture_depth_2d;

fn mirror_world(pixel:vec2f)->vec2f{
    let origin=pixel/camera.zoom+camera.camera_pos-vec2f(0.,15.);
    return vec2f(origin.y/30.+origin.x/60.,origin.y/30.-origin.x/60.);
}

fn mirror_bank(p:vec2f)->f32{
    let dims=vec2f(textureDimensions(geo_field));
    return textureSampleLevel(geo_field,geo_sampler,clamp(p,vec2f(0.5),dims-0.5)/dims,1,0.).r;
}

@fragment
fn fs_mirror_record(input:SkyVertex)->@location(0) vec4f{
    let dims=vec2f(textureDimensions(mirror_color));
    let pixel=input.uv*dims;
    if tactical_a_raw_at(floor(pixel)+0.5)<127u {return vec4f(0.);}
    let xy=mirror_world(pixel);
    if mirror_bank(xy)>0.83 {return vec4f(0.);}
    let base=native_z_origin_row(camera.camera_pos.y+camera.native_z_origin_y,camera.native_z_pan);
    let y=pixel.y/camera.zoom+camera.camera_pos.y;
    var hit=0.;
    var gain=0.;
    // Use the same filtered coast and mean level as the beach. Raw cells
    // snap at diagonals, especially conspicuous against a bright snow bank.
    let size=vec2f(textureDimensions(geo_field));
    let level=(128.+0.42*32.)/255.;
    var last=curve_sample(xy,size);
    var previous=0.;
    var stop=155.;
    var shore_found=last>=level;
    // Cross the vertical mirror ray with the stored native Z of the
    // already-composed SHP/VXL meshes. Weight high-contrast hulls near
    // the water. Stop reading at the first opaque curtain of shroud.
    let count=i32(round(mix(11.,18.,smoothstep(0.1,0.71,live_budget()))));
    for(var k=1;k<=count;k++){
        let step=f32(k)*18./f32(count);
        let d=step*3.+step*step*0.28;
        let uv=pixel-vec2f(0.,d*camera.zoom);
        let texel=vec2i(floor(uv));
        if texel.y<0 || tactical_a_raw_at(vec2f(texel)+0.5)<127u {stop=d;break;}
        let z=textureLoad(mirror_depth,texel,0);
        let row=world_row_from_native_depth(z,base);
        let h=row-(y-d);
        if !shore_found && previous<62. {
            let shore=curve_sample(xy-vec2f(d/30.),size);
            if shore>=level {
                let t=clamp((level-last)/max(0.00001,shore-last),0.,1.);
                let crossing=mix(previous,d,t);
                // A tangent to a spit can jump between two roots of the
                // distance field. Fade the shallow one over its approach.
                let rise=curve_sample(xy-vec2f((crossing+9.)/30.),size)-
                         curve_sample(xy-vec2f((crossing-9.)/30.),size);
                let reflected=2.*crossing;
                let light=0.69*smoothstep(0.003,0.064,rise)*
                          (1.-smoothstep(13.,119.,reflected));
                if light>gain {hit=reflected;gain=light;}
                shore_found=true;
            }
            previous=d;
            last=shore;
        }
        if h>d*0.5+3. && h<220. {
            let delta=abs(h-d*0.5);
            let strength=(1.-smoothstep(0.,22.,delta))*(1.-smoothstep(37.,139.,d));
            if strength>gain {gain=strength;hit=d;}
        }
    }
    // The reflected tap can be farther than the crossing. Do not
    // jump over the map edge or a closed shroud curtain behind it.
    if hit>=stop {return vec4f(0.);}
    gain*=1.-smoothstep(pixel.y/camera.zoom-9.,pixel.y/camera.zoom,hit);
    if gain<0.012 {return vec4f(0.);}
    let uv=pixel-vec2f(0.,hit*camera.zoom);
    let texel=vec2i(floor(uv));
    if texel.y<0 || tactical_a_raw_at(vec2f(texel)+0.5)<127u {return vec4f(0.);}
    let source=textureLoad(mirror_color,texel,0).rgb;
    return vec4f(source*gain,gain);
}

// A surface ship can share native Z with the water. Compare linear
// area samples taken before and after the body pass. Even a one-pixel
// detail at the edge must stop the underlying warped reflection.
@group(3) @binding(3) var hull_plate:texture_2d<f32>;

fn hull_scene(p:vec2i)->vec3f{
    let dims=vec2f(textureDimensions(mirror_color));
    let scale=select(4.,2.,geo.sea.y>=0.5 && live_budget()>=0.425);
    let uv=(vec2f(p)+0.5)/ceil(dims/scale);
    if scale<3. {
        return textureSampleLevel(mirror_color,geo_sampler,uv,0.).rgb;
    }
    let d=1./dims;
    return 0.25*(textureSampleLevel(mirror_color,geo_sampler,uv+d,0.).rgb+
                 textureSampleLevel(mirror_color,geo_sampler,uv-d,0.).rgb+
                 textureSampleLevel(mirror_color,geo_sampler,uv+vec2f(d.x,-d.y),0.).rgb+
                 textureSampleLevel(mirror_color,geo_sampler,uv+vec2f(-d.x,d.y),0.).rgb);
}

@fragment
fn fs_hull_plate(input:SkyVertex)->@location(0) vec4f{
    let dims=vec2f(textureDimensions(mirror_color));
    let center=floor(input.uv*dims)+0.5;
    if tactical_a_raw_at(center)<127u || mirror_bank(mirror_world(center))>0.64 {
        return vec4f(0.);
    }
    if geo.finish.w>0. {
        // The lower resolution plate filters a 2x2 or 4x4 source
        // footprint. Stop before this footprint crosses fog or wraps
        // around the repeating landscape sampler at a screen edge.
        let r=select(2.,1.,geo.sea.y>=0.5 && live_budget()>=0.425);
        let lo=input.uv*dims-r;
        let hi=input.uv*dims+r;
        if any(lo<vec2f(0.)) || any(hi>dims) {return vec4f(0.);}
        if tactical_a_raw_at(lo)<127u || tactical_a_raw_at(hi-0.01)<127u ||
           tactical_a_raw_at(vec2f(lo.x,hi.y-0.01))<127u ||
           tactical_a_raw_at(vec2f(hi.x-0.01,lo.y))<127u {return vec4f(0.);}
    }
    // The scene is linear in the GPU. Compand before quantizing the
    // background so dark hull paint remains separable from dark water.
    return vec4f(sqrt(hull_scene(vec2i(input.position.xy))),1.);
}

fn hull_sample(p:vec2i)->vec4f{
    if p.y<0 {return vec4f(0.);}
    let water=textureLoad(hull_plate,p,0);
    if water.a<0.5 {return vec4f(0.);}
    let body=hull_scene(p);
    let d=abs(water.rgb-sqrt(body));
    return vec4f(body,smoothstep(0.0024,0.017,max(d.r,max(d.g,d.b))));
}

@fragment
fn fs_hull_mirror(input:SkyVertex)->@location(0) vec4f{
    let p=vec2i(input.position.xy);
    if textureLoad(hull_plate,p,0).a<0.5 {discard;}
    if hull_sample(p).a>0.003 {return vec4f(0.);}
    // Walk up to the nearest keel, using a local waterline per column.
    // A gap in the visible water terminates the search.
    let units=f32(textureDimensions(mirror_color).y)/
        (f32(textureDimensions(hull_plate).y)*camera.zoom);
    let dy=max(1,i32(round(1.45/units)));
    var result=vec4f(0.);
    for(var k=1;k<=38;k++){
        let h=k*dy;
        let distance=(f32(h)-0.5*f32(dy))*units;
        if distance>=40. || h>p.y {break;}
        let q=p-vec2i(0,h);
        if textureLoad(hull_plate,q,0).a<0.5 {break;}
        if hull_sample(q).a>0.18 {
            let reflected=i32(round(f32(h)+distance*1.16/units))-1;
            let ray=hull_sample(p-vec2i(0,reflected));
            let gain=ray.a*0.74*(1.-smoothstep(1.,40.,distance));
            result=vec4f(ray.rgb*gain,gain);
            break;
        }
    }
    if result.a<0.015 {discard;}
    return result;
}

@fragment
fn fs_reflection(input:VertexOutput)->FragOutput{
    let source=covered_color(input);
    if source.a<0.999 || tactical_a_raw_at(input.position.xy)<127u {discard;}
    let kind=u32(round(textureLoad(geo_field,vec2i(input.map_cell),0,0).a*255.))&7u;
    let pos=ocean_position(input);
    let hard=!tidal_kind(kind);
    if hard && !connected_water(input) {discard;}
    // Avoid evaluating coast curvature or currents when the recorded ray
    // missed. Keep warped reflections off a hull sharing the water depth.
    let dims=vec2f(textureDimensions(mirror_color));
    let at=vec2i(input.position.xy/camera.screen_size*dims);
    let center=textureLoad(mirror_color,at,0);
    if center.a<0.005 {discard;}
    let b=surface_bank(pos,hard);
    let line=select(swash_line(b),b.x,hard);
    if !hard && line>=-0.06 {discard;}
    let t=geo.drift.z;
    let g=sea_tex(pos*vec2f(0.26,0.47)+t*vec2f(0.044,-0.063),0.76);
    let detail=geo.finish.w;
    var displacement=(g.rg-0.5)*vec2f(14.,5.);
    var facet=0.5;
    var attenuation=1.;
    let cell=input.map_cell+geo_footprint(input.diamond,(input.fx_flags>>24u)&31u);
    let snowpack=geo_soil_at(cell).y;
    if detail>0. {
        let xy=vec2f(pos.x-pos.y,pos.x+pos.y);
        let broad=sea_tex(xy*vec2f(0.043,0.109)+geo.drift.xy+vec2f(t*0.009,t*0.043),0.);
        let channel=river_sample(pos,cell);
        let deep=bank_depth(b);
        let flow=surface_velocity(channel,deep);
        let speed=length(flow);
        let ice=winter_edge(b,deep,speed,channel.z*motion_quality(),!hard,snowpack);
        let scatter=motion_quality()*saturate(0.61*channel.z+0.23*geo.air.y+0.32*geo.air.x);
        // A slow eddy carries a compact image. Fast riffles break bright
        // reflections into short facets before the wake and hull masks.
        let broken=smoothstep(0.36,0.89,speed)*motion_quality();
        attenuation*=1.-0.49*ice-0.54*scatter-0.13*broken;
        let drift=vec2f(flow.x-flow.y,flow.x+flow.y);
        let shear=(broad.g-0.5)*drift*vec2f(6.,3.)*(1.+1.32*broken);
        let surface=(broad.rg-0.5)*vec2f(7.,9.)+shear;
        displacement+=detail*(surface-0.29*displacement)+scatter*(g.rg-0.5)*vec2f(11.,6.);
        facet=saturate(0.5+dot(broad.rg-0.5,vec2f(-0.52,0.81))+0.48*(g.g-0.5));
        if textureDimensions(geo_waves).x>1u {
            let wake=geo_sparse(cell*geo.climate.w,geo_waves,geo_wave_pages);
            attenuation-=detail*saturate(wake.r+wake.b+0.42*wake.g);
        }
    }
    let coord=input.position.xy+displacement*(1.+geo.air.x)*camera.zoom;
    let uv=coord/camera.screen_size;
    if any(uv<=vec2f(0.001)) || any(uv>=vec2f(0.999)) {discard;}
    let margin=0.5/dims;
    if detail>0. && (tactical_a_raw_at(coord)<127u || any(uv<margin) ||
        any(uv>vec2f(1.)-margin)) {discard;}
    var color=textureSampleLevel(mirror_color,geo_sampler,uv,0.);
    if color.a<=0.008 {discard;}
    if detail>0. {
        // Stretch only the bright facets, keeping RGB premultiplied
        // until the final mix. Empty samples must never halo a vessel.
        let side=coord+vec2f((g.r-0.5)*8.,g.g-0.5)*camera.zoom;
        let tap=side/camera.screen_size;
        if all(tap>=margin) && all(tap<=vec2f(1.)-margin) && tactical_a_raw_at(side)>=127u {
            color=mix(color,textureSampleLevel(mirror_color,geo_sampler,tap,0.),0.35*detail*facet);
        }
        attenuation*=1.+detail*((facet-0.5)*0.75-0.33*(1.-bank_depth(b)));
    }
    if geo.geology.x>0. && u32(geo.climate.z)==1u {
        let open=geo_ice_layer(vec3f(0.),pos,b,shore_frost(snowpack)).a;
        // The shore colour uses this same blend. Only the visible share
        // of opaque ice can hide a reflection.
        attenuation=saturate(attenuation)*mix(1.,open,geo.geology.x);
    }
    let filter_color=vec3f(0.63,0.82,0.87)+detail*facet*vec3f(0.14,0.08,0.077);
    let tint=filter_color*color.rgb/color.a;
    let fade=select(smoothstep(0.,0.63,-line),0.81,hard);
    let weight=geo.sea.y*geo.detail.x*0.69*fade*(1.-0.32*geo.air.x)*saturate(attenuation);
    var result:FragOutput;
    result.color=vec4f(tint,weight*color.a);
    result.depth=tile_depth(input);
    return result;
}
