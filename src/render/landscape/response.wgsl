// A coverage-preserving height blend. The weights stay at the authored
// endpoints, while raised grains break up the otherwise airbrushed border.
fn transition(t:f32, top:vec4f, base:vec4f, gain:f32)->f32{
    let dh=(top.a-base.a)*0.56+dot(top.rgb-base.rgb,vec3f(0.23,0.39,0.15));
    return saturate(t+gain*(t*(1.-t))*2.26*clamp(dh,-0.58,0.58));
}

// Direct response of rough vegetation, damp loam, exposed rock, wet
// bitumen and ice. The half-vector and AO use stable object space and
// prefiltered gradients. No sampling of an adjacent sprite's silhouette.
fn substrate_response(rgb:vec3f, s:Survey, kind:u32, q:vec2f, moisture:f32, snow:f32,
                      layers:vec4f, micro:vec3f, rise:vec2f)->vec3f {
    let strength=geo.finish.x;
    if strength<=0. || kind==5u {return rgb;}
    let pavement=kind==6u;
    let road=kind==3u;
    let hard=pavement || road;
    let rock=select(layers.y,1.,kind==2u);
    let soil=select(layers.x,1.,kind==7u);
    let wet=smoothstep(0.33,0.97,moisture)*(1.-snow);
    let pebbles=mix(micro.x,micro.y,soil);
    let height=mix(pebbles,micro.z,rock);
    let shadow=smoothstep(0.59,0.90,1.-height);
    let valley=layers.w*(1.-0.65*length(rise));
    let pools=saturate(layers.z+wet*(0.19+0.77*valley+shadow*0.24));
    let cavity=(shadow*0.075+0.076*max(valley,0.))*(1.-snow);
    var rough=mix(0.89,0.72,soil);
    rough=mix(rough,0.62,rock);
    if hard {rough=select(0.64,0.73,pavement);}
    rough=mix(rough,0.23,pools);
    rough=mix(rough,0.61,snow);
    let normal=normalize(s.material_normal+earth_normal(rise*0.38)-vec3f(0.,0.8660254,0.50));
    let halfway=normalize(solar_normal()+vec3f(0.,0.,1.));
    let ndh=saturate(dot(normal,halfway));
    let light=geo.sun.z;
    let specular=pow(ndh,mix(67.,5.,rough))*(1.-rough);
    let fine=smoothstep(0.47,1.21,camera.zoom);
    let scale=select(0.044+wet*0.137,0.071+wet*0.23,hard);
    let spec=specular*(scale+0.14*pools)*light*(1.-saturate(s.mark.g+s.mark.a));
    let sparkle=smoothstep(0.957,0.997,geo_grain(floor(q*20.72)).x)*snow*fine*ndh*ndh;
    let reflected=vec3f(0.82,0.90,1.)*(spec+sparkle*0.091)*select(1.,0.29,kind==2u);
    var col=rgb*(1.-cavity*(1.-pools*0.74));
    if hard && snow<0.95 && fine>0. {
        let exposed=1.-smoothstep(0.005,0.082,min(rgb.g-rgb.r,rgb.g-rgb.b));
        let grit=geo_grain(floor(q*29.32)).z-0.5;
        let wear=smoothstep(0.36,0.75,micro.y+grit*0.16);
        let roughness=0.965+0.099*grit+0.094*wear;
        let dry=rgb*roughness+vec3f(0.039,0.032,0.023)*wear;
        col=mix(col,dry*(1.-wet*0.106),fine*exposed*(1.-snow)*0.72);
    }
    return mix(rgb,col+reflected,strength);
}
