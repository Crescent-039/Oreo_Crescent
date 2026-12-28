// Only used on native Z-read ground draws. The original fragment path
// still decides texel admission, palette, cloak, lighting and silhouette.
// Never read or replay another object through a building or through fog.
@group(3) @binding(0) var leaf_mask:texture_2d<u32>;

fn through_leaves(pixel:FragOutput,screen:vec2f,flags:u32)->FragOutput {
    let packed=textureLoad(leaf_mask,vec2i(screen),0).r;
    if packed==0u {return pixel;}
    let leaf_z=leaf_reference(screen)+2048-i32(packed&4095u);
    let gap=decoded_native_z(pixel.depth)-leaf_z;
    if gap<=0 {return pixel;}
    // A short transition prevents a one-row change at the foot from
    // flashing the whole branch. Blending in linear light buries dark
    // silhouettes (particularly infantry) in bright leaves. Let dark
    // body texels cut further into the foliage, but never lift a shadow.
    let luma=dot(pixel.color.rgb,vec3f(0.2126,0.7152,0.0722));
    let strength=select(mix(0.36,0.68,smoothstep(0.005,0.20,luma)),1.,(flags&64u)!=0u);
    let absorption=f32(packed>>12u)/15.*strength*smoothstep(0.,4.,f32(gap));
    return FragOutput(vec4f(pixel.color.rgb,pixel.color.a*(1.-absorption)),pixel.depth);
}
