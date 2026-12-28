// A bounded layer above the ground, evaluated only where the tactical mask
// is known. The camera never enters the field lookup or the advection clock.
fn valley_air(p:vec2f,cell:vec2f)->vec4f {
    let dims=vec2f(textureDimensions(geo_field));
    let coord=clamp(cell,vec2f(0.5),dims-0.5)/dims;
    let base=textureSampleLevel(geo_field,geo_sampler,coord,0,0.);
    let level=base.r*255.-128.;
    let bank=textureSampleLevel(geo_field,geo_sampler,coord,2,0.).g;
    let valley=1.-smoothstep(-0.5,5.8,level);
    let riparian=1.-smoothstep(0.38,0.88,bank);
    let wooded=woodland_at(cell,level);
    let wind=geo.plants.z+geo.air.x;
    let time=geo.drift.z;
    let breeze=vec2f(-time*(0.018+geo.plants.z*0.041),time*0.004);
    let field=p*vec2f(0.00146,0.0041)+geo.drift.xy;
    let cloud=sea_tex(field*0.65+breeze,2.);
    let detail=sea_tex(field*vec2f(1.41,2.03)+cloud.rg*0.18+breeze*1.63,1.43);
    let pockets=smoothstep(0.24,0.77,0.62*cloud.b+0.38*detail.b);
    let mist=(0.16+0.64*riparian+0.41*wooded+0.12*geo.climate.y)
        *(0.31+valley*0.69)*(0.38+0.62*pockets);
    let dusk=geo.sky.y;
    let dark=geo.sky.x;
    let weather=geo.air.y+geo.air.z;
    let direction=normalize(vec2f(geo.sun.x,0.97));
    let shaft=vec2f(dot(p,direction),dot(p,vec2f(-direction.y,direction.x)));
    var scatter=0.;
    let fine=smoothstep(0.16,0.46,view_detail());
    if dusk>0.03 && geo.haze.x>0.01 && fine>0. {
        // Warm shafts are interrupted by open sky. Only a softly scattered
        // fraction of sunlight reaches the air between two wooded banks.
        let rays=sea_tex(shaft*vec2f(0.00077,0.0051)+geo.drift.xy+breeze*0.46,1.4);
        let sky_gap=smoothstep(0.32,0.79,rays.b+0.22*(detail.g-0.5));
        scatter=fine*sky_gap*dusk*(0.19+0.81*wooded)*(1.-0.83*geo.air.w)*geo.sun.z;
    }
    let cold=mix(vec3f(0.56,0.68,0.74),vec3f(0.83,0.86,0.91),geo.air.z);
    let light=mix(cold,vec3f(0.98,0.69,0.41),saturate(dusk*0.34+scatter*0.81))
        *mix(vec3f(1.),vec3f(0.32,0.45,0.64),dark);
    let density=geo.haze.x*(0.49*mist+0.36*scatter+0.08*weather);
    let flash=geo.haze.z*smoothstep(0.34,0.79,cloud.b+0.12*detail.b)*0.28;
    var haze=vec4f(light*density+vec3f(0.81,0.88,1.)*flash,density+flash);
    if geo.haze.y>0. || geo.air.z>0.16 {
        let squall=sea_tex(field*vec2f(0.75,1.5)+vec2f(-time*0.21,time*0.021)+cloud.rg*0.32,1.21);
        let band=smoothstep(0.19,0.76,squall.b*0.76+detail.b*0.24);
        let layer=geo.haze.y*0.64+geo.look.x*geo.air.z*geo.air.x*0.39*geo.detail.x;
        let volume=layer*(0.31+0.69*band)*(1.-0.41*wooded);
        let dust=mix(vec3f(0.67,0.405,0.185),vec3f(0.91,0.72,0.38),squall.b);
        let veil=mix(cold,dust,select(0.,1.,geo.haze.y>0.));
        haze+=vec4f(veil*(1.-0.68*dark),1.)*volume;
        if geo.haze.y>0. && geo.look.w>0.31 {
            let sand=vec2f(p.x-124.*time,p.y-11.*time*wind)*vec2f(0.25,1.);
            let grit=geo_grain(floor(sand));
            let strand=smoothstep(0.92,1.,grit.x)*smoothstep(0.16,0.35,fract(sand.x))*
                (1.-smoothstep(0.49,0.91,fract(sand.x)))*volume;
            haze+=vec4f(veil*(0.45+grit.y),1.)*strand;
        }
    }
    if geo.haze.w>0. && riparian<0.5 {
        // Thin, rising dust over dry open land, shaded by relief and trees.
        let thermal=sea_tex(field*vec2f(2.8,1.6)+vec2f(-time*0.022,time*0.12)+detail.rg*0.12,1.1);
        let plumes=smoothstep(0.51,0.88,thermal.b+0.38*(cloud.g-0.5));
        let amount=geo.haze.w*plumes*0.19*(1.-wooded)*(1.-smoothstep(0.05,0.49,riparian));
        haze+=vec4f(0.87,0.69,0.43,1.)*amount;
    }
    return haze;
}
