// Appended to zdepth_shader.wgsl on maps with an enabled surface.
struct SurfaceParams {
    detail: vec4f, // contribution, reciprocal scale, variation, gravel
    climate: vec4f, // snow, moisture, biome, contact samples/cell
    drift: vec4f, // noise offset, committed seconds, spring
    plants:vec4f, // forest, understory, breeze, gust
    air:vec4f, // storm front, precipitation, snowflakes, cloud
    sky:vec4f, // night, horizon, autumn, winter
    sea:vec4f, // current speed, reflection, aquatic life, erosion
    options:vec4f, // ground autumn, ground spring, splash count, seasonal palette
    homes:array<vec4f,8>, // bases in xy, first zw holds tree count and fixed print flag
    splashes:array<vec4f,24>,
    cover_clock:vec4f, // active ms, fade ms, period ms, crop rows
    finish:vec4f, // relief, ecology, exposed rock, shallow water
    scars:vec4f, // crater relief, weather interaction, cached solar cast xy
    sun:vec4f, // ground cast xy per height, daylight, grade contrast
    look:vec4f, // aerial perspective, hydrodynamics, transit particles, detail budget
    haze:vec4f, // valley fog, sandstorm, local lightning, heat
    motion:vec4f, // impulse count, particle count, live detail reduction, projected scarp layer (0 if absent)
    impulses:array<vec4f,12>,
    puffs:array<vec4f,224>,
    weather: OreoClimate, // ground cache only. Keep the rest of the uniform layout stable.
    geology: vec4f, // amount, rock family, authored layers, snow line (-1 off)
    strata: vec4f, // vent strength, first field layer, first detail layer, reserved
};

// Projected map coordinates stay continuous across TMPs. Contact marks,
// map visibility and depth are always resolved by the host shader.
struct GeoSample {
    world: vec2f,
    field_uv: vec2f,
    kind: u32,
    lod: f32,
    legacy: vec3f,
    art: vec3f,
    terrain: vec4f,
    edges: vec4f,
    shape: vec4f,
    bank: vec4f,
    grass: vec4f,
    soil: vec4f,
    stone: vec4f,
    frost: vec4f,
    cover: vec4f, // local snowpack, rain, path influence, native ground
    sand: f32, // deposition after shelter and slope
};
@group(2) @binding(1) var geo_field: texture_2d_array<f32>;
@group(2) @binding(2) var geo_material: texture_2d_array<f32>;
@group(2) @binding(5) var<uniform> geo: SurfaceParams;

// The CPU uses the same capped budget to size the reflection target.
// The static ground deliberately reads the authored geo.look.w instead.
fn live_budget()->f32 {
    return min(geo.look.w, 1.0-geo.motion.z);
}

// Live secondary details only. Do not drive the cached ground, season,
// depth, footprint or foliage visibility with a viewport-dependent value.
// Wide views drop subpixel work first. Full budget always wins at 4K.
fn view_detail()->f32 {
    let pixels=camera.screen_size.x*camera.screen_size.y;
    let load=smoothstep(2304000.,8294400.,pixels);
    let reach=smoothstep(0.27,0.91,camera.zoom);
    let budget=live_budget();
    return saturate(budget-0.27*load*(1.-smoothstep(0.81,1.,budget)))*reach;
}

fn geo_grain(grid:vec2f) -> vec3f {
    var n=vec3u(vec2i(grid).xyx)*vec3u(202159u,369211u,788053u);
    n=(n ^ n.zxy ^ n.yzx ^ (n>>vec3u(13u)))*vec3u(2246822519u,3266489917u,747796405u);
    return vec3f(n>>vec3u(16u)) / 65535.0;
}

// A flat colour per fine cell looks like a checkerboard when zoomed
// in. Interpolate random values in a fixed, tilted frame for continuous
// surface detail. Discrete plant and stone locations still use geo_grain.
fn surface_grains(grid:vec2f)->vec3f {
    let tilt=mat2x2f(vec2f(0.92,0.392),vec2f(-0.392,0.92));
    let q=tilt*grid+geo.drift.xy;
    let cell=floor(q);
    let t=smoothstep(vec2f(0.),vec2f(1.),fract(q));
    let a=mix(geo_grain(cell),geo_grain(cell+vec2f(1.,0.)),t.x);
    let b=mix(geo_grain(cell+vec2f(0.,1.)),geo_grain(cell+1.),t.x);
    return mix(a,b,t.y);
}

fn surface_grain(grid:vec2f)->f32 {
    return surface_grains(grid).r;
}

// Bounded isolated pebbles, with the light coming from map north-west.
fn geo_pebbles(col:vec3f, p:vec2f, weight:f32) -> vec3f {
    let g=p*4.65;
    let h=geo_grain(floor(g));
    let q=fract(g)-vec2f(0.5)-(h.yz-0.5)*0.45;
    let size=0.13+0.10*h.y;
    let d=length(q*vec2f(1.0,1.3));
    let shape=(1.0-smoothstep(size-0.055,size+0.07,d))*select(0.0,1.0,h.x<weight);
    let shade=0.90+0.52*h.z-2.2*(q.x+q.y);
    return mix(col,col*vec3f(0.87,0.87,0.89)*shade,shape*0.86);
}

// A single interpolated horizon read. The baked sectors are in the
// unprojected map grid, so a cliff can shade a valley, not itself.
fn valley_exposure(sectors:vec4f)->vec3f{
    let arc=geo.scars.zw;
    let angle=clamp(arc.x/max(0.01,length(arc)),-0.924,0.924);
    let left=mix(sectors.x,sectors.y,smoothstep(-0.924,-0.383,angle));
    let right=mix(sectors.z,sectors.w,smoothstep(0.383,0.924,angle));
    let horizon=mix(left,right,smoothstep(-0.383,0.383,angle));
    let indirect=0.25*dot(sectors,vec4f(1.));
    let direct=smoothstep(0.69,1.28,horizon*(1.+0.54*length(arc)));
    let shade=0.146*indirect+(0.068+0.255*geo.sun.z)*direct;
    return vec3f(1.)-vec3f(1.,0.938,0.787)*shade;
}

fn valley_light(loc:vec2f)->vec3f{
    if !has_horizon() {return vec3f(1.);}
    let uv=loc/vec2f(textureDimensions(geo_field));
    let sector=textureSampleLevel(geo_field,geo_sampler,uv,5,0.);
    return valley_exposure(sector);
}

// Both colour and receivers use the same ray even when native elevation,
// ramp and sub-tile ownership differ. Contact marks still use geo_footprint.
fn projected_ground(input:VertexOutput)->vec2f {
    let z=f32((input.fx_flags>>16u)&255u)-128.;
    let x=(input.diamond.x-30.)/60.;
    let y=input.diamond.y/30.-z*0.5;
    return input.map_cell+vec2f(y+x,y-x);
}

// Terrain, cliffs and shoreline ice use the same physical coordinates and
// retained local deposits, even after a weather front has receded.
fn geo_soil_at(p:vec2f)->vec3f {
    if geo.weather.clock.w<=0.5 {return vec3f(geo.climate.yx,0.);}
    var soil=geo.weather.base.soil;
    for (var i=0u; i<u32(geo.weather.clock.y); i+=1u) {
        let area=geo.weather.zones[i];
        soil=mix(soil,area.air.soil,oreo_zone_weight(p,area.bounds)*area.coverage);
    }
    return soil.xyz;
}

fn geo_dust(base:vec3f,soil:vec4f,sand:f32)->vec3f {
    return mix(base,vec3f(0.58,0.40,0.23)*(0.88+0.25*soil.a)+0.08*soil.rgb,sand*0.64);
}

fn surface_color(input:VertexOutput, art:vec3f) -> vec3f {
    let cell=vec2i(input.map_cell);
    let dims=vec2f(textureDimensions(geo_field));
    let profile_bits=u32(round(textureLoad(geo_field,cell,0,0).a*255.0));
    let kind=profile_bits&7u;
    if kind==0u {return art;}
    // Artificial slopes, docks and mixed water cliffs stay authored.
    if !tidal_kind(kind) && connected_water(input) {return art;}
    if kind==5u && textureLoad(geo_field,cell,1,0).r<0.29 {return art;}
    let p=input.map_cell+geo_footprint(input.diamond,(input.fx_flags>>24u)&31u);
    let absolute=projected_ground(input);
    let seed=geo.drift.xy;
    let scale=geo.detail.y;
    // Only the continuous material weights are preprojected. Physical
    // cell IDs, contact marks and water still use their original coordinates.
    let coord=clamp(absolute,vec2f(0.5),dims-0.5)/dims;
    let terrain=textureSampleLevel(geo_field,geo_sampler,coord,0,0.0);
    let edges=textureSampleLevel(geo_field,geo_sampler,coord,1,0.0);
    let shape=textureSampleLevel(geo_field,geo_sampler,coord,2,0.0);
    let level=terrain.r*255.0-128.0;
    let rise=(vec2f(terrain.g,shape.r)*255.-128.)/84.;
    let bend=(shape.a*255.-128.)/84.;
    let slope=min(0.60,length(rise)*0.27);
    let signed=(edges.rg*255.0-128.0)/32.0;
    let substrate=terrain.b;
    let deposits=geo_soil_at(p);
    let climate=deposits.yx;
    let dust=deposits.z;
    let biome=u32(geo.climate.z);
    // Low-frequency, periodic displacement shared by all four layers.
    let warp=material_warp(absolute);
    let rock=rock_profile(profile_bits,absolute,warp);
    let q=absolute+warp*(0.79*geo.detail.z);
    let close=grain_lod();
    var layers=vec4f(0.);
    let paving=paving_weight(kind,shape.b,signed.y,warp);
    if close>0. && kind!=5u {layers=ground_layers(substrate,edges,close,rock.weight,paving);}
    let uv=q*(scale/15.0)+seed;
    let survey=survey_ground(p,kind,vec3f(0.),uv,layers,true,rock.weight,paving,climate);
    let d=uv+grain_offset(survey.grains.z);
    let lod=max(0.0,log2(1.12*scale/max(0.1,camera.zoom)));
    let grass=textureSampleLevel(geo_material,geo_sampler,d,0,lod);
    let soil=textureSampleLevel(geo_material,geo_sampler,d.yx*1.13,1,lod);
    let stone=textureSampleLevel(geo_material,geo_sampler,d*1.47,2,lod+0.4);
    let frost=textureSampleLevel(geo_material,geo_sampler,d*0.87,3,lod);
    let variation=geo.detail.z;
    let cloud=variation*(warp.x*0.78+warp.y*0.70+(grass.a-0.5)*0.64);
    let speck=variation*(soil.a+select(stone.a,frost.a,biome==3u)-1.0);
    let paths=1.0-smoothstep(-0.55,1.25,signed.y+speck*0.7);
    var bank=vec4f(5.0,0.5,0.5,0.5);
    if signed.x < 3.95 {bank=coast_profile(absolute,signed.x,shape.g);}
    let coast=bank.x;
    let beach=1.0-smoothstep(0.06,2.54,coast);
    let rain=saturate(climate.y+beach*0.35+0.16*saturate(bend*0.61)-max(level-3.0,0.0)*0.021);
    let dry=smoothstep(0.24,0.64,0.38-rain*0.4+cloud+speck*0.28+0.72*(0.5-edges.b));
    let soil_mask=saturate(max(dry,paths*0.95)+beach*0.66);
    // Break up runs of rough LAT tiles. The gameplay surface stays in
    // the original grid and both sides sample the same continuous mask.
    let rock_mask=smoothstep(0.14,0.89,0.78*slope+substrate*0.77+speck*0.86+cloud*0.37);
    let scattered=geo_grain(floor(absolute*25.4)).y-0.5;
    // A flat value per crystal would stamp the same diamonds into the
    // snow line and its albedo. The warped, continuous grain belongs to
    // the projected surface, so it also crosses the lip of a cliff.
    var powder=0.;
    if climate.x>0. {
        powder=surface_grains((absolute+warp*0.083)*25.4).g-0.5;
    }
    let drift=climate.x+0.009*clamp(level,-4.0,10.0)-0.18*slope-0.11*substrate
        -0.05*paths-0.15*beach-0.32*cloud-0.26*speck+(frost.a-0.5)*0.18+powder*0.18;
    let snow=smoothstep(0.28,0.73,drift)*saturate(climate.x*6.0);
    let mix_gain=select(geo.finish.x,0.,biome==3u);
    let loam=transition(soil_mask,soil,grass,mix_gain);
    let bed=mix(grass,soil,loam);
    let granite=transition(rock_mask,stone,bed,mix_gain);
    var albedo=mix(bed.rgb,stone.rgb,granite);
    albedo*=1.0+cloud*0.21;
    let sand=smoothstep(0.08,0.88,dust+cloud*0.31+speck*0.21-0.3*slope)*saturate(dust*4.);
    albedo=geo_dust(albedo,soil,sand);
    // Damp earth darkens. Low pockets become cool, reflective puddles.
    let puddles=smoothstep(0.85,1.25,rain-0.56*slope+cloud*0.39+speck*0.29);
    albedo*=1.0-0.19*rain*rain;
    albedo=mix(albedo,vec3f(0.34,0.43,0.50)+0.18*soil.rgb,puddles*0.76);
    if geo.sea.w>0. || geo.options.w>0. {
        // The generated, walkable sand LAT is also a continuous dirt trail.
        let trail=1.-smoothstep(0.13,0.43,edges.b+0.28*speck);
        let exposed=saturate(trail*geo.sea.w*1.45)*(1.-beach);
        let clay=mix(vec3f(0.64,0.48,0.295),soil.rgb,0.61)*(0.98+speck*0.47+0.23*cloud);
        albedo=mix(albedo,clay*(1.-0.25*rain),exposed);
        let change=(1.-soil_mask)*(1.-rock_mask)*(1.-exposed)*geo.options.w;
        albedo*=mix(vec3f(1.),vec3f(1.24,0.935,0.79),change*geo.options.x);
        albedo*=mix(vec3f(1.),vec3f(0.91,1.12,1.07),change*geo.options.y);
    }
    let snow_albedo=frost.rgb*(1.0+0.05*cloud+powder*0.061);
    albedo=mix(albedo,snow_albedo,snow);
    if coast < 3.0 && (tidal_kind(kind) || rock.strength>0.) {
        let sand=bank_color(albedo,soil.rgb,stone.rgb,absolute,bank,biome,snow);
        albedo=mix(albedo,sand,select(rock.strength,1.,tidal_kind(kind)));
    }
    if biome==3u && variation>0.0 {
        // Separate the large, crooked hot veins from fine cooling cracks.
        // Rotated octaves and a world-space warp avoid repeating identical
        // clusters every material period. Only basalt samples these maps.
        let flow=mat2x2f(vec2f(0.84,0.54),vec2f(-0.54,0.84));
        let vein=flow*(absolute+warp*2.35+vec2f(speck,cloud)*0.31)*scale;
        let ridge=textureSampleLevel(geo_material,geo_sampler,vein/18.7+seed,2,max(0.0,lod-0.38)).a;
        let splinters=textureSampleLevel(geo_material,geo_sampler,
            flow*vein/7.85-seed,2,lod+0.65).a;
        let basin=textureSampleLevel(geo_material,geo_sampler,flow*absolute/112.0-seed,3,0.0).a-0.5;
        let hot=cloud*0.82+speck*0.35+basin*0.65+scattered*0.065-0.065*slope;
        let intensity=smoothstep(-0.09,0.27,hot);
        let opening=clamp(0.018+intensity*0.245+scattered*0.045,0.005,0.32);
        let crack=min(ridge,splinters*1.46+0.34*(1.0-intensity));
        let heat=1.0-smoothstep(0.0,opening+0.16,crack);
        let lava=mix(vec3f(0.19,0.025,0.005),vec3f(0.98,0.21,0.015),heat);
        let core=vec3f(0.99,0.79,0.26+scattered*0.14);
        let molten=mix(lava,core,smoothstep(0.60,0.96,heat)*intensity);
        let shelf=1.0-smoothstep(0.64,2.76,coast+scattered*0.43);
        let lava_weight=(1.0-snow)*(1.0-shelf)*(0.07+0.93*intensity)*saturate(variation*2.0);
        let cooled=(1.0-smoothstep(0.02,0.34,stone.a))*(0.20+0.34*(1.0-intensity));
        let groove=(1.0-smoothstep(0.024,0.47,crack))*(0.27+0.39*intensity);
        albedo*=1.0-max(cooled,groove)*(1.0-snow)*(1.0-shelf);
        albedo+=vec3f(0.39,0.06,0.0)*heat*lava_weight;
        albedo=mix(albedo,molten,lava_weight*(1.0-smoothstep(opening-0.09,opening+0.12,crack)));
    }
    let gravel=geo.detail.w*(0.12+0.62*substrate+0.34*paths+0.39*beach+0.23*slope);
    if kind==5u {
        albedo=geo_pebbles(albedo,absolute*scale+seed,gravel*(1.0-0.5*snow));
    } else {
        albedo=land_gravel(albedo,absolute*scale+seed,gravel*(1.0-0.5*snow),close);
    }

    var sample_art=art;
    if rock.strength>0. && rock.weight>0. {
        sample_art=mix(art,rock_facet(absolute,rock,rise,warp,stone),rock.strength);
    }
    let luma=dot(sample_art,vec3f(0.28,0.57,0.15));
    // Repaint the exposed rock and retain the authored shadows on
    // shelves. Only the dark, drawn road/rock pixels should contribute,
    // never their snow- or grass-coloured TMP background.
    let original_snow=art.b>art.r*0.93 && art.b>art.g*0.96;
    let background=select(smoothstep(0.0,0.075,art.g-art.r),
        smoothstep(0.42,0.77,luma),original_snow);
    let face_weight=rock.weight*mix(1.-background,1.,rock.strength);
    if face_weight>0. {
        let relief=clamp(0.37+luma*1.04,0.31,1.19);
        let cap=smoothstep(0.44,0.80,luma+speck*0.19)*saturate(climate.x*1.32);
        let wall=vec2f(absolute.x-absolute.y,absolute.x+absolute.y);
        let face=textureSampleLevel(geo_material,geo_sampler,
            wall*vec2f(0.084,0.238)+seed+warp*0.031,2,lod+0.28);
        let sediment=wall.y*2.75+wall.x*0.49+cloud*1.07+stone.a*0.39;
        let ledge=fract(sediment);
        let joint=1.-smoothstep(0.03,0.26,abs(ledge-0.18));
        let lip=1.-smoothstep(0.02,0.24,abs(ledge-0.48));
        let strata=mix(stone.rgb,face.rgb,0.49)*mix(vec3f(0.69,0.66,0.59),vec3f(1.12,1.075,1.07),face.a)
                    *(1.-joint*0.22+lip*0.147);
        let cliff=mix(mix(stone.rgb,strata,geo.sea.w)*relief,
                      snow_albedo*min(relief,1.),saturate(cap+lip*geo.sea.w*snow*0.36));
        albedo=mix(albedo,mix(cliff,sample_art,0.19),face_weight);
    } else if kind==7u {
        let rut=select(0.0,1.0,art.r>art.g)-0.55*smoothstep(0.48,0.76,luma);
        let road=max(saturate(rut),1.0-background);
        albedo=mix(albedo,art*(1.0-0.17*rain*rain),road);
    } else if kind==3u || kind==6u {
        // A paved TMP can include roadside grass and bare earth. Let
        // those pixels continue the biome instead of retaining a strip
        // of summer grass around every road in winter.
        let turf=smoothstep(0.005,0.070,min(art.g-art.r,art.g-art.b));
        let edge=smoothstep(-1.30,0.15,signed.y+speck*0.85+cloud*0.47);
        let stripe=smoothstep(0.57,0.81,luma);
        let dust=snow*(0.05+0.32*edge*edge)*(1.0-0.8*stripe);
        let eroded=geo.sea.w*smoothstep(0.33,0.73,edge*0.51+speck*0.58+0.33*stone.a+0.28*scattered);
        let chips=geo.sea.w*(1.-stripe)*smoothstep(0.41,0.69,speck*0.55+cloud*0.32+scattered*0.61+0.22);
        let grit=mix(art,soil.rgb,saturate(0.66*eroded+chips*0.36));
        let paved=mix(grit*(1.0-0.17*rain*rain),snow_albedo,dust);
        albedo=mix(paved,albedo,max(turf,1.-paving));
    }
    // Biotope expects magnitude, leeward exposure and drainage, not
    // encoded signed derivatives. Neutral flats must have zero drainage.
    let terrain_masks=vec4f(terrain.r,slope/0.60,terrain.ba);
    let flow_masks=vec4f(0.5+dot(rise,vec2f(0.137,0.044)),shape.gb,saturate(bend*0.62));
    let backdrop=select(background,1.-paving,kind==3u || kind==6u);
    albedo=biotope(albedo,kind,absolute,sample_art,terrain_masks,edges,flow_masks,grass,soil,stone,snow_albedo,
        warp,vec4f(rain,snow,coast,backdrop),vec4f(paths,rock_mask,soil_mask,scattered),face_weight,climate.x);
    // Painted details continue onto the turf of a shoulder but never
    // cross the vertical face. The native category still owns contact.
    let land=select(0.,1.,kind==1u || kind==2u)*select(1.,rock.strength,kind==2u)*(1.-rock.weight);
    if close>0. && abs(signed.y)<0.86 && (land>0. || kind==3u || kind==6u || kind==7u) {
        let shoulder=close*geo.finish.x*geo.sea.w*(1.-snow)*smoothstep(0.13,0.68,coast);
        let margin=road_margin(albedo,art,paving,soil,stone,signed.y,rain,shoulder,survey.grains);
        albedo=mix(albedo,margin,select(1.,land,kind==1u || kind==2u));
    }
    if geo.geology.x>0.0 && (kind==1u || kind==2u || kind==4u) {
        let s=GeoSample(absolute,coord,kind,lod,albedo,art,terrain,edges,shape,bank,
            grass,soil,stone,frost,vec4f(climate.x,rain,paths,background),sand);
        albedo=mix(albedo,geo_outcrop(s),geo.geology.x);
    }
    if kind!=3u && kind!=6u && kind!=5u {
        // Fade on both sides of a protected strip before a hard class
        // transition. The closest retained native pixels still meet.
        let native_dist=(edges.a*255.0-128.0)/32.0;
        let edge=smoothstep(0.0,1.14,native_dist+speck*0.50*saturate(native_dist*2.0));
        albedo=mix(art,albedo,edge);
    }

    if land>0. {
        let undisturbed=albedo;
        if geo.cover_clock.w>0. && edges.b>0.61 {
            albedo=farmland(albedo,absolute,edges.b,grass,soil,snow_albedo,
                            vec4f(rain,snow,paths,beach),vec3f(cloud,speck,warp.x));
        }
        if geo.sun.w>0. && shape.b>0.01 && signed.y>0.75 {
            albedo=passage(albedo,absolute,shape.b,soil,stone,snow,rain,warp,rise,signed.y);
        }
        albedo=mix(undisturbed,albedo,land);
    }
    albedo=hillside(albedo,rise,bend,absolute,kind,snow,soil,stone,warp,lod,rock.weight,paving);

    albedo=substrate_response(albedo,survey,kind,absolute,rain,snow,
        vec4f(loam,granite,puddles,flow_masks.a),vec3f(grass.a,soil.a,stone.a),rise);
    albedo=weathered_ground(albedo,survey,soil.rgb,stone.rgb,snow_albedo,kind,p,snow,rain,speck,substrate);
    let decoration=profile_bits>>3u;
    if decoration!=0u && profile_bits!=OUTCROP_PROFILE {
        albedo=site_detail(albedo,decoration,p-input.map_cell,input.map_cell,warp.x,rain,snow,stone.rgb);
    }
    // Adjacent TMPs of different elevations can place their contact
    // points several cells apart. Project only static shade across them.
    albedo*=valley_light(mix(p,absolute+0.5*level,rock.strength));
    return mix(art,saturate(albedo),geo.detail.x);
}

@fragment
fn fs_landscape(input:VertexOutput) -> FragOutput {
    let original=covered_color(input);
    let depth=tile_depth(input);
    var color=original;
    if original.a>=0.999 && tactical_a_raw_at(input.position.xy)>OREO_SHROUD_FLOOR {
        color=vec4f(surface_color(input,original.rgb),original.a);
    }
    var out: FragOutput;
    var point=input;
    let ramp=(input.fx_flags>>24u)&31u;
    if geo.geology.x>0.0 && ramp!=0u && (input.fx_flags&8192u)!=0u {
        // The four light samples belong to physical corners, not the flat
        // screen diamond. Only change the light lookup, never TMP depth.
        let q=geo_footprint(input.diamond,ramp);
        point.diamond=vec2f(30.+30.*(q.x-q.y),15.*(q.x+q.y));
    }
    out.color=vec4f(lit_terrain(point,color),color.a);
    out.depth=depth;
    if camera.pad1>0.5 {out.color=debug_depth_color(depth);}
    return out;
}
