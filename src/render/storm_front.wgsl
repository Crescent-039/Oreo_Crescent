// StormFront. Tactical coordinates are in world pixels at 60 by 30 per tile.
// Colours are combined in the art's encoded space before the final display write.
struct Flash {
    point: vec4f,
    origin: vec4f,
}
struct Params {
    clip: vec4f,
    clock: vec4f,
    counts: vec4u,
    skies: array<vec4f,4>,
    flashes: array<Flash,12>,
}
@group(0) @binding(0) var field: texture_2d<f32>;
@group(0) @binding(1) var bilinear: sampler;
@group(0) @binding(2) var<uniform> params: Params;
@group(0) @binding(3) var cloud_map: texture_2d<f32>;
@group(0) @binding(4) var arc_map: texture_2d<f32>;
@group(0) @binding(5) var hit_map: texture_2d<f32>;

@vertex fn vertex(@builtin(vertex_index) index: u32) -> @builtin(position) vec4f {
    let p=array<vec2f,3>(vec2f(-1.,-1.), vec2f(3.,-1.), vec2f(-1.,3.));
    return vec4f(p[index],0.,1.);
}

const lilac=vec3f(.316,.342,1.);
const electric=vec3f(.138,.44,1.);
const white=vec3f(1.,1.18,1.38);
const cold=vec3f(.51,.781,1.26);
const fire=vec3f(1.,.29,.049);
fn tex(bit:u32)->bool{return (u32(params.clock.w)&bit)!=0u;}
fn rnd(a:f32)->f32{
    var x=u32(a);
    x=(x^(x>>16u))*0x7feb352du;
    x=(x^(x>>15u))*0x846ca68bu;
    return f32(x^(x>>16u))*(1./4294967296.);
}
fn rand2(p:vec2f)->f32{
    var q=fract(vec3f(p.xyx)*vec3f(.1031,.11369,.13787));
    q+=dot(q,q.yzx+19.19);
    return fract((q.x+q.y)*q.z);
}
fn turn(p:vec2f,a:f32)->vec2f{
    return vec2f(p.x*cos(a)-p.y*sin(a),p.y*cos(a)+p.x*sin(a));
}
fn gate(a:f32,b:f32,x:f32)->f32{return 1.-smoothstep(a,b,x);}
fn pulse(p:vec2f,r:vec2f)->f32{
    let q=p/r;
    return exp2(-1.443*dot(q,q));
}
fn fog_noise(p:vec2f)->f32{
    let f=fract(p);let i=floor(p);let e=f*f*(3.-2.*f);
    return mix(mix(rand2(i),rand2(i+vec2f(1.,0.)),e.x),
        mix(rand2(i+vec2f(0.,1.)),rand2(i+1.),e.x),e.y);
}
fn art(tile:u32,uv:vec2f)->vec4f {
    if any(abs(uv-.5)>vec2f(.499)) {return vec4f(0.);}
    if !tex(2u) {
        // A short branched fallback when an installation has no custom bolt kernels.
        let k=uv.y*18.+f32(tile);
        let x=.5+(fog_noise(vec2f(k,4.))-.5)*.115;
        let d=abs(uv.x-x);
        return vec4f(gate(.001,.01,d),gate(.002,.021,d),gate(0.,.082,d),gate(.001,.01,d));
    }
    let at=vec2f(f32(tile%6u),f32(tile/6u));
    return textureSampleLevel(arc_map,bilinear,(at+uv)/6.,0.);
}
fn vapor(index:u32,uv:vec2f)->vec4f {
    let tile=vec2f(f32(index%15u),f32(index/15u));
    let size=vec2f(256.,204.);
    let coord=tile*size+clamp(uv*size,vec2f(.5),size-.5);
    return textureSampleLevel(cloud_map,bilinear,coord/vec2f(3840.,4096.),0.);
}
fn ring(p:vec2f,r:f32,w:f32)->f32{
    return 1.-smoothstep(w*.19,w,abs(length(p)-r));
}
fn plate(p:vec2f,frame:f32,size:f32,flip:f32)->vec4f{
    if frame<0. || frame>=46. || !tex(4u) {return vec4f(0.);}
    let uv=p*vec2f(flip,1.)/size+vec2f(.5,.6875);
    if any(abs(uv-.5)>vec2f(.496)) {return vec4f(0.);}
    let tile=vec2f(f32(u32(frame)%8u),floor(frame/8.));
    return textureSampleLevel(hit_map,bilinear,(tile+uv)/vec2f(8.,6.),0.);
}
fn world(px:vec2f)->vec3f{
    let uv=clamp(px,params.clip.xy+.5,params.clip.zw-.5)/vec2f(textureDimensions(field));
    let rgb=textureSampleLevel(field,bilinear,uv,0.).rgb;
    if params.clock.z>.5{return srgb_encode(rgb);}
    return rgb;
}
// Short rain traces have independent lifetimes. Travel with the storm.
fn needles(p:vec2f,t:f32,amount:f32,layer:f32)->f32{
    let drift=vec2f(p.x-.276*p.y,p.y-t*(17.8+layer*5.4));
    let grid=drift/vec2f(14.+layer*14.,52.+layer*12.);
    let cell=floor(grid);
    let r=rand2(cell+layer);
    if r>amount {return 0.;}
    let b=fract(r*79.12);
    let q=fract(grid)-vec2f(.12+b*.76,.25+fract(r*572.92)*.5);
    let life=.5+.5*cos(t*(.312+.056*b)+r*256.);
    let l=.045+.043*layer+.094*fract(r*339.73);
    return gate(.0,.047-.009*layer,abs(q.x))*gate(.0,l,abs(q.y))*life;
}
fn scorch(a:vec2f,age:f32)->f32{
    let q=a*vec2f(1.,2.);
    return ring(q,8.+age*6.5,5.+age*.25)*gate(1.,13.,age);
}

// A front grades the ground and carries the wind. Its individual storm cells
// are born from live, visible clouds, each with its own target and lifetime.
struct Weather {
    strength:f32,
    mist:f32,
    rain:f32,
    wind:vec2f,
}
fn weather(pos:vec2f,sky:vec4f,z:f32)->Weather{
    let strength=smoothstep(0.,52.,sky.z)*gate(.012,.986,sky.w);
    let dist=(pos-sky.xy)/z;
    let shadow=pulse(dist+vec2f(0.,67.),vec2f(542.,386.));
    var c:Weather;
    c.strength=strength*min(1.,.31+.86*shadow);
    c.rain=gate(286.,481.,abs(dist.x))*gate(58.,296.,abs(dist.y+27.))*smoothstep(.35,.89,strength);
    c.wind=dist;
    c.mist=strength*pulse(dist+vec2f(0.,171.),vec2f(364.,128.))*.092;
    return c;
}
// Fast transient with cut-off and a much weaker repeat illumination.
fn intensity(a:f32)->f32{
    if a<0.{return 0.;}
    return 1.08*exp(-.95*a)+.385*exp2(-2.7*(a-3.)*(a-3.));
}
struct Vapour {
    color:vec3f,
    alpha:f32,
    haze:vec3f,
    shade:f32,
}
fn vapour(pt:vec2f,f:Flash,z:f32,t:f32)->Vapour{
    var cloud:Vapour;
    let a=f.point.z;
    if a < -38. || a>=39. {return cloud;}
    let seed=f.point.w;
    let primary=gate(4.,48.,length(f.origin.xy-f.point.xy)/z);
    let age=clamp(a,-38.,39.);
    let phase=.5+(age/76.);
    let birth=gate(-37.,-16.,a);
    let end=smoothstep(6.,38.,a);
    let energy=intensity(a);
    let size=149.+58.*rnd(seed+188.)+31.*primary;
    let width=size*(1.-birth*.117+.083*end);
    let height=size*(.652+.158*rnd(seed+321.))*(1.-.143*end);
    let wind=vec2f(-26.*birth+38.*end+.18*age,-15.+5.7*sin(phase*4.6+seed)-end*18.);
    let p=pt-f.origin.zw-wind;
    let visibility=smoothstep(-38.,-22.,a)*gate(19.,37.,a);
    cloud.shade=pulse(pt-vec2f(18.+wind.x,7.),vec2f(.61*width,.26*width))*visibility;
    let uv=p/vec2f(width,height)+.5;
    if any(abs(uv-.5)>vec2f(.5)){return cloud;}
    let scale=1.+(rnd(seed+1.)-.5)*.066;
    let spin=(rnd(seed+6.)-.5)*.075;
    let texel=turn(uv-.5,spin)*vec2f(scale,1.)+.5;
    let tau=clamp(25.+a*select(.64,.655,a<0.),0.,49.);
    let layer=min(5u,u32(rnd(seed+121.)*6.))*50u;
    var fog:vec4f;
    if tex(1u){
        let lo=u32(tau);
        fog=mix(vapor(layer+lo,texel),vapor(layer+min(lo+1u,49u),texel),fract(tau));
        fog=vec4f(fog.rgb/max(.002,fog.a),fog.a);
    }else{
        let base=fog_noise(texel*13.+vec2f(t*.007,0.));
        let n=.73*base+.27*fog_noise(texel*51.-t*.005);
        fog=vec4f(.09+n*.52,base,0.,gate(.17,.39,length(uv-.5)-.103*n)*gate(.35,.495,length(texel-.5)));
    }
    let body=saturate(fog.r);
    let glint=pow(body,1.21);
    let rim=pow(body,2.84)*gate(.11,.59,uv.y);
    let coverage=smoothstep(-38.,-29.,a)*gate(24.,37.,a);
    let tint=vec3f(.029,.038,.073)+glint*vec3f(.718,.804,.958)+rim*vec3f(.121,.161,.204);
    let opacity=saturate(fog.a*1.06)*coverage;
    let hidden=.38+.62*min(1.,fog.g);
    let spot=vec2f((rnd(seed+71.)-.5)*.35,.61);
    let pre=pulse(vec2f(a+16.+6.*rnd(seed),0.),vec2f(1.12,1.));
    let current=smoothstep(-7.,-1.,a)*gate(-.1,.0,a);
    let echo=.5*exp2(-.84*(a-7.)*(a-7.));
    let light=pre*.41+current*.61+energy*.89+echo*.24;
    let source=uv-vec2f(.5,.61);
    let firefly=pulse(source-vec2f(spot.x,0.)*pre,vec2f(.268,.235));
    let ink=art(24u+u32(seed)%6u,turn(source,(rnd(seed+41.)-.5)*.8)/vec2f(1.024,.79)+.5);
    let nerve=(ink.x*white*1.41+ink.g*cold+ink.b*electric)*smoothstep(.29,.93,fog.g);
    let silver=fog.b*(cold*.646+electric*.371+white*.236)*(.012+.48*light+.28*pre+.17*echo);
    let soft=smoothstep(.16,.75,fog.g+.31*fog.b);
    let luminous=firefly*(.26+fog.b*.5+soft*.214);
    cloud.color=tint+silver*.83+light*(luminous*vec3f(.41,.795,1.39)*hidden+nerve*1.34);
    cloud.alpha=opacity;
    cloud.haze=(.102*light+.041*fog.b*light)*electric*firefly*visibility*opacity;
    return cloud;
}
fn branch(p:vec2f,h:vec2f,seed:f32)->vec4f{
    let s=1.+(rnd(seed+96.)-.5)*.31;
    let q=1.+p.y/-h.y;
    let uv=vec2f(.5+(p.x-h.x*(1.-q))/(-h.y*s)*.90625,.046875+q*.90625);
    return art(u32(seed)%24u,uv);
}
fn embers(p:vec2f,age:f32,seed:f32)->vec3f{
    // Cylindrical trajectories in tactical projection. Gravitational fall
    // is shared within a packet so its angular coordinate stays stable.
    let t=age-1.;
    if t<0. || t>=27.{return vec3f(0.);}
    var radiance=vec3f(0.);
    for(var k=0;k<3;k++){
        let i=f32(k);
        let q=(p+vec2f(0.,t*(4.5+2.78*i)-t*t*.36))*vec2f(1.,1.93);
        let theta=atan2(q.y,q.x)*(16./6.2831853)+seed*2.+i*3.531;
        let r=rnd(floor(theta)+9811.+i*191.);
        let rad=length(q);
        let part=fract(theta)-.5;
        let delta=t*(1.5+fract(r*7.41)*5.35);
        let side=part*max(8.,rad)*.392699;
        let along=rad-delta;
        let glow=exp2(-.16*side*side-.055*along*along);
        let whitehot=exp2(-2.7*side*side-.318*along*along);
        radiance+=(glow*.37*fire+whitehot*vec3f(1.45,.685,.126))*gate(7.+r*6.,9.+r*18.,t)*(.32+r);
    }
    return radiance;
}


@fragment fn fragment(@builtin(position) frag:vec4f)->@location(0) vec4f{
    let px=frag.xy;
    let z=max(.05,params.clock.x);
    var sky:Weather;
    for(var i=0u;i<params.counts.x;i++){
        let w=weather(px,params.skies[i],z);
        if w.strength>sky.strength{sky=w;}
    }
    // Very local blast refraction, a few source texels on the expanding ring only.
    var offset=vec2f(0.);
    for(var i=0u;i<params.counts.y;i++){
        let f=params.flashes[i];
        let a=f.point.z;
        if a>=0. && a<12. {
            let q=(px-f.point.xy)/z;
            let kick=scorch(q,a);
            offset+=q/max(length(q),1.)*kick*(4.2-.25*a);
        }
    }
    let original=world(px+offset*z);
    let lum=dot(original,vec3f(.2126,.7152,.0722));
    // Use photometric darkening to keep metal silhouettes and burning tanks readable.
    let wet=mix(original,vec3f(lum),.26)*vec3f(.451,.558,.759)+vec3f(.008,.026,.063);
    let hot=smoothstep(.32,.82,original.r-original.b)*smoothstep(.48,.92,original.r);
    var base=mix(original,wet,sky.strength*(1.-hot*.85));
    base+=sky.mist*vec3f(.118,.177,.252);
    var tint=vec3f(0.);
    var cover=0.;
    var peak=0.;
    var shadow=0.;
    var haze=vec3f(0.);
    // Draw in stable world depth order so different cells can cross without popping.
    for(var i=0u;i<params.counts.y;i++){
        let f=params.flashes[i];
        let pt=(px-f.point.xy)/z;
        let cell=vapour(pt,f,z,params.clock.y);
        let alpha=cell.alpha;
        tint=mix(tint,cell.color,alpha);
        cover+=alpha*(1.-cover);
        peak=max(peak,cell.color.b*alpha);
        shadow=max(shadow,cell.shade);
        haze+=cell.haze;
    }
    base*=1.-shadow*.245;
    var glow=vec3f(0.);
    var front=vec3f(0.);
    var dark=0.;
    var flash=0.;
    var scatter=vec3f(0.);
    for(var i=0u;i<params.counts.y;i++){
        let f=params.flashes[i];
        let pt=(px-f.point.xy)/z;
        let age=f.point.z;
        let seed=f.point.w;
        let ground=pt*vec2f(1.,1.96);
        let distance2=dot(ground,ground);
        let summit=f.origin.zw;
        let tip=pt-summit;
        let column=pt.y/summit.y;
        let winding=rnd(seed+73.);
        let reach=length((f.origin.xy-f.point.xy)/z);
        let master=gate(4.,50.,reach);
        let weight=.74+.24*winding+.22*master;
        let energy=intensity(age)*weight;
        let lead=smoothstep(-7.,-1.,age)*gate(-.1,.0,age);
        if age<13. && age>=-7.{
            // Core daylight bleaches locally. The far side of the map never flashes white.
            let glow_amt=exp2(-distance2/29614.)*energy;
            let sky_splash=pulse(tip,vec2f(78.,51.));
            let heat=(.22+min(1.,peak)*.18)*sky_splash*(energy+.32*lead);
            scatter+=heat*vec3f(.16,.295,.641);
            let bounce=exp2(-distance2/4298.)*energy;
            flash+=glow_amt*.36;
            glow+=(.21+lum*.447)*glow_amt*vec3f(.368,.672,1.272)+bounce*vec3f(.22,.363,.54);
            if age<=8. && column>=-.055 && column<=1.06 {
                let arc=branch(pt,summit,seed);
                let reveal=select(1.,smoothstep(.39,1.,column)*lead*.49,age<0.);
                let buried=mix(1.,.18,cover*smoothstep(.66,1.013,column));
                let ion=vec3f(.107,.336,1.21);
                let outer=arc.b*ion*.878+arc.g*vec3f(.371,.79,1.58)*.857;
                let width=arc.r*white*1.62+arc.a*white+outer;
                let faint=lead*(arc.a*.41+arc.r*.5);
                let flicker=(.24*exp2(-2.4*(age-3.)*(age-3.))+exp2(-1.46*max(age,0.)));
                let light=select(width*flicker,white*faint+outer*.57*lead,age<0.);
                front+=light*reveal*buried*weight;
                // A one-tick negative afterimage follows the brilliant return stroke.
                if age==1. {
                    dark=max(dark,min(1.,(.91*arc.r+.87*arc.a+.26*arc.g)*buried));
                }
                if age>=0. {
                    let side=pt.x-summit.x*column;
                    glow+=cold*exp2(-side*side/3552.)*energy*.088;
                }
            }
            if age>=0.{
                let size=176.+winding*73.+17.*master;
                let q=turn(ground,seed*.207)/size;
                let fan=art(30u+u32(seed)%6u,q+.5);
                let fade=gate(.29,.486,length(q)-age*.047)*gate(1.,11.,age);
                glow+=(fan.x*white*1.28+fan.y*cold+fan.z*electric*.86)*fade*(.86+.19*cos(age*2.));
                let rad=scorch(pt,age);
                glow+=rad*vec3f(.08,.244,.37)*(.42+lum);
                let puddle=exp2(-distance2/950.)*exp(-age*.517);
                glow+=vec3f(.585,.977,1.73)*puddle;
                front+=white*(pulse(pt,vec2f(8.,9.))+pulse(pt,vec2f(79.,1.513))*.82)*energy;
            }
        }
        if age>=0. && all(abs(pt)<vec2f(155.,189.)){
            let im=plate(pt,age,154.+31.*winding+23.*master,select(-1.,1.,rnd(seed+87.)>.5));
            let grading=mix(vec3f(1.04,1.082,1.115),vec3f(.68,.755,.91),smoothstep(5.,22.,age)*sky.strength);
            base=mix(base,im.rgb*grading,im.a);
            front+=embers(pt,age,seed)*(.67+.34*winding);
            let ash=exp2(-distance2/1760.)*smoothstep(3.,11.,age)*gate(12.,43.,age);
            glow+=ash*fire*(.24+.077*cos(age*1.3))*(.39+lum);
        }
    }
    let city_light=clamp(flash,0.,.83);
    base+=glow;
    base=base*(1.-cover)+tint+scatter*(.69+.31*cover)+haze;
    // Weighted exposure avoids clipping an entire cloud bank on nearby simultaneous strikes.
    base+=front;
    base=mix(base,vec3f(.027,.026,.087),dark*.94);
    if sky.rain>.002 {
        let rain=needles(sky.wind,params.clock.y,.32,0.)*.46+needles(sky.wind,params.clock.y,.34,1.)*.72;
        let visible=sky.rain*(1.-cover*.85);
        base+=vec3f(.53,.704,.93)*visible*rain*(.47+city_light);
    }
    let over=max(base-.82,vec3f(0.));
    var out_rgb=min(base,vec3f(.82))+.18*(1.-exp(-over/.18));
    // Exactly preserve unchanged pixels as the storm fades offscreen.
    out_rgb=mix(base,out_rgb,clamp(sky.strength+cover+length(glow+front)*.42,0.,1.));
    out_rgb=clamp(out_rgb,vec3f(0.),vec3f(1.));
    if params.clock.z>.5 {out_rgb=srgb_decode(out_rgb);}
    return vec4f(out_rgb,1.);
}
