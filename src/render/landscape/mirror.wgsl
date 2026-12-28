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
    var water=0.;
    var last=0.;
    // Cross the vertical mirror ray with the stored native Z of the
    // already-composed SHP/VXL meshes. Weight high-contrast hulls near
    // the water. Stop reading at the first opaque curtain of shroud.
    for(var k=1;k<=18;k++){
        let d=f32(k)*3.+f32(k*k)*0.28;
        let uv=pixel-vec2f(0.,d*camera.zoom);
        let texel=vec2i(floor(uv));
        if texel.y<0 || tactical_a_raw_at(vec2f(texel)+0.5)<127u {break;}
        let z=textureLoad(mirror_depth,texel,0);
        let row=world_row_from_native_depth(z,base);
        let h=row-(y-d);
        let shore=mirror_bank(xy-vec2f(d/30.));
        if shore<0.45 {water=d;}
        if shore>0.51 && last<0.51 && water>0. && hit==0. {
            hit=water+d;
            gain=0.84*(1.-smoothstep(18.,123.,hit));
        }
        last=shore;
        if h>d*0.5+3. && h<220. {
            let delta=abs(h-d*0.5);
            let strength=(1.-smoothstep(0.,22.,delta))*(1.-smoothstep(37.,139.,d));
            if strength>gain {gain=strength;hit=d;}
        }
    }
    if gain<0.025 {return vec4f(0.);}
    let uv=pixel-vec2f(0.,hit*camera.zoom);
    let texel=vec2i(floor(uv));
    if texel.y<0 || tactical_a_raw_at(vec2f(texel)+0.5)<127u {return vec4f(0.);}
    let source=textureLoad(mirror_color,texel,0).rgb;
    return vec4f(source*gain,gain);
}

@fragment
fn fs_reflection(input:VertexOutput)->FragOutput{
    let source=covered_color(input);
    if source.a<0.999 || tactical_a_raw_at(input.position.xy)<127u {discard;}
    let kind=u32(round(textureLoad(geo_field,vec2i(input.map_cell),0,0).a*255.));
    let pos=ocean_position(input);
    let hard=!tidal_kind(kind);
    if hard && !connected_water(input) {discard;}
    let b=shore_at(pos);
    if !hard && b.x>=-0.06 {discard;}
    let t=geo.drift.z;
    let g=sea_tex(pos*vec2f(0.26,0.47)+t*vec2f(0.044,-0.063),0.76);
    let coord=input.position.xy+(g.rg-0.5)*vec2f(14.,5.)*(1.+geo.air.x)*camera.zoom;
    let uv=coord/camera.screen_size;
    if any(uv<=vec2f(0.001)) || any(uv>=vec2f(0.999)) {discard;}
    let color=textureSampleLevel(mirror_color,geo_sampler,uv,0.);
    if color.a<=0.008 {discard;}
    let tint=vec3f(0.63,0.82,0.87)*color.rgb/color.a;
    let fade=select(smoothstep(0.,0.63,-b.x),0.81,hard);
    let weight=geo.sea.y*geo.detail.x*0.69*fade*(1.-0.32*geo.air.x);
    var result:FragOutput;
    result.color=vec4f(tint,weight*color.a);
    result.depth=tile_depth(input);
    return result;
}
