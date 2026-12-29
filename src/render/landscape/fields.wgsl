// The water pass keeps its existing submerged gravel treatment. Resolve
// exposed stones in world space, preserving the original centres at all
// zooms. Fade subpixel highlights before the silhouette.
fn land_gravel(col:vec3f, p:vec2f, weight:f32, close:f32) -> vec3f {
    if weight<=0. {return col;}
    let pixels=camera.zoom/geo.detail.y;
    let resolved=smoothstep(0.26,0.79,pixels);
    if resolved<=0. {return col;}
    if close<=0. {return mix(col,geo_pebbles(col,p,weight),resolved);}
    let g=p*4.65;
    let h=geo_grain(floor(g));
    if h.x>=weight {return col;}
    let local=fract(g)-0.5;
    let inset=1.-smoothstep(0.404,0.50,max(abs(local.x),abs(local.y)));
    let q=local-(h.yz-0.5)*0.45;
    let size=0.13+0.10*h.y;
    let aa=clamp(0.062/pixels,0.026,0.12);
    let face=q*vec2f(1.,1.30);
    let d=length(face);
    let level=close*geo.finish.x;
    let shape=1.-smoothstep(size-mix(0.055,aa,level),size+mix(0.07,aa,level),d);
    let density=mix(1.,inset*smoothstep(h.x,h.x+0.053,weight),level);
    let axis=solar_axis();
    let ray=axis*inverseSqrt(0.49+dot(axis,axis));
    let diffuse=-dot(face,ray)/size;
    let tone=0.90+0.52*h.z;
    let shade=mix(tone-2.2*(q.x+q.y),clamp(tone+0.76*diffuse*geo.sun.z,0.38,1.62),level);
    let foot=length(face-ray*(0.068*level));
    let contact=(1.-smoothstep(size-aa,size+0.086+aa,foot))*(1.-shape);
    let stone=col*vec3f(0.87,0.87,0.89)*shade;
    let base=col*(1.-contact*level*0.38);
    return mix(col,mix(base,stone,shape*0.86),density*resolved);
}

// A compacted grit band crosses the road mask. The ditch on its outside
// holds dark sediment in rain while the highest grains stay exposed.
// The original markings and TMP shadows remain visible through the verge.
fn road_margin(col:vec3f, art:vec3f, paving:f32, soil:vec4f, stone:vec4f,
               dist:f32, rain:f32, amount:f32, grains:vec4f) -> vec3f {
    if amount<=0. {return col;}
    let luma=dot(art,vec3f(0.28,0.57,0.15));
    let stripe=smoothstep(0.47,0.69,luma);
    let lane=mix(1.,(1.-stripe)*smoothstep(0.08,0.24,luma),paving);
    let crest=smoothstep(0.041,0.39,grains.z);
    let sink=saturate(-grains.z+grains.w*3.);
    let offset=dist+0.24*(soil.a-0.5)+0.15*(stone.a-0.5)+0.058*sink-0.081*crest;
    let outside=1.-smoothstep(0.54,0.85,abs(dist));
    let grit=1.-smoothstep(0.041,0.30,abs(offset-0.064));
    let drain=1.-smoothstep(0.04,0.215,abs(offset-0.326));
    let aggregate=mix(soil.rgb,stone.rgb,0.31+0.52*crest);
    let gravel=aggregate*(0.93+0.19*crest-0.34*rain);
    let packed=soil.rgb*vec3f(0.87,0.80,0.76)*(1.-rain*(0.19+0.31*sink));
    let ditch=mix(col,packed,drain*(0.12+0.43*rain+0.16*sink));
    let fringe=mix(ditch,gravel,grit*(0.21+0.57*crest));
    return mix(col,fringe,amount*outside*lane);
}

// Mown turns at the parcel edge, small missing stalks and rough furrows.
// All detail is anchored to the land. Avoid a high contrast line at each
// cell boundary and fade rows that would alias at the current view scale.
fn furrow(x:f32,grain:f32,noise:f32)->vec3f {
    let ridge=abs(fract(x)-0.5);
    let seed=geo_grain(vec2f(floor(x),11.)).x;
    return vec3f(1.-smoothstep(0.14,0.49,ridge+0.14*(grain-0.5)+0.09*noise),
                 seed, sin(x*6.28318));
}

fn farmland(base:vec3f,p:vec2f,mask:f32,grass:vec4f,soil:vec4f,frost:vec3f,
            climate:vec4f,noise:vec3f)->vec3f{
    let rain=climate.x;
    let snow=climate.y;
    let banks=max(climate.z,climate.w);
    let edge=mask+noise.y*0.084+noise.z*0.081;
    let area=smoothstep(0.62,0.83,edge)*(1.-smoothstep(0.12,0.89,banks));
    if area<=0. {return base;}
    let head=smoothstep(0.71,0.845,edge);
    let field=p+geo.drift.xy+noise.z*0.21;
    let pos=(field+0.021*sin(p.yx*1.64)+noise.y*0.027)*3.7;
    let close=smoothstep(0.48,1.11,camera.zoom);
    let stalk=mix(0.5,surface_grain(field*vec2f(15.,12.)),close);
    // Blend the two signals, never their phase. A gradual change of UV
    // direction between distant plots would pinch the outer rows.
    let orientation=smoothstep(0.89,0.955,mask);
    let stripe=mix(furrow(pos.y,stalk,noise.y),furrow(pos.x,stalk,noise.y),orientation);
    let seed=stripe.y;
    let cut=smoothstep(0.23,0.48,seed+0.19);
    let growth=(0.16+0.84*head)*(0.78+0.22*cut);
    let row=stripe.x;
    let satin=0.88+0.38*noise.x+0.33*grass.a+0.16*noise.y;
    let stubble=vec3f(0.53,0.40,0.19);
    let new_shoots=vec3f(0.35,0.51,0.16);
    let straw=mix(vec3f(0.56,0.57,0.18),vec3f(0.85,0.67,0.29),
                  saturate(0.45+0.76*noise.x+0.56*(seed-0.5)));
    let dry=mix(straw,stubble,geo.options.x);
    let blade=mix(dry,new_shoots,geo.options.y)*satin;
    let loam=soil.rgb*vec3f(1.02,0.99,0.81)*(0.73+0.42*soil.a);
    let planting=growth*mix(0.59,row,close)*(1.-0.65*geo.sky.w);
    let tops=mix(loam,blade,planting);
    let axis=solar_axis();
    let incidence=mix(axis.y,axis.x,orientation)*inverseSqrt(0.64+dot(axis,axis));
    let slope=mix(0.071,0.23*incidence*geo.sun.z,geo.finish.x);
    let light=1.+close*((stalk-0.5)*0.19+slope*stripe.z);
    let iced=saturate(snow*(1.05-0.16*planting)+snow*noise.y*0.17);
    // Even a continuous blanket follows the tilled ridges. Compress
    // their contrast in winter and keep both slopes inside the snow range.
    let relief=close*head*(0.086*(row-0.61)+0.55*slope*stripe.z+0.054*(seed-0.5));
    let frozen=frost*(0.972+relief);
    let wheat=mix(tops*light*(1.-0.26*rain),frozen,iced);
    return mix(base,wheat,area*geo.cover_clock.w);
}

// A worn pass cuts between rocky shoulders. The light strip recedes into
// native soil at the landing. No directional decals or navigability hints
// are drawn on an ordinary hillside or a bridge.
fn passage(base:vec3f,p:vec2f,cut:f32,soil:vec4f,stone:vec4f,snow:f32,
           rain:f32,warp:vec2f,rise:vec2f,road:f32)->vec3f{
    let steep=smoothstep(0.13,0.77,length(rise));
    let approach=smoothstep(0.79,1.91,road);
    let fine=surface_grain((p+0.13*warp)*vec2f(15.5,13.2));
    let grain=(fine-0.5)*smoothstep(0.45,1.65,camera.zoom);
    let crest=cut+0.088*warp.x+0.15*(stone.a-0.5)+0.048*grain;
    let shoulder=smoothstep(0.17,0.54,crest)*(1.-smoothstep(0.59,0.81,crest));
    let gravel=stone.rgb*(0.69+0.61*stone.a+0.25*grain);
    let centre=smoothstep(0.43,0.86,crest);
    let path=soil.rgb*vec3f(1.21,1.17,1.05)+vec3f(0.10,0.082,0.047);
    let hue=mix(gravel*vec3f(0.94,0.92,0.87),path,centre);
    let face=hue*(1.+0.18*grain-0.18*rain-0.22*shoulder+0.13*steep);
    let pale=mix(face,vec3f(0.72,0.76,0.81)*(0.63+0.31*soil.a),snow*0.65);
    let amount=smoothstep(0.11,0.69,crest)*approach*clamp(geo.sun.w,0.,1.);
    return mix(base,pale,(0.68+0.17*steep)*amount);
}
