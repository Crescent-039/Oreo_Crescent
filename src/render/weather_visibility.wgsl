// Read the unlifted tactical A value. Full shroud has a nonzero floor on
// retail terrain, and filtered edge texels can still look completely black.
// Use the same dark band for materials, standalone snow and post effects.
const OREO_SHROUD_FLOOR: u32 = 10u;

fn oreo_weather_visibility(raw_a: u32) -> f32 {
    return smoothstep(f32(OREO_SHROUD_FLOOR), 64.0, f32(raw_a));
}
