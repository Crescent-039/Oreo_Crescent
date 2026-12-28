// Roots are instances of the existing visible TMP walk. No object, behavior
// tick, draw call per plant, or following-camera RNG in the game world.
@group(2) @binding(10) var plant_book: texture_2d_array<f32>;

fn gale(p:vec2f)->f32{
    let t=geo.drift.z;
    let drift=p.x-p.y;
    let wave=sin(t*2.77-drift*0.172+(p.x+p.y)*0.073);
    let gust=sin(t*4.55-drift*0.21+(p.x+p.y)*0.035);
    let zone=0.7+0.3*sin(drift*0.12-t*1.41);
    return (geo.plants.z*0.021+geo.plants.w*0.014+geo.air.x*zone*0.153)*(wave+0.46*gust);
}

fn planted(idx:u32,instance:Instance,shadow:bool)->VertexOutput{
    let vertex=idx%6u;
    var v=tile_vertex(vertex,instance);
    v.position=vec4f(2.,2.,0.,1.);
    let mask=textureLoad(geo_field,vec2i(v.map_cell),3,0);
    let habitat=u32(round(mask.g*255.));
    let slope=(v.fx_flags>>24u)&31u;
    if habitat==0u || habitat==2u || slope>4u || (instance.fx_flags&256u)!=0u {return v;}
    let seed=geo.drift.xy;
    let p=v.map_cell;
    let n=geo_grain(p+round(seed*300.));
    let k=min(vec3f(0.99999),geo_grain(p.yx+vec2f(201.,345.)+round(seed.yx*141.)));
    let fringe=habitat==3u || habitat==1u;
    let wet=habitat==1u;
    let forest=smoothstep(0.14,0.86,mask.r);
    let adult=geo.plants.x>0. && n.x<forest*0.74 && !wet && slope==0u;
    let bush=!adult && !wet && k.x<(0.15+forest*0.32)*geo.plants.y;
    let weed=!adult && !bush;
    if shadow && weed {return v;}
    let lod=smoothstep(0.30,0.70,camera.zoom);
    let tufts=select(select(0.54,0.46,fringe),0.09+0.96*mask.r,wet);
    if weed && (geo.plants.y==0. || lod==0. || n.z>geo.plants.y*tufts) {return v;}
    var opening=1.;
    if !weed {
        for(var i=0;i<8;i++){
            let base=geo.homes[i].xy;
            let q=abs(p-base);
            if base.x>0. {opening=min(opening,smoothstep(9.,14.,max(q.x,q.y)+n.z*1.5));}
        }
        if k.y>opening {return v;}
    }
    let elevation=f32((instance.fx_flags>>16u)&255u)-128.;
    let conifer=select(0.30,0.06,fringe)+clamp(elevation*0.113,0.,0.44)+select(0.,0.50,geo.climate.z==1.);
    var stamp=floor(k.y*16.);
    if k.z<conifer {stamp+=16.;}
    var width=select(55.,59.,stamp>=16.)+k.x*24.;
    if bush {stamp=32.+min(7.,floor(n.z*8.));width=22.+k.y*23.;}
    if weed {
        stamp=select(40.,56.,n.y>0.71)+floor(k.y*8.);
        if fringe {stamp=48.+floor(k.y*8.);}
        width=select(9.,14.,fringe)+n.y*select(10.,16.,wet);
    }
    let shade=select(0.,1.,shadow);
    let motion=gale(p)*(0.71+0.45*k.z)*select(1.,0.83,stamp>=16. && stamp<32.);
    let at=instance.position-instance.diamond_offset+vec2f(30.,15.);
    let jitter=vec2f(k.x-0.5,n.y-0.5);
    let foot=at+vec2f(29.*(jitter.x-jitter.y),14.*(jitter.x+jitter.y)-select(7.5,0.,slope==0u));
    var corners=array<vec2f,6>(vec2f(0,0),vec2f(1,0),vec2f(0,1),vec2f(0,1),vec2f(1,0),vec2f(1,1));
    let uv=corners[vertex];
    let rel=vec2f(mix(-0.32,1.32,uv.x),uv.y);
    let rise=119./128.-rel.y;
    var delta=vec2f((rel.x-0.5)*width,-rise*width);
    if shadow {delta=vec2f(delta.x*0.86+rise*width*0.52,rise*width*0.285);}
    let pixel=(foot+delta-camera.camera_pos)*camera.zoom;
    let row=foot.y+elevation*15.+select(10.,18.,shadow);
    v.position=vec4f(pixel/camera.screen_size*vec2f(2.,-2.)+vec2f(-1.,1.),
        stored_native_depth(32768+native_z_origin_row(camera.camera_pos.y+camera.native_z_origin_y,camera.native_z_pan)-i32(round(row))),1.);
    v.uv=rel;
    v.diamond=vec2f(30.,15.);
    v.z_adjust=stamp;
    v.canvas_top=max(0.,log2(124./max(0.5,camera.zoom*width))-0.32);
    v.shore_corners=vec4f(motion,n.y,select(1.,lod,weed),shade);
    return v;
}

@vertex
fn vs_crown(@builtin(vertex_index) idx:u32,instance:Instance)->VertexOutput{return planted(idx,instance,false);}
@vertex
fn vs_branch_shadow(@builtin(vertex_index) idx:u32,instance:Instance)->VertexOutput{return planted(idx,instance,true);}

@fragment
fn fs_crown(input:VertexOutput)->@location(0) vec4f{
    if tactical_a_raw_at(input.position.xy)<=5u {discard;}
    let id=input.z_adjust;
    let evergreen=id>=16. && id<32.;
    let tuft=id>=40.;
    let phase=input.shore_corners.y;
    let sway=input.shore_corners.x;
    let h=max(0.,119./128.-input.uv.y);
    let flutter=sin(h*17.+geo.drift.z*7.34+phase*6.28);
    let u=input.uv.x-h*h*sway*(1.+flutter*0.062);
    if u<0.014 || u>0.986 || input.uv.y<0.014 || input.uv.y>0.986 {discard;}
    let origin=vec2f(id-floor(id/8.)*8.,floor(id/8.));
    let level=min(input.canvas_top,3.65);
    // Trilinear filtering uses both adjacent levels. At LOD 4 an entire
    // plant is only eight texels wide: keep both footprints in its cell.
    let margin=vec2f(0.5*exp2(ceil(level))/128.);
    let uv=(origin+clamp(vec2f(u,input.uv.y),margin,1.-margin))/8.;
    let wood=textureSampleLevel(plant_book,geo_sampler,uv,0,level);
    let leaves=textureSampleLevel(plant_book,geo_sampler,uv,1,level);
    let needles=leaves.rgb/max(0.01,leaves.a);
    let bark=wood.rgb/max(0.01,wood.a);
    let frost=geo.climate.x;
    let autumn=geo.sky.z;
    let winter=geo.sky.w;
    let spring=geo.drift.w;
    let fall=saturate(autumn*0.28+winter+0.11*spring);
    let shed=smoothstep(fall-0.23,fall+0.05,needles.g)*(1.-smoothstep(0.81,0.98,winter));
    let cover=select(shed,1.,evergreen||tuft);
    let a=leaves.a*cover;
    var alpha=wood.a*(1.-a)+a;
    let shadow=input.shore_corners.w>0.5;
    if shadow {
        let root=vec2f((input.uv.x-0.5)*7.,(input.uv.y-119./128.)*4.2);
        alpha=max(alpha,(1.-smoothstep(0.,1.,dot(root,root)))*0.91);
    }
    if alpha<0.038 {discard;}
    let faded=select(1.,1.-smoothstep(0.22,0.93,frost),tuft);
    let visibility=faded*input.shore_corners.z*geo.detail.x;
    if shadow {
        return vec4f(0.009,0.012,0.013,alpha*visibility*(0.47-0.14*geo.sky.x));
    }
    let lum=needles.r;
    var green=mix(vec3f(0.19,0.34,0.085),vec3f(0.42,0.57,0.115),phase);
    green=mix(green,vec3f(0.47,0.66,0.18),spring*0.65);
    let copper=mix(vec3f(0.67,0.19,0.036),vec3f(0.87,0.63,0.085),saturate(phase+0.45*needles.g-0.15));
    green=mix(green,copper,saturate(autumn*1.16+winter*0.72));
    if evergreen {
        green=mix(vec3f(0.09,0.245,0.17),vec3f(0.25,0.435,0.20),phase);
        green*=1.-0.13*winter;
    }
    if tuft {
        green=mix(vec3f(0.355,0.49,0.15),vec3f(0.57,0.595,0.23),phase);
        green=mix(green,vec3f(0.58,0.41,0.18),autumn*0.71);
    }
    let light=0.28+1.39*lum+lum*lum*0.22;
    var col=green*light+vec3f(0.08,0.055,0.01)*lum*lum;
    col*=1.-geo.climate.y*0.12;
    if id<16. && phase>0.69 {col=mix(col,vec3f(0.95,0.67,0.63),spring*smoothstep(0.68,0.91,needles.g));}
    var grain=mix(vec3f(0.25,0.18,0.11),vec3f(0.43,0.35,0.28),phase)*(bark.r*1.66);
    if tuft {
        grain=select(vec3f(0.74,0.68,0.35),vec3f(0.35,0.24,0.12),id>=48.);
        if id>=56. {grain=mix(vec3f(0.88,0.64,0.08),vec3f(0.92,0.89,0.76),phase);}
    }
    let snowCol=mix(vec3f(0.53,0.64,0.71),vec3f(0.98,0.99,1.),lum);
    let onTop=smoothstep(0.43,0.96,needles.b+frost*0.56-0.29);
    col=mix(col,snowCol,onTop*frost);
    grain=mix(grain,vec3f(0.82,0.87,0.92),smoothstep(0.18,0.72,bark.b)*frost);
    col=(grain*wood.a*(1.-a)+col*a)/alpha;
    return vec4f(lit_terrain(input,vec4f(saturate(col),1.)),alpha*visibility);
}
