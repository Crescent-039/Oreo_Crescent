//! One listener at the tactical viewport, with a soft edge around the
//! centre so a tiny fog or rain district never switches the whole mix.
use crate::audio::sfx::WeatherMix;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::render::climate::{Climate, Sample, strike};
use crate::rules::terrain_rules::LandType;

fn local(
    world: [f32; 2],
    climate: &Climate,
    terrain: Option<&ResolvedTerrainGrid>,
) -> (Sample, f32) {
    let [x, y] = world;
    let row = (y - 15.) / 30.;
    let col = x / 60.;
    let flat = [row + col, row - col];
    let mut xy = flat;
    let mut coast = 0.;
    if let Some(map) = terrain {
        // Inverse of map_cell projection with the local height correction.
        for _ in 0..3 {
            let Some(cell) = map.cell(xy[0] as u16, xy[1] as u16) else {
                break;
            };
            coast = if cell.land_type == LandType::Beach.as_index() {
                1.
            } else if cell.land_type == LandType::Water.as_index() {
                0.72
            } else {
                0.
            };
            let corrected = flat.map(|p| p + f32::from(cell.level) * 0.5);
            if corrected == xy {
                break;
            }
            xy = corrected;
        }
    }
    (climate.field.sample(xy), coast)
}

fn listener(
    climate: &Climate,
    terrain: Option<&ResolvedTerrainGrid>,
    at: [f32; 2],
    size: [f32; 2],
    volume: f32,
) -> (Sample, WeatherMix) {
    let [w, h] = size;
    let mut center = Sample::default();
    let mut mix = WeatherMix {
        volume,
        ..Default::default()
    };
    // Normalized separable weights. Terrain only, no object or occupancy queries.
    for (dx, wx) in [(-0.24, 0.2), (0., 0.6), (0.24, 0.2)] {
        for (dy, wy) in [(-0.23, 0.2), (0., 0.6), (0.23, 0.2)] {
            let (s, shore) = local([at[0] + dx * w, at[1] + dy * h], climate, terrain);
            if dx == 0. && dy == 0. {
                center = s;
            }
            let f = wx * wy;
            mix.wind += s.wind() * f;
            mix.rain += s.fall[0] * f;
            mix.snow += s.fall[1] * f;
            mix.dust += s.fall[3] * f;
            mix.storm += s.sky[3] * f;
            mix.coast += shore * f * (0.52 + s.wind() * 0.49);
        }
    }
    let (cycle, age) = strike(climate.tick, climate.seed);
    // About half a second after the light. Deduplication is mixer-owned.
    mix.strike = (9..=20).contains(&age).then_some(cycle);
    (center, mix)
}

pub(super) fn update(state: &mut crate::app::AppState, origin: [f32; 2], size: [f32; 2]) {
    let climate = &state.match_state.match_presentation.climate;
    let mut mix = None;
    if climate.field.active()
        && let Some(fx) = state.renderer.reshade.as_mut()
    {
        let terrain = state
            .match_state
            .sim_runtime
            .presentation()
            .and_then(|rt| rt.simulation.resolved_terrain());
        let center = [origin[0] + size[0] * 0.5, origin[1] + size[1] * 0.5];
        let (sample, ambient) = listener(
            climate,
            terrain,
            center,
            size,
            fx.tuning().weather.volume * 0.01,
        );
        fx.set_weather_listener(sample);
        mix = Some(ambient);
    }
    if let Some(sfx) = state.audio.sfx_player.as_mut() {
        let directory = state.config.game_config().map(|c| c.paths.settings_dir());
        sfx.set_weather(directory, mix);
    }
}

#[cfg(all(test, tests_app_presentation_render))]
mod tests {
    use super::*;
    use crate::{map::climate::Plan, rules::ini_parser::IniFile};
    #[test]
    fn pan_moves_listener_between_regional_mixes_without_touching_time() {
        let p = Plan::parse(&IniFile::from_str(
            "[OreoWeather]\nMode=Rain\nZone1=Ice,10,10,6,2,Blizzard,100,-10,65,95\n",
        ))
        .unwrap();
        let mut climate = Climate::new(p);
        climate.update(80, None, Default::default(), 1., None);
        let before = climate.field;
        let (_, ice) = listener(&climate, None, [0., 330.], [300., 180.], 0.6);
        let (_, rain) = listener(&climate, None, [0., 1830.], [300., 180.], 0.6);
        assert!(ice.snow > 1.5 && ice.rain == 0. && rain.rain > 0.8 && rain.snow == 0.);
        assert_eq!(before, climate.field);
    }
}
