// The two world passes share an advected cloud field. Nothing here reads
// last frame's colour, the simulation RNG, or any individual actor state.
struct SkyVertex{
    @builtin(position) position:vec4f,
    @location(0) uv:vec2f,
};

@vertex
fn vs_sky(@builtin(vertex_index) index:u32)->SkyVertex{
    let uv=vec2f(f32((index<<1u)&2u),f32(index&2u));
    return SkyVertex(vec4f(uv*vec2f(2.,-2.)+vec2f(-1.,1.),0.,1.),uv);
}

struct WeatherFront {
    q:vec2f,
    warp:vec2f,
    bank:f32,
};

// The blitter's neutral fallback outside the A texture must not reveal
// a bank or a ridge through a clamped atmosphere sample at the map edge.
fn sky_sight(pixel:vec2f)->u32 {
    if tactical_a_source.enabled==0u {return 127u;}
    let pos=vec2i(floor(block_world(pixel)+camera.camera_pos-tactical_a_source.origin));
    if any(pos<vec2i(0)) || any(pos>=vec2i(textureDimensions(tactical_a))) {return 0u;}
    return tactical_a_raw_at(pixel);
}

fn weather_front(p:vec2f)->WeatherFront {
    // Only constant wind speeds multiply elapsed time. A gust moves the
    // front by a bounded offset so it cannot fling it back late in a match.
    let time=geo.drift.z;
    let progress=time*(0.31+geo.plants.z+geo.plants.w*0.44)
        +0.64*geo.plants.w*sin(time*0.39);
    let q=p-progress*vec2f(25.,5.6);
    let axis=vec2f(q.x+0.27*q.y,q.y-0.15*q.x);
    // Fixed mips here keep the broad cloud mass intact at strategic zoom.
    // Alpha on material 0 remains noise even on maps with custom albedo.
    let mass=textureSampleLevel(wind,geo_sampler,axis/vec2f(6170.,4290.)+geo.drift.xy,3.);
    let warp=mass.rg-0.5;
    let folds=textureSampleLevel(geo_material,geo_sampler,
        q/vec2f(1530.,1120.)-geo.drift.yx+0.074*warp,0,4.).a;
    let bank=smoothstep(0.32,0.68,0.68*mass.b+0.32*folds);
    return WeatherFront(q,warp,bank);
}

@fragment
fn fs_sky(input:SkyVertex)->@location(0) vec4f{
    let raw=sky_sight(input.position.xy);
    if raw<=5u {discard;}
    let night=geo.sky.x;
    let sunset=geo.sky.y;
    let light=mix(vec3f(1.),vec3f(0.29,0.365,0.57),night)
        *mix(vec3f(1.),vec3f(1.07,0.86,0.70),sunset);
    // The ambient day/night grade also applies to remembered terrain.
    // No moving bank or local weather is drawn through tactical fog.
    if geo.air.w<=0. || raw<127u {return vec4f(light,1.);}
    let p=block_world(input.position.xy)+camera.camera_pos;
    let front=weather_front(p);
    let bank=front.bank;
    let shade=geo.air.w*(0.11+0.89*bank);
    let storm=geo.air.x*smoothstep(0.,0.35,geo.air.w)*(0.28+0.72*bank);
    let diffuse=mix(vec3f(0.39,0.35,0.30),vec3f(0.23),night);
    return vec4f(light*(1.-diffuse*shade-0.128*storm),1.);
}

// Scale and fall speed are independent for the near and far layers.
fn precipitation(world:vec2f,layer:vec2f,seed:vec2f,rain:bool,density:f32)->f32{
    let time=geo.drift.z;
    let p=world*layer.x;
    let size=select(vec2f(28.,26.),vec2f(32.,53.),rain);
    let breeze=geo.plants.z+geo.plants.w*0.48;
    let angle=select(0.11+0.83*breeze,0.065+0.20*breeze,rain);
    let drift=select(24.,375.,rain)*layer.y;
    let gust=geo.air.x*8.*sin(time*1.73);
    // Unskew each rain stream and stagger its falling phases. This breaks
    // both horizontal rows and the dense diagonal lattice at storm strength.
    let x=(p.x-p.y*angle-gust)/size.x+seed.x;
    let column=geo_grain(vec2f(floor(x),seed.y*199.+27.));
    let velocity=drift*(0.78+0.44*column.z);
    let z=vec2f(x,(p.y-velocity*time)/size.y+seed.y+column.y);
    let h=geo_grain(floor(z));
    if h.x>=density {return 0.;}
    let v=fract(z)-0.5;
    let dy=v.y-select(0.74,0.47,rain)*(h.z-0.5);
    let oscillation=sin(time*2.7+h.z*6.28);
    let dx=v.x-select(0.59,0.84,rain)*(h.y-0.5)-select(0.086*oscillation,0.,rain);
    let q=vec2f(dx,dy)*size;
    let distance=select(length(q),length(q*vec2f(1.62,0.101+0.139*h.x)),rain);
    let r=select(0.58+h.z*0.91,0.61+0.33*column.x,rain);
    let footprint=layer.x/max(0.25,camera.zoom);
    let coverage=1.-smoothstep(0.23*r,r+0.51*footprint,distance);
    let weight=min(1.,(r+0.51)/(r+0.51*footprint));
    return coverage*weight*smoothstep(0.,0.08,density-h.x)*(0.45+0.55*h.y);
}

@fragment
fn fs_weather(input:SkyVertex)->@location(0) vec4f{
    if sky_sight(input.position.xy)<127u {discard;}
    let p=block_world(input.position.xy)+camera.camera_pos;
    let front=weather_front(p);
    let fine=smoothstep(0.09,0.58,view_detail());
    // The climate pass draws precipitation once, including regional fronts.
    let intensity=select(geo.air.yz,vec2f(0.),geo.weather.clock.w>0.5);
    let local=intensity*(0.43+0.57*front.bank);
    var showers=0.;
    var snow=0.;
    if intensity.x>0.002 {
        showers=precipitation(p,vec2f(1.),geo.drift.xy,true,local.x);
        if fine>0. {
            showers+=fine*precipitation(p,vec2f(1.44,1.22),vec2f(123.4,78.9),true,local.x*0.66);
        }
    }
    if intensity.y>0.002 {
        snow=precipitation(p,vec2f(1.),-geo.drift.xy,false,local.y)
            +precipitation(p,vec2f(0.77,1.17),vec2f(83.,17.1),false,local.y*0.65);
        if fine>0. {
            snow+=fine*precipitation(p,vec2f(1.89,1.39),vec2f(64.1,139.),false,local.y*0.81);
        }
    }
    var haze=vec4f(0.);
    if any(geo.haze>vec4f(0.002)) {
        haze=valley_air(p,mirror_world(input.position.xy),front,fine);
    }
    // Resolve local optical thickness before compositing the foreground
    // flakes. Clear air between drops transmits the unaltered battlefield.
    let cover=min(0.76,snow*0.79+showers*0.29);
    let scattered=haze.a/(1.+haze.a);
    // Roll off the densest banks smoothly below 36% opacity.
    let excess=max(0.,scattered-0.24);
    let veil=min(0.24,scattered)+0.12*excess/(0.12+excess);
    let opacity=cover+veil*(1.-cover);
    let tint=mix(vec3f(0.65,0.81,0.96),vec3f(0.91,0.96,1.),saturate(snow));
    let drops=tint*(1.-geo.sky.x*0.48)*(1.-0.14*front.bank);
    let color=mix(haze.rgb/max(0.001,haze.a),drops,cover/max(0.001,opacity));
    return vec4f(color,opacity);
}
