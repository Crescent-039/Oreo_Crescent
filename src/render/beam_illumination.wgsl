@group(1) @binding(2) var surface_codes: texture_2d<u32>;
@group(1) @binding(3) var beam_grid: texture_2d<f32>;

fn beam_record(i: u32) -> vec4f {
    return textureLoad(beam_grid, vec2i(i32(i % 256u), i32(i / 256u)), 0);
}

fn beam_bin(pixel: vec2f) -> vec2u {
    let tile = floor(pixel / 128.);
    let size = beam_record(0u).zw;
    if any(tile >= size) { return vec2u(0u); }
    return vec2u(beam_record(2u + u32(tile.y * size.x + tile.x)).xy);
}

// Receivers use the object's visible height. A shadow can remove
// incident energy, never the underlying unlit surface or the beam itself.
fn light_tile(world:vec2f)->vec2u{
    let grid=grid_record(0u);
    let at=vec2i(floor((world-grid.xy)/128.));
    if any(at<vec2i(0)) || any(at>=vec2i(grid.zw)){return vec2u(0u);}
    return vec2u(grid_record(2u+u32(at.x)+u32(at.y)*u32(grid.z)).xy);
}

fn local_passage(items:vec2u,p:vec2f,height:f32,ray:vec3f)->f32{
    if dot(ray,ray)<42. {return 1.;}
    var shadow=0.;
    var tested=0u;
    for(var j=0u;j<items.y;j++) {
        let b=grid_record(items.x+j);
        if b.w>=0. {continue;}
        let id=i32(-1.-b.w);
        let dz=height-b.z/0.8660254;
        let local=vec3f(p.x-b.x,(p.y-b.y+0.8660254*dz)*2.,dz);
        shadow=max(shadow,occlusion(id,local,ray,true,true));
        tested+=1u;
        if shadow>0.99 || tested>=12u {break;}
    }
    // Keep a small indirect contribution around the corner.
    return 1.-shadow*0.86;
}

fn flash_transmission(world:vec2f,height:f32)->f32{
    if grid_record(1u).y<0.5{return 1.;}
    let items=light_tile(world);
    var nearest=vec3f(0.);
    var best=0.;
    for(var j=0u;j<items.y;j++){
        let e=grid_record(items.x+j);
        if e.w<=0. {continue;}
        let dz=e.z/0.8660254-height;
        let ray=vec3f(e.x-world.x,(e.y-world.y+0.8660254*dz)*2.,dz);
        let brightness=e.w*saturate(1.-dot(ray,ray)/45500.);
        if brightness>best{best=brightness;nearest=ray;}
    }
    if best<0.02 {return 1.;}
    return mix(1.,local_passage(items,world,height,nearest),smoothstep(0.02,0.16,best));
}

fn beam_light(bin: vec2u, pixel: vec2f, height: f32, n: vec3f) -> vec3f {
    // Inverse isometric projection, in the same camera basis as surface_normal.
    let p = vec3f(pixel.x, -pixel.y, 2. * height * frame.camera.z + 1.7320508 * pixel.y);
    var result = vec3f(0.);
    var strongest=0.;
    var toward=vec3f(0.);
    for (var i = 0u; i < bin.y; i += 3u) {
        let a = beam_record(bin.x + i);
        let v = beam_record(bin.x + i + 1u).xyz - a.xyz;
        let t = clamp(dot(p - a.xyz, v) / max(dot(v, v), .00001), 0., 1.);
        let delta = a.xyz + t * v - p;
        let d2 = dot(delta, delta);
        if d2 >= a.w * a.w { continue; }
        let light = beam_record(bin.x + i + 2u);
        let facing = max(0., dot(n, delta) * inverseSqrt(max(d2, .00001)));
        let falloff = 1. - smoothstep(0., a.w, sqrt(d2));
        // Overlapping segments at a bend form one luminous line. Summing
        // them would make brightness depend on the configured knot spacing.
        let irradiance=light.rgb*(light.w*falloff*(.06+1.8*facing));
        result=max(result,irradiance);
        let level=dot(irradiance,vec3f(.299,.587,.114));
        if level>strongest {strongest=level;toward=delta;}
    }
    if strongest>0.006 && grid_record(1u).y>0.5 {
        // Trace to the nearest point on the dominant finite segment.
        // Convert camera coordinates to the same world basis as sunlight.
        let off=select(0.015625,0.,frame.camera.z==1.);
        let world=frame.camera.xy+(pixel-vec2f(off))/frame.camera.z;
        let v=toward/frame.camera.z;
        let dz=0.8660254*v.y+0.5*v.z;
        let ray=vec3f(v.x,(-v.y+0.8660254*dz)*2.,dz);
        result*=local_passage(light_tile(world),world,height,ray);
    }
    return result;
}

// Camera +X points right, +Y up and +Z toward the viewer. 255 is
// explicitly unlit GLB art and must also mask any building behind it.
fn surface_normal(code: u32) -> vec3f {
    if code == 0u || code > 225u { return vec3f(0.); }
    let index = code - 1u;
    let p = vec2f(f32(index % 15u), f32(index / 15u)) / 7. - 1.;
    let z = 1. - abs(p.x) - abs(p.y);
    let fold = (1. - abs(p.yx)) * select(vec2f(-1.), vec2f(1.), p >= vec2f(0.));
    return normalize(vec3f(select(p, fold, z < 0.), z));
}
