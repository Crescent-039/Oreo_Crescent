// World-space banks and breaking waves. The retained ground and filter
// classification share the mean waterline. Only live passes move the swash.
@group(2) @binding(9) var wind: texture_2d<f32>;

fn tidal_kind(kind:u32) -> bool {
    return kind==5u || kind==4u || kind==1u;
}

// A wall or bridge foot can contain both solid artwork and water.
// Require a connected path to an actual wet edge in the live map.
fn connected_water(input:VertexOutput) -> bool {
    if (input.fx_flags & 256u)!=0u {return true;}
    let edges=(input.fx_flags>>9u)&15u;
    if edges==0u {return false;}
    let pixel=vec2i(input.uv*vec2f(textureDimensions(water_material)));
    let links=u32(round(textureLoad(water_material,pixel,0).r*255.0));
    return (links & edges)!=0u;
}

fn sea_tex(uv:vec2f, lod:f32) -> vec4f {
    return textureSampleLevel(wind,geo_sampler,uv,max(0.0,lod-log2(max(0.125,camera.zoom))));
}

fn curve_sample(p:vec2f,dims:vec2f)->f32 {
    let uv=clamp(p,vec2f(0.5),dims-0.5)/dims;
    return textureSampleLevel(geo_field,geo_sampler,uv,2,0.).g;
}

// Signed curvature of the smoothed distance field. On an inside bend
// the land projects into the channel and the centre sample exceeds its
// neighbourhood. Deposit fine sand there, scour the opposite bank.
fn bend_deposit(p:vec2f,center:f32)->f32 {
    let dims=vec2f(textureDimensions(geo_field));
    let dx=vec2f(1.82,0.);
    let dy=dx.yx;
    let sum=curve_sample(p+dx,dims)+curve_sample(p-dx,dims)
           +curve_sample(p+dy,dims)+curve_sample(p-dy,dims);
    return clamp((4.*center-sum)*7.2,-1.,1.);
}

// x: signed distance, positive inland. yzw: bars, pebble clusters, grit.
// All displacements are stationary; only the swash advances up the bank.
fn coast_profile(p:vec2f, raw:f32, blurred:f32) -> vec4f {
    let shift=geo.drift.xy;
    let basin=sea_tex(p/36.0+shift,0.0).b;
    let ripple=sea_tex((p+basin*1.75)/12.8-shift,0.0).b;
    let fleck=sea_tex(p/4.75+shift,0.7).b;
    let noise=(basin-0.5)*1.35+(ripple-0.5)*0.48+(fleck-0.5)*0.23;
    let bank_distance=mix(raw,(blurred*255.0-128.0)/32.0,0.86);
    let dist=bank_distance - 0.42 + clamp(noise*(0.52+0.78*geo.detail.z),-0.69,0.69);
    let weight=geo.finish.w*(1.-smoothstep(1.58,2.93,abs(bank_distance)));
    if weight<=0. {return vec4f(dist,basin,ripple,fleck);}
    let bend=bend_deposit(p,blurred);
    let shelf=saturate(basin+0.38*weight*bend);
    let ledges=(ripple-0.5)*0.24+(fleck-0.5)*0.15;
    let shift_line=weight*(0.109*bend+ledges*(0.52+0.48*geo.detail.z));
    return vec4f(dist+shift_line,shelf,ripple,fleck);
}

// Discontinuous drifts of fine stone and damp gravel. Vary the width
// independently of the water to avoid two parallel outlines along a river.
fn bank_color(base:vec3f,soil:vec3f,rock:vec3f,p:vec2f,b:vec4f,biome:u32,snow:f32) -> vec3f {
    let rough=smoothstep(0.29,0.81,0.5*b.y + 0.5*b.w + (b.z-0.5)*0.85);
    let drift=b.x + (b.y-0.5)*1.4 + (b.w-0.5)*0.61;
    let coast=select(0.0,1.0,biome==4u);
    let width=1.52+coast*0.67;
    let coverage=(1.0-smoothstep(0.09,width,drift))*(1.0-smoothstep(2.25,2.95,b.x));
    let sand=mix(soil*vec3f(1.15,1.08,0.96)+vec3f(0.12,0.12,0.11),
                 vec3f(0.74,0.68,0.49)+soil*0.17,coast*0.62);
    var bank=mix(sand,rock*vec3f(0.95,1.03,0.97),rough*0.79);
    if biome==3u {bank=mix(rock,soil,0.54)*0.84;}
    if biome==1u {bank=mix(bank,vec3f(0.39,0.43,0.46),0.57);}
    let damp=1.0-smoothstep(-0.19,0.76,b.x+0.26*(b.z-0.5));
    let grit=geo_grain(floor(p*26.0)).z;
    bank*=1.0+(grit-0.5)*(0.24+rough*0.37)+(b.w-0.5)*0.19;
    bank*=1.0-0.34*damp;
    bank+=vec3f(0.015,0.044,0.044)*damp;
    let pebbles=0.13+rough*(0.33+geo.detail.w*0.52);
    bank=geo_pebbles(bank,p*1.22,pebbles);
    if geo.finish.w>0. && coverage>0. {
        let deposit=smoothstep(0.30,0.82,b.y+0.18*(b.w-0.5));
        let bar=b.x+0.47*(b.z-0.5)+0.29*(b.w-0.5)+0.05*(grit-0.5);
        let strand=(1.-smoothstep(0.025,0.22,abs(bar-0.27)))*smoothstep(0.21,0.67,b.z);
        let gravel=rock*vec3f(0.79,0.86,0.86)*(0.71+0.51*grit);
        let fine=sand*(0.91+0.23*grit)*vec3f(1.06,1.04,0.96);
        let minerals=mix(gravel,fine,deposit)*(1.-0.39*damp);
        let exposed=mix(bank,minerals,0.48-0.21*snow);
        bank=mix(bank,exposed*(1.-0.22*strand),geo.finish.w);
        bank=strand_stones(bank,p,b,damp);
    }
    let snow_cover=snow*smoothstep(-0.36,0.76,b.x);
    return mix(base,bank,coverage*(1.0-snow_cover));
}

fn ocean_position(input:VertexOutput) -> vec2f {
    let z=f32((input.fx_flags>>16u)&255u)-128.0;
    let dx=(input.diamond.x-30.0)/60.0;
    let dy=input.diamond.y/30.0-z*0.5;
    return input.map_cell+vec2f(dy+dx,dy-dx);
}

fn shore_at(p:vec2f) -> vec4f {
    let dims=vec2f(textureDimensions(geo_field));
    let uv=clamp(p,vec2f(0.5),dims-0.5)/dims;
    let raw=(textureSampleLevel(geo_field,geo_sampler,uv,1,0.0).r*255.0-128.0)/32.0;
    let shape=textureSampleLevel(geo_field,geo_sampler,uv,2,0.0).g;
    return coast_profile(p,raw,shape);
}

fn bank_depth(b:vec4f) -> f32 {
    // Sandbars stretch into the stream independently of the shoreline.
    // The depth must converge on open water as the signed field saturates.
    let shelf=clamp(3.31+4.18*(b.y-0.5)+1.22*(b.z-0.5),1.51,4.66);
    return smoothstep(-0.21,shelf,-b.x+(b.w-0.5)*0.26);
}

// Leave the bed fixed under a short, asymmetric uprush and return. The
// maximum retreat is bounded so a static filter mask stays on wet pixels.
fn swash_line(b:vec4f)->f32 {
    if geo.finish.w<=0. || b.x< -1.65 || b.x>0.30 {return b.x;}
    let time=geo.drift.z;
    let phase=time*2.63+geo.air.x*sin(time*1.63)+b.z*3.32+b.y*2.16+b.w*1.14;
    let run=sin(phase)-0.28*sin(2.*phase+0.61);
    let reach=0.094+0.041*geo.air.x+0.024*b.w;
    let edge=1.-smoothstep(0.45,1.65,-b.x);
    return b.x-clamp(run*reach,-0.164,0.187)*edge*geo.finish.w;
}

@fragment
fn fs_tide_mask(input:VertexOutput) -> WaterMaskOutput {
    let kind=u32(round(textureLoad(geo_field,vec2i(input.map_cell),0,0).a*255.0))&7u;
    var coverage=vec2f(-1.0);
    var reserve=0.0;
    if tidal_kind(kind) {
        let b=shore_at(ocean_position(input));
        coverage=vec2f(select(0.0,1.0,b.x < -0.04-0.164*geo.finish.w),bank_depth(b));
        // The mask may be reused while weather, wakes and waves advance.
        // Use only the stationary shelf and authored style, never live snow.
        let ice=u32(geo.climate.z)==1u;
        let reef=u32(geo.climate.z)==4u;
        let end=select(2.925,3.71,ice || reef);
        let shelf=1.0-smoothstep(select(0.14,1.65,ice),end,-b.x);
        reserve=geo.geology.x*geo.detail.x*shelf*select(0.78,0.98,ice);
    }
    var out=terrain_mask(input,coverage);
    // Covered terrain uses alpha > 0.5. Keep coverage, height, water
    // classification and refraction eligibility exactly as before. Only
    // visible liquid uses the high alpha range for an optional second pass.
    if out.terrain.r>0.8 {
        out.terrain.a=1.0-reserve*0.375;
    }
    return out;
}

// Reject invisible quads before rasterization. The same per-pixel TMP
// depth comparison later keeps this surface below cliff faces and decks.
@vertex
fn vs_tide(@builtin(vertex_index) idx:u32, instance:Instance) -> VertexOutput {
    var v=tile_vertex(idx,instance);
    let cell=vec2i(v.map_cell);
    let kind=u32(round(textureLoad(geo_field,cell,0,0).a*255.0))&7u;
    let mixed=(v.fx_flags & 7936u)!=0u;
    if geo.strata.x>0.0 && (kind==1u || kind==2u) {
        // Test the support, including the bilinear footprint. Looking
        // only at the centre cuts triangular holes in a cooling fan.
        let z=i32((v.fx_flags>>16u)&255u)-128;
        let point=cell-vec2i(z/2);
        let end=vec2i(textureDimensions(geo_field))-1;
        if kind==2u ||
            textureLoad(geo_field,clamp(point+vec2i(-1,-1),vec2i(0),end),i32(geo.strata.y)+3,0).a>0.0 ||
            textureLoad(geo_field,clamp(point+vec2i(1,1),vec2i(0),end),i32(geo.strata.y)+3,0).a>0.0 ||
            textureLoad(geo_field,clamp(point+vec2i(1,-1),vec2i(0),end),i32(geo.strata.y)+3,0).a>0.0 ||
            textureLoad(geo_field,clamp(point+vec2i(-1,1),vec2i(0),end),i32(geo.strata.y)+3,0).a>0.0 {return v;}
        // A flat tile's interpolated catchment can span the surrounding
        // 3x3 footprint. Keep its whole diamond if even a corner is hot.
        for (var y=-1; y<=1; y++) {
            for (var x=-1; x<=1; x++) {
                let xy=clamp(point+vec2i(x,y),vec2i(0),end);
                if textureLoad(geo_field,xy,i32(geo.strata.y)+1,0).a>0.50 {return v;}
            }
        }
    }
    if !mixed && (!tidal_kind(kind) || (kind==1u && textureLoad(geo_field,cell,1,0).r>0.82)) {
        v.position=vec4f(2.0,2.0,0.0,1.0);
    }
    return v;
}

// Opposing, anisotropic swells and short ripples. p is isometric map
// space; project before stretching so the prevailing wind is horizontal.
// Keep the projected foot of a hard quay identical in water and reflection.
fn surface_bank(pos:vec2f,hard_bank:bool)->vec4f {
    var b=shore_at(pos);
    if hard_bank {
        // The visible foot of a quay is submerged, including concave
        // corners several mixed tiles away from the channel. Do not clamp
        // an entire wall to the same foam phase.
        let foot=0.52+0.51*(b.y-0.5)+0.34*(b.z-0.5)+0.22*(b.w-0.5);
        b.x=min(b.x,-max(0.15,foot+0.36*max(b.x,0.0)));
    }
    return b;
}

fn shore_frost(snowpack:f32)->f32 {
    return select(0.,smoothstep(0.31,0.76,snowpack),u32(geo.climate.z)==1u);
}

fn moving_water(p:vec2f, b:vec4f, line:f32, cell:vec2f, sight:bool, soft_bank:bool) -> vec3f {
    let xy=vec2f(p.x-p.y,p.x+p.y);
    let t=geo.drift.z;
    let open=select(0.0,1.0,geo.climate.z==4.0);
    let deep=bank_depth(b);
    let detail=geo.finish.w;
    let swell=sea_tex(xy*vec2f(0.043,0.109)+geo.drift.xy+vec2f(t*0.009,t*0.043),0.0);
    let gust=sea_tex(xy*vec2f(0.087,0.187)-geo.drift.xy+vec2f(-t*0.032,t*0.063)+swell.bb*0.028,0.25);
    let crosswind=sea_tex(vec2f(xy.x*0.179+xy.y*0.041,xy.y*0.34-xy.x*0.056)+vec2f(t*0.081,-t*0.075),0.62);
    let wind_speed=0.70+0.43*open+0.49*geo.climate.y+geo.plants.z*0.28+geo.air.x*0.61;
    var current=vec4f(0.5);
    let river=river_sample(p,cell);
    let flow=surface_velocity(river,deep);
    let wake_energy=river.z*motion_quality();
    let silt=river_silt(deep,b);
    let snowpack=geo_soil_at(cell).y;
    let ice=winter_edge(b,deep,length(flow),wake_energy,soft_bank,snowpack);
    if geo.sea.x!=0. {current=river_swirl(p,t,flow);}
    let grad=((swell.rg-0.5)*0.62+(gust.rg-0.5)*0.47+(crosswind.rg-0.5)*0.31
        +(current.rg-0.5)*0.72*abs(geo.sea.x))*wind_speed;
    let key=mix(vec2f(-0.46,1.0),normalize(vec2f(-geo.sun.x,0.85)),motion_quality());
    let sun=clamp(dot(grad,key),-0.6,0.6);
    let rough=0.5+sun;
    let streaks=smoothstep(0.57,0.98,rough)*smoothstep(0.32,0.88,swell.b+gust.b*0.30);
    let glint=smoothstep(0.718,1.04,rough)*smoothstep(0.35,0.83,crosswind.b);
    let ripples=sea_tex(xy*vec2f(0.028,0.061)+0.21*swell.bb+vec2f(-t*0.007,t*0.018),0.35);
    let shafts=0.3+0.7*smoothstep(0.34,0.72,ripples.b);
    let pocket=sea_tex(p/49.0-geo.drift.yx,0.0).b;
    let shallow=river_shallow();
    let channel=river_channel();
    let pool=vec3f(0.088,0.139,0.116)*(pocket-0.49)+vec3f(0.026,0.047,0.039)*(b.y-0.5);
    var col=mix(shallow,channel,deep)+pool;
    if geo.climate.z==1.0 {col=mix(col,col.bgr*vec3f(0.43,0.98,1.38)+vec3f(0.03,0.04,0.16),0.43);}
    if geo.climate.z==3.0 {col=mix(col,vec3f(0.11,0.115,0.14),0.46);}
    if deep<0.99 {
        // Parallax vanishes as the shore breaks the surface. Displace
        // underwater features together, never the fixed exposed stones.
        let parallax=grad*mix(0.074,0.012+0.23*deep,detail);
        let lens=(swell.rg-0.5)*deep*detail*0.12;
        let bed=p+parallax+lens;
        let grain=geo_grain(floor(mix(p,bed,detail)*22.0));
        let sand=textureSampleLevel(geo_material,geo_sampler,bed/10.9+geo.drift.xy,1,0.6).rgb;
        let ridges=sea_tex(bed/6.9+geo.drift.xy,0.25);
        let shoal=b.w*0.48+0.52*ridges.b;
        let moss=smoothstep(0.43,0.78,shoal+0.19*(b.y-0.5));
        var floor_color=mix(sand*vec3f(1.03,1.15,1.04)+0.08,vec3f(0.13,0.235,0.197),moss);
        floor_color*=1.0+(grain.y-0.5)*0.46+(ridges.b-0.5)*0.23;
        floor_color=geo_pebbles(floor_color,bed*1.21,0.15+shoal*0.65);
        // Shallow reef patches under the surface. Dark clustered crevices
        // and sun-facing caps remain still as caustics cross them.
        let reef=sea_tex(mix(p,bed,detail)/3.74+geo.drift.xy,0.3);
        let coverage_reef=smoothstep(0.48,0.83,shoal+(b.z-0.5)*0.38+0.13*reef.b);
        let coral=mix(vec3f(0.09,0.22,0.19),vec3f(0.32,0.18,0.19),smoothstep(0.45,0.68,b.z)*open);
        let caps=smoothstep(0.46,0.70,reef.b+0.25*ridges.b-0.42*reef.a);
        floor_color=mix(floor_color,coral*(0.52+caps*0.97)+vec3f(0.31,0.36,0.32)*caps*reef.g,coverage_reef);
        if detail>0. {
            let deposit=smoothstep(0.29,0.84,b.y+0.27*(ridges.b-0.5));
            let corrugation=sin(21.*b.x+8.4*ridges.b+4.1*b.w);
            let sandbar=sand*vec3f(1.18,1.26,1.11)+vec3f(0.14,0.15,0.098);
            let fine=sandbar*(0.98+corrugation*0.074+0.22*(grain.x-0.5));
            let gravel=geo_pebbles(floor_color,bed*0.56,0.42+0.33*geo.detail.w);
            let settled=mix(gravel,fine,deposit*(1.-0.59*coverage_reef));
            floor_color=mix(floor_color,settled,0.72*detail);
            let stable=mix(p,bed,smoothstep(0.035,0.48,deep));
            floor_color=strand_stones(floor_color,stable,b,1.);
        }
        if geo.sea.z>0. {
            let sway=vec2f(0.057*sin(t*1.64+p.y*5.),0.045*cos(t+p.x*7.));
            let stem=sea_tex((bed+sway*0.46)*vec2f(1.5,0.41),0.61).a;
            let grass=smoothstep(0.55,0.79,ridges.a*0.60+reef.b*0.39+stem*0.31);
            floor_color=mix(floor_color,vec3f(0.10,0.32,0.18)*(0.38+stem),grass*geo.sea.z);
            floor_color=river_weeds(floor_color,bed,flow,moss*0.62+0.63*reef.b);
        }
        let refracted=sea_tex(bed/7.44+grad*0.023+vec2f(t*0.005,t*0.012),0.5).a;
        let focus=1.0-smoothstep(0.00,0.12,abs(refracted+0.35*ridges.a-0.27));
        let shelf=1.0-smoothstep(0.0,0.97,deep);
        let attenuation=vec3f(1.)-detail*deep*vec3f(0.63,0.21,0.14);
        let clarity=shelf*(0.41+0.19*shoal+detail*0.17*(1.-deep));
        col=mix(col,floor_color*attenuation,clarity);
        col+=shelf*focus*(0.031+0.06*gust.b)*vec3f(0.76,1.0,0.85);
        let caustic=(1.-smoothstep(0.,0.085,abs(refracted-0.14-0.29*gust.a)))*focus;
        let fine=motion_quality()*smoothstep(0.22,0.54,view_detail());
        var lattice=0.;
        if fine>0. && shelf>0.01 && geo.sun.z>0.26 {
            lattice=sun_pool(bed,vec2f(swell.b,ripples.b),grad,flow,t)*geo.sun.z*(1.-silt);
        }
        col+=vec3f(0.18,0.22,0.17)*detail*(caustic*shafts+fine*lattice*0.73)*shelf;
    }
    if geo.sea.z>0. {
        let fish=river_fish(p+grad*(0.023+deep*0.13*detail),deep,geo.sea.z,t);
        col=mix(col,vec3f(0.045,0.107,0.128),fish*0.58);
    }
    let stain=vec3f(0.389,0.339,0.205)*(0.71+0.42*current.b+0.33*(gust.b-0.5));
    col=mix(col,stain,silt*(0.46+0.54*current.g));
    col=river_wake(col,p,t,flow,wake_energy,crosswind);
    col+=vec3f(0.048,0.079,0.081)*(current.b-0.5)*abs(geo.sea.x);
    col+=vec3f(0.60,0.89,1.0)*(0.096*sun+(0.112*streaks+0.34*glint)*shafts);
    col+=vec3f(0.038,0.058,0.086)*(ripples.b-0.5)*(0.47+open*0.53);
    // Breaking fronts arrive from the channel, fragment and vanish at the
    // swash line, instead of tracing a constantly glowing parallel outline.
    let wash=saturate((0.024-line)*4.8)*(1.0-smoothstep(0.34,1.51,-line));
    let phase=-line*6.32+t*2.63+sin(t*1.63)*geo.air.x+(b.z-0.5)*2.14+1.68*gust.b+0.93*swell.b;
    let crest=1.0-smoothstep(0.024,0.23,abs(fract(phase*0.159155)-0.5));
    let bubbles=clamp(0.18+1.18*crosswind.b-0.74*gust.a+0.83*sun,0.0,1.0);
    let broken=smoothstep(0.36,0.79,b.y*0.38+gust.b*0.38+crosswind.b*0.37);
    let foam=wash*crest*crest*bubbles*broken*(0.48+open*1.32+geo.air.x*1.34+0.61*abs(geo.sea.x));
    let white=mix(vec3f(0.79,0.89,0.78),vec3f(0.40,0.68,1.0),open);
    col=mix(col,white,saturate(foam));
    if geo.geology.x>0.0 {
        col=geo_tide_detail(col,p,b,deep,grad,shore_frost(snowpack));
    }
    if detail>0. && soft_bank && line> -1.71 {
        // The retreating edge leaves a broken lace of foam over dark
        // wet sand. Its short streaks separate from the incoming front.
        let back=-line+0.089*(crosswind.b-0.5)+0.12*(b.w-0.5);
        let drift=fract((back*1.37-t*0.43)+0.29*b.z+0.14*gust.b);
        let lace=1.-smoothstep(0.025,0.21,abs(drift-0.5));
        let lip=1.-smoothstep(0.018,0.146,abs(back-0.055));
        let froth=smoothstep(0.17,0.83,0.77*crosswind.b+0.34*gust.g-0.63*crosswind.a);
        let return_wash=(0.74*lip+0.37*lace*wash)*froth*(0.47+0.62*broken);
        col=mix(col,vec3f(0.79,0.93,0.90),detail*return_wash);
        col=river_rocks(col,p,b,deep,flow,crosswind);
        if geo.sea.z>0. && sight {
            col=river_lilies(col,p,b,line,flow,wake_energy);
        }
    }
    if geo.air.y>0.0 {col+=rain_rings(p,t)*vec3f(0.21,0.28,0.33);}
    if soft_bank {col=river_ice(col,p,b,flow,ice,t);}
    if sight && geo.options.z>0. {
        let impact=water_contact(cell,swell.b,flow,crosswind);
        let tint=mix(vec3f(0.49,0.414,0.265),vec3f(0.19,0.43,0.43),deep);
        col=mix(col,tint,impact.z*detail*(0.82-0.33*deep));
        col*=1.-0.23*detail*impact.y;
        col=mix(col,vec3f(0.83,0.91,1.),saturate(impact.x));
    }
    // Velocity-dependent V fronts travel independently from the present
    // hull. Turbulence disperses into the underlying water, never onto land.
    if sight && textureDimensions(geo_waves).x>1u {
        let deflect=(grad*0.18+(ripples.rg-0.5)*0.18);
        let wake=geo_sparse((cell+deflect)*geo.climate.w,geo_waves,geo_wave_pages);
        if any(wake>vec4f(0.0)) {
            let spume=sea_tex(xy*vec2f(0.31,0.46)+grad*0.08+vec2f(t*0.089,-t*0.108),0.9);
            let broken_front=smoothstep(0.14,0.88,spume.b*0.91+crosswind.b*0.49-0.78*spume.a+sun);
            let churn=smoothstep(0.32,0.78,spume.g*0.64+gust.b*0.64-0.46*crosswind.a+0.52*sun);
            col*=1.0-0.62*wake.g-0.21*wake.a;
            let churned=detail*saturate(0.76*wake.b+wake.a)*(1.-deep)*(0.37+0.43*churn);
            col=mix(col,vec3f(0.43,0.41,0.31),churned);
            let pileup=wash*min(1.,wake.r+wake.b)*bubbles*(0.75+crest*0.45);
            let bow=motion_quality()*smoothstep(0.13,0.69,wake.g+wake.r)
                *smoothstep(0.08,0.64,spume.g*0.82+spume.b*0.34+sun)*(1.-wake.a);
            let trail=wake.r*(0.21+0.96*broken_front)+wake.b*(0.28+0.73*churn)+pileup+0.66*bow;
            let froth=mix(vec3f(0.29,0.58,0.80),vec3f(0.88,0.97,1.0),broken_front);
            col=mix(col,froth,saturate(trail));
        }
    }
    return saturate(col);
}

@fragment
fn fs_tide(input:VertexOutput) -> FragOutput {
    let source=covered_color(input);
    let pos=ocean_position(input);
    let sight=tactical_a_raw_at(input.position.xy);
    if source.a<0.999 || sight<=5u {discard;}
    let kind=u32(round(textureLoad(geo_field,vec2i(input.map_cell),0,0).a*255.0))&7u;
    if geo.strata.x>0.0 && (kind==1u || kind==2u) && !connected_water(input) {
        let dims=vec2f(textureDimensions(geo_field));
        let uv=clamp(pos,vec2f(0.5),dims-0.5)/dims;
        let margins=(textureSampleLevel(geo_field,geo_sampler,uv,1,0.)*255.-128.)/32.;
        let buffer=smoothstep(0.47,1.83,min(margins.x,min(margins.y,margins.w)));
        if sight>=127u && buffer>0.0 {
            let trail=input.map_cell+geo_footprint(input.diamond,(input.fx_flags>>24u)&31u);
            let fire=geo_vent(pos,uv,margins.x,geo_soil_at(trail).y);
            if fire.a>0.001 {
                let marks=geo_ink(trail*geo.climate.w);
                let cover=1.0-saturate(marks.r+marks.g+marks.b+marks.a);
                let light=lit_terrain(input,vec4f(fire.rgb,1.));
                let alpha=fire.a*geo.detail.x*geo.geology.x*geo.strata.x*cover*buffer;
                return FragOutput(vec4f(light,alpha),tile_depth(input));
            }
        }
        if margins.x>1.9 {discard;}
    }
    let hard_bank=!tidal_kind(kind);
    if hard_bank && !connected_water(input) {discard;}
    let b=surface_bank(pos,hard_bank);
    let line=select(swash_line(b),b.x,hard_bank);
    let exposed=line>=0.095;
    if exposed && (hard_bank || geo.finish.w<=0. || line>=0.57) {discard;}
    // Both sides of the wet edge share the ground's physical horizon.
    let cell=input.map_cell+geo_footprint(input.diamond,(input.fx_flags>>24u)&31u);
    let light=valley_light(cell);
    if exposed {
        // A receding wave leaves a dark, reflective film on the exposed
        // strand. Use the live pass so the cached beach never holds time.
        let wet=(1.-smoothstep(0.16,0.57,line))*smoothstep(0.095,0.18,line);
        let sparkle=sea_tex(pos*0.163+vec2f(0.021,-0.066)*geo.drift.z,0.78);
        let flake=smoothstep(0.51,0.81,sparkle.r*0.45+sparkle.b*0.33+0.39*b.w);
        let film=mix(vec3f(0.112,0.197,0.163),vec3f(0.57,0.731,0.751),flake*geo.sun.z);
        let alpha=geo.detail.x*geo.finish.w*wet*(0.18+0.18*flake)*(1.-geo_soil_at(cell).y*0.74);
        return FragOutput(vec4f(lit_terrain(input,vec4f(film*light,1.)),alpha),tile_depth(input));
    }
    let rgb=moving_water(pos,b,line,cell,sight>=127u,!hard_bank)*light;
    let weight=1.0-smoothstep(-0.22,0.095,line);
    let depth=tile_depth(input);
    var result:FragOutput;
    result.color=vec4f(lit_terrain(input,vec4f(mix(source.rgb,rgb,geo.detail.x),1.0)),weight);
    result.depth=depth;
    return result;
}
