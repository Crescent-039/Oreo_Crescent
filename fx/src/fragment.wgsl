
@fragment
fn pr_fragment(v: PrPixel) -> @location(0) vec4f {
    let p = v.pos.xy;
    let seen = fx_visibility(p);
    if seen <= 0.0 { discard; }
    let mask = u32(v.identity.w) & 3u;
    let owner = u32(v.identity.z);
    if mask != 0u {
        let id = pr_id(p);
        if (mask==1u && id==0u) || (mask==2u && id!=0u) ||
           (mask==3u && (owner==0u || id!=owner)) { discard; }
    }
    let f = Fx(p,v.local*0.5+vec2f(0.5),v.local,fx_world(p),
        v.ends.xy,v.ends.zw,v.area.xy,v.area.zw,
        v.time.x,v.time.y,v.time.z,v.time.w,
        v.identity.x,v.identity.y,v.rotation.z,pr_frame.size.z,v.p,v.q,
        pr_frame.camera.z,pr_frame.light.rgb,pr_frame.light.a,
        v.art.xy,v.art.z,v.art.w,owner,pr_frame.clip.zw-pr_frame.clip.xy,v.extra.x,v.extra.y,v.extra.zw);
    let color = shade(f);
    let safe = clamp(select(vec4f(0),color,abs(color)<vec4f(65536)),vec4f(0),vec4f(1));
    let rgb = select(safe.rgb,pr_decode(safe.rgb),pr_frame.size.w>0.5);
    let alpha = safe.a*seen*v.rotation.w;
    if v.identity.w >= 4.0 { return vec4f(mix(vec3f(1),rgb,alpha),1.0); }
    return vec4f(rgb,alpha);
}
