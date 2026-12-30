fn weather_sheet(uv:vec2f,roll:f32,bank:f32)->vec2f {
    let squall=sea_tex(uv,1.9).b;
    let bands=smoothstep(0.29,0.76,0.79*squall+0.21*roll);
    return vec2f((0.12+0.88*bank)*(0.19+0.81*bands),squall);
}

// Projected height and its signed gradients already include folds in the
// terrain. Only sample the receiving column, never a neighbouring hidden
// cell, live depth, or the contents of an actor or reflection buffer.
fn valley_air(p:vec2f,cell:vec2f,front:WeatherFront,fine:f32)->vec4f {
    let dims=vec2f(textureDimensions(geo_field));
    let coord=clamp(cell,vec2f(0.5),dims-0.5)/dims;
    let base=textureSampleLevel(geo_field,geo_sampler,coord,0,0.);
    let shape=textureSampleLevel(geo_field,geo_sampler,coord,2,0.);
    let level=base.r*255.-128.;
    let rise=(vec2f(base.g,shape.r)*255.-128.)/84.;
    let bend=(shape.a*255.-128.)/84.;
    let distance=(shape.g*255.-128.)/32.;
    let wooded=woodland_at(cell,level);
    let hollow=smoothstep(0.02,0.51,bend);
    let brow=smoothstep(0.02,0.49,-bend);
    let slope=smoothstep(0.11,0.87,length(rise));
    let low=1.-smoothstep(-0.35,5.85,level);
    let shore=(1.-smoothstep(0.25,3.91,distance))*(0.31+0.69*smoothstep(-3.96,-0.83,distance));
    let damp=geo.climate.y;
    let dark=geo.sky.x;
    let time=geo.drift.z;
    let rain=geo.air.y;
    let flakes=geo.air.z;
    let volume=geo.look.x*geo.detail.x;
    let storm=geo.air.x;
    let breeze=geo.plants.z+0.48*geo.plants.w;
    let night=mix(vec3f(1.),vec3f(0.26,0.38,0.57),dark);

    // Slow near-ground filaments collect in concavities, skim the bank,
    // then break up over the channel. Exposed rock and ridges stay sharp.
    let drift=vec2f(-time*(0.004+0.011*breeze),-time*0.004);
    let uv=p*vec2f(0.00056,0.00134)+geo.drift.xy+drift;
    let roll=sea_tex(uv+0.08*front.warp,2.32);
    var pockets=roll.b;
    if fine>0. && geo.haze.x>0. {
        let silk=sea_tex(uv*vec2f(2.87,2.09)+0.14*(roll.rg-0.5)+drift*0.32,1.69);
        pockets=mix(pockets,silk.b,0.31*fine);
    }
    let bank=smoothstep(0.27,0.74,pockets+0.077*(front.bank-0.5));
    let shelter=(1.-0.74*brow)*(1.-0.62*slope);
    let source=0.04+0.68*shore+0.28*wooded+0.47*hollow+0.16*damp*low;
    let mist=source*(0.21+0.79*low)*shelter*(0.19+0.81*bank);

    // In an isometric view there is no screen-space horizon. Estimate
    // extra path length behind a rising foreground shoulder from the local
    // down-screen gradient. Never fade the top edge of the viewport.
    let shoulder=smoothstep(0.025,0.62,dot(rise,vec2f(0.707107)));
    let grazing=max(geo.sky.y,0.74*smoothstep(0.74,1.83,abs(geo.sun.x))*(1.-dark));
    let depth=(0.17*shoulder+0.115*hollow+0.057*low)*(1.-0.82*brow);
    let perspective=depth*(0.16+0.84*grazing)*(0.52+0.48*bank);

    // A pair of fixed oblique projections keeps shafts pinned to the map
    // as the sun turns. Cross zero only when their weight has faded out.
    let slant=smoothstep(0.56,1.55,abs(geo.sun.x));
    let beam=slant*grazing*(1.-dark)*(1.-0.83*geo.air.w*front.bank)*fine;
    var scatter=0.;
    var sunlight=1.;
    if beam>0. && geo.haze.x>0. {
        // The baked horizon is in physical cell coordinates. Undo the
        // elevation shift before sampling it at the visible receiver.
        let physical=clamp(cell+level*0.5,vec2f(0.5),dims-0.5);
        let opening=smoothstep(0.64,1.,valley_light(physical).r);
        sunlight=mix(1.,opening,slant*fine*(1.-dark));
        let axis=vec2f(select(-0.84,0.84,geo.sun.x>0.),0.543);
        let q=front.q+vec2f(0.,time*1.1);
        let shaft=vec2f(dot(q,axis),dot(q,vec2f(-axis.y,axis.x)));
        let rays=sea_tex(shaft*vec2f(0.00032,0.00245)+geo.drift.xy,1.74);
        let gap=smoothstep(0.40,0.77,rays.b+0.12*(pockets-0.5));
        let solar=vec2f(geo.sun.x+geo.sun.y,geo.sun.y-geo.sun.x)*0.707107;
        let exposed=smoothstep(-0.53,0.25,dot(rise,solar));
        let broken=0.13+0.57*wooded+0.34*shore+0.36*front.bank*(1.-front.bank);
        scatter=beam*gap*broken*exposed*opening*(1.-0.43*hollow);
    }
    let frost=saturate(flakes+0.31*geo.climate.x);
    let cold=mix(vec3f(0.49,0.64,0.73),vec3f(0.78,0.84,0.91),frost);
    let amber=vec3f(0.99,0.68,0.36);
    let light=mix(cold,amber,0.34*grazing*sunlight)*(1.-0.26*geo.air.w*front.bank)*night;
    let density=geo.haze.x*(0.56*mist+perspective);
    let direct=geo.haze.x*0.43*scatter;
    var haze=vec4f(light,1.)*density+vec4f(amber,1.)*direct;
    let flash=geo.haze.z*front.bank*smoothstep(0.42,0.81,roll.b+0.12*pockets)*0.25;
    haze+=vec4f(0.81,0.88,1.,1.)*flash;

    // A thaw can show both rain and snow. Crossfade the two sheets, never
    // their coordinates, or a remote bank would race across the map.
    let dust=geo.haze.y;
    let track=front.q;
    let warp=geo.drift.yx+0.063*(roll.rg-0.5);
    if rain>0.002 {
        let falling=vec2f(track.x-track.y*(0.065+0.20*breeze),track.y-time*62.);
        let sheet=weather_sheet(falling*vec2f(0.00157,0.00036)+warp,roll.b,front.bank);
        let shower=volume*rain*sheet.x*(0.19+0.14*storm);
        haze+=vec4f(vec3f(0.36,0.49,0.61)*night,1.)*shower;
    }
    // Dry grains and spindrift travel along the ground and leave a
    // sheltered wake behind wood and raised banks.
    if flakes+dust>0.002 {
        let blowing=vec2f(track.x-time*48.,track.y-0.125*track.x);
        let sheet=weather_sheet(blowing*vec2f(0.00043,0.00261)+warp,roll.b,front.bank);
        let lee=(1.-0.49*wooded)*(1.-0.41*hollow);
        let snow=volume*flakes*sheet.x*(0.20+0.37*storm)*lee;
        haze+=vec4f(cold*night,1.)*snow;
        if dust>0. {
            let sand=mix(vec3f(0.63,0.37,0.16),vec3f(0.91,0.69,0.37),sheet.y);
            let amount=dust*(0.09+0.64*sheet.x)*lee;
            haze+=vec4f(sand*night,1.)*amount;
            if fine>0. {
                let grains=blowing*vec2f(0.25,1.);
                let grit=geo_grain(floor(grains));
                let strand=smoothstep(0.92,1.,grit.x)*smoothstep(0.16,0.35,fract(grains.x))
                    *(1.-smoothstep(0.49,0.91,fract(grains.x)))*fine;
                haze+=vec4f(sand*night*(0.45+grit.y),1.)*(strand*amount);
            }
        }
    }
    if geo.haze.w>0. && distance>0. {
        let thermal=sea_tex(uv*vec2f(4.1,3.2)+vec2f(0.,time*0.12)+roll.rg*0.12,1.1);
        let plumes=smoothstep(0.51,0.88,thermal.b+0.38*(roll.g-0.5));
        let amount=geo.haze.w*plumes*0.19*(1.-wooded)*smoothstep(0.,3.,distance);
        haze+=vec4f(0.87,0.69,0.43,1.)*amount;
    }
    return haze;
}
