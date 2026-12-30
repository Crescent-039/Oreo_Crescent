// Layer zero is transparent. With no material, preserve the legacy refraction.
@group(1) @binding(0) var laser_images: texture_2d_array<f32>;

fn laser_sample(layer: u32, uv: vec2f, nearest: bool) -> vec4f {
    if nearest {
        let size = vec2i(textureDimensions(laser_images));
        return textureLoad(laser_images, clamp(vec2i(uv * vec2f(size)), vec2i(0), size-1), i32(layer), 0);
    }
    return textureSampleLevel(laser_images, vera_linear_clamp, uv, i32(layer), 0.0);
}

@fragment
fn BlitLaser(input: VeraPixel) -> @location(0) vec4f {
    let start = input.args.xy;
    let segment = input.args.zw - start;
    let p = input.position.xy;
    let len = length(segment);
    if len < 0.001 { discard; }
    let along = saturate(dot(p - start, segment) / dot(segment, segment));
    let delta = p - start - segment * along;
    let distance = length(delta);
    let radius = input.params.x;
    if distance >= radius { discard; }
    let falloff = 1.0 - distance / radius;
    let strength = falloff * falloff * input.params.y * radius * 0.55;
    let shift = delta / max(distance, 0.5) * strength;
    let bits = u32(input.params.z);
    if bits == 0u { return vera_sample_color(p + shift); }

    let image = bits & 255u;
    let distort = (bits >> 8u) & 255u;
    let tiled = (bits & 65536u) != 0u;
    let fades = (bits & 131072u) != 0u;
    let nearest = (bits & 262144u) != 0u;
    let side = dot(delta, vec2f(-segment.y,segment.x)) / len;
    let u = along * select(1.0, len / (8.0 * radius), tiled);
    let scroll = frame.target_time.z * input.params.w / 256.0;
    let uv = vec2f(fract(u - scroll), 0.5 + 0.5 * side / radius);
    let ink = laser_sample(image, uv, nearest);
    let warp = laser_sample(distort, uv, nearest);
    let background = vera_sample_color(p + shift * warp.r * warp.a);
    let opacity = ink.a * select(1.0, saturate(input.params.y), fades);
    return vec4f(background.rgb + ink.rgb * opacity, background.a);
}
