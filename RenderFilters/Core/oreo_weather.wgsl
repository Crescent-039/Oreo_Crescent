// Works with the loose rain, sandstorm, volumetric-fog and snow kernels.
// Ground is drawn onto terrain only. Sky sees the composed battlefield,
// including the water/elevation and shroud planes, before HUD + subtitles.
struct WeatherFinish { args:vec4f, params:vec4f, tint:vec4f }
struct WeatherFrame {
    field:OreoClimate,
    rain:WeatherFinish,
    fog:WeatherFinish,
    sand:WeatherFinish,
}
@group(3) @binding(0) var<uniform> weather:WeatherFrame;

fn air_at(world:vec2f, elevation:f32) -> OreoAir {
    let map_y = (world.y - 15. + 15.*elevation)/30.;
    let xy = map_y + vec2f(world.x, -world.x)/60.;
    var a = weather.field.base;
    for (var i=0u; i<u32(weather.field.clock.y); i+=1u) {
        a = oreo_mix_air(a, xy, weather.field.zones[i]);
    }
    return a;
}

@fragment
fn WeatherGround(pixel:VeraPixel) -> @location(0) vec4f {
    let p = pixel.position.xy;
    let base = vera_sample_color(p);
    let cell = vera_terrain_at(p);
    if !cell.covered {return base;}
    let w = vera_world_at(p);
    let visibility = vera_visibility(w);
    if visibility<=0. || vera_is_water(w) {return base;}
    let soil = air_at(w, cell.level).soil;
    if max(max(soil.x,soil.y),soil.z)<0.001 {return base;}

    // Stable, multiscale accumulation. Avoid filling in high-contrast road
    // markings and the dark details in the original theatre art.
    let sheet = w*vec2f(1.,2.) + vec2f(0.,cell.level*30.);
    let low = fog_noise(sheet/89.);
    let fine = dust_noise(sheet/15.,97u);
    let grain = dust_random(dust_hash(vec2i(floor(sheet*0.71)),103u)) - 0.5;
    let patches = (low-0.5)*0.55+(fine-0.5)*0.32+grain*0.13;
    let luma = dot(base.rgb,vec3f(0.2126,0.7152,0.0722));
    let detail = smoothstep(0.012,0.135,luma);
    let wet = soil.x;
    let puddles = smoothstep(0.85,1.16,wet+patches-0.016*max(cell.level-3.,0.));
    var land = base.rgb*(1.-0.24*wet);
    let reflection = vec3f(0.17,0.245,0.32)*(0.48+0.78*low+0.26*fine+grain*0.06);
    land = mix(land,land*0.63+reflection,puddles*0.78);
    let dust = smoothstep(0.17,0.91,soil.z+patches)*saturate(soil.z*3.);
    land = mix(land,land*0.62+vec3f(0.235,0.135,0.052)*(1.+0.55*patches),dust*0.82);
    let drift = soil.y - 0.87*patches + 0.012*clamp(cell.level,-4.,12.);
    let frost = smoothstep(0.13,0.78,drift)*saturate(soil.y*4.);
    let flakes = vec3f(0.605,0.72,0.845)*(0.68+0.23*fine+0.17*low+0.054*grain);
    land = mix(land,flakes*0.79+land*0.21,frost*(0.60+0.35*detail));
    return vec4f(mix(base.rgb,land,visibility*smoothstep(0.,0.012,luma)),base.a);
}

fn weather_rain(world:vec2f, input:VeraPixel, a:OreoAir, t:f32, detail:f32, rgb:vec3f) -> vec3f {
    let r = weather.rain;
    let density = min(2.,a.fall.x*r.args.x*1.34);
    let size = r.args.w;
    let vector = vec2f(0.59*a.sky.x,1.+0.14*a.sky.y);
    let dir = normalize(vector);
    let time = t*r.args.y;
    let path = (vec2f(0.,t)+vec2f(0.59,0.14)*a.motion.xy)*r.args.y;
    let layer = rain_streaks(world-path*239.,dir,0.,density*0.23,size,24.,0.,0.38);
    var front = 0.;
    if detail>0.75 {
        front = rain_streaks(world-path*389.,dir,0.,density*0.20,size,41.,0.,0.55);
    }
    var drop = input;
    drop.args = vec4f(density,r.args.y,0.,size);
    drop.params = vec4f(r.params.xy,time,t);
    let contacts = rain_distant(world,drop,dir);
    let lines = 1.-(1.-layer)*(1.-front)*(1.-contacts.x);
    let alpha = 1.-r.params.x;
    let air = mix(rgb,vera_adjust_color(vec3f(0.56,0.72,0.94),r.tint.xyz),lines*alpha);
    return mix(air,vera_adjust_color(vec3f(0.72,0.91,1.),r.tint.xyz),contacts.y*alpha);
}

fn weather_snow(world:vec2f, a:OreoAir, t:f32, detail:f32, rgb:vec3f) -> vec3f {
    let style = weather.field.style;
    let direction = normalize(vec2f(a.sky.x,1.+0.22*a.sky.y));
    let path = (vec2f(0.,t)+vec2f(1.,0.22)*a.motion.xy)*style.z;
    let params = vec4f(a.fall.y,fract(path/36.),fract(t*style.z/4.8));
    let landing = vec4f(select(0.,fract(t/36.),style.z>0.),style.w,max(0.01,style.z),36.);
    let settled = distant_snow(world,params,vec4f(style.xy,direction),landing);
    let drift = snow_layer(world,params,style.x,29.,87.,0.145,vec2f(0.90,1.75),0.69);
    var near = 0.;
    if detail>0.75 {
        near = snow_layer(world,params,style.x,47.,112.,0.17,vec2f(1.25,2.55),0.80);
    }
    let color = vera_adjust_color(vec3f(0.80,0.91,1.),weather.field.color.xyz);
    return mix(rgb,color,(1.-(1.-drift)*(1.-near)*(1.-settled))*style.y);
}

// A low, rolling blanket anchored on the height mask. Keep the higher
// quality spline only for intentional fog banks, not faint rain mist.
fn weather_fog(pixel:vec2f, w:vec2f, a:OreoAir, level:f32, detail:f32, rgb:vec3f) -> vec3f {
    let f = weather.fog;
    let ceiling = f.args.y;
    let softness = max(0.5,f.args.z);
    var floor_level = level;
    if detail>0.75 && a.fall.z>=0.40 {
        floor_level = fog_surface_level(pixel,w,level);
    }
    let height = max(0.,ceiling+softness-floor_level);
    if height<=0. {return rgb;}
    let slices = select(2u,4u,detail>0.75 && a.fall.z>0.32);
    let step_h = height/f32(slices);
    var optical = 0.;
    for (var i = 0u; i<slices; i+=1u) {
        let h = floor_level+(f32(i)+0.5)*step_h;
        let spot = (w*vec2f(1.,2.)+vec2f(19.,37.)*h-a.motion.xy*f.params.y*25.)/(136.*f.args.w);
        let local = max(0.,1.+(fog_noise(spot)-0.5)*(2.8*f.params.x));
        optical += local*(1.-smoothstep(ceiling,ceiling+softness,h))*step_h;
    }
    let mist = vera_adjust_color(vec3f(0.42,0.50,0.56),f.tint.xyz);
    return mix(rgb,mist,1.-exp(-0.28*f.args.x*a.fall.z*optical));
}

fn weather_sand(w:vec2f,a:OreoAir,detail:f32,rgb:vec3f) -> vec3f {
    let s = weather.sand;
    let density = min(2.,a.fall.w*s.args.x);
    let wind = a.motion.xy*s.args.y;
    let point = w*vec2f(1.,1.64);
    let eddy = dust_noise((point-119.*wind)/(s.params.z*vec2f(112.,64.)),17u);
    let bank = dust_noise((point-76.*wind)/(s.params.z*vec2f(312.,122.))+vec2f(0.,0.54*eddy),53u);
    let gust = mix(0.53,smoothstep(0.23,0.78,0.77*bank+0.23*eddy),s.params.y);
    let ground = select(1.,0.17,vera_is_water(w));
    let ribbon = dust_noise((point-135.*wind)/(s.params.z*vec2f(191.,29.)),91u);
    let lift = ground*gust*smoothstep(0.33,0.82,ribbon);
    let opacity = 1.-exp(-density*s.args.w*(0.32+1.34*gust+0.73*lift));
    let sand = mix(vec3f(0.39,0.225,0.105),vec3f(0.64,0.42,0.205),0.27+0.48*eddy);
    let air = mix(rgb,vera_adjust_color(sand,s.tint.xyz),opacity);
    let dir = normalize(select(vec2f(1.,0.),a.sky.xy,length(a.sky.xy)>0.001));
    let normal = vec2f(-dir.y,dir.x);
    var spray = 0.;
    if detail>0.75 {
        let small = w-237.*wind;
        spray = 0.34*ground*dust_streaks(vec2f(dot(small,dir),dot(small,normal)),vec2f(54.,20.),s.params.x*0.47,113u);
    }
    let near = w-387.*wind;
    spray += 0.53*dust_streaks(vec2f(dot(near,dir),dot(near,normal)),vec2f(91.,34.),s.params.x*0.37,211u);
    return mix(air,vera_adjust_color(vec3f(0.87,0.62,0.34),s.tint.xyz),min(0.7,spray*density*(0.43+0.57*gust)));
}

fn weather_light(input:VeraPixel, base:vec3f, w:vec2f, level:f32, air:OreoAir) -> vec3f {
    let p = input.position.xy;
    let t = weather.field.clock.x;
    let detail = weather.field.clock.z;
    // Overcast veil and travelling, light-absorbing cloud banks.
    let patches = fog_noise((w*vec2f(1.,2.)-air.motion.xy*21.)/373.);
    var color = base*(1.-vec3f(0.46,0.38,0.27)*air.sky.z*(0.44+patches*0.68));
    if air.fall.z>0.001 { color = weather_fog(p,w,air,level,detail,color); }
    if air.fall.w>0.001 { color = weather_sand(w,air,detail,color); }
    if air.fall.x>0.001 { color = weather_rain(w,input,air,t,detail,color); }
    if air.fall.y>0.001 { color = weather_snow(w,air,t,detail,color); }
    let flash = air.motion.z*air.sky.w*weather.field.color.w;
    color += (0.07+0.91*color)*vec3f(0.72,0.88,1.)*flash;
    return saturate(color);
}

@fragment
fn WeatherSky(input:VeraPixel) -> @location(0) vec4f {
    let p = input.position.xy;
    let scene = vera_sample_color(p);
    let cell = vera_terrain_at(p);
    let w = vera_world_at(p);
    let visibility = vera_visibility(w);
    if !cell.covered || visibility<=0. {return scene;}

    // Blend radiance, never particle coordinates. Interpolating two
    // integrated wind vectors stretches flakes along the feathered seam,
    // increasingly so as the match gets longer. Walk from the topmost
    // zone down and stop immediately at an opaque one.
    let row = (w.y - 15. + 15.*cell.level)/30.;
    let xy = row + vec2f(w.x, -w.x)/60.;
    var weight = 1.;
    var color = vec3f(0.);
    for (var i=u32(weather.field.clock.y); i>0u; i-=1u) {
        let zone = weather.field.zones[i-1u];
        let amount = oreo_zone_weight(xy,zone.bounds)*zone.air.motion.w;
        if amount<=0. { continue; }
        color += weight*amount*weather_light(input,scene.rgb,w,cell.level,zone.air);
        weight *= 1.-amount;
        if weight<0.001 { break; }
    }
    if weight>=0.001 {
        color += weight*weather_light(input,scene.rgb,w,cell.level,weather.field.base);
    }
    return vec4f(mix(scene.rgb,color,visibility),scene.a);
}
