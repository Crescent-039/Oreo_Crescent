//! Time is always the committed simulation frame. Match pause, camera
//! scroll, GPU refresh rate and Studio screenshot cadence are independent.
use super::{Surface, Weather};
use std::collections::{HashSet, VecDeque};
const RINGS: usize = 24;
const LIFETIME: u32 = 76;

pub(super) const COVER_CLOCK: usize = 64 + RINGS * 4;
pub(super) const DETAILS: usize = COVER_CLOCK + 4;
pub(super) const SUN: usize = DETAILS + 8;
pub(super) const LOOK: usize = SUN + 4;
pub(super) const HAZE: usize = LOOK + 4;
pub(super) const TRANSIT: usize = HAZE + 4;
pub(super) const FLOATS: usize = TRANSIT + super::transit::FLOATS;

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

// Shared cast vector for the renderer, independent of the draw order.
// Only the static grade light follows the quantized revision clock.
pub(super) fn sunlight(s: &Surface, frame: u32) -> [f32; 4] {
    let [x, y] = cast(solar_arc(s, frame));
    let fixed = sun_step(s, frame) as f32 * std::f32::consts::TAU / 256.;
    let day = blend((fixed.cos() + 0.12) / 0.46);
    let cloud = (s.clouds as f32 / 100.).max(
        if matches!(
            s.weather,
            Weather::Storm | Weather::Blizzard | Weather::Sandstorm
        ) {
            0.73
        } else {
            0.
        },
    );
    [
        x,
        y,
        (0.28 + 0.72 * day) * (1. - 0.43 * cloud),
        s.sun_shadows as f32 * s.strength as f32 / 10_000.,
    ]
}

pub(super) fn phase(s: &Surface, frame: u32) -> f32 {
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
            precipitation: u[17].max(u[18]) > 0.002 || u[HAZE..HAZE + 4].iter().any(|v| *v > 0.002),
        }
    }
}

#[derive(Default)]
pub(super) struct WeatherFrame {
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
        self.transit.write(&mut output[TRANSIT..], frame);
        let season = phase(s, frame);
        let [summer, autumn, winter, spring] = year(season);
        let time = frame as f32 / 30.;
        let pct = |v: u8| f32::from(v) / 100.;
        let extreme = matches!(
            s.weather,
            Weather::Storm | Weather::Blizzard | Weather::Sandstorm
        );
        let gust = if extreme { 1.0 } else { pct(s.gusts) };
        let breeze = pct(s.wind);
        let front = 0.5 + 0.32 * (time * 0.172).sin() + 0.18 * (time * 0.333 + 1.72).sin();
        let strength = if extreme {
            0.95
        } else {
            gust * blend((front - 0.32) * 1.96)
                * (0.30 * summer + autumn + 0.96 * winter + 0.64 * spring)
        };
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
        let sun = solar_arc(s, frame).cos();
        let night = blend((0.31 - sun) / 1.09);
        let horizon = blend(1. - sun.abs() * 2.1);
        output[10..32].copy_from_slice(&[
            time,
            spring,
            pct(s.forest),
            pct(s.understory),
            breeze,
            gust,
            strength,
            rain,
            snowfall,
            pct(s.clouds).max(if extreme { 0.73 } else { 0.0 }),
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
        let [x, y, power, strength] = sunlight(s, frame);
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
        // Dry air needs no second screen pass. Overcast reduces the
        // sun shafts, but spray, spindrift and dust have their own tint.
        let volume = pct(s.air_depth) * pct(s.strength);
        let fog = volume * (horizon * (1.0 - 0.38 * night) + rain * 0.52 + snowfall * 0.42).min(1.);
        let dust = if s.weather == Weather::Sandstorm {
            volume * (0.83 + 0.17 * front)
        } else {
            0.
        };
        let heat = if matches!(s.biome, super::Biome::Volcanic | super::Biome::Badlands) {
            volume
                * blend((sun - 0.32) * 1.7)
                * (1. - rain.max(snowfall)).max(0.)
                * (1. - output[4])
                * (1. - output[5])
        } else {
            0.
        };
        let flash = if s.weather == Weather::Storm {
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
    fn authored_solar_phase_pins_daylight_and_never_drifts_at_wrap() {
        let mut s = Surface {
            day_cycle: 0,
            day_offset: 75,
            ..Default::default()
        };
        assert_eq!(sun_step(&s, 0), 192);
        assert_eq!(sun_step(&s, u32::MAX), 192);
        assert_eq!(sunlight(&s, 0), sunlight(&s, u32::MAX));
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
