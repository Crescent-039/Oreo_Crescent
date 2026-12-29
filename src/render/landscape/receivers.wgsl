// Same octahedral code and vertically projected height as the VXL/GLB
// receivers. A marks provenance: 1 soil, 2 solid wood/leaves, 3 low cover.
// A real model can overwrite any of them later in the very same Z pass.
struct TerrainReceiver {
    @location(0) code:vec4u,
    @builtin(frag_depth) depth:f32,
}
fn ground_receiver(n:vec3f,lift:f32,tag:u32,depth:f32) -> TerrainReceiver {
    let v=n/max(0.0001,abs(n.x)+abs(n.y)+abs(n.z));
    let fold=(1.-abs(v.yx))*select(vec2f(-1.),vec2f(1.),v.xy>=vec2f(0.));
    let oct=vec2u(round((select(v.xy,fold,v.z<0.)+1.)*7.));
    let h=u32(clamp(round(lift)+32768.,0.,65535.));
    return TerrainReceiver(vec4u(oct.x+oct.y*15u+1u,h&255u,h>>8u,tag),depth);
}
@fragment
fn fs_earth_receiver(input:VertexOutput)->TerrainReceiver {
    if tactical_a_raw_at(input.position.xy)<127u {discard;}
    let cell=vec2i(input.map_cell);
    let kind=u32(round(textureLoad(geo_field,cell,0,0).a*255.))&7u;
    if kind==0u || kind==5u || connected_water(input) {discard;}
    if covered_color(input).a<0.999 {discard;}
    let ramp=(input.fx_flags>>24u)&31u;
    let z=f32((input.fx_flags>>16u)&255u)-128.;
    let p=input.map_cell+geo_footprint(input.diamond,ramp);
    let x=(input.diamond.x-30.)/60.;
    let y=input.diamond.y/30.-z*0.5;
    let absolute=input.map_cell+vec2f(y+x,y-x);
    let q=absolute+material_warp(absolute)*(0.79*geo.detail.z);
    let d=q*(geo.detail.y/15.)+geo.drift.xy;
    let s=deposit(p,kind,ramp,absolute,d);
    return ground_receiver(s.normal,s.lift,1u,tile_depth(input));
}
@fragment
fn fs_tree_receiver(input:VertexOutput)->TerrainReceiver {
    let tree=plant_pixel(input,true);
    if tactical_a_raw_at(input.position.xy)<127u {discard;}
    return ground_receiver(tree.normal,tree.lift,2u,tree.depth);
}
@fragment
fn fs_timber_receiver(input:VertexOutput)->TerrainReceiver {
    let tree=plant_pixel(input,false);
    if tree.color.a<0.40 || tactical_a_raw_at(input.position.xy)<127u {discard;}
    return ground_receiver(tree.normal,tree.lift,3u,tree.depth);
}