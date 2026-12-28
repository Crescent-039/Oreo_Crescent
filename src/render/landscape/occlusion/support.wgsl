// One entry per visible opaque plant pixel, in the original native Z
// coordinate system. Binding 0 is reserved for the Studio owner key.
@group(3) @binding(1) var woodland_surface:texture_2d<u32>;

// A bottom-seeded sprite inherits the bottom of its ENTIRE rectangle.
// Only against solid vegetation, cap that estimate at the actual foot
// of this column. This matters most at the ends of diagonal vehicles and
// along the receding sides of a foundation. Never change an actor's own
// Z store or its relationship with other bodies, bridges or the ground.
fn column_occluded(v:VertexOutput, z:i32, screen:vec2f, at:vec2f, actor_indices:texture_2d<u32>)->bool {
    // Shadow, waterline, bridge-split, rotated and non-vertical walks
    // keep their own hardware depth, not a projected column.
    if (v.fx_flags&192u)!=0u || (v.z_gradient&0xcffu)!=2u || v.column.y<=0. {return false;}
    let surface=textureLoad(woodland_surface,vec2i(screen),0).r;
    if surface==0u {return false;}
    let plant_z=65535-i32(surface);
    // The live depth test already rejects this case. The ownership
    // replay uses LessEqual for writers so it must reject ties too.
    if plant_z<=z {return true;}
    // Multipart units already share a single composite depth at this
    // pixel. Trimming individual pieces would cut holes through the gun
    // and expose the hull instead of the tree. Z_GRADIENT_SHARED_FOOT_FLAG.
    if (v.z_gradient&0x10000u)!=0u {return false;}
    let origin=native_z_origin_row(camera.camera_pos.y+camera.native_z_origin_y,camera.native_z_pan);
    let y=i32(floor(v.world_pos.y));
    let advance=32768+origin-y+i32(round(v.z_adjust))-plant_z;
    // One row down to the foot contributes one row of ground distance
    // plus 1/3 row of vertical gradient. Allow one texel for quantisation.
    let below=(advance*3)/4-1;
    if below<=0 {return false;}
    let size=vec2i(textureDimensions(actor_indices));
    let x=clamp(i32(floor(at.x*f32(size.x))),0,size.x-1);
    let past=min(size.y,i32(round(v.column.x*f32(size.y))));
    let start=i32(floor((at.y+(f32(below)+0.5-fract(v.world_pos.y))*v.column.y)*f32(size.y)));
    // Uniformly scaled or replacement pictures may have a smaller index
    // plane. Stay strictly inside the current sprite's half-open bounds.
    if past<=0 || start<0 || size.y<=1 {return false;}
    for(var row=past-1; row>=start; row--){
        if textureLoad(actor_indices,vec2i(x,row),0).r!=0u {return false;}
    }
    return true;
}
