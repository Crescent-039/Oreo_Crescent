//! Time is always the committed simulation frame. Match pause, camera
//! scroll, GPU refresh rate and Studio screenshot cadence are independent.
use super::{Surface, Weather};
use std::collections::{HashSet, VecDeque};
#[cfg(all(test, tests_render_a_r))]
mod gpu_tests;

const RINGS: usize = 24;
const LIFETIME: u32 = 76;

pub(super) const COVER_CLOCK: usize = 64 + RINGS * 4;
pub(super) const DETAILS: usize = COVER_CLOCK + 4;
pub(super) const SUN: usize = DETAILS + 8;
pub(super) const LOOK: usize = SUN + 4;
pub(super) const HAZE: usize = LOOK + 4;
pub(super) const TRANSIT: usize = HAZE + 4;
pub(super) const GROUND: usize = TRANSIT + super::transit::FLOATS;
pub(super) const GEOLOGY: usize = GROUND + std::mem::size_of::<super::super::climate::Field>() / 4;
pub(super) const STRATA: usize = GEOLOGY + 4;
pub(super) const FLOATS: usize = STRATA + 4;

// SurfaceParams contains the same vec4-aligned field as the weather pass.
// Only the quantized soil and zone weights participate in terrain caching.
pub(super) fn apply_climate(
    u: &mut [f32; FLOATS],
    ground: &super::super::climate::Field,
    air: super::super::climate::Sample,
) {
    u[GROUND..GEOLOGY].copy_from_slice(bytemuck::cast_slice(std::slice::from_ref(ground)));
    if ground.active() {
        let [rain, snow, _, dust] = air.fall;
        let gust = air.sky[3].max(dust).max(snow - 0.5).clamp(0., 1.);
        // Live river ripples, wave crests and tree motion use the same storm.
        u[14] = u[14].max(air.wind().min(1.));
        u[15] = u[15].max(gust);
        u[16] = u[16].max(gust);
        u[17] = rain.min(1.);
        u[18] = snow.min(1.);
        // Keep local valley mist and heat. The weather pass owns dust,
        // lightning and falling particles.
        u[HAZE + 1..HAZE + 3].fill(0.);
    }
}

// Cached ground colour depends only on this bin and the other weather
// keys. Moving crowns and cast silhouettes follow the continuous arc.
pub(super) fn sun_step(s: &Surface, frame: u32) -> u32 {
    let (step, period) = solar_phase(s, frame);
    (step * 256 / period) as u32
}

fn cast(arc: f32) -> [f32; 2] {
    let (west, sun) = arc.sin_cos();
    let distance = 1. + 0.54 * (1. - sun.max(0.));
    [
        (0.34 * sun.max(0.) + west * 1.29) * distance,
        0.49 + 0.31 * west.abs(),
    ]
}

// Keep the sub-frame part of authored offsets even for short day cycles.
// A fixed sun needs no separate renderer or additional simulation clock.
fn solar_phase(s: &Surface, frame: u32) -> (u64, u64) {
    let length = u64::from(s.day_cycle.max(1));
    let period = 100 * length;
    let time = 100 * (u64::from(frame) % length) + u64::from(s.day_offset) * length;
    (time % period, period)
}

fn solar_arc(s: &Surface, frame: u32) -> f32 {
    let (step, period) = solar_phase(s, frame);
    (step as f64 * std::f64::consts::TAU / period as f64) as f32
}

fn extreme_weather(s: &Surface, air: Option<super::super::climate::Sample>) -> bool {
    match s.weather {
        Weather::Storm => air.is_none_or(|a| a.sky[3] > 0.),
        Weather::Blizzard => air.is_none_or(|a| a.fall[1] > 1.),
        Weather::Sandstorm => air.is_none_or(|a| a.fall[3] > 0.),
        _ => false,
    }
}

// The same percent drives native cast shadows, terrain shading and the sky.
// Rounding before comparing bins avoids re-recording a stationary view for
// sub-percent interpolation changes at a moving weather front.
pub(super) fn cloud_cover(s: &Surface, air: Option<super::super::climate::Sample>) -> u8 {
    let front = air.map_or(0, |a| (a.sky[2].clamp(0., 1.) * 100.).round() as u8);
    let floor = if extreme_weather(s, air) { 73 } else { 0 };
    s.clouds.max(front).max(floor)
}

// Shared cast vector for the renderer, independent of the draw order.
// Only the static grade light follows the quantized revision clock.
pub(super) fn sunlight(
    s: &Surface,
    frame: u32,
    air: Option<super::super::climate::Sample>,
) -> [f32; 4] {
    let [x, y] = cast(solar_arc(s, frame));
    let fixed = sun_step(s, frame) as f32 * std::f32::consts::TAU / 256.;
    let day = blend((fixed.cos() + 0.12) / 0.46);
    let cloud = f32::from(cloud_cover(s, air)) / 100.;
    [
        x,
        y,
        (0.28 + 0.72 * day) * (1. - 0.43 * cloud),
        s.sun_shadows as f32 * s.strength as f32 / 10_000.,
    ]
}

pub(in crate::render) fn phase(s: &Surface, frame: u32) -> f32 {
    let speed = if s.weather == Weather::Seasons {
        (frame % s.period) as f32 * 4. / s.period as f32
    } else {
        0.
    };
    (speed + s.season_offset as f32) % 4.
}

fn blend(a: f32) -> f32 {
    let p = a.clamp(0., 1.);
    p * p * (3. - 2. * p)
}

// The landscape pass and the dynamic weather pass share one authored front.
// In particular, seasonal soil can turn white without any falling snow.
fn weather_front(time: f32) -> f32 {
    0.5 + 0.32 * (time * 0.172).sin() + 0.18 * (time * 0.333 + 1.72).sin()
}

fn rain_snow(s: &Surface, [summer, autumn, winter, spring]: [f32; 4], front: f32) -> [f32; 2] {
    let pct = |v: u8| f32::from(v) / 100.;
    let snowfall = match s.weather {
        Weather::Blizzard => 1.,
        Weather::Snow => pct(s.precipitation),
        Weather::Seasons => pct(s.precipitation) * winter * (0.28 + 0.72 * front),
        _ => 0.,
    };
    let rain = match s.weather {
        Weather::Storm => 1.,
        Weather::Rain => pct(s.precipitation),
        Weather::Seasons => {
            pct(s.precipitation)
                * (spring * 0.69 + autumn + summer * 0.13)
                * blend((front - 0.19) * 1.8)
        }
        _ => 0.,
    };
    [rain, snowfall]
}

pub(in crate::render) fn terrain_precipitation(s: &Surface, frame: u32) -> [f32; 2] {
    rain_snow(s, year(phase(s, frame)), weather_front(frame as f32 / 30.))
}

// A cold pool forms overnight, hangs on after sunrise, then burns off.
// A shorter, weaker evening inversion starts as the valley cools. The two
// lobes meet continuously at midnight, even for a fixed authored sun.
fn cold_pool([west, sun]: [f32; 2], wet: f32, snow: f32, wind: f32) -> f32 {
    let morning = blend(0.5 - west);
    let warm_up = 1. - blend((sun - 0.18) / 0.72);
    let cool_down = 1. - blend((sun - 0.04) / 0.59);
    let twilight = blend((sun + 0.72) / 0.78);
    let inversion = morning * warm_up + (1. - morning) * cool_down * 0.64;
    let damp_night = 0.28 * blend((wet - 0.56) / 0.44);
    let supply = (0.58 + 0.42 * wet) * (1. - 0.28 * snow);
    (damp_night + (inversion - damp_night) * twilight) * supply * (1. - 0.46 * wind)
}

pub(super) fn year(pos: f32) -> [f32; 4] {
    std::array::from_fn(|k| {
        let a = (pos - k as f32).abs();
        1. - blend(a.min(4. - a))
    })
}

#[derive(Default, Clone, Copy, PartialEq, Debug)]
pub(super) struct Passes {
    pub(super) light: bool,
    pub(super) precipitation: bool,
}

impl Passes {
    // Read the actual strengths supplied to the shaders. A clear day with
    // a configured rainfall budget should not consume either full-screen pass.
    pub(super) fn for_frame(u: &[f32; FLOATS]) -> Self {
        Self {
            light: u[19] > 0. || u[20] > 0. || u[21] > 0.,
            precipitation: (u[GROUND + 3] < 0.5 && u[17].max(u[18]) > 0.002)
                || u[HAZE..HAZE + 4].iter().any(|v| *v > 0.002),
        }
    }
}

#[derive(Default)]
pub(super) struct WeatherFrame {
    pub(super) air: Option<super::super::climate::Sample>,
    pub(super) transit: super::transit::Transit,
    sources: HashSet<u64>,
    seen: HashSet<u64>,
    rings: VecDeque<(u64, [i32; 3], u32)>,
}
impl WeatherFrame {
    pub(super) fn begin(&mut self, frame: u32, previous: Option<u32>) {
        if previous.is_some_and(|p| frame < p) {
            self.rings.clear();
            self.seen.clear();
        }
        std::mem::swap(&mut self.seen, &mut self.sources);
        self.seen.clear();
        self.rings
            .retain(|&(_, _, t)| frame.saturating_sub(t) < LIFETIME);
    }

    pub(super) fn splash_count(&self) -> u32 {
        self.rings.len() as u32
    }

    pub(super) fn impact(&mut self, id: u64, pos: [i32; 3], frame: u32) {
        // A briefly culled explosion must not restart its wave. Age the
        // original in simulation time, including frames skipped by the GPU.
        if !self.seen.insert(id)
            || self.sources.contains(&id)
            || self.rings.iter().any(|&(source, p, f)| {
                source == id
                    || ((source ^ id) >> 63 != 0
                        && frame.saturating_sub(f) <= 12
                        && p[0].abs_diff(pos[0]) <= 96
                        && p[1].abs_diff(pos[1]) <= 96
                        && p[2] == pos[2])
            })
        {
            return;
        }
        if self.rings.len() >= RINGS {
            self.rings.pop_front();
        }
        self.rings.push_back((id, pos, frame));
    }

    pub(super) fn write(
        &self,
        output: &mut [f32; FLOATS],
        s: &Surface,
        frame: u32,
        homes: &[[f32; 2]; 8],
        palette: [u8; 2],
    ) {
        self.transit.write(&mut output[TRANSIT..GROUND], frame);
        let season = phase(s, frame);
        let [summer, autumn, winter, spring] = year(season);
        let time = frame as f32 / 30.;
        let pct = |v: u8| f32::from(v) / 100.;
        // Select the source before deriving local fog and heat. Replacing just
        // the final particle strengths would still leave a veil of old rain.
        let extreme = extreme_weather(s, self.air);
        let sand = self
            .air
            .map_or(s.weather == Weather::Sandstorm, |a| a.fall[3] > 0.);
        let gust = if extreme { 1.0 } else { pct(s.gusts) };
        let breeze = pct(s.wind);
        let front = weather_front(time);
        let squall = if extreme {
            0.95
        } else {
            gust * blend((front - 0.32) * 1.96)
                * (0.30 * summer + autumn + 0.96 * winter + 0.64 * spring)
        };
        let [rain, snowfall] = self.air.map_or_else(
            || rain_snow(s, [summer, autumn, winter, spring], front),
            |a| [a.fall[0].min(1.), a.fall[1].min(1.)],
        );
        let (west, sun) = solar_arc(s, frame).sin_cos();
        let night = blend((0.31 - sun) / 1.09);
        let horizon = blend(1. - sun.abs() * 2.1);
        output[10..32].copy_from_slice(&[
            time,
            spring,
            pct(s.forest),
            pct(s.understory),
            breeze,
            gust,
            squall,
            rain,
            snowfall,
            pct(cloud_cover(s, self.air)),
            night,
            horizon,
            autumn,
            winter,
            s.current as f32 / 100.,
            pct(s.reflections),
            pct(s.life),
            pct(s.wear),
            pct(palette[0]),
            pct(palette[1]),
            self.rings.len() as f32,
            if s.weather == Weather::Seasons || s.season_offset != 0 {
                1.
            } else {
                0.
            },
        ]);
        // World-space cast per pixel of vertical rise. Positive x points
        // screen right. The front ground axis is foreshortened by 1/2
        // at projection, not here. Use a low fill when the sun has set.
        let fixed = sun_step(s, frame) as f32 * std::f32::consts::TAU / 256.;
        let [x, y, power, strength] = sunlight(s, frame, self.air);
        let live_cast = if strength > 0. { [x, y] } else { cast(0.) };
        output[SUN - 2..SUN].copy_from_slice(&cast(fixed));
        output[SUN..SUN + 4].copy_from_slice(&[
            live_cast[0],
            live_cast[1],
            power,
            s.slope_contrast as f32 / 85.,
        ]);
        output[LOOK..LOOK + 4].copy_from_slice(&[
            pct(s.air_depth),
            pct(s.water_motion),
            pct(s.contact_fx),
            pct(s.detail_budget),
        ]);
        // A squall mixes out the inversion. Use the actual climate, so
        // autumn rain and spring thaw can replenish it after the front.
        let volume = pct(s.air_depth) * pct(s.strength);
        let mixing = (0.61 * breeze + 0.62 * squall).min(1.);
        let pool = cold_pool([west, sun], output[5], output[4], mixing);
        let fog = if sand {
            0.
        } else {
            volume * (pool * (1. - 0.72 * (rain + snowfall)) + rain * 0.48 + snowfall * 0.36)
        };
        let dust = if self.air.is_none() && sand {
            volume * (0.83 + 0.17 * front)
        } else {
            0.
        };
        let heat = if matches!(s.biome, super::Biome::Volcanic | super::Biome::Badlands) && !sand {
            volume
                * blend((sun - 0.32) * 1.7)
                * (1. - rain.max(snowfall)).max(0.)
                * (1. - output[4])
                * (1. - output[5])
        } else {
            0.
        };
        let flash = if self.air.is_none() && s.weather == Weather::Storm {
            // One soft, local glow in the cloud bank, never a white frame.
            let cycle = 477 + u32::from(s.seed) % 137;
            let at = (frame % cycle + u32::from(s.seed) % cycle) % cycle;
            volume * blend(1. - at.abs_diff(83) as f32 / 8.)
        } else {
            0.
        };
        output[HAZE..HAZE + 4].copy_from_slice(&[fog, dust, flash, heat]);
        for (i, &[x, y]) in homes.iter().enumerate() {
            output[32 + i * 4] = x;
            output[33 + i * 4] = y;
        }
        // homes[0].z is reserved for the physical plane's mixed-site flag.
        // Avoid four taps per pixel on maps without hand-planted roots.
        output[34] = s.trees.len() as f32;
        for (i, &(_, [x, y, level], born)) in self.rings.iter().enumerate() {
            let age = frame.saturating_sub(born) as f32 / LIFETIME as f32;
            output[64 + i * 4..68 + i * 4].copy_from_slice(&[
                x as f32 / 256.,
                y as f32 / 256.,
                age,
                level as f32,
            ]);
        }
    }
}

#[cfg(all(test, tests_render_a_r))]
mod tests {
    use super::*;
    #[test]
    fn regional_soil_keeps_the_season_and_does_not_draw_rain_twice() {
        use crate::render::climate::Field;
        let style = Surface {
            weather: Weather::Seasons,
            period: 1440,
            ..Default::default()
        };
        let mut u = weather_at(&style, 360);
        let mut field = Field::default();
        field.clock = [48., 1., 1., 1.];
        field.base.fall[0] = 1.;
        field.zones[0].air.soil[1] = 0.763;
        let ground = field.ground();
        let stamps = u[TRANSIT..GROUND].to_vec();
        // Map-specific geology follows the weather block and belongs to the terrain.
        let geology = [0.64, 2., 1., 8., 0.42, 0., 5., 0.];
        u[GEOLOGY..].copy_from_slice(&geology);
        u[HAZE..HAZE + 4].fill(0.);
        apply_climate(&mut u, &ground, field.base);
        assert_eq!(u[28..30], [1., 0.]);
        assert_eq!(u[17], 1.);
        assert_eq!(u[TRANSIT..GROUND], stamps);
        assert_eq!(u[GEOLOGY..], geology);
        assert_eq!(
            bytemuck::bytes_of(&ground),
            bytemuck::cast_slice::<f32, u8>(&u[GROUND..GEOLOGY])
        );
        assert_eq!(GROUND % 4, 0);
        assert!(!Passes::for_frame(&u).precipitation);
        u[HAZE] = 0.2;
        assert!(Passes::for_frame(&u).precipitation);
        field.base.sky[0] = 0.64;
        assert_eq!(field.ground(), ground);
        field.zones[0].air.soil[1] = 0.54;
        assert_ne!(field.ground(), ground);
    }

    #[test]
    fn authored_solar_phase_pins_daylight_and_never_drifts_at_wrap() {
        let mut s = Surface {
            day_cycle: 0,
            day_offset: 75,
            ..Default::default()
        };
        assert_eq!(sun_step(&s, 0), 192);
        assert_eq!(sun_step(&s, u32::MAX), 192);
        assert_eq!(sunlight(&s, 0, None), sunlight(&s, u32::MAX, None));
        s.day_cycle = 8192;
        assert_eq!(sun_step(&s, 2048), 0);
        assert_eq!(sun_step(&s, 2047), 255);
        assert_eq!(sun_step(&s, 8192), 192);
        s.day_offset = 100;
        assert_eq!(sun_step(&s, 0), 0);
        s.day_cycle = 241;
        for t in [0, 34, 91, 162, 240, u32::MAX - 241] {
            assert_eq!(sun_step(&s, t), sun_step(&s, t + 241));
            assert_eq!(solar_arc(&s, t), solar_arc(&s, t + 241));
        }
    }
    #[test]
    fn disabling_weather_stops_storm_deposits_but_keeps_the_biome_and_seasons() {
        use super::super::{Biome, ground_cover};
        let mut style = Surface {
            biome: Biome::Tundra,
            snow: None,
            moisture: 46,
            period: 240,
            ..Default::default()
        };
        for weather in [
            Weather::Rain,
            Weather::Storm,
            Weather::Snow,
            Weather::Blizzard,
        ] {
            style.weather = weather;
            let muted = ground_cover(&style, 240, true);
            let active = ground_cover(&style, 240, false);
            assert_eq!((muted.snow, muted.wet), (74, 46));
            assert_ne!((muted.snow, muted.wet), (active.snow, active.wet));
        }
        style.snow = Some(9);
        assert_eq!(ground_cover(&style, 240, true).snow, 9);
        style.weather = Weather::Seasons;
        for frame in [0, 60, 120, 180] {
            let muted = ground_cover(&style, frame, true);
            let active = ground_cover(&style, frame, false);
            assert_eq!((muted.snow, muted.wet), (active.snow, active.wet));
        }
    }

    #[test]
    fn changing_a_storm_to_clear_releases_its_cloud_floor_for_all_casters() {
        use crate::render::climate::Sample;
        let clear = Some(Sample::default());
        for weather in [Weather::Storm, Weather::Blizzard, Weather::Sandstorm] {
            let mut style = Surface {
                weather,
                sun_shadows: 90,
                clouds: 8,
                ..Default::default()
            };
            assert_eq!(cloud_cover(&style, None), 73);
            assert_eq!(cloud_cover(&style, clear), 8);
            let mut sky = WeatherFrame::default();
            sky.air = clear;
            let v = super::super::uniforms(
                &style,
                super::super::climate(&style, 0),
                &sky,
                0,
                &[[0.; 2]; 8],
                None,
            );
            assert_eq!(v[19], 0.08);
            assert_eq!(v[SUN + 2], sunlight(&style, 0, clear)[2]);
            assert!(v[SUN + 2] > sunlight(&style, 0, None)[2]);
            style.weather = Weather::Clear;
            assert_eq!(v[SUN + 2], sunlight(&style, 0, None)[2]);
            let mut front = Sample::default();
            front.sky[2] = 0.5401;
            let power = sunlight(&style, 0, Some(front));
            front.sky[2] = 0.542;
            assert_eq!(power, sunlight(&style, 0, Some(front)));
            front.sky[2] = 0.56;
            assert_ne!(power, sunlight(&style, 0, Some(front)));
        }
    }

    #[test]
    fn day_shadow_reverses_and_cached_grade_has_identical_solar_bins() {
        let s = Surface {
            day_cycle: 8192,
            ..Default::default()
        };
        let sample = |frame| {
            super::super::uniforms(
                &s,
                super::super::climate(&s, frame),
                &WeatherFrame::default(),
                frame,
                &[[0.; 2]; 8],
                None,
            )
        };
        let noon = sample(0);
        let dusk = sample(2048);
        let dawn = sample(6144);
        assert!(dusk[SUN] > 1.4 && dawn[SUN] < -1.4 && noon[SUN].abs() < 0.6);
        assert_eq!(&noon[SUN - 2..SUN + 4], &sample(8192)[SUN - 2..SUN + 4]);
        assert!(sample(4096)[SUN + 2] < 0.32);
        for frame in (0..8192).step_by(32) {
            let (a, b) = (sample(frame), sample(frame + 31));
            assert_eq!(&a[SUN - 2..SUN], &b[SUN - 2..SUN]);
            assert_eq!(a[SUN + 2], b[SUN + 2]);
        }
    }
    #[test]
    fn weather_only_draws_contributing_passes() {
        let layers = |weather, clouds, day_cycle, frame| {
            let s = Surface {
                weather,
                clouds,
                day_cycle,
                precipitation: 75,
                gusts: 100,
                ..Default::default()
            };
            let u = super::super::uniforms(
                &s,
                super::super::climate(&s, frame),
                &WeatherFrame::default(),
                frame,
                &[[0.; 2]; 8],
                None,
            );
            let p = Passes::for_frame(&u);
            [p.light, p.precipitation]
        };
        assert_eq!(layers(Weather::Clear, 0, 0, 0), [false, false]);
        assert_eq!(layers(Weather::Rain, 0, 0, 0), [false, true]);
        assert_eq!(layers(Weather::Clear, 20, 0, 0), [true, false]);
        assert_eq!(layers(Weather::Clear, 0, 3600, 1800), [true, false]);
        assert_eq!(layers(Weather::Blizzard, 0, 0, 0), [true, true]);
        assert_eq!(layers(Weather::Sandstorm, 0, 0, 0), [true, true]);
        assert_eq!(layers(Weather::Clear, 0, 3600, 900), [true, true]);
    }

    fn weather_at(style: &Surface, frame: u32) -> [f32; FLOATS] {
        super::super::uniforms(
            style,
            super::super::climate(style, frame),
            &WeatherFrame::default(),
            frame,
            &[[0.; 2]; 8],
            None,
        )
    }

    #[test]
    fn disabling_weather_never_restarts_the_terrain_particles_or_wet_haze() {
        use crate::map::climate::{Kind, Plan};
        use crate::render::climate::{Climate, Controls, Mode};
        let frame = 83;
        let mut plan = Plan::new(Kind::Storm);
        plan.enabled = false;
        for weather in [
            Weather::Rain,
            Weather::Snow,
            Weather::Storm,
            Weather::Blizzard,
            Weather::Sandstorm,
            Weather::Seasons,
        ] {
            let style = Surface {
                weather,
                season_offset: 2,
                precipitation: 100,
                air_depth: 85,
                ..Default::default()
            };
            let air_at = |c: &Climate, rain| {
                let mut s = style.clone();
                s.precipitation = rain;
                let mut sky = WeatherFrame::default();
                sky.air = c.terrain_air();
                let mut u = super::super::uniforms(
                    &s,
                    super::super::climate(&s, frame),
                    &sky,
                    frame,
                    &[[0.; 2]; 8],
                    None,
                );
                apply_climate(&mut u, &c.field().ground(), c.field().base);
                u
            };
            let mut disabled = Climate::new(Some(plan.clone()));
            assert_eq!(air_at(&disabled, 100)[17..19], [0.; 2]);
            let mut c = Climate::default();
            let fallback = air_at(&c, 100);
            assert!(fallback[17].max(fallback[18]).max(fallback[HAZE + 1]) > 0.);
            for (mode, detail) in [(Mode::Off, 1.), (Mode::Map, 0.), (Mode::Clear, 1.)] {
                let controls = Controls {
                    mode,
                    ..Default::default()
                };
                c.update(frame, Some(&style), controls, detail, None);
                let u = air_at(&c, 100);
                assert_eq!(u, air_at(&c, 0));
                assert_eq!(u[17..19], [0.; 2]);
                assert_eq!(u[HAZE + 1..HAZE + 3], [0.; 2]);
                assert_eq!(u[22..24], fallback[22..24]);
            }
            disabled.update(frame, Some(&style), Controls::default(), 1., None);
            assert_eq!(air_at(&disabled, 100), air_at(&disabled, 0));
            c.update(frame, Some(&style), Controls::default(), 1., None);
            assert!(c.field().active());
            assert!(c.field().base.fall.iter().any(|v| *v > 0.));
        }
    }

    #[test]
    fn morning_mist_pools_then_lifts_as_the_sun_climbs() {
        let mut style = Surface {
            day_cycle: 10000,
            air_depth: 100,
            moisture: 96,
            ..Default::default()
        };
        let fog = |s: &Surface, f| weather_at(s, f)[HAZE];
        let dawn = fog(&style, 7500);
        let late = fog(&style, 8400);
        assert!(dawn > fog(&style, 2500) && dawn > late && late > 0.35);
        assert!(fog(&style, 5000) > 0. && fog(&style, 5000) < dawn);
        assert_eq!(fog(&style, 0), 0.);
        style.wind = 100;
        assert!(fog(&style, 7500) < dawn * 0.8);
        style.wind = 0;
        style.moisture = 0;
        assert!(fog(&style, 7500) < dawn * 0.7);
        style.moisture = 96;
        style.day_offset = 75;
        style.day_cycle = 0;
        assert_eq!(fog(&style, u32::MAX), dawn);
        style.strength = 50;
        style.air_depth = 50;
        assert_eq!(fog(&style, 0), dawn * 0.25);
        style.air_depth = 0;
        assert!(!Passes::for_frame(&weather_at(&style, 0)).precipitation);
    }

    #[test]
    fn season_and_solar_wraps_leave_no_jump_in_air_density() {
        let s = Surface {
            day_cycle: 3600,
            period: 7200,
            weather: Weather::Seasons,
            precipitation: 100,
            moisture: 84,
            wind: 57,
            gusts: 100,
            air_depth: 100,
            ..Default::default()
        };
        let mut prior = weather_at(&s, 0);
        for frame in 1..=s.period {
            let u = weather_at(&s, frame);
            for k in [17, 18, 20, 21, HAZE] {
                assert!((0.0..=1.0).contains(&u[k]), "frame {frame}, lane {k}");
                assert!((u[k] - prior[k]).abs() < 0.025, "frame {frame}, lane {k}");
            }
            prior = u;
        }
    }

    #[test]
    fn disabling_scattering_keeps_precipitation_but_not_dust_or_lightning() {
        for weather in [Weather::Storm, Weather::Blizzard, Weather::Sandstorm] {
            let mut s = Surface {
                weather,
                biome: super::super::Biome::Badlands,
                air_depth: 100,
                ..Default::default()
            };
            let full = weather_at(&s, 83);
            assert!(Passes::for_frame(&full).precipitation);
            assert_eq!(full[HAZE + 3], 0.);
            if weather == Weather::Sandstorm {
                assert!(full[HAZE + 1] > 0. && full[HAZE] == 0.);
            } else if weather == Weather::Storm {
                assert_eq!(full[HAZE + 2], 1.);
            }
            s.air_depth = 0;
            let dry = weather_at(&s, 83);
            assert_eq!(dry[HAZE..HAZE + 4], [0.; 4]);
            assert_eq!(dry[17..20], full[17..20]);
            assert_eq!(
                Passes::for_frame(&dry).precipitation,
                weather != Weather::Sandstorm
            );
        }
    }

    #[test]
    fn seasons_loop_and_cohorts_crossfade() {
        let s = Surface {
            weather: Weather::Seasons,
            period: 480,
            ..Default::default()
        };
        for f in 0..480 {
            let a = year(phase(&s, f));
            assert!((a.iter().sum::<f32>() - 1.).abs() < 0.0001);
            assert_eq!(a, year(phase(&s, f + 480)));
        }
        assert_eq!(year(phase(&s, 240)), [0., 0., 1., 0.]);
    }
    #[test]
    fn a_splash_keeps_its_original_age_across_culling_and_skipped_frames() {
        let mut w = WeatherFrame::default();
        w.impact(17, [5, 6, 2], 20);
        w.begin(21, Some(20));
        w.begin(22, Some(21));
        w.impact(17, [8, 9, 2], 22);
        w.begin(28, Some(22));
        assert_eq!(w.rings.len(), 1);
        assert_eq!(w.rings[0], (17, [5, 6, 2], 20));
        w.begin(20 + LIFETIME, Some(28));
        assert!(w.rings.is_empty());
    }
    #[test]
    fn splash_is_bounded_and_never_teleports() {
        let mut w = WeatherFrame::default();
        for id in 0..80 {
            w.impact(id, [0, 7, 0], 20);
        }
        assert_eq!(w.rings.len(), RINGS);
        w.begin(21, Some(20));
        w.impact(79, [4, 5, -2], 21);
        assert!(w.rings.iter().all(|(_, p, _)| *p == [0, 7, 0]));
        w.begin(0, Some(21));
        assert!(w.rings.is_empty());
    }
}
