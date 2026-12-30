// Trace a bounded, unnormalized segment in real height units. A column
// stores both bottom and top. Light can pass below a raised gantry.
fn occlusion(id:i32,base:vec3f,delta:vec3f,self_hit:bool,beam:bool)->f32 {
    let lo=vec2f(atlas_pair(vec2i(id,3))-32768);
    let dims=atlas_pair(vec2i(id,5));
    let hi=lo+vec2f(dims)*2.;
    let ceiling=f32(atlas_pair(vec2i(id,6)).x)+1.5;
    if (base.z>ceiling && delta.z>=0.) || any(dims<=vec2i(0)) {return 0.;}
    let inv=1./select(vec2f(0.0001),delta.xy,abs(delta.xy)>vec2f(0.0001));
    let a=(lo-base.xy)*inv;
    let b=(hi-base.xy)*inv;
    let enter=min(a,b);
    let exit_at=max(a,b);
    let span=max(0.001,length(delta));
    var t=max(max(enter.x,enter.y),select(1.1,5.8,self_hit)/span);
    let stop=min(select(1.,1.-1.4/span,beam),min(exit_at.x,exit_at.y));
    if t>stop {return 0.;}
    let table=atlas_pair(vec2i(id,4));
    let stride=max(select(2.6,3.9,beam)/span,(stop-t)/43.);
    var shade=0.;
    for(var j=0u;j<44u;j++) {
        if t>stop {break;}
        let hit=base+delta*t;
        if hit.z>ceiling && delta.z>=0. {break;}
        let cell=vec2i(floor((hit.xy-lo)*0.5));
        let interval=atlas_pair(table+clamp(cell,vec2i(0),dims-1));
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
