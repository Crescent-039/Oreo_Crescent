// Water held in a crater is local to the ground, not a new river cell.
// Only the glint and rain rings move. The wet soil stays in TerrainPicture.
fn basin_cell(p:vec2i)->bool {
    let last=vec2i(textureDimensions(geo_pages))-vec2i(1);
    // Include the neighbouring page on either side of a bilinear seam,
    // as well as the extra reach of a raised TMP footprint.
    let lo=clamp((p*8-vec2i(5))/32,vec2i(0),last);
    let hi=clamp((p*8+vec2i(20))/32,vec2i(0),last);
    if textureLoad(geo_pages,lo,0).a>0. {return true;}
    if all(lo==hi) {return false;}
    if textureLoad(geo_pages,hi,0).a>0. {return true;}
    return all(lo!=hi) && (textureLoad(geo_pages,vec2i(hi.x,lo.y),0).a>0.
        || textureLoad(geo_pages,vec2i(lo.x,hi.y),0).a>0.);
}

@vertex
fn vs_basin(@builtin(vertex_index) idx:u32, instance:Instance)->VertexOutput {
    var v=tile_vertex(idx,instance);
    let cell=vec2i(v.map_cell);
    let bits=u32(round(textureLoad(geo_field,cell,0,0).a*255.));
    let k=bits&7u;
    // Projected rock templates can also contain flat, wet shoulders.
    let solid=bits==OUTCROP_PROFILE || (k==2u && geo.motion.w<=0.);
    if k==0u || solid || k==5u || !basin_cell(cell) {
        v.position=vec4f(2.,2.,0.,1.);
    }
    return v;
}

@fragment
fn fs_basin(input:VertexOutput)->FragOutput {
    let ramp=(input.fx_flags>>24u)&31u;
    let cell=input.map_cell+geo_footprint(input.diamond,ramp);
    let p=cell*geo.climate.w;
    let raw=geo_ink(p);
    if raw.a+raw.b<=0.009 || tactical_a_raw_at(input.position.xy)<127u {discard;}
    let absolute=projected_ground(input);
    let bits=u32(round(textureLoad(geo_field,vec2i(input.map_cell),0,0).a*255.));
    let warp=material_warp(absolute);
    let cliff=rock_profile(bits,absolute,warp).weight;
    if cliff>=1. {discard;}
    let dims=vec2f(textureDimensions(geo_field));
    let uv=clamp(absolute,vec2f(0.5),dims-0.5)/dims;
    let contact=surface_contact(p,raw,crater_depth(paving_at(bits&7u,uv,warp)),cliff);
    let wet=pit_fill(contact.mark.a,contact.cover.a,geo_soil_at(cell).yx);
    if wet<0.02 {discard;}
    if connected_water(input) || covered_color(input).a<0.999 {discard;}
    // The swash is already animated by the main water pass.
    let plane=ocean_position(input);
    if shore_at(plane).x<0.28 {discard;}
    // The bowl follows the underlying slope. Its free surface is level:
    // changing a TMP ramp must not put a bend in a reflected streak.
    let axis=vec2f(plane.x-plane.y,plane.x+plane.y);
    let t=geo.drift.z;
    let wind_speed=0.035+0.10*geo.plants.z+0.056*geo.air.x;
    let cloud=sea_tex(axis*0.041+geo.drift.xy*0.53,1.26);
    let line=axis*vec2f(0.075,0.197)+geo.drift.xy+(cloud.rg-0.5)*0.091;
    let swell=sea_tex(line-vec2f(0.018,t*wind_speed),0.78);
    let ripple=sea_tex(line*vec2f(2.03,1.51)+vec2f(-0.031,0.46)*t*wind_speed,1.06);
    let grad=(swell.rg-0.5)+0.53*(ripple.rg-0.5);
    let streak=dot(grad,vec2f(-0.66,1.12));
    let glint=smoothstep(0.117,0.38,streak)*(0.46+0.54*cloud.b);
    let sky=smoothstep(0.20,0.88,0.74*swell.b+0.26*ripple.b);
    let drops=rain_rings(plane,t)*(1.-geo.air.z);
    let light=mix(vec3f(0.145,0.226,0.238),vec3f(0.43,0.56,0.59),sky)
        *(0.72+0.49*cloud.b);
    let spec=saturate(glint*0.61+drops*0.76);
    let surface=mix(light,vec3f(0.91,0.935,0.91),spec);
    let weight=wet*(0.22+0.094*sky+0.43*spec)*geo.detail.x;
    var out:FragOutput;
    out.depth=tile_depth(input);
    out.color=vec4f(lit_terrain(input,vec4f(surface,1.)),weight);
    return out;
}
