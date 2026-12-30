// Colour only. The terrain cache owns this pass, so all positions are projected
// world positions and the only changing inputs are the cached climate and palette.
// The fourth plane stores physical roots (not the projected land or its category).
fn floor_site(cell:vec2i)->vec2f {
    let site=textureLoad(geo_field,cell,3,0).rg;
    // Named roots encode scale and species in RG. Use an ordinary
    // understory value before filtering so a larger ID or scale cannot
    // turn the neighbouring cells into a dense patch of forest.
    return select(site,vec2f(0.40,4./255.),site.g>=63.5/255.);
}

fn woodland_at(p:vec2f, level:f32) -> f32 {
    if geo.plants.x<=0. || textureNumLayers(geo_field)<4u {return 0.;}
    let dims=vec2f(textureDimensions(geo_field));
    let center=clamp(p+level*0.5,vec2f(0.5),dims-0.5);
    var roots:vec2f;
    if geo.homes[0].z>0. {
        let cell=center-0.5;
        let lo=vec2i(cell);
        let hi=min(lo+vec2i(1),vec2i(dims)-vec2i(1));
        let t=fract(cell);
        let a=mix(floor_site(lo),floor_site(vec2i(hi.x,lo.y)),t.x);
        let b=mix(floor_site(vec2i(lo.x,hi.y)),floor_site(hi),t.x);
        roots=mix(a,b,t.y);
    } else {
        roots=textureSampleLevel(geo_field,geo_sampler,center/dims,3,0.).rg;
    }
    // The reed bed also uses R. Only terrestrial sites (codes 3 and 4)
    // contribute to the forest floor, with a soft transition at a clearing.
    return smoothstep(0.10,0.86,roots.r)*smoothstep(1.65,2.91,roots.g*255.);
}

// One bounded, randomly oriented leaf or a forked twig. Centres are inset so
// neither the stroke nor its shade needs to search neighbouring sites.
fn forest_litter(base:vec3f, world:vec2f, abundance:f32, autumn:f32, fine:f32) -> vec3f {
    let grid=mat2x2f(vec2f(3.15,1.82),vec2f(-1.82,3.15))*world+geo.drift.xy*113.;
    let h=geo_grain(floor(grid));
    let chance=smoothstep(h.x,h.x+0.09,abundance);
    let q=fract(grid)-0.5-(h.yz-0.5)*0.21;
    let dir=normalize(vec2f(h.y-0.5,abs(h.z-0.5)+0.021));
    let x=dot(q,dir);
    let y=dot(q,vec2f(-dir.y,dir.x));
    let width=0.042/max(0.46,camera.zoom);
    let blade=abs(y)+abs(x)*(0.36+0.18*h.z)-0.094;
    let stick=max(abs(x)-0.29,abs(y+abs(x)*0.22)-0.042);
    let spur=max(abs(x-0.083)-0.084,abs(y-x*0.57)-0.035);
    let twig=h.z<0.20;
    let d=select(blade,min(stick,spur),twig);
    let ink=1.-smoothstep(-width,width,d);
    let copper=mix(vec3f(0.43,0.33,0.13),vec3f(0.83,0.39,0.066),autumn);
    let tint=select(copper*(0.71+0.49*h.y),vec3f(0.23,0.14,0.076),twig);
    let fold=1.18-0.51*smoothstep(-0.06,0.06,y);
    return mix(base,tint*fold,ink*chance*fine);
}

// Chipped, partly buried stones at the end of a runnel. Use flat facets,
// a shaded underside and a contact rim distinct from the smaller round gravel.
fn talus_chips(base:vec3f, world:vec2f, rock:vec3f, density:f32, fine:f32) -> vec3f {
    let grid=mat2x2f(vec2f(2.32,0.35),vec2f(-0.46,3.17))*world-geo.drift.xy*75.;
    let h=geo_grain(floor(grid));
    let chance=smoothstep(h.x,h.x+0.08,density);
    let q=fract(grid)-0.5-(h.yz-0.5)*0.29;
    let v=vec2f(q.x+q.y*(h.z-0.5)*0.83,q.y);
    let d=max(max(abs(v.x),abs(v.y)*1.06),dot(abs(v),vec2f(0.67,0.72)));
    let r=0.104+0.124*h.y;
    let aa=0.047/max(0.45,camera.zoom);
    let cap=1.-smoothstep(r-aa,r+aa,d);
    let edge=1.-smoothstep(r,r+0.096,d);
    let axis=geo.scars.zw;
    let sun=axis*inverseSqrt(0.52+dot(axis,axis));
    let light=mix(v.x*0.53+v.y,dot(v,sun),grain_lod());
    let facet=1.28-0.58*smoothstep(-0.019,0.073,light)
                  +0.21*smoothstep(-0.12,0.05,v.x-v.y);
    let rubble=mix(base*(1.-edge*0.43),rock*facet,cap);
    return mix(base,rubble,fine*chance);
}

// A short uphill sample separates the turf at the upper edge from the fan
// below a face. The original TMP luminance still describes the major facets.
// The same warped joints carry moisture down the face and out onto the apron.
fn rock_exposure(base:vec3f, p:vec2f, world:vec2f, art:vec3f, terrain:vec4f, shape:vec4f,
                 grass:vec4f, soil:vec4f, stone:vec4f, frost:vec3f, warp:vec2f,
                 rain:f32, snow:f32, face:f32, exposed:f32, fine:f32, snowpack:f32) -> vec3f {
    // Do not fetch a neighbour on open ramps. Fade its contribution before
    // the last nonzero rock texel so the apron cannot end on a cell border.
    let margin=smoothstep(0.02,0.16,max(terrain.b,shape.a));
    var above=0.;
    if margin>0. {
        let dims=vec2f(textureDimensions(geo_field));
        let back=clamp(p-0.54,vec2f(0.5),dims-0.5)/dims;
        above=textureSampleLevel(geo_field,geo_sampler,back,0,0.).b*margin;
    }
    let steep=smoothstep(0.12,0.65,terrain.g);
    let rough=smoothstep(0.09,0.77,terrain.b);
    let crest=smoothstep(0.015,0.41,terrain.b-above+warp.x*0.14)*rough;
    let toe=saturate(1.5*(above-terrain.b)+0.93*shape.a);
    let fan=toe*smoothstep(0.04,0.39,above+terrain.g)*smoothstep(0.02,0.16,max(terrain.b,terrain.g));
    // Roughness also marks packed sand on level trails. Reserve long
    // vertical joints for an actual wall or an inclined outcrop.
    let bank=max(face,exposed*rough*0.58*steep);
    let relief=geo.finish.x;
    let erosion=geo.finish.z;
    let wall=world+vec2f(0.28*warp.y,warp.x*0.56+warp.y*0.23);
    // A second use for the stationary, precomputed cellular edge distance.
    // Long vertical blocks interrupt the bedding instead of outlining each tile.
    let slab=sea_tex(wall*vec2f(0.285,0.094)+geo.drift.xy,0.87);
    let joint=1.-smoothstep(0.025,0.31,slab.a);
    let phase=wall.y*2.81+wall.x*0.33+0.70*slab.b+0.32*soil.a;
    let seam=abs(fract(phase)-0.5);
    let ledge=abs(fract(phase+0.19)-0.5);
    let bed=(1.-smoothstep(0.016,0.168,seam))*smoothstep(0.04,0.69,stone.a);
    let shelf=(1.-smoothstep(0.012,0.18,ledge))*(1.-joint);
    let facets=0.83+0.31*slab.r+0.25*(stone.a-0.5);
    let luma=dot(art,vec3f(0.28,0.57,0.15));
    let shade=mix(0.88,clamp(0.39+1.13*luma,0.40,1.14),face);
    let mineral=mix(vec3f(0.76,0.81,0.85),vec3f(1.18,1.11,0.98),slab.b);
    let cut=stone.rgb*mineral*shade*facets;
    var color=mix(base,cut,relief*bank*0.54*(1.-snow));
    color*=1.+relief*bank*fine*(shelf*0.26-bed*0.25-joint*0.42)*(1.-0.73*snow);

    // Narrow gullies continue through rough ground and widen at a wet foot.
    let run=abs(fract(wall.x*1.72+0.36*slab.g+0.07*wall.y)-0.5);
    let channel=1.-smoothstep(0.011,0.087+0.066*rain,run);
    let drainage=max(bank,max(steep*0.34,fan));
    let grooves=erosion*drainage*(1.-snow)*smoothstep(0.23,0.78,slab.b+0.4*toe);
    color*=1.-grooves*(channel*(0.18+0.23*rain)+joint*0.13);
    // Recess the wet joint between two strata and break the upper
    // shelf into sun-facing flakes. Keep the original TMP silhouette.
    let close=grain_lod()*relief*bank*(1.-snow);
    if close>0. {
        let axis=geo.scars.zw;
        let facing=dot(axis,vec2f(0.31,0.87))*inverseSqrt(0.51+dot(axis,axis));
        let offset=fract(phase+0.19)-0.5;
        let split=smoothstep(0.13,0.73,slab.g+0.45*(stone.a-0.5));
        let bevel=shelf*clamp(-offset*14.,-1.,1.)*facing;
        let cavity=joint*(0.51+0.49*bed)+channel*bed*rain*erosion;
        color*=1.+close*(0.29*bevel*geo.sun.z*split-0.18*cavity);
    }
    let silt=1.-smoothstep(0.02,0.15,abs(run-0.155));
    color=mix(color,soil.rgb*(1.12-0.48*rain),silt*grooves*(0.14+0.37*fan));
    // A continuous ridge need not carry a continuous stripe of moss.
    // The same sheltered pockets catch snow above the vertical joints.
    let pocket=smoothstep(0.24,0.78,0.55*slab.b+0.43*slab.r+0.31*warp.y
                          +0.32*(grass.a-0.5)+0.13*shelf-0.12*joint);
    let ledges=saturate(crest*1.16+(shelf*0.52+0.45*joint*rain)*soil.a);
    let cover=mix(1.,0.26+0.65*pocket,face);
    let moss=ledges*smoothstep(0.21,0.79,grass.a+slab.g*0.29)*bank*cover;
    let peat=mix(soil.rgb,grass.rgb,0.56+0.40*rain);
    color=mix(color,peat*(0.73+slab.b*0.39),moss*relief*(1.-snow));
    let hold=mix(0.89,0.39+0.53*pocket,face);
    let held=saturate(crest*hold+shelf*0.84+toe*0.36+0.31*slab.g);
    let dust=smoothstep(0.23,0.89,snowpack+held*0.36-0.21*joint);
    let crown=bank*held*dust*saturate(snowpack*4.)*relief;
    color=mix(color,frost*(0.73+0.18*shade+0.08*slab.b),crown);
    // Talus collects in patches at the landing. Fade coverage as well as
    // density so that no stones are stuck to the face or clipped in half.
    let landing=1.-smoothstep(0.04,0.67,face);
    let apron=fan*erosion*(1.-snow)*landing*smoothstep(0.15,0.73,slab.b+0.32*soil.a);
    color=mix(color,mix(stone.rgb,soil.rgb,0.34)*(0.93-0.29*rain),apron*0.39);
    if apron>0.01 && geo.detail.w>0. && fine>0. {
        let patches=smoothstep(0.12,0.64,slab.b+warp.y*0.66);
        color=talus_chips(color,world,stone.rgb*(1.-rain*0.22),
                          saturate(apron*geo.detail.w*4.4*patches),fine*landing);
    }
    return color;
}

// rain, snow, signed coast distance, TMP background and the four existing
// surface masks arrive from surface_color. Do not resample the four materials.
fn biotope(base:vec3f, kind:u32, p:vec2f, art:vec3f, terrain:vec4f, edges:vec4f,
           shape:vec4f, grass:vec4f, soil:vec4f, stone:vec4f, frost:vec3f,
           warp:vec2f, climate:vec4f, masks:vec4f, face:f32, snowpack:f32) -> vec3f {
    if kind==0u || kind==5u || (all(geo.finish==vec4f(0.)) && geo.scars.y==0.) {return base;}
    let rain=climate.x;
    let snow=climate.y;
    let coast=climate.z;
    var ground=smoothstep(0.02,0.43,coast);
    // Stay off painted lanes, ruts and the wet side of the live shoreline.
    if kind==3u || kind==6u {
        ground*=max(climate.w,smoothstep(0.005,0.070,min(art.g-art.r,art.g-art.b)));
    } else if kind==7u {
        ground*=select(0.,climate.w,art.g>=art.r);
    }
    if ground<=0. {return base;}

    let world=vec2f(p.x-p.y,(p.x+p.y)*0.5);
    let fine=smoothstep(0.31,0.88,camera.zoom);
    let level=terrain.r*255.-128.;
    let high=smoothstep(1.1,6.8,level+warp.x*1.6);
    let lee=saturate(0.5-shape.r)*2.87;
    let ridge=smoothstep(0.06,0.42,terrain.g);
    let inland=smoothstep(0.58,2.07,coast);
    let shoulder=smoothstep(0.08,0.56,masks.x)*(1.-smoothstep(0.71,1.,masks.x));
    let trail=1.-smoothstep(0.12,0.49,edges.b);
    let autumn=geo.options.x;
    let spring=geo.options.y;
    let under=(1.-face)*(1.-snow);
    let green=select(1.,0.32,geo.climate.z==2.);
    let basalt=geo.climate.z==3.;
    let weather=geo.scars.y;
    let ecology=geo.finish.y*green;
    var color=base;
    if ecology>0. && !basalt && under>0. {
        var forest=0.;
        if inland>0. {forest=woodland_at(p,level)*inland;}
        let gap=4.*forest*(1.-forest);
        let exposed=saturate(high*0.79+ridge*0.41+0.27*warp.x-0.41*lee);
        let fringe=saturate(shoulder+trail*(1.-trail)*3.7);
        let meadow=(1.-0.76*masks.y)*(1.-0.79*trail)*inland;
        let tuft=smoothstep(0.16,0.76,grass.a+warp.x*0.55+0.23*soil.a);
        let fresh=saturate(rain*0.35+spring*0.45+0.42*tuft+gap*0.38-exposed*0.44);
        let straw=mix(grass.rgb,soil.rgb,0.43)*vec3f(1.21,1.09,0.87);
        let growth=mix(straw,grass.rgb*vec3f(0.79,1.11,0.86),fresh);
        let belt=meadow*(0.21+0.39*exposed+0.19*tuft)+0.52*fringe;
        color=mix(color,growth*(1.-rain*0.14),ecology*under*saturate(belt)*(1.-0.63*autumn));
        // The canopy floor is cool humus, the margins catch warm autumn leaves.
        let loam=mix(soil.rgb*vec3f(0.69,0.69,0.61),grass.rgb*0.66,tuft*0.66);
        let mulch=mix(loam,soil.rgb*vec3f(1.12,0.68,0.37),autumn*(0.41+0.32*gap));
        color=mix(color,mulch,forest*under*ecology*(0.46+0.39*soil.a));
        let litter=(forest*0.35+gap*0.28+0.073*fringe)*(0.63+autumn+0.14*spring)*under;
        if litter>0.02 && fine>0. {
            color=forest_litter(color,world,saturate(litter),autumn,fine*ecology);
        }
    }
    if geo.finish.w>0. && coast<2.95 && under>0. {
        // A broken wrack line and oxidised silt above the swash, then a
        // darker damp fringe. Neither term participates in the water mask.
        let sand=coast+warp.y*0.77+(soil.a-0.5)*0.62;
        let strand=1.-smoothstep(0.045,0.35,abs(sand-0.63));
        let deposits=smoothstep(0.33,0.78,grass.a+warp.x+0.23*masks.w);
        let wetland=1.-smoothstep(0.19,0.92,abs(sand-1.31));
        let weed=mix(soil.rgb,grass.rgb,green*(0.53+spring*0.32));
        let shore=geo.finish.w*under*(1.-smoothstep(2.16,2.95,coast));
        color=mix(color,weed*vec3f(0.73,0.85,0.67),shore*deposits*wetland*0.61);
        color*=1.-shore*strand*deposits*(0.21+fine*0.19);
    }

    if weather>0. && !basalt {
        let dry=1.-smoothstep(0.16,0.52,rain);
        let clay=smoothstep(0.36,0.87,max(masks.z,trail)+warp.y*0.46);
        let bare=dry*clay*under*inland*(1.-masks.y)*fine;
        if bare>0.01 {
            let crust=sea_tex((p+warp*0.29)*0.31-geo.drift.xy,1.12).a;
            let split=1.-smoothstep(0.062,0.34,crust);
            let rim=1.-smoothstep(0.,0.18,abs(crust-0.43));
            color*=1.+weather*bare*(0.096*rim-0.45*split);
        }
        if rain>0.65 && under>0. {
            let low=shape.a*0.89+0.18*(1.-high)+0.26*grass.a+0.39*warp.x
                    +0.28*warp.y+0.14*soil.a-0.47*ridge;
            let basin=low+0.48*(rain-0.86)+masks.w*0.033*fine;
            let pool=smoothstep(0.51,0.63,basin);
            let rim=1.-smoothstep(0.,0.088,abs(basin-0.51));
            let water=weather*under*inland*smoothstep(0.65,0.95,rain)*(1.-0.94*ridge);
            let sheen=vec3f(0.34,0.44,0.52)+soil.rgb*0.17+0.11*warp.y;
            color*=1.-water*rim*0.23;
            color=mix(color,sheen,water*pool*0.77);
        }
        if snowpack>0. {
            let drift=saturate(0.95*shape.a+0.82*lee+0.18*ridge+0.22*high);
            let bank=smoothstep(0.26,0.75,snowpack+0.41*drift+0.13*warp.y);
            let dust=drift*bank*weather*under*saturate(snowpack*4.);
            color=mix(color,frost*vec3f(0.88,0.93,0.99),dust);
        }
    }
    if (geo.finish.x>0. || geo.finish.z>0.) &&
       (face>0. || terrain.g>0.02 || (terrain.b>0.02 && shape.a>0.02)) {
        color=rock_exposure(color,p,world,art,terrain,shape,grass,soil,stone,frost,warp,
                            rain,snow,face,masks.y,fine,snowpack);
    }
    return mix(base,color,ground);
}
