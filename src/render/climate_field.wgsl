// Mirrored in climate.rs. A district can leave snow or moisture after
// the front has moved on, so ground coverage has its own blend weight.
struct OreoAir {
    fall: vec4f,
    sky: vec4f,
    soil: vec4f,
    motion: vec4f,
}
struct OreoArea {
    bounds: vec4f,
    coverage: vec4f,
    air: OreoAir,
}
struct OreoClimate {
    clock: vec4f,
    style: vec4f,
    color: vec4f,
    base: OreoAir,
    zones: array<OreoArea, 8>,
}
fn oreo_zone_weight(xy:vec2f, bounds:vec4f) -> f32 {
    return smoothstep(0., max(bounds.w, 0.001), bounds.z - distance(xy, bounds.xy));
}

fn oreo_mix_air(a:OreoAir, xy:vec2f, zone:OreoArea) -> OreoAir {
    let b = zone.air;
    let land = oreo_zone_weight(xy, zone.bounds);
    let air = land * b.motion.w;
    return OreoAir(mix(a.fall,b.fall,air), mix(a.sky,b.sky,air),
        mix(a.soil,b.soil,land * zone.coverage), mix(a.motion,b.motion,air));
}
