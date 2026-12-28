// Screen passes leave the HUD and the shroud untouched. Anchoring in world
// pixels keeps rain curtains, cloud shadows and drifting flakes under the camera.
struct SkyVertex{
    @builtin(position) position:vec4f,
    @location(0) uv:vec2f,
};

@vertex
fn vs_sky(@builtin(vertex_index) index:u32)->SkyVertex{
    let uv=vec2f(f32((index<<1u)&2u),f32(index&2u));
    return SkyVertex(vec4f(uv*vec2f(2.,-2.)+vec2f(-1.,1.),0.,1.),uv);
}

fn cloud_at(p:vec2f)->f32{
    // A gust changes the instantaneous offset, never elapsed time. A speed
    // multiplied by the entire match age would race backwards late in a map.
    let progress=geo.drift.z*(0.32+geo.plants.z+geo.plants.w*0.39)
        +geo.air.x*0.91*sin(geo.drift.z*0.39);
    let drift=progress*vec2f(0.019,0.006);
    let w=p/vec2f(1250.,670.)+geo.drift.xy;
    let a=sea_tex(w*0.30-drift,3.).b;
    let b=textureSampleLevel(geo_material,geo_sampler,w*0.39-drift*0.7,0,3.).a;
    let c=textureSampleLevel(geo_material,geo_sampler,w*0.86-drift*1.92,2,2.).a;
    return smoothstep(0.29,0.69,0.26*a+0.55*b+0.19*c);
}

@fragment
fn fs_sky(input:SkyVertex)->@location(0) vec4f{
    let p=input.position.xy/camera.zoom+camera.camera_pos;
    if tactical_a_raw_at(input.position.xy)<=5u {discard;}
    var shade=0.;
    if geo.air.w>0. {shade=cloud_at(p)*geo.air.w;}
    let night=geo.sky.x;
    let sunset=geo.sky.y;
    let storm=geo.air.x*smoothstep(0.,0.35,geo.air.w);
    let light=mix(vec3f(1.),vec3f(0.29,0.365,0.57),night)
        *mix(vec3f(1.),vec3f(1.07,0.86,0.70),sunset);
    let wet=1.-shade*0.37-0.145*storm;
    return vec4f(light*wet,1.);
}

fn precipitation(p:vec2f,speed:f32,seed:vec2f,rain:bool,density:f32)->f32{
    let time=geo.drift.z;
    let size=select(vec2f(28.,26.),vec2f(32.,53.),rain);
    let wind=geo.plants.z+geo.plants.w*0.48;
    let angle=0.065+0.20*wind;
    let drift=select(24.,375.,rain)*speed;
    let gust=geo.air.x*11.*sin(time*1.73);
    // Unskew each rain stream and stagger its falling phases. This breaks
    // both horizontal rows and the dense diagonal lattice at storm strength.
    let x=(p.x-p.y*angle-gust)/size.x+seed.x;
    let column=geo_grain(vec2f(floor(x),seed.y*199.+27.));
    let velocity=drift*(0.78+0.44*column.z);
    let z=vec2f(x,(p.y-velocity*time)/size.y+seed.y+column.y);
    let h=geo_grain(floor(z));
    if h.x>density {return 0.;}
    let v=fract(z)-0.5;
    let dy=v.y-select(0.74,0.47,rain)*(h.z-0.5);
    let oscillation=sin(time*2.7+h.z*6.28);
    let dx=v.x-select(0.59,0.84,rain)*(h.y-0.5)-select(0.086*oscillation,0.,rain);
    let q=vec2f(dx,dy)*size;
    let distance=select(length(q),length(q*vec2f(1.62,0.101+0.139*h.x)),rain);
    let r=select(0.58+h.z*0.91,0.61+0.33*column.x,rain);
    let coverage=1.-smoothstep(0.23*r,r+0.51/max(0.42,camera.zoom),distance);
    return coverage*smoothstep(0.,0.08,density-h.x+0.008)*(0.45+0.55*h.y);
}

@fragment
fn fs_weather(input:SkyVertex)->@location(0) vec4f{
    let p=input.position.xy/camera.zoom+camera.camera_pos;
    let raw=tactical_a_raw_at(input.position.xy);
    if raw<=5u {discard;}
    let intensity=geo.air.yz;
    let tint=vec3f(0.65,0.81,0.96);
    var showers=0.;
    var snow=0.;
    if intensity.x>0.002 {
        showers=precipitation(p,1.,geo.drift.xy,true,intensity.x)
            +precipitation(p*1.44,1.22,vec2f(123.4,78.9),true,intensity.x*0.66);
    }
    if intensity.y>0.002 {
        snow=precipitation(p,1.,-geo.drift.xy,false,intensity.y)
            +precipitation(p*1.89,1.39,vec2f(64.1,139.),false,intensity.y*0.81)
            +precipitation(p*0.77,1.17,vec2f(83.,17.1),false,intensity.y*0.65);
    }
    let body=saturate(snow*0.81+showers*0.28);
    let air=intensity.y*0.035+intensity.x*0.018;
    let sun=1.-geo.sky.x*0.48;
    let drops=mix(tint,vec3f(0.91,0.96,1.),saturate(snow))*sun;
    let cover=saturate(body+air);
    var haze=vec4f(0.);
    if any(geo.haze>vec4f(0.002)) {haze=valley_air(p,mirror_world(input.position.xy));}
    let opacity=cover+min(0.56,haze.a)*(1.-cover);
    let color=mix(haze.rgb/max(0.001,haze.a),drops,cover/max(0.001,opacity));
    return vec4f(color,opacity*saturate(f32(raw)/127.));
}
