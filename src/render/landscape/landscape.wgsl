// Appended to zdepth_shader.wgsl on maps with an enabled surface.
struct SurfaceParams {
    detail: vec4f, // contribution, reciprocal scale, variation, gravel
    climate: vec4f, // snow, moisture, biome, contact samples/cell
    drift: vec4f,
};
@group(2) @binding(1) var geo_field: texture_2d_array<f32>;
@group(2) @binding(2) var geo_material: texture_2d_array<f32>;
@group(2) @binding(3) var geo_marks: texture_2d<f32>;
@group(2) @binding(4) var geo_sampler: sampler;
@group(2) @binding(5) var<uniform> geo: SurfaceParams;

// The footprint is measured in map cells. The projected pixel remains
// anchored to its TMP even if a fractional camera zoom snaps quad corners.
fn geo_point(input: VertexOutput) -> vec2f {
    let offset = vec2f((input.diamond.x-30.0)/60.0,input.diamond.y/30.0);
    let local = vec2f(offset.y+offset.x,offset.y-offset.x);
    var rise = 0.0;
    switch (input.fx_flags >> 24u) & 31u {
        case 1u: {rise = 2.0*local.x;}
        case 2u: {rise = 2.0*local.y;}
        case 3u: {rise = (1.0-local.x)/1.5;}
        case 4u: {rise = (1.0-local.y)/1.5;}
        default: {}
    }
    return input.map_cell + local + vec2f(0.5*saturate(rise));
}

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
    if kind==0u || kind==5u || (input.fx_flags & 256u)!=0u {return art;}
    // Same water atlas and contact edges as the water pass. Preserve a
    // superset of the pixels that can participate in refraction for any
    // recognition threshold, including at the edge of the explored area.
    let wet_edges=(input.fx_flags>>9u)&15u;
    // Isolated blue pixels of a shore TMP (small ripples and the tips
    // of inset coves) may not be edge-connected in the refraction mask.
    // Keep the authored water colour too, but leave dry sand repaintable.
    if kind==4u && art.b>art.r+0.012 && art.b>=art.g {return art;}
    if wet_edges!=0u {
        let dims_water=textureDimensions(water_material);
        if dims_water.x<=1u {return art;}
        let sample_coord=vec2i(input.uv*vec2f(dims_water));
        let wet_links=u32(round(textureLoad(water_material,sample_coord,0).r*255.0));
        if (wet_links & wet_edges)!=0u {return art;}
    }
    let p=geo_point(input);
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
    let coast=mix(signed.x,(shape.g*255.0-128.0)/32.0,0.89)+cloud*1.10+speck*0.65;
    let beach=1.0-smoothstep(0.2,3.35,coast);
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
    // A noisy, continuous dry bank shared by both shore and ground TMPs.
    // Keep the actual wet sand and foam just short of the water.
    let grains=soil.rgb*0.65+0.35*stone.rgb;
    let sand=select(grains*vec3f(1.24,1.12,0.96)+vec3f(0.09,0.07,0.04),grains*0.86,biome==3u);
    let shelf=saturate(1.0-smoothstep(0.64,2.76,coast+scattered*0.43));
    albedo=mix(albedo,sand,shelf*(1.0-0.91*snow));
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
    } else if kind==4u {
        // Wet pixels already returned via the water atlas. In the fringe
        // retain the hand-drawn foam, without a grass-green rim on basalt.
        let surf=1.0-smoothstep(0.12,1.04,signed.x+0.27*speck);
        let spray=smoothstep(0.00,0.16,art.b-art.r)*saturate(2.1-2.2*luma);
        let damp=mix(albedo,albedo*clamp(0.40+luma*0.77,0.48,0.97),surf);
        albedo=mix(damp,art,spray);
    } else if (input.fx_flags >> 24u)!=0u {
        albedo*=clamp(0.95+0.07*luma,0.93,1.03);
    }
    if kind!=3u && kind!=6u {
        // Fade on both sides of a protected strip before a hard class
        // transition. The closest retained native pixels still meet.
        let native_dist=(edges.a*255.0-128.0)/32.0;
        let edge=smoothstep(0.0,1.14,native_dist+speck*0.50*saturate(native_dist*2.0));
        albedo=mix(art,albedo,edge);
    }

    let relief=shape.r*255.0/128.0;
    let relief_art=select(0.0,0.70*(1.0-background),kind==2u);
    // Snow already uses most of the palette range. Limit only the
    // additional relief gain, before scene lighting and RGB565 conversion.
    // Clipping a whole sunlit ramp to white otherwise exposes tile tints.
    let bright=smoothstep(0.58,0.94,max(albedo.r,max(albedo.g,albedo.b)));
    let soft=mix(relief,1.0,bright*select(0.28,0.94,relief>1.0));
    albedo*=mix(soft,1.0,select(relief_art,0.70,kind==4u));

    let mdims=vec2f(textureDimensions(geo_marks));
    let markp=clamp(p*geo.climate.w,vec2f(0.5),mdims-0.5);
    let tracks=textureSampleLevel(geo_marks,geo_sampler,markp/mdims,0.0);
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
    out.color=vec4f(lit_terrain(input,color),color.a);
    out.depth=depth;
    if camera.pad1>0.5 {out.color=debug_depth_color(depth);}
    return out;
}
