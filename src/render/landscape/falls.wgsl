// A short, immutable strip per sound bank. The feeder, side and curtain
// have different projections. In particular the curtain can rise above
// the receiving TMP. No pixel on an unrelated river searches for a ledge.
struct FallsVertex {
    @builtin(position) position:vec4f,
    @location(0) uv:vec2f,            // across, progress through this piece
    @location(1) point:vec2f,         // physical, unprojected cell
    @location(2) @interpolate(flat) ledge:vec4f, // xy, half width, +x flow
    @location(3) @interpolate(flat) grade:vec4f, // water Z, drop, source, runout
    @location(4) @interpolate(flat) state:vec4f, // discharge, phase, LOD, spray
    @location(5) @interpolate(flat) part:u32,
};

fn falls_world(p:vec2f,h:f32)->vec2f {
    return vec2f(30.*(p.x-p.y),15.*(p.x+p.y+1.-h));
}

// At the top of the cliff the edge meanders around tougher shelves.
// Both sides of a strip evaluate precisely the same join. No time or
// view-dependent noise moves the stone, the waterline or the visibility ray.
fn crest_profile(q:f32, phase:f32)->vec2f {
    let p=q*1.74+phase;
    let bank=sin(p)*0.16+sin(p*2.37+phase)*0.066+cos(q*10.13+phase)*0.041;
    return vec2f(-1.21+bank,0.092*sin(q*3.4-phase)+0.034*cos(p*4.9));
}

@vertex
fn vs_falls(@builtin(vertex_index) idx:u32,
            @location(0) site:vec4f,@location(1) grade:vec4f,
            @location(2) setback:f32)->FallsVertex {
    var v:FallsVertex;
    v.position=vec4f(2.,2.,0.,1.);
    if camera.pad1>0.5 {return v;}
    var corners=array<vec2f,6>(vec2f(0,0),vec2f(1,0),vec2f(0,1),
                               vec2f(0,1),vec2f(1,0),vec2f(1,1));
    var uv=corners[idx%6u];
    let id=idx/6u;
    let quad=max(1u,id)-1u;
    var piece=quad;
    // Twenty-four transverse strips tessellate the feeder and four
    // ballistic spans. Match the draw range in Pipelines::waterfalls.
    let strips=24u;
    if id==1u {
        piece=72u; // runoff precedes the stone and foam
    } else if quad>=2u && quad<2u+5u*strips {
        let band=quad-2u;
        piece=2u+band/strips;
        uv.x=(f32(band%strips)+uv.x)/f32(strips);
    } else if quad>=2u+5u*strips {
        piece=quad-5u*(strips-1u);
    }
    let normal=vec2f(site.w,1.-site.w);
    let tangent=normal.yx;
    let n=geo_grain(floor(site.xy*11.)+floor(geo.drift.xy*97.));
    let t=geo.drift.z;
    let phase=6.283185*n.x;
    // The phase is independent of the varying weather envelope. A thaw
    // swells the stream without jumping its texture forwards in time.
    let pulse=sin(t*1.37+phase)+0.62*sin(t*2.63+phase*1.7);
    let volume=clamp(0.74+0.12*geo.air.x+0.19*geo.air.y+0.13*geo.drift.w
                     -0.23*geo.sky.w+0.082*pulse+0.084*abs(geo.sea.x),0.39,1.18);
    let lod=view_detail();
    let edge=site.z+1.12;
    var q=vec2f(2.*uv.x-1.,uv.y);
    var cross=q.x*edge;
    let crest_edge=crest_profile(select(cross,edge,piece==1u),phase);
    let lip=crest_edge.x;
    var d=0.;
    var lift=0.;
    var offset=vec2f(0.);
    var visibility=1.;
    v.part=piece;
    if piece==0u {
        // Boil and broadening train of surface waves.
        cross=q.x*(site.z+3.18);
        // The measured run includes its first cell, centred at d=0.
        d=mix(-0.89,grade.w-0.5,uv.y);
        q=vec2f(cross,d);
    } else if piece==72u {
        if setback<=0. {return v;}
        // Only these lanes have a continuous, unobstructed low bank.
        cross=q.x*site.z;
        d=mix(-setback-0.44,0.77,uv.y);
        q=vec2f(cross,uv.y);
        visibility=setback+1.21;
        v.part=9u;
    } else if piece==1u || piece==2u {
        // The front side supports the raised feeder, which narrows into
        // a spring. Shared exact positions at the rim avoid a hairline.
        let along=select(uv.x,uv.y,piece==2u);
        d=mix(-grade.z,lip,along);
        lift=mix(grade.y*1.08,grade.y+crest_edge.y,along);
        let rim=1.12+site.z*mix(0.46,1.,along);
        if piece==1u {
            cross=rim;
            lift*=1.-uv.y;
            q=uv;
        } else {
            cross=q.x*rim;
            q=vec2f(cross,along);
        }
    } else if piece<=6u {
        // Ballistic sheet. Progress is flight time, not vertical distance.
        // Tessellation makes its path nearly horizontal at the lip and
        // almost vertical at the foot. Shading uses the same flight clock.
        let u=(f32(piece-3u)+uv.y)*0.25;
        d=mix(lip,0.10,u);
        lift=(grade.y+crest_edge.y)*(1.-u*u);
        q=vec2f(cross,u);
        v.part=3u;
    } else if piece==7u {
        let u=uv.y;
        cross=q.x*(site.z+1.57)+u*u*geo.plants.z*0.69;
        d=0.22+0.29*(1.-u);
        lift=mix(-0.46,(0.79+0.45*grade.y)*volume,u);
        q=vec2f(cross,u);
    } else {
        // Independent, bounded sprays. An instance has no particle queue,
        // and a dimmed or culled drop cannot change another drop's seed.
        let k=f32(piece-8u);
        let keep=saturate((lod*geo.look.y*72.-k)*0.17);
        if keep<=0. {return v;}
        let bead=geo_grain(floor(site.yx*41.)+vec2f(193.,337.)*(k+1.));
        let u=fract(t*(1.41+bead.y*1.67)+bead.x*3.19+phase);
        let launch=(0.34+0.31*grade.y)*volume*(0.28+0.72*bead.z);
        let travel=0.27+1.13*bead.x;
        let drift=(bead.y-0.5)*1.58+geo.plants.z*0.31;
        cross=(bead.x*2.-1.)*site.z*0.93+drift*u;
        d=0.09+travel*u;
        lift=4.*launch*u*(1.-u);
        let vel=normal*travel+tangent*drift;
        let ray=vec2f(30.*(vel.x-vel.y),15.*(vel.x+vel.y-4.*launch*(1.-2.*u)));
        let speed=max(0.01,length(ray));
        let dir=ray/speed;
        let width=0.42+0.61*bead.y;
        q=uv*2.-1.;
        offset=q.x*width*vec2f(-dir.y,dir.x)+q.y*dir*(width+speed*0.018);
        visibility=keep*smoothstep(0.,0.17,u)*(1.-smoothstep(0.68,1.,u))*(0.53+0.41*bead.z);
        v.part=8u;
    }
    // Positive only when the map itself supplies a recessed rock wall.
    // Hit the measured rock, never the walkable low bank in front of it.
    if piece!=0u && v.part!=9u {d-=setback;}
    let point=site.xy+tangent*cross+normal*d;
    let floor_pos=falls_world(point,grade.x);
    let world=floor_pos-vec2f(0.,lift*15.)+offset;
    let pixel=(world-camera.camera_pos)*camera.zoom;
    let row=floor_pos.y+grade.x*15.+16.;
    let origin=native_z_origin_row(camera.camera_pos.y+camera.native_z_origin_y,camera.native_z_pan);
    v.position=vec4f(pixel/camera.screen_size*vec2f(2.,-2.)+vec2f(-1.,1.),
                     stored_native_depth(32768+origin-i32(round(row))),1.);
    v.ledge=site;
    v.grade=grade;
    v.uv=q;
    v.point=point;
    v.state=vec4f(volume,phase,lod,visibility);
    return v;
}

// Scoured joints, wet faces and mossy rock caps share the map's stone
// layer (including a supplied replacement) and the upper bank's weather.
fn spill_rock(p:vec2f,wet:f32,top:f32)->vec3f {
    let bed=sea_tex(p*vec2f(0.089,0.13)+geo.drift.xy,0.46);
    let detail=textureSampleLevel(geo_material,geo_sampler,
        p*vec2f(0.13,0.087)+0.12*bed.gb+geo.drift.yx,2,max(0.,0.47-log2(max(0.13,camera.zoom))));
    let r=p.y*0.82+0.41*p.x+1.14*bed.b+0.41*detail.a;
    let split=abs(fract(r)-0.47);
    let joint=1.-smoothstep(0.012,0.132,split);
    let cap=1.-smoothstep(0.027,0.24,abs(split-0.17));
    let ridge=smoothstep(0.15,0.87,0.63*bed.r+0.28*detail.a+0.59*bed.b-0.36*bed.a);
    let stone=detail.rgb*vec3f(0.855,0.925,0.923)*
        (0.49+ridge*0.43+top*0.22-joint*0.27+cap*0.17)*(1.-0.31*wet);
    let colony=geo.finish.y*smoothstep(0.35,0.82,0.64*bed.b+0.47*bed.a+top*0.31-0.28*wet);
    let moss=mix(vec3f(0.152,0.27,0.118),vec3f(0.33,0.285,0.117),geo.sky.z);
    let dust=geo.climate.x*top*smoothstep(0.21,0.77,bed.b+0.25*detail.a-0.52*wet);
    return mix(mix(stone,moss*(0.49+0.64*ridge),colony),vec3f(0.79,0.84,0.88),dust);
}

// Impact and downstream train are drawn only on the actual wet surface.
// This keeps white water away from a spit, island or far bank even when
// the footprint overlaps it. The motion follows the local signed current.
fn spill_pool(v:FallsVertex)->vec4f {
    let dims=vec2f(textureDimensions(geo_field));
    if any(v.point<vec2f(0.)) || any(v.point>=dims) {discard;}
    let kind=u32(round(textureLoad(geo_field,vec2i(v.point),0,0).a*255.))&7u;
    if kind!=5u && kind!=4u {discard;}
    // The CPU already sounded the whole central run. Only the widening
    // wings can reach into a second channel on the far side of a spit.
    let span=v.ledge.z;
    let d=v.uv.y;
    let tangent=vec2f(1.-v.ledge.w,v.ledge.w);
    if abs(v.uv.x)>=span {
        let root=v.ledge.xy+tangent*clamp(v.uv.x,0.5-span,span-0.5)
            +tangent.yx*clamp(d,0.,v.grade.w-1.);
        if !waterway_clear(root,v.point) {discard;}
    }
    let plane=v.point-v.grade.x*0.5;
    let bank=shore_at(plane);
    let line=swash_line(bank);
    if line>=0. {discard;}
    let flow=river_sample(plane,v.point).xy;
    let power=v.state.x;
    let t=geo.drift.z;
    let aft=max(0.,d);
    let speed=1.48+v.grade.y*0.19;
    let skew=dot(flow,tangent)*min(1.74,aft*aft*0.16);
    let local=vec2f(v.uv.x-skew,d);
    let large=sea_tex(local*vec2f(0.079,0.12)+vec2f(v.state.y,-t*speed*0.067),0.65);
    let small=sea_tex(local*0.22+0.21*(large.rg-0.5)+vec2f(t*0.027,-t*speed*0.163),0.74);
    let flank=abs(local.x)+(large.b-0.5)*0.91+(small.b-0.5)*0.29;
    let radius=length(vec2f(max(0.,flank-span*0.71),d*0.77));
    let distance=radius+0.19*(large.g-0.5)+0.39*(small.b-0.5);
    let mouth=1.-smoothstep(0.19,1.38*power+0.33,distance);
    let path=1.-smoothstep(span*0.47,span+0.56+min(2.1,aft*0.33),flank);
    let fade=(1.-smoothstep(0.54,0.99,aft/(v.grade.w-0.5)))*smoothstep(-0.85,0.08,d);
    let bubbles=smoothstep(0.15,0.75,0.71*large.b+0.64*small.b+0.43*small.g-0.67*small.a);
    let lace=1.-smoothstep(0.035,0.24,abs(fract(distance*0.86-t*speed*0.42+large.b*0.39)-0.5));
    let train=path*(0.18+0.75*lace)*(0.16+0.84*bubbles)*(1.-0.65*saturate(aft/v.grade.w));
    let foam=saturate(0.32*mouth+0.76*bubbles*mouth+train);
    let aerated=mix(river_shallow(),vec3f(0.37,0.72,0.69),0.27+large.b*0.53);
    let surface=mix(aerated,vec3f(0.84,0.951,0.933),foam);
    let alpha=saturate(0.22*path+0.83*mouth+0.86*train)*fade*power;
    return vec4f(surface,saturate(alpha)*smoothstep(0.,0.28,-line));
}

// A common wet lip across the last part of the stream and the leading
// edge of the free sheet. Nearby slots feed thin fingers of falling water.
// Seeding only from the ledge keeps the dry islands still as the flow rises.
fn spill_slots(q:f32, phase:f32)->f32 {
    // Broad gullies feed a few strong jets. Both sides of the lip
    // split into finer strands along identical stationary seams.
    let bend=q+0.21*sin(q*2.42+phase)+0.052*cos(q*6.77-phase*1.6);
    let gully=sin(bend*3.49+phase*3.1)+0.43*cos(bend*1.74-phase);
    let seam=0.62*sin(q*6.17-phase)+0.35*cos(q*13.3-phase*2.4);
    return smoothstep(-0.85,0.27,gully+seam+0.4);
}
fn spill_crest(q:f32, half:f32, phase:f32, volume:f32, t:f32, slot:f32)->vec3f {
    let face=sea_tex(vec2f(phase+q*0.43,phase-0.22*t),0.63);
    let stone=spill_rock(vec2f(q+phase,0.),0.74,0.58);
    let edge=abs(q)+0.16*sin(phase-q*4.21)+0.17*(face.b-0.5);
    let channel=1.-smoothstep(half*(0.68+0.14*volume),half*(0.96+0.10*volume),edge);
    let pearly=smoothstep(0.05,0.85,0.92*face.b+0.28*face.r-0.64*face.a);
    let water=mix(river_channel(),vec3f(0.85,0.955,0.95),0.17+0.68*pearly+0.122*volume);
    return mix(stone,water,channel*(0.13+0.87*slot));
}

fn spill_source(v:FallsVertex)->vec4f {
    let s=v.uv.y;
    let q=v.uv.x;
    let half=v.ledge.z;
    let t=geo.drift.z;
    let volume=v.state.x;
    let phase=v.state.y;
    let span=v.grade.z-1.21;
    let p=vec2f(q,(s-1.)*span);
    let n=sea_tex(p*vec2f(0.17,0.218)+phase,0.46);
    let side_step=(1.-s)*(0.43*sin(4.21*s+phase)+half*0.23*cos(2.8*s+phase*1.83));
    let center=q+side_step+0.28*(n.b-0.5);
    let axis=vec2f(center,p.y*0.84);
    let rush=sea_tex(axis*vec2f(0.19,0.24)+vec2f(phase,-0.32*t),0.43);
    let churn=sea_tex(vec2f(center+0.38*rush.b,p.y)*0.46+vec2f(phase,-0.52*t)+n.gr*0.119,0.83);
    let width=half*(0.179+0.72*s*s)*(0.76+0.24*volume);
    let slot=spill_slots(q,phase);
    let bank=abs(center)+0.22*sin(q*2.36-phase)+0.54*(n.a-0.36)+0.15*(n.g-0.5);
    let depth=width-bank;
    let wet=smoothstep(-0.24,0.12,depth);
    let moss=smoothstep(0.04,0.57,-depth);
    let rocks=spill_rock(p+vec2f(phase,0.),0.21+0.63*wet,0.42+moss*0.58);
    let white=smoothstep(0.36,0.8,rush.b*0.49+0.38*churn.b+0.26*rush.r+0.35*churn.g-0.6*rush.a);
    let lip=smoothstep(0.75,0.99,s);
    let stream=mix(river_channel(),river_shallow(),saturate(0.21+0.33*rush.b+0.29*n.g-0.32*n.a));
    let shallows=1.-smoothstep(0.,0.47,depth);
    let water=mix(stream,vec3f(0.75,0.902,0.912),white*(0.33+0.21*shallows+0.35*lip)+0.059*lip);
    let bed=mix(rocks,water,wet*(0.79+0.21*churn.b)*(1.-lip*(1.-slot)));
    let rim=half*mix(0.46,1.,s)+1.12;
    let side=1.-smoothstep(rim-0.89,rim-0.01,abs(q)+0.37*(n.b-0.5));
    let spring=smoothstep(0.012,0.33,s+0.16*(n.b-0.45)-0.16*abs(q)/rim);
    let crest=spill_crest(q,half,phase,volume,t,slot);
    let seal=smoothstep(0.864,1.,s);
    return vec4f(mix(bed,crest,seal),spring*side);
}

fn spill_sheet(v:FallsVertex)->vec4f {
    let q=v.uv.x;
    let u=v.uv.y;
    let t=geo.drift.z;
    let half=v.ledge.z;
    let head=v.grade.y;
    let speed=1.92*inverseSqrt(head);
    let phase=v.state.y;
    let volume=v.state.x;
    let fixed=sea_tex(vec2f(q*0.118+phase,phase+0.038*u),0.15);
    let flow=u-speed*t;
    let jet_line=q+0.038*sin(q*5.69+phase)*u+0.13*u*u*(fixed.r-0.46);
    let yarn=sea_tex(vec2f(jet_line*0.23+phase+0.048*fixed.b,0.151*flow),0.24);
    let strands=sea_tex(vec2f(jet_line*0.51+0.096*yarn.b+phase,0.29*flow),0.32);
    let edge=abs(q+0.25*(fixed.r-0.5)+0.31*(yarn.b-0.5)*(0.35+u));
    let width=half*(0.797+0.13*volume-0.094*sin(3.14*u));
    let spill=1.-smoothstep(width-0.28,width+0.17,edge+0.37*(fixed.b-0.5));
    let slot=spill_slots(jet_line,phase);
    let split=0.58*fixed.b+0.38*fixed.g-0.49*fixed.a+0.47*yarn.b+0.16*(volume-0.76);
    let lanes=smoothstep(0.23,0.58,split);
    let tear=smoothstep(0.16,0.73,0.73*strands.b+0.39*strands.r+0.29*yarn.g-0.47*strands.a);
    let foot=smoothstep(0.61,1.,u);
    let curtain=mix(0.14,1.,slot)+0.16*foot;
    let skin=spill*mix(0.75,1.,u)*saturate((0.21+0.72*lanes+0.31*tear)*curtain+0.08*tear);
    let mist=smoothstep(0.64,0.99,u+0.14*(yarn.b-0.54));
    let white=saturate(0.15+0.31*lanes+0.32*tear+0.33*mist+0.27*(yarn.g-0.5)
                       +v.state.z*0.21*(strands.r-0.5));
    let jet=mix(vec3f(0.124,0.329,0.37),vec3f(0.89,0.963,0.965),white);
    let frost=geo.sky.w*(1.-smoothstep(0.12,0.76,lanes))*(1.-foot);
    let veil=mix(jet,vec3f(0.66,0.82,0.87),frost*0.67);
    let bed=spill_rock(vec2f(q+phase,head*u*u),0.35+0.64*spill*curtain,0.15+0.31*(1.-u));
    let erosion=abs(q)+0.32*(fixed.b-0.5)+0.20*sin(phase+3.4*q+u*3.1);
    let border=1.-smoothstep(half+0.19,half+1.08,erosion);
    let toe=1.-smoothstep(0.83,1.,u+0.11*(fixed.a-0.5));
    let crest=spill_crest(q,half,phase,volume,t,slot);
    let wet=mix(crest,mix(bed,veil,skin),smoothstep(0.,0.268,u));
    let fringes=1.-smoothstep(0.81,0.994,u+0.14*(strands.r-0.49));
    return vec4f(wet,max(spill*fringes,border*toe));
}

// Low water races over the footing before joining the river. Unlike
// the airborne sheet it follows the flat bank, so a foot on this plane
// never appears to stand midway up the falls.
fn spill_runout(v:FallsVertex)->vec4f {
    let q=v.uv.x;
    let s=v.uv.y;
    let half=v.ledge.z;
    let t=geo.drift.z;
    let phase=v.state.y;
    let power=v.state.x;
    let path=vec2f(q+(0.23*sin(s*4.9+phase)+0.21*cos(6.3*s-phase))*s,s*v.state.w);
    let fixed=sea_tex(path*0.214+phase,0.31);
    let waves=sea_tex(path*vec2f(0.19,0.18)+0.14*fixed.rb+vec2f(phase,-0.33*t),0.37);
    let grain=sea_tex((path+waves.rg*0.31)*vec2f(0.47,0.41)+vec2f(0.019*t,-0.73*t),0.74);
    let width=half*(0.85-0.22*sin(2.84*s)+0.14*power);
    let bank=width-abs(path.x)-0.57*(fixed.b-0.54)-0.19*(waves.g-0.5);
    let stream=smoothstep(-0.38,0.12,bank);
    let rocks=spill_rock(path+phase,0.9,0.37);
    let rapid=1.-smoothstep(0.04,0.7,s);
    let bubbles=smoothstep(0.17,0.91,0.73*waves.b+0.45*grain.b+0.31*grain.r-0.53*waves.a);
    let teal=mix(river_channel(),river_shallow(),0.49+0.39*waves.b);
    let water=mix(teal,vec3f(0.85,0.960,0.96),
        saturate(0.24*rapid+(0.61+0.38*rapid)*bubbles+0.13*(grain.g-0.5)));
    let foam=1.-smoothstep(0.71,1.,s+0.16*(grain.b-0.52));
    let side=smoothstep(-0.86,-0.17,bank);
    // The bank between the rocky toe and the pool is traversable.
    // Let vehicles cross a shallow, stony ford. Neither the cobbles
    // nor the channels under the turbulent surface move with the foam.
    let from_toe=path.y-0.44;
    let to_pool=v.state.w-0.77-path.y;
    let shelf=smoothstep(0.02,0.46,from_toe)*smoothstep(0.17,0.96,to_pool);
    let shoal=smoothstep(0.14,0.72,0.51*fixed.a+0.48*fixed.r+0.22*fixed.g
        +0.36*(1.-spill_slots(path.x,phase))-0.22*fixed.b-0.25*(power-0.79));
    let exposure=shelf*(0.29+0.71*shoal);
    let gravel=mix(rocks,vec3f(0.53,0.50,0.39),0.24+0.31*fixed.g);
    let bed=talus_chips(rocks*1.14,v.point*0.37+phase,gravel,0.81,exposure);
    let chips=talus_chips(bed,v.point,gravel*1.26,0.58,exposure*v.state.z);
    let rill=stream*(1.-exposure*(0.69+0.22*shoal-0.12*grain.b));
    let wet=mix(chips,water,rill);
    // Fade inside the surveyed footprint, before the warped stream
    // can reach the road or protected tile in either neighbouring lane.
    let edge=smoothstep(0.,0.31,half-abs(q));
    return vec4f(wet,foam*side*edge*smoothstep(0.0,0.085,s));
}

fn spill_mist(v:FallsVertex)->vec4f {
    let q=v.uv.x;
    let u=v.uv.y;
    let t=geo.drift.z;
    let half=v.ledge.z;
    let p=vec2f(q*0.093-v.state.y-t*geo.plants.z*0.029,u*0.138-t*0.093);
    let billow=sea_tex(p,0.71);
    let plume=sea_tex(p*2.19+0.16*billow.rg+vec2f(0.061,-0.07)*t,0.76);
    let a=0.61*billow.b+0.46*plume.b-0.23*plume.a;
    let fan=1.-smoothstep(half*0.41,half+1.51,abs(q)+0.42*(billow.g-0.5));
    let haze=(1.-smoothstep(0.18,0.98,u+0.31*(0.5-a)))*smoothstep(0.,0.21,u);
    let fringe=smoothstep(0.12,0.68,a+0.46*(0.47-u));
    let mix_air=fan*haze*fringe*v.state.x;
    let tint=mix(vec3f(0.54,0.785,0.78),vec3f(0.92,0.977,0.99),saturate(0.21+a+u*0.35));
    return vec4f(tint,saturate(mix_air*0.86));
}

// An authored cliff and its sheet can still be in frame when the pool
// slips off the bottom or a side. A real A texel always wins, including
// a fogged one. Never admit an on-screen hole in the visibility texture.
fn spill_visible(v:FallsVertex)->bool {
    if tactical_a_source.enabled==0u {return true;}
    let pixel=v.position.xy;
    if !splash_visible(pixel) {return false;}
    // Interpolate the physical point first. Clamping at the two ends of
    // a broad pool, mist or runout quad pulls both wings towards its middle.
    let tangent=vec2f(1.-v.ledge.w,v.ledge.w);
    let lateral=dot(v.point-v.ledge.xy,tangent);
    let span=v.ledge.z-0.5;
    let root=v.ledge.xy+tangent*clamp(lateral,-span,span);
    let anchor=(falls_world(root,v.grade.x)-camera.camera_pos)*camera.zoom;
    let origin=vec2i(floor(block_world(anchor)+camera.camera_pos-tactical_a_source.origin));
    if all(origin>=vec2i(0)) && all(origin<vec2i(textureDimensions(tactical_a))) {
        return tactical_a_raw_at(anchor)>=127u;
    }
    // Water contacts, the train, mist and airborne drops still need
    // direct sight of their source. Only the fixed bank can be clipped.
    let screen=camera.screen_size;
    if v.part==0u || v.part>=7u || (all(anchor>=vec2f(0.)) && all(anchor<screen)) {
        return false;
    }
    // Require both the nearest edge texel and the last visible pixel
    // along the actual fragment-to-pool ray. Both checks reject outside-A.
    let lo=vec2f(0.5);
    let hi=screen-lo;
    if !splash_visible(clamp(anchor,lo,hi)) {return false;}
    let ray=anchor-pixel;
    let edge=select(pixel,screen-pixel,ray>vec2f(0.));
    let limit=edge/max(abs(ray),vec2f(0.0001));
    let last=clamp(pixel+ray*min(limit.x,limit.y),lo,hi);
    return splash_visible(last);
}

@fragment
fn fs_falls(v:FallsVertex)->@location(0) vec4f {
    if !spill_visible(v) {discard;}
    var rgba=vec4f(0.);
    if v.part==0u {
        rgba=spill_pool(v);
    } else if v.part==1u {
        let p=vec2f(v.uv.x*v.grade.z,v.uv.y*v.grade.y);
        let rock=spill_rock(p+v.state.y,0.38+0.47*v.uv.y,0.23);
        let fade=smoothstep(0.03,0.46,v.uv.x-0.21*v.uv.y);
        let toe=1.-smoothstep(0.51,0.95,v.uv.y);
        // Soften the return wall into the original shoulder. A thin
        // side seen nearly edge-on would otherwise be a dark triangle.
        let notch=sea_tex(p*0.27+v.state.y,0.71);
        let root=smoothstep(0.21,0.84,v.uv.x+0.41*notch.b-0.25*v.uv.y);
        rgba=vec4f(rock*0.91,0.80*fade*toe*root);
    } else if v.part==2u {
        rgba=spill_source(v);
    } else if v.part==3u {
        rgba=spill_sheet(v);
    } else if v.part==7u {
        rgba=spill_mist(v);
    } else if v.part==9u {
        rgba=spill_runout(v);
    } else {
        rgba=vec4f(0.91,0.97,0.99,v.state.w*(1.-smoothstep(0.12,1.,dot(v.uv,v.uv))));
    }
    let daylight=0.88+0.12*geo.sun.z;
    return vec4f(srgb_decode(saturate(rgba.rgb*daylight*valley_light(v.point))),rgba.a*geo.detail.x);
}
