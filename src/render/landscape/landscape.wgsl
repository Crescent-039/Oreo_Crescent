// Appended to zdepth_shader.wgsl on maps with an enabled surface.
struct SurfaceParams {
    detail: vec4f, // contribution, reciprocal scale, variation, gravel
    climate: vec4f, // snow, moisture, biome, contact samples/cell
    drift: vec4f, // seed.xy, seconds, volcanic overflow
    geology: vec4f, // amount, rock family, authored layers, snow line (-1 off)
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
    cover: vec4f, // local snowfall coverage, rain, path influence, native ground
};
@group(2) @binding(1) var geo_field: texture_2d_array<f32>;
@group(2) @binding(2) var geo_material: texture_2d_array<f32>;
@group(2) @binding(5) var<uniform> geo: SurfaceParams;

fn geo_grain(grid:vec2f) -> vec3f {
    var n=vec3u(vec2i(grid).xyx)*vec3u(202159u,369211u,788053u);
    n=(n ^ n.zxy ^ n.yzx ^ (n>>vec3u(13u)))*vec3u(2246822519u,3266489917u,747796405u);
    return vec3f(n>>vec3u(16u)) / 65535.0;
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

fn surface_color(input:VertexOutput, art:vec3f) -> vec3f {
    let cell=vec2i(input.map_cell);
    let dims=vec2f(textureDimensions(geo_field));
    let kind=u32(round(textureLoad(geo_field,cell,0,0).a*255.0));
    if kind==0u {return art;}
    // Artificial slopes, docks and mixed water cliffs stay authored.
    if !tidal_kind(kind) && connected_water(input) {return art;}
    if kind==5u && textureLoad(geo_field,cell,1,0).r<0.29 {return art;}
    let p=input.map_cell+geo_footprint(input.diamond,(input.fx_flags>>24u)&31u);
    // Anchor detail in the undistorted projected world plane so it
    // continues across virtual tiles, compound slopes and vertical faces.
    let z=f32((input.fx_flags>>16u)&255u)-128.0;
    let offset=vec2f((input.diamond.x-30.0)/60.0,input.diamond.y/30.0-z*0.5);
    let absolute=input.map_cell + vec2f(offset.y+offset.x,offset.y-offset.x);
    let seed=geo.drift.xy;
    let scale=geo.detail.y;
    // Only the continuous material weights are preprojected. Physical
    // cell IDs, contact marks and water still use their original coordinates.
    let coord=clamp(absolute,vec2f(0.5),dims-0.5)/dims;
    let terrain=textureSampleLevel(geo_field,geo_sampler,coord,0,0.0);
    let edges=textureSampleLevel(geo_field,geo_sampler,coord,1,0.0);
    let shape=textureSampleLevel(geo_field,geo_sampler,coord,2,0.0);
    let level=terrain.r*255.0-128.0;
    let slope=terrain.g*0.60;
    let signed=(edges.rg*255.0-128.0)/32.0;
    let substrate=terrain.b;
    let climate=geo.climate.xy;
    let biome=u32(geo.climate.z);
    // Low-frequency, periodic displacement shared by all four layers.
    let warp=vec2f(textureSampleLevel(geo_material,geo_sampler,absolute/49.0+seed,0,0.0).a,
                   textureSampleLevel(geo_material,geo_sampler,absolute/39.0-seed,1,0.0).a)-0.5;
    let q=absolute+warp*(0.79*geo.detail.z);
    let d=q*(scale/15.0)+seed;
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
    let rain=saturate(climate.y+beach*0.35+0.16*shape.a-max(level-3.0,0.0)*0.021);
    let dry=smoothstep(0.24,0.64,0.38-rain*0.4+cloud+speck*0.28+0.72*(0.5-edges.b));
    let soil_mask=saturate(max(dry,paths*0.95)+beach*0.66);
    // Break up runs of rough LAT tiles. The gameplay surface stays in
    // the original grid and both sides sample the same continuous mask.
    let rock_mask=smoothstep(0.14,0.89,0.78*slope+substrate*0.77+speck*0.86+cloud*0.37);
    let scattered=geo_grain(floor(absolute*25.4)).y-0.5;
    let drift=climate.x+0.009*clamp(level,-4.0,10.0)-0.18*slope-0.11*substrate
        -0.05*paths-0.15*beach-0.32*cloud-0.26*speck+(frost.a-0.5)*0.18+scattered*0.18;
    let snow=smoothstep(0.28,0.73,drift)*saturate(climate.x*6.0);
    var albedo=mix(mix(grass.rgb,soil.rgb,soil_mask),stone.rgb,rock_mask);
    albedo*=1.0+cloud*0.21;
    // Damp earth darkens. Low pockets become cool, reflective puddles.
    let puddles=smoothstep(0.85,1.25,rain-0.56*slope+cloud*0.39+speck*0.29);
    albedo*=1.0-0.19*rain*rain;
    albedo=mix(albedo,vec3f(0.34,0.43,0.50)+0.18*soil.rgb,puddles*0.76);
    let snow_albedo=frost.rgb*(1.0+0.05*cloud+scattered*0.055);
    albedo=mix(albedo,snow_albedo,snow);
    if coast < 3.0 && tidal_kind(kind) {
        albedo=bank_color(albedo,soil.rgb,stone.rgb,absolute,bank,biome,snow);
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
    albedo=geo_pebbles(albedo,absolute*scale+seed,gravel*(1.0-0.5*snow));

    let luma=dot(art,vec3f(0.28,0.57,0.15));
    // Repaint the exposed rock and retain the authored shadows on
    // shelves. Only the dark, drawn road/rock pixels should contribute,
    // never their snow- or grass-coloured TMP background.
    let original_snow=art.b>art.r*0.93 && art.b>art.g*0.96;
    let background=select(smoothstep(0.0,0.075,art.g-art.r),
        smoothstep(0.42,0.77,luma),original_snow);
    if kind==2u {
        let relief=clamp(0.37+luma*1.04,0.31,1.19);
        let cap=smoothstep(0.44,0.80,luma+speck*0.19)*saturate(climate.x*1.32);
        let cliff=mix(stone.rgb*relief,snow_albedo*min(relief,1.0),cap);
        albedo=mix(mix(cliff,art,0.19),albedo,background);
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
        let paved=mix(art*(1.0-0.17*rain*rain),snow_albedo,dust);
        let terminal=smoothstep(0.045,0.361,shape.b*(1.0+speck*0.48+0.24*scattered));
        albedo=mix(paved,albedo,max(turf,terminal));
    } else if (input.fx_flags >> 24u)!=0u {
        albedo*=clamp(0.95+0.07*luma,0.93,1.03);
    }
    if geo.geology.x>0.0 && (kind==1u || kind==2u || kind==4u) {
        let s=GeoSample(absolute,coord,kind,lod,albedo,art,terrain,edges,shape,bank,
            grass,soil,stone,frost,vec4f(snow,rain,paths,background));
        albedo=mix(albedo,geo_outcrop(s),geo.geology.x);
    }
    if kind!=3u && kind!=6u && kind!=5u {
        // Fade on both sides of a protected strip before a hard class
        // transition. The closest retained native pixels still meet.
        let native_dist=(edges.a*255.0-128.0)/32.0;
        let edge=smoothstep(0.0,1.14,native_dist+speck*0.50*saturate(native_dist*2.0));
        albedo=mix(art,albedo,edge);
    }

    let relief=shape.r*255.0/128.0;
    var relief_art=select(0.0,0.70*(1.0-background),kind==2u);
    if kind==1u || kind==2u {
        relief_art=mix(relief_art,0.69*smoothstep(0.49,0.95,terrain.b),geo.geology.x);
    }
    // Snow already uses most of the palette range. Limit only the
    // additional relief gain, before scene lighting and RGB565 conversion.
    // Clipping a whole sunlit ramp to white otherwise exposes tile tints.
    let bright=smoothstep(0.58,0.94,max(albedo.r,max(albedo.g,albedo.b)));
    let soft=mix(relief,1.0,bright*select(0.28,0.94,relief>1.0));
    albedo*=mix(soft,1.0,select(relief_art,0.70,kind==4u));

    let tracks=geo_ink(p*geo.climate.w);
    let compressed=mix(albedo*0.41,soil.rgb*0.54,0.30+0.53*snow);
    albedo=mix(albedo,compressed,tracks.r*(0.64+0.25*snow));
    albedo=mix(albedo,stone.rgb*0.30,tracks.g*0.83);
    albedo=mix(albedo,soil.rgb*0.85+0.28,tracks.b*0.93);
    albedo*=1.0-tracks.a*0.62;
    return mix(art,saturate(albedo),geo.detail.x);
}

@fragment
fn fs_landscape(input:VertexOutput) -> FragOutput {
    let original=covered_color(input);
    let depth=tile_depth(input);
    var color=original;
    if original.a>=0.999 && tactical_a_raw_at(input.position.xy)>5u {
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
