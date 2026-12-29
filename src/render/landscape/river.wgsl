// The feeder and its aerated pool use the receiving water's palette.
fn river_shallow()->vec3f {
    return select(vec3f(0.27,0.51,0.45),vec3f(0.20,0.50,0.50),geo.climate.z==4.);
}
fn river_channel()->vec3f {
    return select(vec3f(0.107,0.289,0.277),vec3f(0.046,0.13,0.216),geo.climate.z==4.);
}

// Geodesic drainage is encoded in the final two channels of the physical
// plane. Advect two patches out of phase so texture stretch never accumulates.
fn river_sample(_projected:vec2f,cell:vec2f)->vec3f {
    // A stationary map may have only the three terrain control layers.
    if geo.sea.x==0. {return vec3f(0.);}
    // The fourth plane is never projected. Reducing ShoreDetail must
    // not move a raised river's current onto a neighbouring bank.
    let dims=vec2f(textureDimensions(geo_field));
    let uv=clamp(cell,vec2f(0.5),dims-0.5)/dims;
    let tex=textureSampleLevel(geo_field,geo_sampler,uv,3,0.);
    // R is reed or forest density on land. Only allow a wake in open
    // water, where the interpolated habitat code is zero.
    let energy=tex.r*(1.-smoothstep(0.06,0.22,tex.g*255.));
    return vec3f((tex.ba*255.-128.)/118.*geo.sea.x,energy*abs(geo.sea.x));
}
fn river_swirl(p:vec2f,time:f32,velocity:vec2f)->vec4f{
    let stamp=p/8.75+geo.drift.xy;
    let speed=velocity*0.32;
    let a=fract(time*0.36);
    let b=fract(a+0.5);
    let p1=sea_tex(stamp-speed*a,0.45);
    let p2=sea_tex(stamp-speed*b,0.45);
    // Zero slope when either phase restarts, including slow bank water.
    let fade=1.-abs(a*2.-1.);
    return mix(p2,p1,mix(fade,fade*fade*(3.-2.*fade),motion_quality()));
}

// Compress only the final, unresolved layer over a bar. The wider
// cross-section, outer-bank acceleration and pier eddies are precomputed.
fn surface_velocity(river:vec3f,deep:f32)->vec2f {
    let bed=1.-smoothstep(0.01,0.42,deep);
    let drag=motion_quality()*bed*(0.32+0.23*geo.sky.w);
    return river.xy*(1.-drag);
}

// Palm-sized cobbles share a single stationary footprint across the wet
// strand. Their contact shade, chipped shoulders and quartz caps are larger
// than the gravel. Only the submerged samples receive optical displacement.
fn strand_stones(base:vec3f,p:vec2f,bank:vec4f,wet:f32)->vec3f {
    let bar=smoothstep(0.21,0.71,0.42*bank.z+0.39*bank.w+0.34*(1.-bank.y));
    let edge=1.-smoothstep(0.61,1.93,abs(bank.x));
    let strength=geo.finish.w*edge*bar;
    if strength<0.016 {return base;}
    let g=mat2x2f(vec2f(1.83,0.87),vec2f(-0.87,1.83))*p+geo.drift.xy*49.;
    let n=geo_grain(floor(g));
    if n.z>0.22+0.48*bar+0.22*geo.detail.w {return base;}
    let q=fract(g)-0.5-0.26*(n.xy-0.5);
    let size=0.19+0.15*n.y;
    let spot=vec2f(q.x+q.y*(n.z-0.5)*0.73,q.y*(1.03+0.49*n.x))/size;
    let r=length(spot)+0.24*(bank.w-0.5);
    let core=1.-smoothstep(0.81,1.,r);
    let shadow=1.-smoothstep(0.75,1.24,length(spot-vec2f(0.18,0.17)));
    let cap=saturate(0.72-0.46*spot.x-0.49*spot.y-0.25*r);
    let vein=1.-smoothstep(0.02,0.19,abs(spot.x+0.59*spot.y-0.26));
    let stone=mix(vec3f(0.265,0.277,0.244),vec3f(0.641,0.562,0.432),n.x);
    let body=stone*(0.52+0.91*cap+0.19*vein*n.y-0.22*wet);
    let quartz=0.17*wet*smoothstep(0.89,1.,cap);
    let settled=mix(base*(1.-0.48*shadow),body+quartz,core);
    return mix(base,settled,strength);
}

// Rooted tufts below the surface. The current pulls the tips downstream
// while the roots stay fixed in the refracted bed. Fade subpixel blades.
fn river_weeds(base:vec3f,bed:vec2f,flow:vec2f,habitat:f32)->vec3f {
    let abundance=geo.sea.z*geo.finish.w*smoothstep(0.34,0.83,habitat)
        *smoothstep(0.30,0.85,camera.zoom)*(1.-0.76*geo.sky.w);
    if abundance<=0. {return base;}
    let g=vec2f(bed.x-bed.y,bed.x+bed.y)*0.88+geo.drift.yx;
    let n=geo_grain(floor(g));
    let q=fract(g)-vec2f(0.5,0.80)-(n.xy-0.5)*vec2f(0.27,0.15);
    let h=-q.y/(0.43+0.26*n.z);
    if h<=0. || h>=1. {return base;}
    let bend=sin(geo.drift.z*2.31+n.y*6.28+h*2.1)*0.058+
        (flow.x-flow.y)*0.078+0.053*(n.x-0.5);
    let x=q.x-h*h*bend;
    let width=0.034*(1.-h)+0.013;
    let center=abs(x+0.031*h);
    let side=abs(abs(x)-0.196*h)+max(0.,h-0.72)*0.71;
    let shape=1.-smoothstep(width*0.27,width+0.024,min(center,side));
    let leaf=mix(vec3f(0.03,0.115,0.085),vec3f(0.38,0.51,0.16),h*(0.63+0.33*n.y));
    let strength=shape*smoothstep(0.,0.09,h)*(1.-smoothstep(0.82,1.,h));
    return mix(base,leaf,strength*abundance);
}

// A few rooted pads in sheltered shallows. Sisters in the same clump
// rotate independently around their stems. White buds open in warm weather.
fn river_lilies(base:vec3f,p:vec2f,b:vec4f,line:f32,flow:vec2f,energy:f32)->vec3f {
    let shelter=(1.-smoothstep(0.34,0.77,length(flow)))*(1.-saturate(energy*2.));
    let growth=geo.sea.z*geo.finish.w*smoothstep(0.21,0.71,view_detail())
        *shelter*(1.-geo.sky.w)*(1.-0.76*geo.air.x);
    let edge=smoothstep(0.043,0.24,-line)*(1.-smoothstep(1.06,1.63,-line));
    if growth*edge<0.019 || geo.climate.z==3. || geo.climate.z==4. {return base;}
    let world=vec2f(p.x-p.y,p.x+p.y);
    let grid=world*0.51+geo.drift.yx*59.;
    let n=geo_grain(floor(grid));
    let stand=smoothstep(0.31,0.72,0.59*b.z+0.39*b.w+0.31*b.y);
    if n.z>0.09+0.47*stand {return base;}
    let root=fract(grid)-0.5-0.25*(n.xy-0.5);
    let t=geo.drift.z;
    var color=base;
    for (var k=0;k<3;k++){
        let a=f32(k)*2.39996+n.x*6.283;
        let unit=vec2f(cos(a),sin(a));
        let sway=sin(1.47*t+6.*n.y+a)*0.012;
        let pad=root-unit*(0.117+0.023*n.y+sway);
        let local=vec2f(dot(unit,pad),dot(vec2f(-unit.y,unit.x),pad))/(0.114-0.018*f32(k));
        let radius=length(local*vec2f(1.,1.17));
        let notch=smoothstep(0.,0.24,local.x)*(1.-smoothstep(0.02,0.17,abs(local.y)-local.x*0.21));
        let leaf=(1.-smoothstep(0.74,1.,radius))*(1.-notch);
        let rim=1.-smoothstep(0.,0.29,abs(radius-0.73));
        let shade=1.-smoothstep(0.75,1.26,length(local-vec2f(0.26,0.12)));
        let green=mix(vec3f(0.17,0.381,0.125),vec3f(0.51,0.46,0.127),geo.sky.z);
        let tip=green*(0.64+0.25*n.y+0.31*rim+0.37*local.x);
        color=mix(color*(1.-0.53*shade),tip,leaf);
    }
    let core=length(root*vec2f(1.,0.85));
    let bud=(1.-smoothstep(0.036,0.079,core))*smoothstep(0.27,0.68,n.y)*(1.-geo.sky.z);
    let pollen=mix(vec3f(0.93,0.68,0.21),vec3f(0.985,0.897,0.84),smoothstep(0.,0.04,core));
    return mix(base,mix(color,pollen,bud),saturate(growth*1.36)*edge);
}

// Turbulence splits at exposed stones. Resolve the wake in a local basis
// aligned to the signed drainage vector, including upstream reversals.
fn river_rocks(base:vec3f,p:vec2f,b:vec4f,deep:f32,flow:vec2f,ripple:vec4f)->vec3f {
    let exposed=smoothstep(0.05,0.31,-b.x)*(1.-smoothstep(0.23,0.72,deep))
        *(1.-smoothstep(1.02,1.46,-b.x));
    if exposed<=0. {return base;}
    let g=p/1.96+geo.drift.xy;
    let n=geo_grain(floor(g));
    let cluster=smoothstep(0.69,1.12,n.z+0.34*b.z-0.21*b.y+0.16*geo.detail.w);
    if cluster<=0. {return base;}
    let q=(fract(g)-0.5-0.33*(n.xy-0.5))*1.96;
    let falloff=1.-smoothstep(0.45,0.65,max(abs(q.x),abs(q.y)));
    if falloff<=0. {return base;}
    let radius=0.126+0.164*n.x;
    let face=q*vec2f(0.89,1.14+0.30*n.y)/radius;
    let r=length(face)+(0.5-b.w)*0.36;
    let rock=1.-smoothstep(0.78,1.02,r);
    let light=saturate(0.63-dot(face,vec2f(0.47,0.17))-r*0.19+(b.w-0.5)*0.55);
    let cap=mix(vec3f(0.081,0.125,0.126),vec3f(0.53,0.53,0.42),light);
    let shadow=1.-smoothstep(0.78,1.42,length(face-vec2f(0.45,0.16)));
    let speed=min(1.,length(flow));
    let axis=select(vec2f(-0.6,-0.8),flow/max(0.01,speed),speed>0.05);
    let along=dot(q,axis);
    let across=abs(dot(q,vec2f(-axis.y,axis.x)));
    let curl=abs(r-1.12)+max(0.,along)*3.;
    let bow=1.-smoothstep(0.08,0.62,curl);
    let leg=across-radius*0.79-max(0.,along)*0.35+(ripple.g-0.5)*0.095;
    let fork=(1.-smoothstep(0.009,0.13,abs(leg)))*smoothstep(-0.06,0.12,along);
    let pulse=sin(20.*along-geo.drift.z*(3.15+6.*speed)+n.z*8.);
    let bubbles=saturate(0.24+ripple.b-0.58*ripple.a+0.19*pulse);
    let foam=saturate((bow+fork)*bubbles*(0.52+speed*0.93+geo.air.x*0.55));
    let wave=mix(base*(1.-0.53*shadow),vec3f(0.82,0.93,0.91),foam);
    return mix(base,mix(wave,cap,rock),geo.finish.w*exposed*cluster*falloff);
}

// Rotate a school through a smooth orbit. A travelling spine bends the tail,
// and paired fins taper just behind the shoulder. All coordinates belong to
// the bed; foam and reflections will be drawn over these silhouettes.
fn fish_shape(q:vec2f,stroke:f32)->f32{
    let s=q.x;
    let a=abs(q.y+0.104*sin(5.9*s+stroke)*smoothstep(0.1,1.,-s));
    let body=length(vec2f((s-0.11)*1.76,a*6.95/(1.+0.46*s)));
    let fin=max(abs(s-0.16+a*0.83)*8.,a*3.74);
    let tail=max(abs(s+0.66-a*0.45)*6.,a*5.43);
    let joint=length(vec2f((s+0.43)*4.2,a*17.0));
    return 1.-smoothstep(0.76,1.19,min(min(body,joint),min(fin,tail)));
}

fn river_fish(p:vec2f,deep:f32,level:f32,t:f32)->f32{
    let world=vec2f(p.x-p.y,(p.x+p.y)*0.91);
    let cell=world/11.2+geo.drift.xy;
    let id=geo_grain(floor(cell));
    if id.x>level*0.69 || deep<0.22 {return 0.;}
    let large=id.y<0.17;
    let size=select(0.59,1.92,large);
    let spin=t*select(0.205,0.127,large)*(0.72+id.z*0.51)+id.y*6.28;
    let rot=vec2f(cos(spin),sin(spin));
    let at=(fract(cell)-0.5)*11.2;
    let q=vec2f(dot(at,vec2f(-rot.y,rot.x)),dot(at,rot)-2.56)/size;
    if dot(q,q)>select(6.5,1.2,large) {return 0.;}
    let stroke=9.0*spin+t*2.37;
    var school=fish_shape(q,stroke);
    if !large {
        for(var k=1;k<6;k++){
            let variation=geo_grain(vec2f(f32(k),id.y*49.+1.));
            let off=(variation.xy-0.5)*2.89+0.097*vec2f(sin(stroke),cos(stroke));
            school=max(school,fish_shape((q+off)*(1.09+variation.z*0.41),stroke+variation.x*5.));
        }
    }
    return school*smoothstep(0.23,0.68,deep)*(1.-smoothstep(4.6,5.5,max(abs(at.x),abs(at.y))));
}

// Only the category byte is stored in physical coordinates on plane zero.
// The height and coast fields have already been projected for shading.
fn waterway_open(cell:vec2i)->bool {
    return (u32(round(textureLoad(geo_field,cell,0,0).a*255.))&7u)==5u;
}

// Both endpoints have already been admitted by the caller. Check intervening
// cells only. As for bridge wakes, a diagonal needs one open orthogonal edge.
// A 3.6-cell impact disk spans at most seven crossings, a spill wing at most
// five. There is no traversal for the common same-cell or adjacent contact.
fn waterway_clear(origin:vec2f,destination:vec2f)->bool {
    var at=vec2i(floor(origin));
    let goal=vec2i(floor(destination));
    let extent=abs(goal-at);
    if extent.x+extent.y<2 {return true;}
    let dir=select(vec2i(-1),vec2i(1),goal>=at);
    // Compare (2*i+1)/dx and (2*j+1)/dy by cross multiplication.
    var cuts=extent.yx;
    for (var k=0;k<7;k++) {
        if cuts.x==cuts.y && !waterway_open(at+vec2i(dir.x,0)) &&
            !waterway_open(at+vec2i(0,dir.y)) {return false;}
        let advance=select(vec2i(0),vec2i(1),cuts<=cuts.yx);
        at+=advance*dir;
        if all(at==goal) {return true;}
        if !waterway_open(at) {return false;}
        cuts+=2*advance*extent.yx;
    }
    return false;
}

// The primary wave loses energy as its circumference increases. Returning
// water generates a second, slower front, and the disturbed bed settles
// downstream. Only pay for the close-up pattern inside this event's disk.
// Channels: reflected foam, depressed trough, suspended sediment.
fn water_contact(p:vec2f,noise:f32,flow:vec2f,grain:vec4f)->vec3f{
    var response=vec3f(0.);
    for(var i=0u;i<u32(geo.options.z);i++){
        let splash=geo.splashes[i];
        let delta=p-splash.xy;
        if dot(delta,delta)>12.96 {continue;}
        if !splash_visible((splash_world(splash)-camera.camera_pos)*camera.zoom) {continue;}
        if !waterway_clear(splash.xy,p) {continue;}
        let a=splash.z;
        let life=1.-a;
        let r=length(delta);
        let x=r-(0.16+2.96*sqrt(a))+(noise-0.5)*0.125;
        let crest=exp(-x*x*58.)+0.56*exp(-pow(abs(x+0.31),2.)*92.);
        let old=select(0.,crest*life*life,r<=3.4);
        if geo.finish.w<=0. {
            response.x=max(response.x,old);
            continue;
        }
        // Two frequencies break the leading edge. Lobe orientation follows
        // the water, while each contact keeps its own phase as the camera pans.
        let roll=delta-flow*(0.32*a);
        let curling=sea_tex(vec2f(roll.x-roll.y,roll.x+roll.y)*vec2f(0.098,0.136)
                            +splash.xy*0.031+vec2f(0.074,-0.15)*a,0.79);
        let spray=sea_tex((p+delta*0.57)*0.31-flow*(0.25*a),1.04);
        let taper=0.25+0.75*smoothstep(0.02,0.65,curling.g+0.14*noise-0.29*grain.r);
        let foam=smoothstep(0.12,0.81,0.86*grain.b+0.71*spray.b+0.35*grain.g-0.66*spray.a);
        let q=length(roll)+(grain.b-0.5)*0.14+(curling.b-0.5)*0.39+0.19*(noise-0.5);
        let d=q-0.16-2.96*sqrt(a);
        let front=1.-smoothstep(0.016,0.154+0.13*a,abs(d));
        let low=1.-smoothstep(0.015,0.23,abs(d+0.205));
        let secondary=1.-smoothstep(0.01,0.105,abs(d+0.34+0.19*(grain.r-0.5)));
        let return_time=max(0.,a-0.27);
        let rebound=(1.-smoothstep(0.024,0.18,abs(q-2.77*sqrt(return_time))))
            *smoothstep(0.,0.12,return_time);
        let boil=(1.-smoothstep(0.13,0.56+1.33*a,q))*(1.-smoothstep(0.27,0.76,a));
        let crown=front*(0.14+1.02*foam)*taper+secondary*0.37*foam;
        let spume=(crown+0.69*rebound*foam+boil*(0.16+0.93*foam)*taper)*life;
        let suspended=length(delta-flow*(0.97*a))+(noise-0.5)*0.61+(grain.b-0.5)*0.3;
        let silt=(1.-smoothstep(0.14,0.48+2.09*sqrt(a),suspended))*life;
        response=max(response,vec3f(mix(old,spume,geo.finish.w),low*taper*life,silt));
    }
    return response;
}

fn rain_patch(site:vec2f,t:f32)->f32 {
    let seed=geo_grain(floor(site));
    let phase=t*(1.08+seed.y*0.47)+seed.x;
    let q=geo_grain(floor(site)+floor(phase)*vec2f(5.,29.));
    let u=fract(phase);
    let r=length(fract(site)-vec2f(0.5)+0.37*(q.yz-0.5));
    let crest=0.263*u;
    let front=1.-smoothstep(0.003,0.039,abs(r-crest));
    let trough=1.-smoothstep(0.,0.043,abs(r-crest+0.053));
    let pulse=smoothstep(0.,0.09,u)*(1.-smoothstep(0.18,0.95,u));
    return (front-0.22*trough)*pulse*(0.45+0.44*seed.z)*smoothstep(0.,0.26,geo.air.y-q.x*1.12);
}
fn rain_rings(p:vec2f,t:f32)->f32{
    let q=mat2x2f(vec2f(0.94,0.57),vec2f(-0.57,0.94))*p;
    var drop=rain_patch(q+geo.drift.xy,t);
    let split=smoothstep(0.5,0.79,view_detail());
    if split>0. {
        drop+=0.51*split*rain_patch(1.49*p.yx-geo.drift.yx,t*1.21);
    }
    return drop*smoothstep(0.28,0.75,camera.zoom);
}
