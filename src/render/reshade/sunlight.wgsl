// Multiplicative sunlight for a terrain-enabled map. Reuse the visible
// building bins and the current VXL / GLB normal pass. The RGB multiplier
// is encoded around 0.5 so it can darken and brighten a UNORM attachment
// without sampling or copying its colour.
@group(3) @binding(0) var light_bins:texture_2d<f32>;
@group(3) @binding(1) var building_maps:texture_2d<u32>;
@group(3) @binding(2) var visible_pose:texture_2d<u32>;

fn light_item(i:u32)->vec4f {
    return textureLoad(light_bins,vec2i(vec2u(i%256u,i/256u)),0);
}
fn pair_at(pos:vec2i)->vec2i {
    let p=textureLoad(building_maps,pos,0);
    return vec2i(vec2u(p.x+(p.y<<8u),p.z+(p.w<<8u)));
}
fn facade(id:i32,p:vec2f)->u32 {
    let tc=vec2i(floor(p))-(pair_at(vec2i(id,0))-32768);
    if any(tc<vec2i(0)) || any(tc>=pair_at(vec2i(id,2))) {return 0u;}
    let texel=textureLoad(building_maps,tc+pair_at(vec2i(id,1)),0);
    return texel.x|(texel.y<<8u)|(texel.z<<16u)|(texel.w<<24u);
}

// Trace a bounded, unnormalized segment in real height units. A column
// stores both bottom and top. Light can pass below a raised gantry.
fn occlusion(id:i32,base:vec3f,delta:vec3f,self_hit:bool,beam:bool)->f32 {
    let lo=vec2f(pair_at(vec2i(id,3))-32768);
    let dims=pair_at(vec2i(id,5));
    let hi=lo+vec2f(dims)*2.;
    let ceiling=f32(pair_at(vec2i(id,6)).x)+1.5;
    if (base.z>ceiling && delta.z>=0.) || any(dims<=vec2i(0)) {return 0.;}
    let inv=1./select(vec2f(0.0001),delta.xy,abs(delta.xy)>vec2f(0.0001));
    let a=(lo-base.xy)*inv;
    let b=(hi-base.xy)*inv;
    let enter=min(a,b);
    let exit_at=max(a,b);
    let span=max(0.001,length(delta));
    var t=max(max(enter.x,enter.y),select(1.1,5.8,self_hit)/span);
    let stop=min(1.,min(exit_at.x,exit_at.y));
    if t>stop {return 0.;}
    let table=pair_at(vec2i(id,4));
    let stride=max(select(2.6,3.9,beam)/span,(stop-t)/43.);
    var shade=0.;
    for(var j=0u;j<44u;j++) {
        if t>stop {break;}
        let hit=base+delta*t;
        if hit.z>ceiling && delta.z>=0. {break;}
        let cell=vec2i(floor((hit.xy-lo)*0.5));
        let interval=pair_at(table+clamp(cell,vec2i(0),dims-1));
        if interval.y>0 {
            let feather=1.5+t*span*0.027;
            let height=hit.z+select(0.,2.5,self_hit);
            let edge=min(f32(interval.y)-height,height-f32(interval.x)+2.);
            shade=max(shade,smoothstep(-feather,feather,edge));
            if shade>0.99 {break;}
        }
        t+=stride;
    }
    return shade;
}

// A short, bounded contact ray extends the existing ground stencil in
// the solar direction. Test visible pose height rather than sprite alpha:
// a nearby tree, infantry sprite or airborne object must not cast this ray.
fn contact_ray(pixel:vec2f, floor_z:f32, cast_dir:vec2f)->f32 {
    let stride=vec2f(cast_dir.x,0.8660254+0.5*cast_dir.y)*frame.camera.z;
    let dims=vec2f(textureDimensions(visible_pose));
    var cover=0.;
    for (var j=0u;j<15u;j++) {
        let t=1.7+f32(j)*(1.45+0.082*f32(j));
        let xy=pixel-stride*t;
        if any(xy<vec2f(0.)) || any(xy>=dims) {break;}
        let other=textureLoad(visible_pose,vec2i(xy),0);
        if other.a!=0u || other.r==0u || other.r>225u {continue;}
        let dz=(f32(other.g|(other.b<<8u))-32768.-floor_z)/0.8660254;
        let rim=min(xy-frame.viewport.xy,frame.viewport.xy+frame.viewport.zw-xy);
        let fade=smoothstep(0.,4.,min(rim.x,rim.y));
        let near=1.-smoothstep(2.,9.+t*0.21,abs(dz-t));
        cover=max(cover,fade*near*(1.-smoothstep(21.,46.,t)));
        if cover>0.99 {break;}
    }
    return cover;
}

@fragment
fn map_light(input:VeraPixel)->@location(0) vec4f {
    let pixel=vec2i(input.position.xy);
    let posed=textureLoad(visible_pose,pixel,0);
    if posed.r==255u {discard;}
    let model=posed.r>0u && posed.r<=225u && posed.a==0u;
    let plant=posed.r>0u && (posed.a==2u || posed.a==3u);
    let p=vera_world_at(input.position.xy);
    let head=light_item(0u);
    let at=vec2i(floor((p-head.xy)/128.));
    if any(at<vec2i(0)) || any(at>=vec2i(head.zw)) {discard;}
    let record=vec4u(light_item(2u+u32(at.y)*u32(head.z)+u32(at.x)));
    let bin=record.xy;
    let q=vec2u(fract((p-head.xy)/128.)*vec2f(8.,6.));
    let bit=q.y*8u+q.x;
    let projected=(select(record.z,record.w,bit>=24u)&(1u<<(bit%24u)))!=0u;
    if bin.y==0u && !model && !projected {discard;}
    let visible=vera_visibility(p);
    if visible<=0.01 {discard;}
    let mask=textureLoad(vera_water_plane,pixel,0);
    if mask.a<0.5 && !model && !plant {discard;}
    let ce=0.8660254;
    let floor_z=(round(mask.b*255.)-128.+select(0.,mask.g,mask.r<.5))*15.;
    var height=floor_z/ce;
    if posed.r>0u {
        height=(f32(posed.g|(posed.b<<8u))-32768.)/ce;
    }
    var normal=vec3f(0.,ce,0.5);
    if model || plant {normal=oreo_pose_normal(posed.r);}
    var owner=0xffffffffu;
    var front=-1e8;
    var nearest=vec4f(0.);
    var incident=0.;
    for(var i=0u;i<bin.y;i++) {
        let obj=light_item(bin.x+i);
        if obj.w>0. {
            let dist=p-obj.xy;
            let power=obj.w*saturate(1.-dot(dist,dist)/37000.);
            if power>incident {incident=power;nearest=obj;}
        } else if !model && !plant && posed.a!=1u {
            let body=facade(i32(-1.-obj.w),p-obj.xy);
            if body==0u {continue;}
            let h=f32((body>>18u)&1023u)+obj.z/ce;
            if h<=front {continue;}
            front=h;
            height=h;
            owner=i;
            normal=normalize(vec3f(f32(body&63u),f32((body>>6u)&63u),f32((body>>12u)&63u))-31.5);
        }
    }
    let cast_dir=input.args.xy;
    let power=input.args.z;
    let sun=normalize(vec3f(-cast_dir.x,ce+cast_dir.y*0.5,0.5-cast_dir.y*ce));
    var shade=0.;
    var flash_shadow=0.;
    var contact=0.;
    let ray=vec3f(-cast_dir,1.)*245.;
    let delta_z=nearest.z/ce-height;
    let flash=vec3f(nearest.x-p.x,(nearest.y-p.y+ce*delta_z)*2.,delta_z);
    for(var i=0u;i<bin.y;i++) {
        let obj=light_item(bin.x+i);
        if obj.w>0. {continue;}
        let id=i32(-1.-obj.w);
        let dz=height-obj.z/ce;
        let local=vec3f(p.x-obj.x,(p.y-obj.y+ce*dz)*2.,dz);
        if shade<0.99 {shade=max(shade,occlusion(id,local,ray,i==owner,false));}
        if incident>0.042 && flash_shadow<0.99 {
            flash_shadow=max(flash_shadow,occlusion(id,local,flash,i==owner,true));
        }
        if abs(dz)<7. && i!=owner {
            let middle=vec2f(pair_at(vec2i(id,3))-32768)+vec2f(pair_at(vec2i(id,5)));
            let radial=local.xy-middle;
            let inside=local-vec3f(radial*0.10,0.);
            contact=max(contact,occlusion(id,inside,vec3f(0.,0.,8.),false,false)*(1.-abs(dz)/7.));
        }
    }
    let body=owner!=0xffffffffu;
    var gain=vec3f(1.);
    if model || body {
        let diffuse=max(0.,dot(normal,sun));
        let bright=select(0.48,0.36,model);
        let rim=pow(saturate(dot(normal,normalize(sun+vec3f(0.,0.,1.)))),21.);
        gain+=power*(vec3f(diffuse-bright)*select(0.38,0.53,model)+rim*0.065);
    }
    let dark=shade*(0.15+power*0.36);
    var extension=0.;
    if projected && !body && !model && !plant {
        extension=contact_ray(input.position.xy,floor_z,cast_dir)*(0.137+0.29*power);
    }
    let occlude=max(max(dark,contact*0.32),extension);
    gain*=1.-min(vec3f(0.48),vec3f(1.,0.945,0.85)*occlude);
    gain*=1.-flash_shadow*min(0.41,incident*0.39);
    let effect=mix(vec3f(1.),gain,visible*input.args.w);
    return vec4f(saturate(effect-0.5),0.5);
}
