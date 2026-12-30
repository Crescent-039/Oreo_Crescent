// Public read-only environment for external Oreo filters. A zero field is
// bound when disabled, including after quitting a match or disabling weather.
@group(0) @binding(3) var<uniform> oreo_environment: OreoClimate;

fn vera_weather_enabled() -> bool {
    return oreo_environment.clock.w > 0.5;
}

fn vera_weather_cell(pixel: vec2f) -> vec2f {
    let w = vera_world_at(pixel);
    let level = vera_terrain_at(pixel).level;
    return (w.y - 15. + 15. * level) / 30. + vec2f(w.x, -w.x) / 60.;
}

fn vera_weather_at(pixel: vec2f) -> OreoAir {
    var air = oreo_environment.base;
    if oreo_environment.clock.y < 0.5 { return air; }
    let xy = vera_weather_cell(pixel);
    for (var i = 0u; i < u32(oreo_environment.clock.y); i+=1u) {
        air = oreo_mix_air(air, xy, oreo_environment.zones[i]);
    }
    return air;
}
