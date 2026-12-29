// The solar frame uses right/near/vertical before isometric projection.
// This is also the basis of the filtered normal stored for point lights.
fn solar_normal()->vec3f {
    let ray=geo.scars.zw;
    return normalize(vec3f(-ray.x,0.8660254+ray.y*0.5,0.5-ray.y*0.8660254));
}
fn solar_axis()->vec2f {
    let r=geo.scars.zw;
    return vec2f(r.x+r.y,r.y-r.x)*0.707107;
}

// Differentiated heights span multiple TMPs, so raised edges occur at
// breaks in grade, not at every new tile in a four-cell ramp. At grazing
// angles local exposure still distinguishes the foot from the ridge.
fn hillside(base:vec3f, rise:vec2f, bend:f32, p:vec2f, kind:u32, snow:f32,
            soil:vec4f, stone:vec4f, warp:vec2f, lod:f32, cliff:f32, paving:f32)->vec3f{
    let steep=length(rise);
    let slope=smoothstep(0.08,0.82,steep);
    let strength=geo.sun.w;
    if strength<=0. || kind==5u || (steep<0.012 && abs(bend)<0.028) {return base;}
    let natural=kind==1u || kind==7u || kind==2u || (paved_kind(kind) && paving<1.);
    let brow=smoothstep(0.065,0.56,-bend);
    let toe=smoothstep(0.065,0.57,bend);
    let edge=saturate(0.56*steep+abs(bend));
    let sun=solar_axis();
    let incidence=dot(sun,rise)/sqrt(0.67+dot(sun,sun));
    let lambert=clamp(incidence*0.53-0.064*steep,-0.40,0.30);
    var col=base;
    if natural && slope>0.018 && cliff<1. {
        // Select the dominant downhill furrows with continuous weights.
        // The two orientations are fixed in map coordinates. Rotating
        // the UV by each local normal would pinch towards the map origin.
        let uv=(p+warp*1.13)*geo.detail.y;
        let furrow=vec2f(0.101,0.277);
        let nx=textureSampleLevel(geo_material,geo_sampler,uv*furrow+geo.drift.xy,1,lod+0.82).a;
        let ny=textureSampleLevel(geo_material,geo_sampler,uv.yx*furrow+geo.drift.xy,1,lod+0.82).a;
        let along_x=rise.x*rise.x/max(0.0001,dot(rise,rise));
        let grit=mix(ny,nx,along_x);
        let ribs=smoothstep(0.23,0.64,grit+0.29*(stone.a-0.5));
        let crop=smoothstep(0.45,0.74,grit+0.37*(soil.a-0.5)+0.12*brow);
        let loam=mix(soil.rgb*vec3f(1.04,1.01,0.94),stone.rgb*vec3f(1.04,0.98,0.89),
                     smoothstep(0.32,0.72,stone.a));
        let wear=slope*(0.14+0.32*crop)*(1.-0.91*snow);
        col=mix(col,loam,wear*strength);
        col*=1.+slope*(ribs-0.52)*0.17*strength*(1.-0.78*snow);
        // Follow two fixed drainage fields, weighted by grade. Using a
        // periodic sawtooth in map axes printed long tile-aligned seams
        // across the pass. Use irregular contour crossings instead.
        let resolved=smoothstep(0.37,1.34,camera.zoom/geo.detail.y);
        let erode=grain_lod()*resolved*geo.finish.z*slope*(1.-snow)*strength;
        if erode>0. {
            let wet=geo.climate.y*geo.scars.y;
            // Rotate the sample domain after stretching it. The gullies
            // follow the slope, but the source lattice no longer puts
            // nearly straight highlights along the TMP diagonals.
            let turn=mat2x2f(vec2f(0.94,-0.342),vec2f(0.342,0.94));
            let pitch=vec2f(0.038,0.104);
            let gx=textureSampleLevel(wind,geo_sampler,turn*(uv*pitch)+geo.drift.xy,1.38);
            let gy=textureSampleLevel(wind,geo_sampler,turn*(uv.yx*pitch)-geo.drift.yx,1.38);
            let across=vec2f(dot(gx.rg-0.5,turn[1]),dot(gy.rg-0.5,turn[1]));
            let tracks=vec2f(gx.b,gy.b)-0.5+0.36*(vec2f(nx,ny)-0.5)+0.13*(soil.a-0.5);
            let width=0.052+0.018*wet+0.012*toe;
            // Approximate a pixel's span in B using the signed RG
            // gradient. The field has 256 texels per repeat, with
            // B / central difference gain = 75 / (2 * 178). Filter the
            // two lips without moving their centres as the camera zooms.
            let span=(0.24*geo.detail.y/max(camera.zoom,1.))*(abs(across)+0.025);
            let coverage=vec2f(width)/(width+1.5*span);
            let sides=abs(tracks);
            let cuts=1.-smoothstep(vec2f(0.003),vec2f(width)+span,sides);
            let lips=1.-smoothstep(vec2f(0.004),vec2f(0.037)+span,abs(sides-width));
            let overhang=sun.yx*inverseSqrt(0.64+dot(sun,sun));
            let tilt=clamp(across*9.,vec2f(-1.),vec2f(1.));
            let wall=clamp(tracks/width,vec2f(-1.),vec2f(1.))*overhang*lips*tilt*coverage;
            let depth_cue=mix(abs(tilt.y),abs(tilt.x),along_x);
            let visible=smoothstep(0.26,0.73,grit+0.24*(stone.a-0.5)+0.13*brow)*(0.37+0.63*depth_cue);
            let groove=mix(cuts.y*coverage.y,cuts.x*coverage.x,along_x);
            let shelf=mix(lips.y*coverage.y,lips.x*coverage.x,along_x);
            let apron=toe*visible*shelf;
            let light=mix(wall.y,wall.x,along_x)*geo.sun.z;
            col*=1.+erode*visible*(0.128*light-(0.134+0.124*wet)*groove);
            col=mix(col,soil.rgb*(1.04-0.32*wet),erode*apron*0.39);
        }
    }
    // The slope always has a readable silhouette, even under overcast
    // light or snow. Preserve existing road markings and vertical TMPs.
    let direct=lambert*(0.48+0.52*geo.sun.z);
    col=mix(col,base,max(cliff,paving));
    let weight=strength*mix(mix(1.,0.61,paving),0.40,cliff);
    let relief=clamp(direct+0.254*brow-0.315*toe-0.033*slope,-0.54,0.43);
    let headroom=vec3f(1.)-smoothstep(vec3f(0.54),vec3f(1.),col);
    let lit=mix(vec3f(1.),headroom,step(0.,relief));
    let color=vec3f(0.035,0.023,0.007)*brow*(1.-snow)
              +vec3f(-0.035,-0.013,0.024)*toe;
    return col*(1.+(lit*relief+color*edge)*weight);
}
