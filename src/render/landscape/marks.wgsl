// The table stores the physical page's two coordinates and a resident bit.
// An absent page contributes transparent ink, including at page boundaries.
@group(2) @binding(3) var geo_marks: texture_2d<f32>;
@group(2) @binding(4) var geo_sampler: sampler;
@group(2) @binding(6) var geo_pages: texture_2d<f32>;

fn geo_slot(pixel:vec2u) -> vec3u {
    return vec3u(round(textureLoad(geo_pages, pixel / vec2u(32u), 0).rgb * 255.0));
}

fn geo_texel(pixel:vec2u) -> vec4f {
    let slot=geo_slot(pixel);
    if slot.z==0u {return vec4f(0.0);}
    return textureLoad(geo_marks,slot.xy * 32u + pixel % vec2u(32u),0);
}

fn geo_ink(position:vec2f) -> vec4f {
    let dims=textureDimensions(geo_marks);
    if dims.x==1u {return vec4f(0.0);}
    let last=textureDimensions(geo_pages)*32u-vec2u(1u);
    let point=clamp(position-vec2f(0.5),vec2f(0.0),vec2f(last));
    let lo=vec2u(point);
    let local=lo % vec2u(32u);
    let f=fract(point);
    if all(local < vec2u(31u)) {
        let slot=geo_slot(lo);
        if slot.z==0u {return vec4f(0.0);}
        let uv=(vec2f(slot.xy*32u + local)+vec2f(0.5)+f)/vec2f(dims);
        return textureSampleLevel(geo_marks,geo_sampler,uv,0.0);
    }
    // The neighbouring physical slot may belong to a distant world cell.
    let hi=min(lo+vec2u(1u),last);
    let top=mix(geo_texel(lo),geo_texel(vec2u(hi.x,lo.y)),f.x);
    let bottom=mix(geo_texel(vec2u(lo.x,hi.y)),geo_texel(hi),f.x);
    return mix(top,bottom,f.y);
}
