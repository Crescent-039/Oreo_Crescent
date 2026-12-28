// Native depth of this screen pixel on a level-zero plane. A local
// difference keeps the full row precision at every zoom, origin and pan.
// The 12-bit signed span covers all +/- 127 terrain levels and the crown.
fn leaf_reference(screen:vec2f)->i32 {
    let origin=native_z_origin_row(camera.camera_pos.y+camera.native_z_origin_y,camera.native_z_pan);
    let row=i32(floor(camera.camera_pos.y+screen.y/camera.zoom));
    return 32768+origin-row;
}
