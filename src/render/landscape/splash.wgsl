// Render the aerial portion of an already admitted water contact, without
// changing the TMP depth used by subsequent actors or allocating particles.
// Both the foam and these ballistic trajectories age in simulation frames.
struct SprayVertex {
    @builtin(position) position:vec4f,
    @location(0) uv:vec2f,
    @location(1) @interpolate(flat) anchor:vec2f,
    @location(2) @interpolate(flat) life:vec4f, // age, noise, opacity, column
};

fn splash_world(event:vec4f)->vec2f {
    return vec2f(30.*(event.x-event.y),15.*(event.x+event.y+1.-event.w));
}

// The source can leave sight while a previously visible wave is still
// expanding. Never use the renderer's outside-A fallback to admit an event.
fn splash_visible(anchor:vec2f)->bool {
    if tactical_a_source.enabled==0u {return true;}
    let p=vec2i(floor(block_world(anchor)+camera.camera_pos-tactical_a_source.origin));
    return all(p>=vec2i(0)) && all(p<vec2i(textureDimensions(tactical_a))) &&
        tactical_a_raw_at(anchor)>=127u;
}

@vertex
fn vs_spray(@builtin(vertex_index) idx:u32,@builtin(instance_index) slot:u32)->SprayVertex {
    var v:SprayVertex;
    v.position=vec4f(2.,2.,0.,1.);
    if geo.finish.w<=0. || camera.pad1>0.5 || slot>=u32(geo.options.z) {return v;}
    let event=geo.splashes[slot];
    if event.z>=0.68 {return v;}
    let foot=splash_world(event);
    let piece=idx/6u;
    let jet=piece<8u;
    let core=piece<2u;
    // The ring queue can change indices between frames. Seed each piece
    // from the point of impact, never the slot, camera or frame number.
    let n=geo_grain(floor(event.xy*256.)+vec2f(71.,239.)*f32(piece+1u));
    let age=event.z-select(n.z*0.06,0.,core);
    let duration=select(select(0.29+0.32*n.x,0.23+0.20*n.x,jet),0.47+0.08*n.x,core);
    if age<=0. || age>=duration {return v;}
    let u=age/duration;
    let angle=f32(piece)*2.399963+1.26*n.y;
    let spread=select(select(55.+96.*n.z,59.+60.*n.z,jet),16.,core);
    let velocity=vec2f(cos(angle),sin(angle)*0.5)*spread;
    let lateral=velocity*age;
    let rise=age*(duration-age)*812.;
    var corners=array<vec2f,6>(vec2f(-1,-1),vec2f(1,-1),vec2f(-1,1),
                                vec2f(-1,1),vec2f(1,-1),vec2f(1,1));
    let q=corners[idx%6u];
    var offset=lateral-vec2f(0.,rise);
    var ground=lateral.y;
    if jet {
        // Sheets start as a crown, thin, and separate from the base on
        // the way down. Give each sheet an independently advancing lip.
        let h=q.y*0.5+0.5;
        let base=0.14+0.46*smoothstep(0.32,0.89,u);
        let fraction=mix(base,1.,h);
        let radius=select(5.+5.*n.y,12.,core)*(1.-0.46*u);
        offset=lateral*fraction+vec2f(q.x*radius,-rise*(h+0.31*base*(1.-h)));
        ground=lateral.y*fraction;
    } else {
        // Droplets point along their instantaneous velocity. Round at
        // the apex, elongated during launch and the return to the water.
        let tangent=velocity-vec2f(0.,812.*(duration-2.*age));
        let speed=max(0.01,length(tangent));
        let axis=tangent/speed;
        // Fine mist separates at the tips. Reserve the broad highlights
        // for the sheets, not the individual falling beads.
        let width=0.57+0.89*n.y*n.y;
        offset+=vec2f(-axis.y,axis.x)*q.x*width+axis*q.y*(width+speed*0.0055);
    }
    let pixel=(foot+offset-camera.camera_pos)*camera.zoom;
    let row=foot.y+15.*event.w+ground+16.;
    let origin=native_z_origin_row(camera.camera_pos.y+camera.native_z_origin_y,camera.native_z_pan);
    v.position=vec4f(pixel/camera.screen_size*vec2f(2.,-2.)+vec2f(-1.,1.),
                     stored_native_depth(32768+origin-i32(round(row))),1.);
    v.uv=q;
    v.anchor=(foot-camera.camera_pos)*camera.zoom;
    v.life=vec4f(u,n.z,smoothstep(0.,0.09,u)*(1.-smoothstep(0.68,1.,u)),select(0.,1.,jet));
    return v;
}

@fragment
fn fs_spray(v:SprayVertex)->@location(0) vec4f {
    if tactical_a_raw_at(v.position.xy)<127u || !splash_visible(v.anchor) {discard;}
    let q=v.uv;
    let u=v.life.x;
    let seed=v.life.y;
    var alpha=v.life.z*geo.detail.x*geo.finish.w;
    var lit=0.;
    if v.life.w>0.5 {
        let h=q.y*0.5+0.5;
        let n=sea_tex(q*vec2f(0.142,0.41)+vec2f(seed,-u*0.32),0.73);
        let flank=abs(q.x+(n.r-0.5)*0.39);
        let rim=0.37+0.43*(1.-h)+0.46*(n.b-0.5);
        let lip=1.-smoothstep(0.74,1.02,h+0.13*flank+0.20*(n.b-0.5));
        let sheet=1.-smoothstep(rim-0.27,rim+0.13,flank);
        let holes=smoothstep(0.09,0.53,n.b+0.36*n.g-0.36*n.a-u*0.22);
        alpha*=sheet*lip*holes*smoothstep(0.,0.14,h)*0.75;
        lit=saturate(0.14+0.68*h+0.57*(n.g-0.5)-0.42*q.x+0.23*flank);
    } else {
        let r=dot(q,q);
        alpha*=(0.53+0.36*seed)*(1.-smoothstep(0.18,1.,r));
        lit=saturate(0.56+0.29*seed-q.x*0.51+q.y*0.24);
    }
    return vec4f(mix(vec3f(0.081,0.268,0.33),vec3f(0.84,0.975,1.),lit),alpha);
}
