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

fn planted(idx:u32,instance:Instance,shadow:bool,raised:bool)->VertexOutput{
    let vertex=idx%6u;
    var v=tile_vertex(vertex,instance);
    v.position=vec4f(2.,2.,0.,1.);
    // The auxiliary shadow quad exists only on frames with moving wood.
    // Reject unaffected tiles before sampling the habitat and wind fields.
    let handoff=shadow && idx>=6u;
    if handoff {
        let root=textureLoad(geo_field,vec2i(v.map_cell),4,0);
        if root.r<=0. || root.a>0. || root.b<=0. || root.b>=PRINT_FADE {return v;}
    }
    let mask=textureLoad(geo_field,vec2i(v.map_cell),3,0);
    let habitat=u32(round(mask.g*255.));
    let named=habitat>=64u && habitat<128u;
    let slope=(v.fx_flags>>24u)&31u;
    if habitat==0u || habitat==2u || slope>4u || (named && slope!=0u) || (instance.fx_flags&256u)!=0u {return v;}
    let seed=geo.drift.xy;
    let p=v.map_cell;
    let n=geo_grain(p+round(seed*300.));
    let k=min(vec3f(0.99999),geo_grain(p.yx+vec2f(201.,345.)+round(seed.yx*141.)));
    let fringe=habitat==3u || habitat==1u;
    let wet=habitat==1u;
    let forest=select(smoothstep(0.14,0.86,mask.r),0.,named);
    let community=geo.finish.y;
    let inland=habitat==4u && mask.r>0.;
    let windward=select(0.5,mask.a,inland);
    let edge=4.*forest*(1.-forest);
    let adult=named || (geo.plants.x>0. && n.x<forest*(0.74+community*(0.055*forest-0.12*edge)) && !wet && slope==0u);
    let bush=!adult && !wet && k.x<(0.15+forest*0.32+community*(0.26*edge-0.083))*geo.plants.y;
    let weed=!adult && !bush;
    if (shadow || raised) && weed {return v;}
    let lod=smoothstep(0.30,0.70,camera.zoom);
    let tufts=select(select(0.54,0.46,fringe),0.09+0.96*mask.r,wet);
    if weed && (geo.plants.y==0. || lod==0. || n.z>geo.plants.y*tufts) {return v;}
    var opening=1.;
    if !weed && !named {
        for(var i=0;i<8;i++){
            let base=geo.homes[i].xy;
            let q=abs(p-base);
            if base.x>0. {opening=min(opening,smoothstep(9.,14.,max(q.x,q.y)+n.z*1.5));}
        }
        if k.y>opening {return v;}
    }
    let elevation=f32((instance.fx_flags>>16u)&255u)-128.;
    let pine=select(0.30,0.06,fringe)+clamp(elevation*0.113,0.,0.44);
    let conifer=mix(pine,select(pine,mask.b,inland),community)+select(0.,0.50,geo.climate.z==1.);
    // Cohorts follow curved bands in soil and wind, with a few pioneers
    // at their boundaries. Wind never moves the species boundary.
    let stand=sin((p.x-p.y)*0.19+5.*mask.b+seed.y*8.)*0.23+
        cos((p.y+p.x)*0.14+mask.r*2.4+seed.x*7.)*0.19;
    let cohort=select(0.50+stand,0.50,fringe);
    let habit=select(k.y,clamp(cohort+0.24*(k.x-0.5),0.001,0.999),n.z<0.62);
    let riverside=fringe && habit<0.74;
    let pioneer=habit>0.74 || (!fringe && n.z<0.13);
    var stamp=select(floor(k.y*8.),12.+floor(k.y*4.),pioneer);
    if riverside {stamp=8.+floor(k.y*4.);}
    if k.z<conifer {
        let family=select(habit,fract(habit+0.25),mask.r<0.38);
        stamp=16.+floor(family*4.)*4.+floor(k.y*4.);
    }
    let juvenile=n.z<0.18+community*(0.19*edge-0.085*forest);
    let mature=1.+community*(0.082*forest-0.125*edge-0.21*(windward-0.5));
    var width=(select(53.,61.,stamp>=16.)+k.x*24.)*mature*select(1.,0.55+0.23*n.y,juvenile);
    if named {
        stamp=f32(habitat);
        width=specimen_span(park_family(stamp))*round(mask.r*255.)*0.01;
    } else if adult && n.y<community*select(0.84,1.29,fringe) {
        // Draw independent form bits after admitting this root. Reusing
        // n.y here would exclude whole variants at lower ecology settings.
        let pick=geo_grain(p+vec2f(613.,727.)+round(seed*109.)).z;
        stamp=woodland_species(stamp,fringe,habit,k,n,stand,pick);
        width*=specimen_span(park_family(stamp))/128.;
    }
    if bush {stamp=32.+min(7.,floor(n.z*8.));width=22.+k.y*23.;}
    if weed {
        let fern=n.x<community*(0.09+0.73*edge+0.44*forest);
        stamp=select(40.,56.,n.y>0.71)+floor(k.y*8.);
        if fern {stamp=44.+floor(k.y*4.);}
        else if stamp>=44. && stamp<48. {stamp-=4.;}
        if fringe {stamp=48.+floor(k.y*8.);}
        width=select(9.,14.,fringe)+n.y*select(10.,16.,wet);
    }
    // Root state is stored separately from flow and habitat. A foundation
    // removes the crown and shadow together, including during a fall.
    let contact=textureLoad(geo_field,vec2i(p),4,0);
    let tag=u32(round(contact.a*255.));
    if tag==255u {return v;}
    let down=contact.r>0.;
    // GroundCover stores heat in the radius of a direction vector. It
    // stays in this slot until the root is cleared. All other trees and
    // vehicle-crushed plants still use the original breakup and timeout.
    let impulse=contact.rg*255.-vec2f(128.);
    let impulse2=dot(impulse,impulse);
    let burned=down && impulse2>=52.*52. && impulse2<=98.*98.;
    var opacity=1.;
    var age=saturate(contact.b*select(1.,1.6,bush||weed));
    if down && tag!=0u {
        // Two bytes give a bounded deadline in active match milliseconds.
        // This branch is entered only between settling and CPU removal.
        let deadline=u32(round(contact.b*255.))+((tag-1u)<<8u);
        let period=u32(geo.cover_clock.z);
        let left=(deadline+period-u32(geo.cover_clock.x))%period;
        opacity=smoothstep(0.,geo.cover_clock.y,f32(left));
        age=1.;
    }
    if burned && (weed || bush) {
        opacity*=1.-smoothstep(0.32,0.92,age);
        if opacity<=0. {return v;}
    }
    // A root is emitted either as ground cover or as raised wood and
    // leaves. Each screen draw is still just the visible tile stream.
    if !shadow && raised!=(!weed && age<0.67) {return v;}
    let shade=select(0.,1.,shadow);
    let shelter=mix(1.,(0.60+windward*0.92)*(1.-forest*0.19),community);
    let species=park_family(stamp);
    let fixed=geo.homes[0].w>0.;
    let from_print=shadow && fixed && species!=0u;
    if handoff && !from_print {return v;}
    let printed=from_print && (age==0. || handoff);
    if from_print && age>0. {
        let transfer=smoothstep(0.,PRINT_FADE,age);
        opacity*=select(transfer,1.-transfer,handoff);
    }
    let stiff=(stamp>=16. && stamp<32.) || species==6u || species==7u || species==14u || species==15u;
    let breeze=gale(p)*shelter*(0.71+0.45*k.z)*select(1.,0.83,stiff);
    var gust=0.;
    if !down && geo.motion.x>0. {gust=pressure_at(p);}
    let motion=clamp(breeze+gust,-0.298,0.298)*(1.-smoothstep(0.,0.42,age));
    let at=instance.position-instance.diamond_offset+vec2f(30.,15.);
    let jitter=select(vec2f(k.x-0.5,n.y-0.5),vec2f(0.),named);
    let foot=at+vec2f(29.*(jitter.x-jitter.y),14.*(jitter.x+jitter.y)-select(7.5,0.,slope==0u));
    var corners=array<vec2f,6>(vec2f(0,0),vec2f(1,0),vec2f(0,1),vec2f(0,1),vec2f(1,0),vec2f(1,1));
    let uv=corners[vertex];
    let rel=vec2f(mix(-0.32,1.32,uv.x),uv.y);
    let rise=119./128.-rel.y;
    var delta=vec2f((rel.x-0.5)*width,-rise*width);
    // Match the oblique source used by Seedling::cast. Native wild trees,
    // toppling trunks and the stationary baked crowns share this direction.
    let sun_axis=select(geo.sun.xy,vec2f(0.45,-0.29),fixed);
    let solar_cast=sun_axis*vec2f(1.,0.5)/0.888;
    // Cast a crown across the light direction on the ground, then apply
    // the isometric half-height. At low sun taper the lateral rotation
    // so a long shadow does not cover several times the required area.
    var across_cast=vec2f(1.,0.);
    if shadow {
        let side=normalize(vec2f(abs(sun_axis.y),select(-sun_axis.x,sun_axis.x,fixed)))*vec2f(0.94,0.47);
        across_cast=mix(side,vec2f(0.86,0.),smoothstep(0.95,1.90,abs(sun_axis.x))*0.62);
        delta=across_cast*delta.x+rise*width*solar_cast;
    }
    var row=foot.y+elevation*15.+10.;
    var upright=1.;
    var tip_shift=vec2f(0.);
    if down {
        // Tip a vertical trunk into the real ground plane about its root.
        // A small damped recoil follows the first contact. The shadow
        // converges to the same footprint as the height disappears.
        // Natural offsets from branch weight, shared by the shadow pass.
        // Even an asymmetric tree still travels away from the epicentre.
        let normal_away=normalize(impulse);
        let tip_bias=select(0.,(k.x-0.5)*0.218,burned);
        let heading=normalize(normal_away+vec2f(-normal_away.y,normal_away.x)*tip_bias);
        let free=min(1.,age/0.78);
        let bounce=saturate((age-0.78)/0.22);
        let lean=free*(0.35+0.65*free)-0.076*sin(3.14159265*bounce)*(1.-bounce);
        // A little residual lift keeps the fork and the ends of heat-felled
        // branches distinct from the tree's own moving cast shadow.
        let angle=lean*select(1.570796327,1.327+0.202*k.y,burned);
        let vertical=cos(angle);
        upright=vertical;
        let ground=heading*vec2f(1.,0.5)*(sin(angle)/0.888);
        let height=select(vec2f(0.,-1.),solar_cast,shadow);
        var axis=ground+height*vertical;
        if burned && !shadow {
            // When a whole trunk points straight at the camera, resolve
            // the end-on crown to a small, continuous lateral arc. A
            // normalised zero-length projection would flip its branches
            // in a single frame. Both root and landing point stay fixed.
            let lift=1.-smoothstep(0.,0.26,length(axis));
            axis.x+=select(-0.155,0.155,heading.x>=0.)*lift;
        }
        tip_shift=axis-height;
        let span=length(axis);
        // Viewed along its length a crown still has volume. Leave room
        // for the branches around the projected centre of the trunk.
        let along=select(vec2f(0.,-1.),axis/max(0.001,span),span>0.001);
        let across=vec2f(-along.y,along.x);
        let base=across_cast;
        var side=mix(base,across,select(1.,smoothstep(0.,0.92,lean),shadow));
        if burned && shadow {
            // Leave a continuous cross-section under the moving crown
            // even as its projection passes through the base of the shadow.
            let transverse=vec2f(-heading.y,heading.x);
            let preferred=select(-transverse,transverse,dot(base,transverse)>=0.);
            side=mix(base,preferred,smoothstep(0.,0.89,lean));
        }
        let debris=fragment_scale(species,u32(stamp)%4u);
        let broken=mix(vec2f(1.),debris,select(smoothstep(0.47,0.79,age),0.,burned));
        let side_width=select(select(0.66,0.46,bush||weed),0.80+0.16*k.z,burned);
        let spread=mix(1.,side_width,lean)*broken.x;
        let reach=mix(1.,select(0.94,0.80,bush||weed),lean)*broken.y;
        let fullness=select(0.34,0.10,shadow);
        delta=width*((rel.x-0.5)*side*spread+rise*axis*reach);
        // A broken log turns around its middle. The heat-felled tree and
        // its shadow must stay attached at rise=0, including end-on views.
        let lever=select(rise-0.58,select(rise,0.,shadow),burned);
        delta+=width*lever*along*max(0.,fullness-span)*reach;
        if shadow {delta+=vec2f(0.75,1.4)*lean;}
        row+=ground.y*width*rise*reach+lean*side.y*width*(rel.x-0.5)*spread;
    }
    // A garden with the fixed tile-art key gets a separate orthographic
    // light view immediately before its four normal atlas planes. Include
    // rear shoots. A short crossfade keeps the crown from popping flat
    // when the original silhouette begins to turn toward the ground.
    if printed {
        delta=(rel-vec2f(43.5,79.5)/128.)*vec2f(1.,0.5)*(width/0.875);
    }
    // A cast is a decal on the ground. Advancing to the projected row
    // keeps its far end above flat terrain, including long morning shadows.
    // Keep the relief test against higher banks and never write depth.
    if shadow {row=foot.y+elevation*15.+delta.y+3.;}
    let pixel=(foot+delta-camera.camera_pos)*camera.zoom;
    v.position=vec4f(pixel/camera.screen_size*vec2f(2.,-2.)+vec2f(-1.,1.),
        stored_native_depth(32768+native_z_origin_row(camera.camera_pos.y+camera.native_z_origin_y,camera.native_z_pan)-i32(round(row))),1.);
    v.uv=rel;
    if has_horizon() {
        let sectors=textureLoad(geo_field,vec2i(p),5,0);
        let weight=select(0.98,0.67,adult);
        v.tint*=mix(vec3f(1.),valley_exposure(sectors),weight);
    }
    // Two spare interpolants carry ash at the actual root and the floor
    // elevation. Restore the centre of the lit diamond in the colour pass.
    var charred=0.;
    if textureDimensions(geo_marks).x>1u {
        let soot=geo_texel(vec2u((p+0.5)*geo.climate.w),geo_marks,geo_pages);
        charred=saturate(soot.g+soot.a*0.48);
    }
    if burned {
        // A negative sign distinguishes local fuel loss from ordinary soil
        // darkening. The same value drives the wood, leaves and shadow.
        let dose=saturate((94.-sqrt(impulse2))/38.);
        charred=-(0.39+0.61*dose);
    }
    v.diamond=vec2f(charred,elevation*15.+select(7.5,0.,slope==0u));
    // Plant fragments need the stamp's world scale, not the cell index.
    // Keep the root depth fixed in wind. Only UV and sampled relief move.
    v.map_cell=vec2f(width/128.,upright);
    if printed {v.map_cell=tip_shift*vec2f(0.875,1.75)*0.888;}
    // Named IDs start at 64. Keep the source in the sign of this flat
    // varying so a wild tree can inherit its surrounding grove's palette.
    v.z_adjust=select(stamp,-stamp,named);
    v.canvas_top=max(0.,log2(124./max(0.5,camera.zoom*width))-0.32);
    let maturity=select(n.y,min(1.,n.y*(1.+community*(0.10*(windward-0.48)-0.16*edge))),adult && !juvenile);
    v.shore_corners=vec4f(motion,maturity,select(1.,lod,weed)*opacity,select(shade+age*0.25,2.,printed));
    return v;
}

@vertex
fn vs_crown(@builtin(vertex_index) idx:u32,instance:Instance)->VertexOutput{return planted(idx,instance,false,false);}
@vertex
fn vs_woodland(@builtin(vertex_index) idx:u32,instance:Instance)->VertexOutput{return planted(idx,instance,false,true);}
@vertex
fn vs_branch_shadow(@builtin(vertex_index) idx:u32,instance:Instance)->VertexOutput{return planted(idx,instance,true,false);}

// Only occupied texels may stamp native Z. Filtered edges and low
// cover still blend, but leave the depth for subsequent actors alone.
struct PlantHit {
    color:vec4f,
    depth:f32,
    normal:vec3f,
    lift:f32,
};
fn shed_cover(cohort:f32)->f32{
    let fall=saturate(geo.sky.z*0.28+geo.sky.w+0.11*geo.drift.w);
    return smoothstep(fall-0.23,fall+0.05,cohort)*(1.-smoothstep(0.81,0.98,geo.sky.w));
}

// The fixed light view shares the normal shadow pass and its native Z
// test. A single extra atlas plane suffices for both bare and leafy casts.
fn ground_print(input:VertexOutput,id:f32,evergreen:bool)->PlantHit{
    let slot=u32(id)%64u;
    let origin=vec2f(f32(slot%8u),f32(slot/8u));
    let page=i32(textureNumLayers(plant_book))-5;
    let level=min(3.65,input.canvas_top+0.18);
    let guard=vec2f(0.5*exp2(ceil(level))/128.);
    let tc=input.uv;
    let motion=input.shore_corners.x;
    var uv=tc;
    if abs(motion)>0.001 || any(input.map_cell!=vec2f(0.)) {
        // The unwarped map anchors low wood on the tile. Shift the top
        // in the direction of the same gust as the visible branches.
        let coarse=min(3.65,level+1.25);
        let margin=vec2f(0.5*exp2(ceil(coarse))/128.);
        let height=textureSampleLevel(plant_book,geo_sampler,(origin+clamp(tc,margin,1.-margin))/8.,page,coarse).a;
        uv-=input.map_cell*height;
        let reach=smoothstep(0.03,0.26,length(tc-vec2f(43.5,79.5)/128.));
        uv.x-=motion*0.875*(height*height*0.72+reach*0.10);
    }
    if any(uv<vec2f(0.)) || any(uv>vec2f(1.)) {discard;}
    let occlusion=textureSampleLevel(plant_book,geo_sampler,(origin+clamp(uv,guard,1.-guard))/8.,page,level);
    let leaf=occlusion.g*select(shed_cover(occlusion.b/max(0.01,occlusion.g)),1.,evergreen);
    let a=leaf+occlusion.r*(1.-leaf);
    if a<0.038 {discard;}
    let opacity=mix(a,smoothstep(0.09,0.49,a),0.90)*input.shore_corners.z*geo.detail.x;
    return PlantHit(vec4f(0.004,0.005,0.004,opacity*(0.30+0.49*geo.sun.z)),input.position.z,vec3f(0.),0.);
}

fn plant_pixel(input:VertexOutput,solid:bool)->PlantHit{
    if tactical_a_raw_at(input.position.xy)<=5u {discard;}
    let id=abs(input.z_adjust);
    let family=park_family(id);
    let form=u32(id)%4u;
    let garden=family!=0u;
    let evergreen=(id>=16. && id<32.) || evergreen_species(family);
    if input.shore_corners.w>1.5 {return ground_print(input,id,evergreen);}
    let tuft=id>=40. && id<64.;
    let phase=input.shore_corners.y;
    let sway=input.shore_corners.x;
    let h=max(0.,119./128.-input.uv.y);
    let flutter=sin(h*17.+geo.drift.z*7.34+phase*6.28);
    var flex=h*h*(1.+flutter*0.062);
    if family==8u || family==9u {
        // Hanging whips lag behind the upper fork. Pin the true trunk
        // and the last few pixels above ground, even during a storm.
        let strands=smoothstep(0.02,0.17,abs(input.uv.x-0.5))*smoothstep(0.,0.12,h);
        let ripple=sin(geo.drift.z*4.8+phase*9.1+input.uv.x*15.+h*5.);
        flex+=strands*(1.-smoothstep(0.28,0.64,h))*(0.24+0.071*ripple);
    }
    let u=input.uv.x-flex*sway;
    if u<0.014 || u>0.986 || input.uv.y<0.014 || input.uv.y>0.986 {discard;}
    let slot=u32(id)%64u;
    let origin=vec2f(f32(slot%8u),f32(slot/8u));
    let page=select(0,i32(textureNumLayers(plant_book))-4,garden);
    let shadow=input.shore_corners.w>0.5;
    let level=min(input.canvas_top+select(0.,0.26+0.54*h,shadow),3.65);
    // Trilinear filtering uses both adjacent levels. At LOD 4 an entire
    // plant is only eight texels wide: keep both footprints in its cell.
    let margin=vec2f(0.5*exp2(ceil(level))/128.);
    var tc=clamp(vec2f(u,input.uv.y),margin,1.-margin);
    if garden && !shadow && level<0.72 {
        // Keep native-scale blades distinct. The filter is continuous
        // across texel boundaries and fades out as mip filtering takes over.
        let p=tc*128.-0.5;
        let w=fract(p);
        let shift=(w*w*(3.-2.*w)-w)*(0.70*(1.-smoothstep(0.,0.72,level)));
        tc=clamp(tc+shift/128.,margin,1.-margin);
    }
    let uv=(origin+tc)/8.;
    let pressed=fract(input.shore_corners.w)*4.;
    let burned=input.diamond.x<0.;
    let dose=max(0.,-input.diamond.x);
    let split=select(smoothstep(0.47,0.79,pressed),0.,tuft||burned);
    var wood=vec4f(0.);
    var leaves=vec4f(0.);
    if split<1. {
        wood=textureSampleLevel(plant_book,geo_sampler,uv,page,level);
        leaves=textureSampleLevel(plant_book,geo_sampler,uv,page+1,level);
        // Strip the canopy on the way down, including conifer needles.
        if burned {
            // Shrivel patches according to the original crown texture. Use
            // pre-multiplied values for the identical colour and shadow cut.
            let cohort=leaves.g/max(0.01,leaves.a);
            let breakage=smoothstep(0.065+cohort*0.25,0.64+cohort*0.29,pressed);
            // Preserve torn groups of scorched needles near the outer
            // edge. A tree's own cohort selects the lighter ash clusters.
            let survivor=smoothstep(0.47,0.84,fract(phase*43.79));
            let loss=saturate(0.97*dose-0.24*survivor);
            let remains=(1.-0.88*loss)*smoothstep(0.04+loss*0.15,0.47+loss*0.32,cohort);
            leaves*=mix(1.,remains,breakage);
        } else if !tuft {leaves*=1.-smoothstep(0.19,0.67,pressed);}
    }
    if split>0. {
        // The wood layer's spare G channel holds 32 pairs of fragments:
        // premultiplied bark lighting above, matching silhouettes below.
        let spire=family==6u || family==7u || family==10u || family==11u || family==14u;
        let timber_row=select(origin.y%4.,origin.y%2.+select(0.,2.,spire),garden);
        let debris_uv=(vec2f(origin.x,timber_row)+tc)/8.;
        let lit=textureSampleLevel(plant_book,geo_sampler,debris_uv,0,level).g;
        let mask=textureSampleLevel(plant_book,geo_sampler,debris_uv+vec2f(0.,0.5),0,level).g;
        wood=mix(wood,vec4f(lit,0.,lit*0.55,mask),split);
    }
    let needles=leaves.rgb/max(0.01,leaves.a);
    if burned {
        // Keep sub-pixel twigs legible as the trunk foreshortens, without
        // drawing a coloured rectangle behind transparent branch tips.
        wood*=1.+smoothstep(0.22,0.78,pressed)*0.68*(1.-wood.a);
    }
    let bark=wood.rgb/max(0.01,wood.a);
    let frost=geo.climate.x;
    let autumn=geo.sky.z;
    let winter=geo.sky.w;
    let spring=geo.drift.w;
    let shed=shed_cover(needles.g);
    // Occasional old snags and sparse leaders. The same partial crown
    // and branch holes feed the shadow, colour and depth samplers.
    let weathered=smoothstep(0.941,0.993,phase)*select(0.,1.,id<32.);
    let sparse=smoothstep(weathered-0.19,weathered+0.04,needles.g);
    let cover=select(shed,1.,evergreen||tuft)*mix(1.,sparse,weathered);
    let a=leaves.a*cover;
    var alpha=wood.a*(1.-a)+a;
    if shadow {
        let root=vec2f((input.uv.x-0.5)*5.2,(input.uv.y-119./128.)*3.36);
        alpha=max(alpha,(1.-smoothstep(0.,1.,dot(root,root)))*0.91*(1.-split));
    }
    if alpha<0.038 {discard;}
    let faded=select(1.,1.-smoothstep(0.22,0.93,frost),tuft);
    let visibility=faded*input.shore_corners.z*geo.detail.x*(1.-pressed*select(0.08,0.46,tuft));
    if shadow {
        let dapple=mix(alpha,smoothstep(0.14,0.83,alpha),0.72);
        return PlantHit(vec4f(0.004,0.005,0.004,dapple*visibility*(0.26+0.44*geo.sun.z)),input.position.z,vec3f(0.),0.);
    }
    let standing=!tuft && pressed<0.67;
    // A covered leaf is a surface, just like bark. Only the filtered
    // silhouette fringe blends into terrain without writing depth.
    let stamps=standing && alpha*visibility*(1.-split)>=0.45;
    if stamps!=solid {discard;}
    var depth=input.position.z;
    var normal=vec3f(0.,0.866025,0.5);
    var lift=input.diamond.y+input.map_cell.y*h*128.*input.map_cell.x;
    let leaf_ratio=saturate(a/max(0.001,alpha));
    if standing {
        // Recover view-ray distance from the SAME wind-displaced footprint
        // as the visible twigs. Seasonal holes expose the branch depth.
        let relief=textureSampleLevel(plant_book,geo_sampler,uv,page+2,level);
        let ray=vec2f(relief.x,relief.z)/max(vec2f(0.001),relief.yw)*160.-64.;
        let d=mix(ray.x,ray.y,leaf_ratio);
        if geo.finish.x>0. {
            let pair=textureSampleLevel(plant_book,geo_sampler,uv,page+3,level);
            let front=mix(pair.xy/max(0.001,relief.y),pair.zw/max(0.001,relief.w),leaf_ratio)*2.-1.;
            normal=normalize(vec3f(front,sqrt(max(0.036,1.-dot(front,front)))));
        }
        // Undo BranchPoint::project to recover the forward ground
        // displacement. The vertical sprite gradient advances one row
        // per three rows of rise. The root and the tilted axis already
        // contributed their own ground row at the vertex.
        let rise=h*128.;
        let forward=max(0.,0.888*d-0.46*rise);
        // Invert the exact atlas projection. Retain negative forward
        // offsets for lighting, independently of the conservative Z clamp.
        let above=(0.888*rise+0.46*d)/(0.888*0.888+0.46*0.46);
        lift=input.diamond.y+max(0.,above)*input.map_cell.x*input.map_cell.y*0.8660254;
        let advance=(rise+2.*forward)/3.*input.map_cell.x*input.map_cell.y;
        depth=stored_native_depth(decoded_native_z(depth)+8-i32(round(advance)));
    }
    var lum=saturate(needles.r);
    if garden && standing && level<0.66 && leaves.a>0.12 {
        // Wind and subpixel panning mix adjacent sunlit and shaded blades.
        // Restore only the locally lost variation, strongest halfway between
        // samples. Keep the alpha and depth footprint continuous and let mip
        // filtering take over at a distance. The 4x4 neighbourhood is wholly
        // inside the same plant, even on the outermost atlas row.
        let phase_xy=fract(tc*128.-0.5);
        let overlap=4.*phase_xy*(1.-phase_xy);
        let near=1.-smoothstep(0.,0.66,level);
        let gain=min(0.42,dot(overlap,vec2f(0.265,0.18)))*near;
        let guard=vec2f(2./128.);
        let low=textureSampleLevel(plant_book,geo_sampler,(origin+clamp(tc,guard,1.-guard))/8.,page+1,2.);
        let local=low.r/max(0.01,low.a);
        lum=saturate(lum+(lum-local)*gain*smoothstep(0.05,0.60,low.a));
        let scale=camera.zoom*input.map_cell.x;
        if scale>1.13 {
            let facet=leaf_fold(vec2f(u,input.uv.y)*128.,family,id,scale);
            lum=saturate(lum+facet*smoothstep(1.13,1.98,scale));
        }
    }
    // Deep, cool interior and warmer tips. Exposure comes from the
    // actual overlapping branches instead of an outline around a blob.
    let hue=saturate(0.27*phase+0.49*fract(id*0.61803)+0.24*needles.g);
    var green=mix(vec3f(0.205,0.305,0.167),vec3f(0.405,0.445,0.197),hue);
    green=mix(green,vec3f(0.45,0.546,0.24),spring*(0.36+0.40*lum));
    let copper=mix(vec3f(0.49,0.205,0.084),vec3f(0.70,0.523,0.212),saturate(hue*1.43+0.46*needles.g-0.39));
    green=mix(green,copper,saturate(autumn*(0.65+0.50*phase)+winter*0.69));
    if evergreen {
        green=mix(vec3f(0.125,0.223,0.182),vec3f(0.292,0.361,0.193),hue);
        green*=1.-0.10*winter;
    }
    if tuft {
        green=mix(vec3f(0.323,0.396,0.147),vec3f(0.537,0.531,0.257),phase);
        if id>=44. && id<48. {green=mix(vec3f(0.14,0.245,0.113),vec3f(0.391,0.491,0.166),phase);}
        green=mix(green,vec3f(0.53,0.394,0.21),autumn*0.71);
    }
    let exposed=smoothstep(0.31,0.84,lum);
    let light=0.30+1.35*lum+0.18*exposed;
    var col=green*light+vec3f(0.016,0.024,0.039)*(1.-lum)+vec3f(0.10,0.069,0.014)*exposed;
    if garden {
        let cultivar=garden_pigment(family,form,hue,lum);
        // In a natural grove retain the local climate and soil colours.
        let local=select(0.30,0.48,evergreen);
        col=mix(cultivar,col,select(local,0.,input.z_adjust<0.));
        // Match fixed-light tile palettes: less diffuse fill in recesses
        // and a lower white point than in a dynamically lit grove. Apply
        // to leaf pigment only, before snow, weather and point lighting.
        if geo.homes[0].w>0. {
            let scale=select(vec3f(0.964,0.953,0.966),vec3f(0.928,0.926,0.956),family==9u);
            col=max(vec3f(0.),col*scale-vec3f(0.019,0.018,0.024));
        }
        if family==5u {
            let amount=saturate(wood.g/max(0.01,leaves.a));
            let bloom=saturate(0.91+0.24*spring-1.53*autumn-2.*winter-0.49*frost);
            // Compact red and violet racemes are smaller and brighter
            // than the loose pale sprays. Preserve leaf gaps between them.
            let bud=select(0.15,select(0.26,0.34,form==3u),form==0u || form==3u);
            col=mix(col,flower_cluster(form,lum,amount),bloom*smoothstep(bud,bud+0.55,amount));
        }
        // Roll off only the sunniest tips before the terrain and day grade.
        // Scaling all three channels together preserves the hue of yellow leaves.
        let peak=max(col.r,max(col.g,col.b));
        col*=1./(1.+0.54*max(0.,peak-0.87));
    }
    col*=1.-geo.climate.y*0.095;
    if id<16. && phase>0.69 {
        let bud=spring*smoothstep(0.77,0.96,needles.g)*(0.1+0.53*exposed);
        col=mix(col,vec3f(0.86,0.78,0.64),bud);
    }
    var grain=mix(vec3f(0.263,0.209,0.159),vec3f(0.427,0.355,0.291),phase)*(bark.r*1.73);
    if garden {
        let redwood=family==7u || family==10u || family==11u;
        let cortex=select(vec3f(0.36,0.253,0.15),vec3f(0.432,0.239,0.128),redwood);
        grain=cortex*(0.26+1.65*bark.r);
    }
    if (id>=12. && id<16.) || family==13u {grain=mix(grain,vec3f(0.73,0.708,0.618),smoothstep(0.43,0.97,bark.r));}
    if split>0. {
        let raw=mix(vec3f(0.56,0.345,0.15),vec3f(0.91,0.695,0.39),phase);
        let log_color=mix(vec3f(0.112,0.062,0.028),vec3f(0.51,0.319,0.173),saturate(bark.r*1.33));
        grain=mix(grain,mix(log_color,raw,smoothstep(0.72,0.955,bark.r)),split);
    }
    if tuft {
        grain=select(vec3f(0.74,0.68,0.35),vec3f(0.35,0.24,0.12),id>=48.);
        if id>=56. {grain=mix(vec3f(0.88,0.64,0.08),vec3f(0.92,0.89,0.76),phase);}
    }
    let snowCol=mix(vec3f(0.53,0.64,0.71),vec3f(0.98,0.99,1.),lum);
    let onTop=smoothstep(0.32,0.72,needles.b+frost*0.58-0.30);
    col=mix(col,snowCol,onTop*frost);
    grain=mix(grain,vec3f(0.82,0.87,0.92),smoothstep(0.18,0.72,bark.b)*frost);
    col=(grain*wood.a*(1.-a)+col*a)/alpha;
    // Fallen wood follows snow and ambient light, with no seasonal foliage.
    col=mix(col,col*vec3f(0.84,0.69,0.63)+vec3f(0.025,0.013,0.004),pressed*(1.-0.66*frost)*(1.-0.63*split));
    if split>0. {
        // Local splinters are close to the ground, never billboards as
        // tall as the original tree. Retain the rough grain in the light.
        let face=normalize(vec3f((bark.r-0.5)*1.26,0.79,0.53));
        normal=normalize(mix(normal,face,split));
        lift+=split*(0.6+1.6*bark.r);
    }
    let carbon=max(0.,input.diamond.x)*(1.-0.68*frost)*mix(0.91,0.49,leaf_ratio);
    col=mix(col,col*vec3f(0.27,0.16,0.094)+vec3f(0.031,0.019,0.014),carbon);
    if burned {
        let fire=smoothstep(0.,0.25+0.06*phase,pressed);
        let soot=mix(vec3f(0.163,0.093,0.056),vec3f(0.032,0.023,0.021),dose);
        let charcoal=soot*(0.54+0.81*bark.r)+col*vec3f(0.12,0.073,0.061);
        let ember=fire*(1.-smoothstep(0.25,0.88,pressed))*dose;
        let incandescent=smoothstep(0.52,0.84,bark.r+0.10*phase)*(1.-leaf_ratio);
        col=mix(col,charcoal,fire)+vec3f(0.78,0.19,0.012)*(ember*incandescent);
    }
    let key=solar_normal();
    col*=1.+geo.finish.x*(dot(normal,key)-0.47)*0.241;
    if standing {
        // Bark darkens into the soil. Sparse sunlit leaflets transmit a
        // restrained warm backlight, without making the canopy translucent.
        let bottom=1.-smoothstep(0.,0.15,h);
        let rim=smoothstep(0.30,0.87,lum)*(1.-smoothstep(0.09,0.77,normal.z));
        let sunset=geo.sky.y*(1.-0.83*geo.air.w);
        let facing=smoothstep(-0.85,0.23,dot(normal,key));
        let transmission=leaf_ratio*rim*(1.-frost)*(0.24+0.76*sunset)*facing;
        col*=1.-0.29*bottom;
        col+=vec3f(0.205,0.103,0.027)*transmission;
        col=mix(col,vec3f(0.305,0.263,0.20)*(0.33+0.97*lum),
            weathered*0.43*(1.-frost));
    }
    let opacity=select(alpha*visibility,1.,solid);
    var lit=input;
    lit.diamond=vec2f(30.,15.);
    return PlantHit(vec4f(lit_terrain(lit,vec4f(saturate(col),1.)),opacity),depth,normal,lift);
}

@fragment
fn fs_crown(input:VertexOutput)->FragOutput{
    let p=plant_pixel(input,false);
    return FragOutput(p.color,p.depth);
}

struct FoliageOutput {
    @location(0) color:vec4f,
    @location(1) surface:u32,
    @builtin(frag_depth) depth:f32,
};

// Hardware Z chooses the nearest occupied branch, even where multiple
// crowns cross. Keep that same word for the sprite footprint check.
@fragment
fn fs_foliage(input:VertexOutput)->FoliageOutput{
    let pixel=plant_pixel(input,true);
    let surface=65535u-u32(decoded_native_z(pixel.depth));
    return FoliageOutput(pixel.color,surface,pixel.depth);
}
