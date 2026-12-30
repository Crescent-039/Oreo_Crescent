// Oreo landforms. Input coordinates are the projected TMP plane, not
// framebuffer pixels. L0 covers the original ground at native magnification.
// This file can be changed between matches. No simulations sample its output.

fn lf_tex(uv:vec2f, layer:i32, lod:f32) -> vec4f {
    return textureSampleLevel(geo_material,geo_sampler,uv,i32(geo.strata.z)+(layer-4),max(0.0,lod));
}

fn lf_turn(p:vec2f) -> vec2f {
    return vec2f(0.8*p.x-0.6*p.y, 0.6*p.x+0.8*p.y);
}

// Three spectral bands control drainage basins, exposed rock and fine
// material transitions. None of these changes when the camera moves.
struct LandPlot {
    px: vec2f,     // projected native pixels
    mass: vec4f,   // long wavelength cover
    grit: vec4f,   // stone and soil
    chip: vec4f,   // stratification noise
    wall: vec4f,   // top-to-foot, width, orientation, validity
    grade: vec4f,  // map gradients, curvature, sun occlusion
    hydro: vec4f,  // worn ramp, drainage, prominence, basin enclosure
    joint: vec4f,  // relief, height, fissure distance and plate tint
};

fn lf_wall(uv:vec2f) -> vec4f {
    let profile=textureSampleLevel(geo_field,geo_sampler,uv,i32(geo.strata.y)+2,0.);
    let f=255.*profile.rgb/max(0.001,profile.a);
    let span=max(f.y/16.,0.25);
    return vec4f((f.x-128.)*8./(127.*span)+0.5,span,clamp((f.z-128.)/127.,-1.,1.),smoothstep(0.01,0.74,profile.a));
}

fn lf_plot(s:GeoSample) -> LandPlot {
    let scale=geo.detail.y;
    let shift=geo.drift.xy;
    let offset=shift*0.5;
    let terrain=textureSampleLevel(geo_field,geo_sampler,s.field_uv,i32(geo.strata.y)+0,0.);
    let hydro=textureSampleLevel(geo_field,geo_sampler,s.field_uv,i32(geo.strata.y)+1,0.);
    let wall=lf_wall(s.field_uv);
    let slope=vec4f((terrain.rgb*255.-128.)/127.,terrain.a);
    let w=s.world;
    let px=vec2f((w.x-w.y)*30.,(w.x+w.y)*15.);
    let mass=lf_tex(w/58.+shift,4,0.);
    let bend=(mass.yx-0.5)*1.6*geo.detail.z;
    let grit=lf_tex((lf_turn(w)+bend)/18.71-offset,4,0.);
    let chip=lf_tex((w+0.17*(grit.ba-0.5))*scale/5.8+shift,4,s.lod+0.50);
    let joint=lf_tex((lf_turn(w)+bend*0.78+(grit.yx-0.5)*0.37)*scale/13.87-shift,5,s.lod);
    let flow=vec4f(hydro.rg,(hydro.b*255.-128.)/127.,hydro.a);
    return LandPlot(px,mass,grit,chip,wall,slope,flow,joint);
}

// Premultiplied coverage and shading of individual chipped stones. The
// projection here is flatter than that of joints on an upright cliff.
fn lf_scree(base:vec3f, uv:vec2f, lith:vec3f, weight:f32, dust:f32, lod:f32) -> vec3f {
    let a=lf_tex(uv,6,lod);
    let v=a.xy/max(0.004,a.z);
    let cap=smoothstep(0.88,1.17,v.y+0.64*dust);
    let sun=v.x*1.93;
    let rock=mix(lith,vec3f(0.88,0.938,0.99),cap);
    let under=base*(1.-a.a*weight*0.68);
    return mix(under,rock*min(sun,1.44-0.46*cap),a.z*weight);
}

// A broken windward slope and a short, steep slip face. The secondary
// ripples follow the same bending field but disappear on stone.
fn lf_dunes(p:LandPlot, dry:f32) -> vec3f {
    let dune_uv=p.px*geo.detail.y;
    let phase=dot(dune_uv,vec2f(0.0038,0.0084))+1.42*p.mass.x+0.58*p.mass.y
        +0.127*p.grit.x+0.054*p.grit.w;
    let dist=fract(phase);
    let power=smoothstep(0.28,0.84,0.61*p.mass.w+0.82*p.mass.x-0.356*p.mass.z-0.23*p.hydro.g);
    let ridge=smoothstep(0.,0.68,dist)*(1.-smoothstep(0.708,0.986,dist));
    let slip=smoothstep(0.668,0.72,dist)*(1.-smoothstep(0.765,0.991,dist));
    let tip=smoothstep(0.50,0.663,dist)*(1.-smoothstep(0.661,0.692,dist));
    let phase2=dot(dune_uv,vec2f(-0.027,0.164))+3.4*p.grit.x+1.17*p.grit.w+0.38*p.chip.x;
    let ripple=sin(phase2*6.28318)+0.33*sin(phase2*12.56636);
    let response=0.175*ridge-0.33*slip+0.09*tip;
    let wind=0.049*ripple*(0.32+0.61*(1.-slip));
    let light=1.+power*response+wind*(0.45+0.58*power);
    return mix(vec3f(0.68,0.389,0.225),vec3f(0.96,0.762,0.476),dry)*(light+0.08*(p.chip.y-0.5))
         +vec3f(-0.04,-0.01,0.038)*power*slip;
}

// Mottled mats of herbaceous cover. Separate brightness and alpha retain
// the spacing of the blades under mip filtering. Dormant in snow/wet sand.
fn lf_turf(base:vec3f,p:LandPlot,s:GeoSample,amount:f32) -> vec3f {
    let uv=(p.px+vec2f(64.,38.)*(p.mass.xy-0.5))*geo.detail.y/vec2f(504.,447.)+geo.drift.xy;
    let a=lf_tex(uv,7,s.lod+0.08);
    let t=a.r/max(a.g,0.004);
    let tint=mix(vec3f(0.172,0.249,0.085),vec3f(0.764,0.778,0.345),saturate((t-0.12)*1.17));
    let flower=select(vec3f(0.97,0.764,0.246),vec3f(0.95,0.919,0.813),p.grit.x<0.46);
    let cluster=smoothstep(0.20,0.61,p.mass.z*0.69+p.grit.b*0.45+p.chip.w*0.25);
    let under=base*(1.-0.58*amount*a.a);
    return mix(mix(under,tint,a.g*amount),flower,a.b*amount*cluster);
}

// Colour and shape of detached material. Blue ice and iron-rich sandstone
// use different inclusions even under identical ground cover.
fn lf_lithology(rock:u32, p:LandPlot) -> vec3f {
    let w=saturate(p.joint.a*0.43+p.mass.y*0.35+p.grit.g*0.22);
    switch rock {
        case 1u: {return mix(vec3f(0.43,0.198,0.109),vec3f(0.955,0.66,0.40),w);}
        case 2u: {return mix(vec3f(0.151,0.365,0.47),vec3f(0.641,0.796,0.896),w);}
        case 3u: {return mix(vec3f(0.103,0.096,0.112),vec3f(0.338,0.315,0.317),w);}
        default: {return mix(vec3f(0.306,0.31,0.30),vec3f(0.656,0.599,0.482),w);}
    }
}

// A cut face follows the fall of the ground. Interpolate height along
// the face so that horizontal seams run continuously around a bend.
fn lf_cut(s:GeoSample,p:LandPlot,base:vec3f,rock:u32,stone:vec3f,mantle:f32) -> vec3f {
    let span=p.wall.y;
    let side=p.wall.z;
    let t=p.wall.x;
    let shift=geo.drift.xy;
    let grain=s.stone.b-dot(s.stone.rb,vec2f(0.22,0.65));
    let jag=(p.chip.a-0.5)*0.048+(p.grit.g-0.5)*0.193+(p.mass.w-0.5)*0.184;
    let push=p.wall.w;
    let h=t+jag;
    let band=span*h;
    let along=p.px.x/32.;
    let phase=along*0.04+p.mass.y;
    let cut=vec2f(along*0.071,0.113*band+0.013*sin(phase*7.))+shift;
    let plates=lf_tex(cut+0.013*(p.grit.gb-0.5),5,s.lod-0.25);
    let chips=lf_tex(cut*2.83+vec2f(0.013*p.chip.x,0.023*p.grit.x),5,s.lod+0.6);
    let luma=dot(s.art,vec3f(0.28,0.57,0.15));
    let raw=clamp((luma-0.386)*1.51,-0.50,0.58);
    let ledge=plates.r*1.0+chips.r*0.39-0.704+0.28*(p.chip.y-0.5)+grain*0.29;
    let softgap=1.-smoothstep(0.03,0.31,plates.b);
    let facing=0.88-0.137*side;
    let seam=band*2.7+0.194*sin(phase*6.)+0.086*p.chip.g;
    let weak=1.-smoothstep(0.013,0.083,abs(fract(seam)-0.5));
    var chip_color=stone;
    var light=1.+raw*0.83+ledge*0.81-0.18*softgap;
    if rock==1u {
        // Iron beds and occasional narrow layers of light sandstone.
        let u=band*1.82+0.203*sin(phase*5.7)+0.16*p.grit.x;
        let strata=sin(u*6.283)+0.37*sin(u*14.17)+0.24*sin(u*32.15);
        let sep=smoothstep(0.61,1.06,strata);
        let pale=1.-smoothstep(0.,0.081,abs(fract(0.51*u+0.12)-0.5));
        let red=mix(vec3f(0.543,0.25,0.143),vec3f(0.898,0.594,0.334),
            saturate(0.43+0.31*strata+(p.grit.a-0.5)*0.497));
        chip_color=mix(mix(red,stone,0.21),vec3f(0.96,0.776,0.514),pale*0.81);
        light=1.+raw*0.55+ledge*0.685+0.12*sep-0.29*weak-0.13*softgap;
    } else if rock==2u {
        // Narrow clefts are deep blue, with bright compression bands and
        // translucent upturned facets immediately below the firn.
        let uv=vec2f(along*0.132+0.004*band,0.041*band)+shift;
        let prism=lf_tex(uv+vec2f((p.grit.x-0.5)*0.007,0.),5,s.lod);
        let split=1.-smoothstep(0.022,0.196,prism.b);
        let ice=saturate(0.91-h*0.82+0.23*(plates.a-0.5)+0.21*(prism.a-0.5));
        chip_color=mix(vec3f(0.066,0.292,0.433),vec3f(0.684,0.914,0.995),ice);
        chip_color=mix(chip_color,vec3f(0.061,0.171,0.326),split*0.72);
        chip_color+=vec3f(0.239,0.216,0.18)*smoothstep(0.69,0.87,prism.r)+vec3f(0.12)*weak;
        light=1.12+raw*0.34+0.34*ledge+0.74*(prism.r-0.5);
    } else if rock==3u {
        // Columnar cooling joints. Each prismatic column has its own crown
        // and missing pieces near the base. Hot vents break through locally.
        let u=along*1.84+0.97*(p.mass.x-0.5)+0.24*(p.grit.x-0.5)+0.058*band+0.048*ledge;
        let row=floor(shift.x*167.);
        let a=floor(u);
        let joint0=a+0.71*(geo_grain(vec2f(a,row)).r-0.5);
        let joint1=a+1.+0.71*(geo_grain(vec2f(a+1.,row)).r-0.5);
        let idx=select(select(a,a+1.,u>joint1),a-1.,u<joint0);
        let col=geo_grain(vec2f(idx,row));
        let low=idx+0.71*(col.r-0.5);
        let high=idx+1.+0.71*(geo_grain(vec2f(idx+1.,row)).r-0.5);
        let f=saturate((u-low)/(high-low));
        let joint=1.-smoothstep(0.004,0.096,min(u-low,high-u));
        let width=0.17+col.b*0.38;
        let prism=1.33-0.49*smoothstep(width-0.03,width+0.045,f)-0.19*smoothstep(0.68,0.75,f);
        let cap=h-(0.08+col.g*0.25-abs(f-0.47)*0.089);
        let rise=smoothstep(-0.01,0.036,cap);
        let breaks=1.-smoothstep(0.51,0.86,h+col.b*0.23-plates.g*0.27);
        let vent=select(0.,smoothstep(0.54,0.83,p.mass.b*0.44+p.grit.g*0.42+0.43*col.r),geo.climate.z==3.);
        let heat=vent*smoothstep(0.21,0.95,h)*joint;
        let core=prism*(1.-0.71*joint)*(0.85+col.y*0.46)+0.66*ledge+raw*0.49-0.29*softgap;
        light=mix(light,core,rise*breaks*0.93)+0.21*(1.-smoothstep(0.028,0.058,abs(cap)));
        chip_color=stone*1.02+vec3f(1.71,0.24,0.012)*heat;
        chip_color+=vec3f(0.34,0.049,0.007)*vent*saturate(h*h);
    } else {
        // Jointed granite and a darker, slightly green seam of moss.
        let moss=smoothstep(0.57,0.81,p.grit.b*0.48+p.chip.x*0.48+0.29*(p.grit.g-0.5)+0.13*p.hydro.g);
        chip_color=mix(stone,stone*vec3f(0.722,0.86,0.55),moss*(1.-mantle)*0.89);
        light+=0.12*(plates.a-0.5)-0.12*weak;
    }
    let near_lip=smoothstep(0.16,0.277,h)*(1.-smoothstep(0.27,0.38,h));
    let foot=smoothstep(0.56,1.13,h);
    let shadow=(1.-foot*0.314-0.224*near_lip)*facing;
    var wall=chip_color*clamp(light*shadow,0.16,1.59)+vec3f(0.013,0.019,0.028);
    let bench=smoothstep(0.50,0.826,plates.r*0.57+chips.r*0.6+0.14*p.chip.y);
    let lip=h+0.077*(plates.a-0.5)-0.048*bench;
    let strata=smoothstep(0.14,0.258,lip)*(1.-smoothstep(0.91,1.08,lip));
    let trim=smoothstep(0.10,0.187,lip)*(1.-smoothstep(0.21,0.305,lip));
    let snowline=mantle*(0.12+0.26*bench)+0.02;
    let cap=saturate(1.-smoothstep(snowline-0.048,snowline+0.056,lip)+0.58*bench*bench);
    let frost=vec3f(0.722,0.827,0.91)+vec3f(0.156)*bench;
    wall=mix(wall,frost,cap*mantle);
    let caprock=mix(stone*clamp(1.18+ledge+raw*0.51,0.49,1.51),frost,0.90*mantle);
    // Back slopes are largely hidden in isometric projection. Native TMP
    // luminance preserves the thin skyline and distinguishes ramp caps.
    let rear=stone*clamp(0.87+raw*1.32+ledge*0.57,0.19,1.42);
    let back=mix(rear,frost,mantle*smoothstep(0.29,0.68,luma+0.19*ledge));
    // Desert ramp-cap templates contain opaque ochre ground. A green
    // chroma test would leave hard diamonds all around the foot.
    let pigment=max(s.cover.w,smoothstep(0.458,0.779,luma));
    let oldrock=(1.-pigment)*smoothstep(0.32,0.92,s.terrain.b+0.28*(p.chip.w-0.5));
    let apron=mix(base,back,oldrock*(1.-0.7*push)*(1.-0.76*p.hydro.x)*0.82);
    let toe=mix(apron,caprock,trim*push*0.98);
    var face=mix(toe,wall,strata*push);
    if rock==0u && (geo.climate.z==0. || geo.climate.z==4.) {
        // A rooted mat overhangs the loamy horizon. Broken strips expose
        // the rock below. Keep a continuous passage through either gate.
        let soil=lf_tex(vec2f(along*0.11,band*0.047)+shift,4,s.lod+0.18);
        let fringe=lip-0.14*(soil.g-0.5)-0.07*(p.chip.y-0.5)-0.043*softgap;
        let backing=push*(1.-mantle)*(1.-p.hydro.r)*smoothstep(0.122,0.688,0.56*soil.r+0.5*p.mass.b);
        let root=smoothstep(0.107,0.223,fringe)*(1.-smoothstep(0.24,0.336,fringe));
        let capsoil=vec3f(0.302,0.215,0.141)*(0.72+0.54*soil.r+0.53*ledge+raw*0.31);
        face=mix(face,capsoil,backing*0.653*root);
        let rim=smoothstep(0.059,0.129,fringe)*(1.-smoothstep(0.182,0.221,fringe));
        let clump=smoothstep(0.23,0.66,0.47*p.grit.r+0.53*soil.y+0.33*(p.mass.b-0.5));
        let sod=mix(base,vec3f(0.312,0.391,0.153),0.59)*(1.02+0.46*ledge+0.41*(soil.g-0.5));
        face=mix(face,sod,backing*rim*clump);
    }
    return face;
}

// Deep, dry catchments collect a lens of cooling lava. The broken plates
// sit still at the margin and drift along broad convection cells inside.
fn lf_basin(w:vec2f,hydro:vec4f,bed:vec4f,coast:f32,snowpack:f32) -> vec4f {
    if hydro.w<0.54 || coast<1.85 {return vec4f(0.);}
    let low=1.-smoothstep(0.033,0.53,bed.g);
    let safe=(1.-smoothstep(0.007,0.33,hydro.r))*smoothstep(1.85,3.46,coast);
    let pressure=smoothstep(0.642,0.953,hydro.w-0.12*(hydro.b-0.34)+0.05*hydro.g);
    let weight=pressure*low*safe;
    if weight<0.004 {return vec4f(0.);}
    let seed=geo.drift.xy;
    let lod=max(0.,log2(1./max(0.1,camera.zoom)));
    let lava=lf_turn(w);
    let m=lf_tex(lava/41.113+seed,4,lod);
    let v=lf_tex(w/11.04-seed,4,lod+0.41);
    let arc=0.062*(m.xy-0.5)+0.011*(v.bg-0.5);
    let clock=geo.drift.z;
    let eddy=vec2f(sin(clock*0.379+4.28*m.r),cos(clock*0.274+4.28*m.g));
    let t=lf_tex(lava/10.78+arc+seed+vec2f(-0.019,0.017)*clock,4,lod+0.58);
    let axis=(lava/22.35+seed.yx)+arc+0.0027*eddy+0.0015*(t.xy-0.5);
    let glass=lf_tex(axis,5,lod);
    let fine=lf_tex(1.817*axis+seed+0.0024*t.ba,5,0.48+lod);
    let stretch=0.451*(m.g-0.5)+0.136*(v.r-0.5)+0.156*(t.y-0.5);
    let face=glass.b+0.23*(fine.a-0.5)+0.19*(t.z-0.5);
    let joint=min(face,fine.b+0.194+0.37*(m.x-0.5));
    let film=smoothstep(0.019,0.164,joint-stretch);
    let border=smoothstep(0.22,0.76,weight+0.39*(v.b-0.5)+0.733*(m.g-0.5)+0.29*(m.x-0.5));
    let plume=smoothstep(0.23,0.82,t.x*0.42+0.34*m.a+0.38*t.b-0.51*joint);
    let coal=vec3f(0.193,0.155,0.174)*(0.12+0.393*v.x+0.867*glass.r+0.48*fine.r);
    let radiance=mix(vec3f(0.704,0.068,0.003),vec3f(1.,0.389,0.013),smoothstep(0.02,0.51,plume));
    let flow=mix(radiance,vec3f(1.,0.91,0.448),smoothstep(0.529,0.91,plume));
    let wash=0.36*(1.-smoothstep(0.104,0.547,face))*film;
    let color=mix(flow,coal,film)+vec3f(0.643,0.104,0.013)*wash;
    let snow=select(0.,smoothstep(geo.geology.w-1.,geo.geology.w+1.,bed.x*255.-128.),geo.geology.w>=0.);
    let cold=smoothstep(0.14,0.79,max(snowpack,snow));
    let melt=smoothstep(-0.141,0.20,stretch+0.31*(v.a-0.5)-0.37*film);
    return vec4f(color,0.934*border*weight*mix(1.,melt,cold));
}

// Bedrock and ground cover share the same drainage and light field.
// A low shadow receives less direct light but keeps cool skylight.
fn geo_outcrop(s:GeoSample) -> vec3f {
    let p=lf_plot(s);
    let rock=u32(geo.geology.y);
    let biome=u32(geo.climate.z);
    let custom=geo.geology.z;
    let lod=s.lod;
    let seed=geo.drift.xy;
    let m=p.mass-0.5;
    let g=p.grit-0.5;
    let c=p.chip-0.5;
    let z=s.terrain.r*255.-128.;
    let slope=saturate(1.21*length(p.grade.xy)+0.15*s.terrain.g);
    let lee=p.grade.a;
    let hollow=max(0.,-p.grade.z);
    let ridge=max(0.,p.grade.z);
    let fleck=geo_grain(floor(p.px*0.91)).y-0.5;
    let gate=smoothstep(0.13,0.974,p.hydro.r+0.347*g.y+0.34*c.b+0.137*fleck);
    let trickle=smoothstep(0.23,0.66,p.hydro.g+0.20*g.w+0.15*c.r);
    let crown=p.hydro.b;
    let bowl=p.hydro.w;
    let wet=saturate(s.cover.y+trickle*0.18+0.11*bowl-0.056*max(crown,0.));
    let paths=s.cover.z;
    let wall=p.wall;
    let face=wall.w;
    let water=smoothstep(-0.17,2.08,s.bank.x);
    let rim=face*(1.-smoothstep(0.01,0.228,abs(wall.x-0.16)+c.w*0.087+g.x*0.144));
    let drop=wall.x+0.21*g.x+0.09*c.g;
    let foot=face*smoothstep(0.69,1.025,drop)*(1.-smoothstep(1.05,1.82,drop));
    let weathering=g.g*0.45+0.33*m.x+0.39*c.w+0.14*fleck;
    let exposure=0.414*slope+0.274*ridge+0.10*hollow+0.18*s.terrain.b+0.091*crown;
    let bare=exposure+0.62*p.mass.b+weathering*1.17+0.18*g.w+0.42*rim;
    let plates=p.joint;
    let shelf=smoothstep(0.69,0.981,bare+0.39*(plates.g-0.50)-0.21*trickle)*water;
    let elevation=z+2.29*m.b+0.89*g.x+0.73*c.g-0.53*p.grade.x+0.52*trickle-0.26*ridge;
    let line=geo.geology.w;
    let high=select(0.,smoothstep(line-3.3,line-0.31,elevation),line>=0.);
    let alpine=select(0.,smoothstep(line-2.01,line+1.67,elevation),line>=0.);
    let talus_band=high*smoothstep(0.49,1.035,slope*0.71+ridge*0.45+0.34*p.grit.x+0.51*plates.g+0.37*m.y);
    let outcrop=max(max(shelf,0.48*foot),talus_band)*(1.-0.985*gate);
    let stone=mix(lf_lithology(rock,p),s.stone.rgb,custom*0.79);
    let glow=smoothstep(0.52,0.91,plates.r*0.84+0.52*p.chip.y);
    let chip=lf_tex((s.world+0.11*p.grit.xy)*geo.detail.y/4.71+seed,5,lod+0.58);
    let ledges=0.39+(plates.r*0.87+chip.r*0.54)+0.17*c.y+0.21*fleck;
    let crack=1.-smoothstep(0.,0.155,plates.b);
    var crag=stone*(ledges-0.16*crack)*mix(vec3f(1.),s.stone.rgb*2.03,0.21);
    crag+=vec3f(0.034,0.033,0.027)*(glow-crack);
    let deposit=0.48*m.y+0.36*m.w+0.17*g.x-0.19*hollow;
    let sediment=0.69*deposit+0.31*weathering+0.26*p.mass.b+0.23*slope+0.13*ridge;
    let dry=smoothstep(0.22,0.59,sediment+0.32*(0.58-wet)+0.21*(0.54-s.edges.b));
    let tracks=max(paths,max(0.63*foot,gate*0.76));
    // Heights are projected with the same interpolation as the slope.
    // Ragged windward snowline; gullies hold snow below the exposed crest.
    let cover=max(s.cover.x,alpine*0.862);
    let winter=saturate(cover*1.23);
    let shade=clamp(1.+0.19*p.grade.x+0.048*p.grade.y-0.11*hollow+0.059*ridge+0.061*crown,0.74,1.20);
    let detail=0.133*g.w+0.147*c.r+0.13*c.w+0.082*fleck;
    let loam=s.soil.rgb*(1.+0.17*m.y+0.16*g.y+0.13*detail);
    let topsoil=max(0.81*dry,tracks);
    let coverage=smoothstep(0.22,0.66,p.mass.x*0.44+p.mass.y*0.41+p.grit.a*0.27+0.21*wet-clamp(z*0.017,0.,0.17));
    let groundcover=(1.-dry)*(1.-tracks)*(1.-shelf)*(1.-winter);
    var color=s.grass.rgb;
    if biome==0u || biome==4u {
        let steppe=mix(vec3f(0.689,0.615,0.343),vec3f(0.388,0.472,0.202),coverage);
        let green=mix(steppe,vec3f(0.152,0.307,0.213),smoothstep(0.55,0.98,wet*0.54+0.18*lee+0.27*hollow+0.56*p.mass.b+g.w*0.27+0.19*trickle));
        let turf=mix(green*(0.99+detail+0.137*m.r),s.grass.rgb,0.32+custom*0.58);
        let dust=mix(loam,loam*vec3f(1.17,1.08,0.97)+vec3f(0.094,0.115,0.081),dry*0.74);
        color=mix(turf,dust,topsoil);
        if groundcover>0.021 {
            color=lf_turf(color,p,s,groundcover*0.91);
        }
        if biome==4u {
            let sand=smoothstep(0.06,0.69,0.52-0.113*s.bank.x+0.41*g.r+0.21*m.b);
            color=mix(color,vec3f(0.849,0.749,0.529)*(1.+detail),sand*0.82);
        }
    } else if biome==1u {
        color=mix(vec3f(0.248,0.297,0.284),vec3f(0.608,0.532,0.365),coverage)*(1.+detail);
        color=mix(color,s.grass.rgb,0.37+custom*0.53);
        color=mix(color,loam,topsoil);
        crag=crag*vec3f(0.77,0.89,1.033);
    } else if biome==2u {
        let sand=saturate(0.32+0.54*p.mass.y+0.32*g.w+0.12*fleck);
        let bed=lf_dunes(p,sand);
        let pavement=smoothstep(0.32,0.83,slope*0.42+deposit*0.97+p.grit.b*0.20+0.35*trickle);
        color=mix(bed,loam*vec3f(1.227,1.16,1.112),pavement);
        color=mix(color,s.grass.rgb,0.13+custom*0.68)*(1.+0.063*fleck);
    } else {
        let tuff=mix(vec3f(0.152,0.153,0.186),vec3f(0.36,0.284,0.242),p.mass.b);
        let crust=tuff*(0.83+1.26*detail+0.33*plates.r-0.27*crack+0.23*c.w+0.21*chip.r);
        color=mix(crust,s.grass.rgb,0.18+custom*0.63);
    }

    let exposed=vec3f(0.413,0.388,0.322)*(0.92+detail+0.29*plates.g+0.34*g.w);
    color=mix(color,exposed,high*0.81);
    let granite=mix(crag,crag*vec3f(0.704,0.793,1.127),high*0.79);
    color=mix(color,granite,outcrop);
    // Broken sun-facing shelves retain snow. Scoured rock on the lee cut
    // breaks the snowfield as accumulation retreats in the spring.
    let load=cover+0.017*clamp(z,-4.,8.)+0.49*deposit+0.17*g.y+0.23*c.g+0.10*fleck
        -0.27*min(1.,outcrop+0.44*ridge)+0.19*hollow+0.10*glow-0.11*crack-0.135*tracks;
    let snow=smoothstep(0.29-0.14*high,0.61+0.077*high,load+high*(0.231*g.x+0.269*c.b))*saturate(cover*4.5);
    let snowbed=mix(vec3f(0.718,0.798,0.875),vec3f(0.935,0.949,0.954),saturate(0.64+0.56*m.r+0.38*g.x+0.55*p.grade.x-0.31*lee));
    let powder=mix(snowbed,s.frost.rgb,0.18+0.60*custom)*(1.+0.15*detail+0.034*fleck);
    let runoff=saturate(hollow+0.39*p.mass.b+0.35*m.x+0.17*p.grit.a+0.54*trickle);
    let puddle=smoothstep(0.95,1.28,wet+0.27*runoff+0.22*g.w+0.25*m.w-0.62*slope);
    color=geo_dust(color,s.soil,s.sand);
    color*=1.-wet*wet*(0.147+0.064*runoff);
    color=mix(color,vec3f(0.302,0.402,0.448)+0.20*color+vec3f(0.102)*c.y,puddle*0.78);
    color=mix(color,powder,snow);
    if snow>0.03 {
        // Stretched sastrugi and blue compression ice in crevasses.
        // A quiet snowfield between exposed bands keeps units legible.
        let wind_uv=lf_turn(p.px)*vec2f(0.00091,0.0057)+seed;
        let drift_uv=wind_uv+0.062*g.xy+0.013*c.zw;
        let wind=lf_tex(drift_uv,4,lod+0.43);
        let streak=smoothstep(0.312,0.72,wind.g+0.21*c.w)-0.5;
        color+=vec3f(0.084,0.069,0.041)*streak*snow;
        if rock==2u {
            let fissure_uv=wind_uv*vec2f(1.87,0.78)+0.124*m.yx+0.094*g.yx+0.018*c.rg;
            let needle=lf_tex(fissure_uv,5,lod+0.69);
            let band=smoothstep(0.61,0.92,0.83*p.mass.b+0.25*p.grit.r+0.24*slope+0.27*ridge);
            let seam=(1.-smoothstep(0.027,0.204,needle.b+0.09*c.r))*band;
            let rim_light=smoothstep(0.45,0.84,needle.r+0.21*streak);
            let cleft=mix(vec3f(0.059,0.293,0.447),vec3f(0.514,0.802,0.887),saturate(needle.r+0.17*wind.b));
            color=mix(color,cleft,snow*seam*0.91);
            color=mix(color,(0.93+0.185*rim_light)*color*vec3f(0.907,0.988,1.047),snow*band*0.69);
        }
    }
    if biome==3u {
        // Lava retreats from the waterline. Broad flows run downhill
        // through cooler rafts of crust. The small cracks share this field.
        let tongue=lf_tex(lf_turn(s.world/27.)+0.034*(p.grit.xy-0.5)+seed,4,lod);
        let run=abs(0.83*(tongue.x-0.5)+0.24*m.y+0.147*g.x+0.067*c.g);
        let pocket=smoothstep(0.29,0.82,p.mass.y*0.47+0.36*p.grit.b+0.14*hollow+0.31*bowl+0.19*trickle-0.12*crown);
        let flow=(1.-smoothstep(0.006,0.080,run))*pocket;
        let hot=saturate(flow*1.14+0.14*crack+0.125*fleck+0.24*chip.r-0.163*chip.g);
        let fissure=1.-smoothstep(-0.03,0.134+0.29*flow,min(plates.b,chip.b+0.1));
        let sparks=smoothstep(0.19,0.68,hot+0.72*fissure-0.24*plates.g+0.24*c.y);
        let fire=mix(vec3f(0.557,0.043,0.008),vec3f(1.,0.269,0.018),smoothstep(0.,0.58,hot));
        let core=mix(fire,vec3f(1.,0.902,0.433),smoothstep(0.57,1.,hot));
        let heat=(1.-snow)*smoothstep(0.81,2.85,s.bank.x)*(1.-gate);
        let inherited=smoothstep(0.08,0.44,s.legacy.r-s.legacy.g);
        color=mix(color,s.legacy,heat*0.59*inherited*max(0.27,pocket));
        color+=vec3f(0.28,0.04,0.01)*flow*heat;
        color=mix(color,core,sparks*heat*max(flow,fissure*pocket)*0.99);
    }
    color*=mix(vec3f(1.),vec3f(0.59,0.67,0.752),lee*0.81);
    color*=mix(shade,min(1.035,shade),snow);
    if face>0.005 || s.terrain.b>0.25 {
        color=lf_cut(s,p,color,rock,stone,winter);
    }
    let mantle=geo.detail.w;
    let drift=saturate(0.17+0.7*p.chip.y+0.61*g.w);
    let debris=smoothstep(0.12,0.85,0.41*ridge+0.67*outcrop+0.53*p.mass.z+0.20*weathering+0.57*foot);
    let talus=saturate(debris+1.07*foot+0.26*rim+0.27*(1.-water)+0.38*trickle)*(1.-paths*0.81);
    let rocks=saturate(mantle*3.25)*(0.94-0.79*snow)*talus*(1.-0.93*gate);
    if rocks>0.012 {
        let spread=(p.px+vec2f(77.,39.)*m.rg+vec2f(10.,6.)*g.rg)*geo.detail.y;
        let shadow=1.-0.49*lee-0.17*hollow;
        let tint=stone*max(0.51,shadow);
        let edge=1.-face*smoothstep(0.17,0.43,wall.x)*(1.-smoothstep(0.83,1.03,wall.x));
        color=lf_scree(color,spread/vec2f(543.,477.)+seed,tint,rocks*edge, snow,lod);
        color=lf_scree(color,spread/vec2f(243.,211.)-seed,tint,rocks*drift*edge,snow,lod+0.93);
    }
    // Compact exposed dirt and snow along the native two-lane ascent.
    if gate>0.001 {
        let abrasion=smoothstep(0.34,0.691,p.chip.w*0.31+p.grit.g*0.43+p.grit.x*0.25+fleck*0.17);
        let rut=1.-smoothstep(0.025,0.094,abs(p.hydro.r-0.78+0.12*g.x+0.04*c.r));
        let trail=mix(loam,stone,0.24);
        let dry_trail=select(trail,vec3f(0.364,0.292,0.248),biome==3u);
        let crust=mix(dry_trail,vec3f(0.66,0.72,0.742),winter);
        let path_light=0.96+0.149*abrasion+detail*1.25+0.19*g.x-0.081*trickle-0.17*lee-0.14*rut;
        color=mix(color,crust*path_light,gate*(0.48+0.32*abrasion));
        color=lf_scree(color,p.px*geo.detail.y/vec2f(282.,218.)+seed,stone,gate*(0.12+0.32*abrasion),snow,lod+0.56);
    }
    // Existing tidal delineation and airfield approaches remain definitive.
    let keep=max(0.86*paths,1.-smoothstep(0.02,1.91,s.bank.x));
    let match_style=mix(color,s.legacy,custom*0.12);
    let coast=mix(match_style,s.legacy,keep);
    if s.bank.x<2.83 && paths<0.4 {
        let wash=smoothstep(-0.042,0.49,s.bank.x)*(1.-smoothstep(0.72,2.01,s.bank.x+g.w*0.47));
        let damp=mix(coast,vec3f(0.214,0.249,0.274)*(1.+detail),0.27*wash*winter);
        let beach=vec3f(0.346,0.352,0.341)*(1.+0.31*g.x+0.18*c.y);
        let shore=lf_scree(damp,p.px/vec2f(315.,226.)+seed,beach,wash*max(0.24,min(1.,mantle*2.72)),winter*0.72,lod+0.53);
        return mix(coast,shore,1.-smoothstep(0.05,0.39,paths));
    }
    return coast;
}

// Wet margins share the exact boundary used by the water mask. The
// additional detail is below wakes and the original bridge / ship draws.
fn lf_ice(col:vec4f,uv:vec2f,offset:vec2f,gap:f32,weight:f32,grit:f32,lod:f32) -> vec4f {
    let a=lf_tex(uv,5,lod);
    let b=lf_tex(uv-offset,5,lod);
    let upper=smoothstep(gap,gap+0.113,a.b+0.17*(a.a-0.5));
    let lower=smoothstep(gap,gap+0.17,b.b+0.18*(b.a-0.5));
    let rim=1.-smoothstep(gap+0.02,gap+0.192,a.b);
    let white=saturate(0.75*a.a+0.43*a.g+0.51*grit);
    let top=mix(vec3f(0.298,0.583,0.719),vec3f(0.884,0.952,0.997),white);
    let sunlight=0.78+0.37*a.r+0.101*rim+0.097*grit;
    let toe=vec3f(0.092,0.337,0.472)+vec3f(0.167,0.24,0.292)*(b.g+0.21*grit);
    let below=lf_tex(uv-vec2f(offset.y*0.59,offset.y*1.96),5,lod+0.73);
    let shade=smoothstep(gap-0.11,gap+0.24,below.b+0.18*(below.a-0.5));
    let wash=col.rgb*mix(1.,0.53,max(lower,shade)*weight);
    let flank=mix(wash,toe,lower*weight);
    let through=col.a*(1.-lower*weight)*(1.-upper*weight);
    return vec4f(mix(flank,top*sunlight,upper*weight),through);
}

// The alpha lane retains the fraction of open water under the moving
// shards. Reflections use this same shape, including gaps between floes.
fn geo_ice_layer(col:vec3f,p:vec2f,b:vec4f,snowpack:f32) -> vec4f {
    var sea=vec4f(col,1.);
    let near_shore=1.-smoothstep(0.28,3.613,-b.x);
    let frost=smoothstep(0.31,0.76,snowpack);
    if u32(geo.climate.z)!=1u || frost<=0. || near_shore<=0. {return sea;}
    let seed=geo.drift.xy;
    let lod=max(0.,log2(1./max(0.1,camera.zoom)));
    let xy=vec2f((p.x-p.y)*30.,(p.x+p.y)*15.);
    // Grounded pressure ice with smaller pieces in its lee. Only the
    // outlying shards drift. Keep the middle of the channel open.
    let dist=-b.x;
    let body=lf_tex(p/21.+seed,4,lod);
    let fine=lf_tex(p/4.35-seed,4,lod+0.81);
    let ice_edge=0.18+1.56*body.g+0.56*(b.y-0.5)+0.29*(fine.g-0.5);
    let broken=dist-ice_edge*frost;
    let edge=1.-smoothstep(-0.38,0.33,broken);
    let breakup=lf_tex(p/51.-seed,4,0.);
    let extent=1.-smoothstep(0.17,1.76,broken+0.45*(b.z-0.5)+1.33*(breakup.r-0.5));
    let drift=vec2f(0.007*sin(geo.drift.z*0.82+seed.x*6.28),0.0039*cos(geo.drift.z*0.48+seed.y*6.28));
    let crack=saturate(0.42*(1.-edge)+0.61*max(0.,broken));
    let grid=xy/vec2f(617.,367.)+0.046*body.rg-0.011*fine.gr+seed;
    let grit=fine.r+0.4*fine.b-0.68;
    sea+=vec4f(0.07,0.15,0.16,0.)*frost*extent;
    sea=lf_ice(sea,grid*2.61+drift+seed,vec2f(0.,0.006),0.47+0.541*crack+0.34*(body.r-0.5),
        frost*extent*0.85,grit,lod+1.046);
    let floe=smoothstep(0.52,0.77,breakup.g+0.37*(body.g-0.5))*(1.-edge)*near_shore;
    if floe>0.002 {
        sea=lf_ice(sea,grid*0.824-3.13*drift,vec2f(0.,0.026),0.378+0.22*crack,
                   frost*floe,grit,lod);
    }
    sea=lf_ice(sea,grid,vec2f(0.,0.012),0.12+crack+0.071*grit,
        frost*edge,grit,lod+0.164);
    return sea;
}

fn geo_tide_detail(start:vec3f,p:vec2f,b:vec4f,deep:f32,ripple:vec2f) -> vec3f {
    let seed=geo.drift.xy;
    let biome=u32(geo.climate.z);
    let lod=max(0.,log2(1./max(0.1,camera.zoom)));
    let xy=vec2f((p.x-p.y)*30.,(p.x+p.y)*15.);
    var sea=start;
    let near_shore=1.-smoothstep(0.28,3.613,-b.x);
    if biome==1u {
        let blue=mix(vec3f(0.123,0.393,0.503),vec3f(0.029,0.113,0.218),deep);
        let whorl=dot(start,vec3f(0.27,0.56,0.17))-(0.39-deep*0.166);
        sea=mix(sea,blue+vec3f(0.72,0.96,1.06)*whorl+0.054*(b.y-0.41),0.89);
    } else if biome==4u {
        // Submerged rock bars. Refraction bends the caustics, not the land.
        let reef_uv=(p+0.107*ripple)/13.37+seed;
        let slab=lf_tex(reef_uv,5,lod);
        let shoal=smoothstep(0.38,0.73,slab.g-0.23*deep+0.34*(b.y-0.49)+0.11*b.z);
        let clear=vec3f(0.019,0.199,0.241)+vec3f(0.053,0.29,0.204)*(1.-deep);
        let trough=lf_tex(p/37.4+seed,4,lod);
        let atlas=0.66*trough.x+0.34*trough.z+0.23*(b.y-0.5);
        let shoals=smoothstep(0.375,0.728,atlas)*deep;
        sea=mix(sea,clear+0.61*(start-vec3f(0.15,0.262,0.277)),0.41);
        sea+=vec3f(0.014,0.094,0.072)*shoals;
        let teal=mix(vec3f(0.103,0.258,0.258),vec3f(0.289,0.691,0.576),slab.r);
        sea=mix(sea,teal,shoal*near_shore*0.57);
        let ridge=lf_tex(reef_uv*1.59+vec2f(0.031,-0.026)*geo.drift.z+0.03*ripple,5,lod+0.56);
        let line=1.-smoothstep(0.003,0.14,0.5*ridge.b+0.32*slab.b);
        sea+=vec3f(0.38,0.64,0.5)*line*near_shore*0.57;
        // Refracted, moving lenses cross a fixed, broken shelf.
        let curl=lf_tex(p/7.914+0.123*ripple+seed+vec2f(-0.034,0.012)*geo.drift.z,5,lod+0.82);
        let reef=(1.-smoothstep(0.013,0.24,abs(ridge.b*0.58+curl.b*0.49-0.21)))*near_shore;
        sea+=vec3f(0.166,0.291,0.236)*reef*saturate(shoal+0.18*shoals)*0.417;
        let edge=1.-smoothstep(0.27,1.52,-b.x);
        let surf=lf_tex(p/7.4+vec2f(0.,0.013)*geo.drift.z,4,lod+0.37);
        let phase=fract(-b.x*0.74+geo.drift.z*0.273+0.19*surf.g+0.16*b.z+0.09*ripple.x);
        let breaking=1.-smoothstep(0.005,0.149,abs(phase-0.49));
        let scatter=smoothstep(0.38,0.748,0.47*curl.r+0.32*surf.b+0.38*surf.y+0.39*ripple.y);
        sea=mix(sea,vec3f(0.892,1.,0.953),edge*breaking*scatter*0.716);
    } else if biome==3u {
        sea=sea*vec3f(1.09,0.78,0.88)+vec3f(0.018,0.002,0.015);
    }
    if frost<0.78 && -b.x<1.98 && geo.detail.w>0. {
        let drift=lf_tex(p/7.+seed,4,lod+0.42);
        let spread=smoothstep(0.22,0.83,b.y*0.42+0.36*b.w+0.48*drift.g);
        let rock=select(vec3f(0.375,0.398,0.347),vec3f(0.209,0.183,0.196),biome==3u);
        let exposure=saturate(1.42+b.x+0.52*(b.z-0.5))*spread;
        let density=exposure*(1.-frost)*saturate(geo.detail.w*2.73);
        sea=lf_scree(sea,(xy+3.5*ripple)/vec2f(532.,397.)+seed,rock,density,0.,lod);
    }
    return mix(start,sea,geo.geology.x);
}

// Routes are selected from actual cliff crests in world space. A shallow,
// crusted feeder accelerates over the lip, breaking into separate strands,
// then spreads and darkens on impact. Only the luminous fraction is dynamic.
fn lf_cascade(p:vec2f,uv:vec2f,coast:f32,snowpack:f32) -> vec4f {
    let route=textureSampleLevel(geo_field,geo_sampler,uv,i32(geo.strata.y)+3,0.);
    if route.a<0.002 || coast<0.19 {return vec4f(0.);}
    let field=route.xyz/route.w;
    let h=field.y*4.-1.;
    let dx=(field.x-0.5)*8.;
    let key=field.z;
    let gate=textureSampleLevel(geo_field,geo_sampler,uv,i32(geo.strata.y)+1,0.).r;
    let z=textureSampleLevel(geo_field,geo_sampler,uv,0,0.).x*255.-128.;
    let snow=select(0.,smoothstep(geo.geology.w-1.2,geo.geology.w+1.52,z),geo.geology.w>=0.);
    let winter=smoothstep(0.09,0.72,max(snow,snowpack));
    let admit=1.-smoothstep(0.08,0.63,gate);
    let weight=route.w*admit*smoothstep(0.21,1.92,coast);
    if weight<0.005 {return vec4f(0.);}
    let seed=geo.drift.xy+vec2f(1.34*key,2.26*key);
    let lod=max(0.,log2(1./max(0.1,camera.zoom)));
    let t=geo.drift.z*(0.089+0.027*key);
    let head=1.-smoothstep(-0.29,0.185,h);
    let plunge=smoothstep(0.032,0.33,h)*(1.-smoothstep(0.762,0.98,h));
    let foot=smoothstep(0.76,1.25,h);
    let impact=smoothstep(0.79,1.023,h)*(1.-smoothstep(1.05,1.46,h));
    let spur=cos(key*21.05);
    let m=lf_tex(p/11.84-seed,4,lod);
    let gravel=lf_tex(p/4.67+seed,4,lod+0.73);
    let crack=lf_tex(p/8.27+seed,5,lod+0.4);
    let steep=dx+0.065*(m.x-0.5)+0.041*sin(7.1*h+key*12.);
    let bend=head*0.66*sin(10.*key+3.4*h)+foot*0.82*spur*(h-0.69);
    let path=steep+bend+(1.-plunge)*(0.936*(m.y-0.5)+0.387*(gravel.g-0.5));
    let width=0.22+0.26*(0.5+0.49*cos(key*29.1));
    let arc=h*0.282-0.242*head+0.31*foot;
    let streak=lf_tex(vec2f(path*0.26,arc*0.41-t)+seed,4,lod+0.59);
    let fall=lf_tex(vec2f(steep*0.158,(h-0.33*h*h)*0.141-0.93*t)+seed,4,lod+0.59);
    let flare=(1.-plunge)*(0.18*head+0.35*foot+0.32*impact);
    let channel=abs(path)-width-flare+0.061*(fall.x-0.5);
    let split=abs(steep-0.31*spur-0.12*fall.y)-0.087;
    let ragged=(0.42*(gravel.g-0.5)+0.28*(gravel.z-0.5)+0.42*(m.z-0.5)+0.24*(crack.y-0.5))*(1.-0.89*plunge);
    let edge=min(channel,split+0.67*(1.-plunge))+ragged;
    let reach=h+0.48*(gravel.w-0.5)+0.37*(m.r-0.5)+0.37*(crack.y-0.5);
    let end=smoothstep(-0.742,-0.079,reach)*(1.-smoothstep(1.1,1.96,reach));
    let bright=1.-smoothstep(-0.21,0.012,edge);
    let skin=lf_tex(p/6.08+seed+0.037*(streak.rg-0.5)-t*0.36,5,lod+0.62);
    let spread=length(vec2f(path,h*2.3-2.34)+0.29*(skin.rb-0.5));
    let ribbon=lf_tex(vec2f(spread*0.139-0.882*t,0.195*path+0.16*streak.r)+seed,4,lod+0.72);
    let eddy=impact*(ribbon.y-0.54);
    let raft=smoothstep(0.423,0.823,0.65*skin.g+0.28*m.z+0.39*streak.r-0.115*impact+0.25*eddy);
    let flow=0.56*streak.y+0.33*fall.z+0.43*gravel.r-0.61*raft+0.144-0.31*eddy;
    let stream=0.72*fall.g+0.41*fall.z+0.32*streak.r-0.28*streak.y;
    let shade=saturate(mix(flow,stream,plunge)+0.22*bright-0.18+0.026*impact);
    let glow=(1.-smoothstep(-0.07,0.74+0.61*impact,edge))*end;
    let dark=mix(vec3f(0.548,0.086,0.008),vec3f(0.981,0.283,0.012),smoothstep(0.02,0.47,shade));
    let core=mix(dark,vec3f(1.,0.911,0.522),smoothstep(0.372,0.985,shade));
    let fill=1.-smoothstep(-0.036,0.078,edge);
    let crust=(1.-plunge)*raft*(0.34+0.66*crack.b);
    let hot=mix(vec3f(0.874,0.268,0.027),core,fill);
    let alpha=max(glow*(0.122+0.113*impact),fill*end*(0.969-0.83*crust));
    // Melt strips persist beside the moving stream. The glowing core
    // displaces the thin snow cover only inside the same narrow channel.
    let melt=1.-smoothstep(0.061,0.631,edge+0.12*(skin.z-0.5));
    let rock=vec3f(0.226,0.177,0.152)*(0.61+0.8*crack.x+0.32*m.z);
    let mask=weight*saturate(alpha);
    let wet=melt*winter*weight*0.916*end*(1.-mask);
    let fade=max(mask+wet,0.0001);
    return vec4f((hot*mask+rock*wet)/fade,fade);
}

// Composite in the live pass. The cached terrain picture must not retain
// a different moment of the flow after a camera scroll or a repair.
fn geo_vent(p:vec2f,uv:vec2f,coast:f32,snowpack:f32) -> vec4f {
    let spray=lf_cascade(p,uv,coast,snowpack);
    let catchment=textureSampleLevel(geo_field,geo_sampler,uv,i32(geo.strata.y)+1,0.);
    if catchment.w<0.54 || coast<1.85 {return spray;}
    let bed=textureSampleLevel(geo_field,geo_sampler,uv,0,0.);
    let pool=lf_basin(p,catchment,bed,coast,snowpack);
    let blend=pool.a*(1.-spray.a);
    let alpha=spray.a+blend;
    return vec4f((spray.rgb*spray.a+pool.rgb*blend)/max(0.0001,alpha),alpha);
}
