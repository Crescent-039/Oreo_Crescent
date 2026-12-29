// A short outward gust followed by a smaller spring-back. Wind and the
// pressure wave use the same geometry for colour, occlusion and shadows.
fn pressure_at(root:vec2f)->f32 {
    var push=0.;
    for(var i=0u;i<u32(geo.motion.x);i++) {
        let f=geo.impulses[i];
        let v=root-f.xy;
        let d2=dot(v,v);
        if d2>32. {continue;}
        let r=sqrt(d2);
        let side=(v.x-v.y)/max(0.33,1.414*r);
        let behind=f.w-r;
        let wave=(1.-smoothstep(0.,1.14,abs(behind)))-
            (1.-smoothstep(0.,1.62,abs(behind-1.41)))*0.42;
        push+=wave*side*(1.-smoothstep(0.18,0.98,f.z))*(1.-smoothstep(1.,5.63,r));
    }
    return clamp(push,-1.,1.)*geo.look.z*0.245;
}

struct WindVertex {
    @builtin(position) position:vec4f,
    @location(0) uv:vec2f,
    @location(1) @interpolate(flat) anchor:vec2f,
    @location(2) @interpolate(flat) life:vec4f,
    @location(3) @interpolate(flat) basis:vec4f,
};

@vertex
fn vs_plume(@builtin(vertex_index) idx:u32,@builtin(instance_index) slot:u32)->WindVertex {
    var v:WindVertex;
    v.position=vec4f(2.,2.,0.,1.);
    if geo.look.z<=0. || camera.pad1>0.5 || slot>=u32(geo.motion.y) {return v;}
    let origin=geo.puffs[2u*slot];
    let heading=geo.puffs[2u*slot+1u];
    let down=heading.z>1.5;
    let wheel=heading.z>0.5 && !down;
    let kind=idx/6u;
    let haze=kind<4u;
    if !haze && (camera.zoom<0.51 || live_budget()<0.25 || (wheel && kind>=10u)) {return v;}
    let at=origin.xy;
    let foot=splash_world(vec4f(at,0.,origin.z));
    let grain=geo_grain(floor(at*317.)+vec2f(f32(kind)*83.,f32(kind)*11.+179.));
    let duration=select(0.38+0.35*grain.z,0.74+grain.z*0.26,haze);
    let life=origin.w/duration;
    if life>1. {return v;}
    let energy=heading.w;
    let axes=vec2f(heading.x-heading.y,heading.x+heading.y)*0.7071;
    let side=select(1.,-1.,(kind&1u)==0u);
    let lateral=side*vec2f(-axes.y,axes.x);
    let z=origin.z*15.;
    let w=geo.plants.z+0.86*geo.air.x;
    let radius=select(6.9,5.8,wheel);
    let scatter=grain.y*4.5-2.;
    var ground=lateral*(radius+scatter+life*(5.+8.*grain.z)*energy)
        -axes*(10.+3.7*grain.y+(8.+15.*grain.x)*energy*life);
    if down {
        let angle=grain.y*6.2831853;
        ground=vec2f(cos(angle),sin(angle))*(11.+10.*grain.x+life*energy*(21.+12.*grain.y));
    }
    ground.x+=life*(1.+w*10.);
    ground.y*=0.5;
    let wet=smoothstep(0.41,0.82,geo.climate.y);
    let snow=smoothstep(0.28,0.89,geo.climate.x);
    let height=select(28.+47.*grain.y,16.+8.*grain.x,haze)*(0.57+0.43*energy);
    let lift=select(life*(1.-life),life*(1.-0.43*life),haze)*height;
    let scale=select(0.61+grain.x*0.76,3.31+8.8*life+grain.x*3.45,haze);
    var corners=array<vec2f,6>(vec2f(-1,-1),vec2f(1,-1),vec2f(-1,1),
                                vec2f(-1,1),vec2f(1,-1),vec2f(1,1));
    let uv=corners[idx%6u];
    let offset=uv*scale*select(vec2f(1.,1.24),vec2f(1.4,0.77),haze);
    let px=(foot+offset+ground-vec2f(0.,lift)-camera.camera_pos)*camera.zoom;
    let row=foot.y+z+ground.y+15.;
    let plane=native_z_origin_row(camera.camera_pos.y+camera.native_z_origin_y,camera.native_z_pan);
    v.position=vec4f(px/camera.screen_size*vec2f(2.,-2.)+vec2f(-1.,1.),
        stored_native_depth(32768+plane-i32(round(row))),1.);
    let appear=smoothstep(0.,0.19,life)*(1.-smoothstep(0.31,1.,life));
    v.anchor=(foot-camera.camera_pos)*camera.zoom;
    v.uv=uv;
    v.life=vec4f(life,grain.x,appear*geo.detail.x*geo.look.z*energy,select(0.,1.,haze));
    v.basis=vec4f(wet,snow,select(0.,1.,down),grain.y);
    return v;
}

@fragment
fn fs_plume(v:WindVertex)->@location(0) vec4f{
    if tactical_a_raw_at(v.position.xy)<127u || !splash_visible(v.anchor) {discard;}
    let r=dot(v.uv,v.uv);
    if r>=1. {discard;}
    let snow=v.basis.y;
    let mud=v.basis.x*(1.-snow);
    let grain=v.life.y;
    var opacity=v.life.z;
    var dirt=mix(vec3f(0.48,0.36,0.205),vec3f(0.73,0.56,0.33),grain);
    if geo.climate.z==3. {dirt=vec3f(0.35,0.30,0.29);}
    if v.life.w>0.5 {
        let fog=sea_tex(v.uv*0.13+vec2f(grain,v.basis.w)-vec2f(v.life.x*0.047,0.),0.62);
        opacity*=0.32*(1.-0.72*mud)*smoothstep(0.19,0.77,fog.b+0.12*grain)
            *(1.-smoothstep(0.04,1.,r));
    } else {
        dirt*=0.57+0.25*v.basis.w-0.18*v.uv.y;
        opacity*=(0.38+0.42*mud+0.34*snow)*(1.-smoothstep(0.28,1.,r));
    }
    let material=mix(mix(dirt,vec3f(0.19,0.11,0.046)*(0.73+grain*0.51),mud),vec3f(0.78,0.88,0.96),snow);
    return vec4f(material,opacity*(1.-v.basis.z*0.18));
}
