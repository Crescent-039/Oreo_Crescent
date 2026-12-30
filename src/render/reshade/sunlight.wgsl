// Multiplicative sunlight for a terrain-enabled map. Reuse the visible
// building bins and the current VXL / GLB normal pass. The RGB multiplier
// is encoded around 0.5 so it can darken and brighten a UNORM attachment
// without sampling or copying its colour.
@group(3) @binding(0) var light_bins:texture_2d<f32>;
@group(3) @binding(1) var building_maps:texture_2d<u32>;
@group(3) @binding(2) var visible_pose:texture_2d<u32>;
@group(3) @binding(3) var section_shadows:texture_2d<f32>;

fn soft_vehicle_shadow(pixel:vec2i)->f32 {
    // A compact filter in render pixels. Cubes in the VXL are actual
    // geometry but should never turn into bright/dark staircases at zoom.
    let hi=vec2i(textureDimensions(section_shadows))-1;
    let step=clamp(i32(round(frame.camera.z*0.86)),1,3);
    let dx=vec2i(step,0);
    let dy=vec2i(0,step);
    let c=textureLoad(section_shadows,pixel,0).r;
    let east=textureLoad(section_shadows,min(pixel+dx,hi),0).r;
    let west=textureLoad(section_shadows,max(pixel-dx,vec2i(0)),0).r;
    let front=textureLoad(section_shadows,min(pixel+dy,hi),0).r;
    let back=textureLoad(section_shadows,max(pixel-dy,vec2i(0)),0).r;
    return 0.36*c+0.16*(east+west+front+back);
}

fn light_item(i:u32)->vec4f {
    return textureLoad(light_bins,vec2i(vec2u(i%256u,i/256u)),0);
}
fn atlas_pair(pos:vec2i)->vec2i {
    let p=textureLoad(building_maps,pos,0);
    return vec2i(vec2u(p.x+(p.y<<8u),p.z+(p.w<<8u)));
}
fn facade(id:i32,p:vec2f)->u32 {
    let tc=vec2i(floor(p))-(atlas_pair(vec2i(id,0))-32768);
    if any(tc<vec2i(0)) || any(tc>=atlas_pair(vec2i(id,2))) {return 0u;}
    let texel=textureLoad(building_maps,tc+atlas_pair(vec2i(id,1)),0);
    return texel.x|(texel.y<<8u)|(texel.z<<16u)|(texel.w<<24u);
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
    var section=0.;
    if input.params.x>0. && !model && !plant {
        // Empty pixels far from a silhouette need only this one fetch.
        // Use a filtered edge on the interior.
        if textureLoad(section_shadows,pixel,0).r>0. {
            section=soft_vehicle_shadow(pixel);
        }
    }
    if bin.y==0u && !model && !projected && section<=0. {discard;}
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
    for(var i=0u;i<bin.y;i++) {
        let obj=light_item(bin.x+i);
        if obj.w<=0. && !model && !plant {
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
    var contact=0.;
    let ray=vec3f(-cast_dir,1.)*245.;
    for(var i=0u;i<bin.y;i++) {
        let obj=light_item(bin.x+i);
        if obj.w>0. {continue;}
        let id=i32(-1.-obj.w);
        let dz=height-obj.z/ce;
        let local=vec3f(p.x-obj.x,(p.y-obj.y+ce*dz)*2.,dz);
        if shade<0.99 {shade=max(shade,occlusion(id,local,ray,i==owner,false));}
        if abs(dz)<7. && i!=owner {
            let middle=vec2f(atlas_pair(vec2i(id,3))-32768)+vec2f(atlas_pair(vec2i(id,5)));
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
        let celestial=mix(vec3f(0.78,0.88,1.04),vec3f(1.0,0.967,0.913),power);
        let upward=dot(normal,vec3f(0.,ce,0.5));
        let ambient=mix(vec3f(0.026,0.015,0.001),vec3f(-0.012,0.013,0.041),saturate(upward*0.5+0.5));
        let direct=select(0.38,0.53,model);
        gain+=power*(celestial*(diffuse*direct+rim*0.074)-vec3f(bright*direct)+ambient*(1.-shade*0.65));
    }
    let dark=shade*(0.15+power*0.36);
    var extension=0.;
    if projected && !body && !model && !plant {
        extension=contact_ray(input.position.xy,floor_z,cast_dir)*(0.137+0.29*power);
    }
    let geometric=select(0.,section*(0.162+0.315*power),!body);
    let occlude=max(max(dark,contact*0.32),max(extension,geometric));
    gain*=1.-min(vec3f(0.48),vec3f(1.,0.945,0.85)*occlude);
    let effect=mix(vec3f(1.),gain,visible*input.args.w);
    return vec4f(saturate(effect-0.5),0.5);
}
