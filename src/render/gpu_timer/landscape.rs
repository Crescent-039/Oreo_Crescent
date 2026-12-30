//! Optional timing for actual submitted work on procedural maps. Never sample
//! a loading screen, CPU wait or blank desktop. Only transient effects use the
//! limiter, so the same map, fog, foundations and cached ground stay intact.
use super::QUERIES_PER_SLOT;

const GROUPS: usize = 8;
const WINDOW: usize = 30;
const SPANS: usize = (QUERIES_PER_SLOT / 2) as usize;

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
#[repr(u8)]
pub(crate) enum Phase {
    #[default]
    Other,
    Ground,
    Water,
    Foliage,
    Objects,
    Light,
    Air,
    BattleFx,
}

#[derive(Default, Clone, Copy)]
pub(super) struct Options {
    pub trace: bool,
    pub inside: bool,
    target_ms: Option<f64>,
}

impl Options {
    pub fn requested() -> Self {
        let trace = std::env::var("OREO_TERRAIN_PROFILE").as_deref() == Ok("1");
        let target_ms = std::env::var("OREO_TERRAIN_TARGET_MS")
            .ok()
            .and_then(|s| Self::target(&s));
        Self {
            trace,
            target_ms,
            inside: false,
        }
    }

    fn target(value: &str) -> Option<f64> {
        value
            .trim()
            .parse::<f64>()
            .ok()
            .filter(|v| (2.0..=100.0).contains(v))
    }

    pub fn enabled(self) -> bool {
        self.trace || self.target_ms.is_some()
    }
}

/// The ceiling actually bound for the draw. The controller may already
/// have changed its decision when a frame is mapped several submissions later.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Surface {
    pub cap: u8,
    /// Composition width and height, then the tactical area's width and height.
    pub extent: [u32; 4],
}

// Reuse the frame timer's normal marks in limiter-only mode. Per-phase
// timestamps are opt-in and all per-slot metadata has a fixed size.
pub(super) struct Tags {
    pub surface: Option<Surface>,
    pub present: [bool; GROUPS],
    pub current: Phase,
    pub spans: [Phase; SPANS],
}
impl Default for Tags {
    fn default() -> Self {
        Self {
            surface: None,
            present: [false; GROUPS],
            current: Phase::Other,
            spans: [Phase::Other; SPANS],
        }
    }
}
impl Tags {
    pub fn begin(&mut self, used: u32) {
        self.spans[(used / 2) as usize] = self.current;
        self.present[self.current as usize] = true;
    }
}

pub(super) type Spent = [f64; GROUPS];

#[derive(Default)]
pub(super) struct History {
    warmed: u8,
    phase_frames: [u8; GROUPS],
    used: usize,
    frames: [f64; WINDOW],
    means: Spent,
    effects: [f64; WINDOW],
    policy: Policy,
}

impl History {
    pub fn sample(&mut self, options: Options, tags: &Tags, spent_ns: Spent) -> u8 {
        let Some(surface) = tags.surface.filter(|s| s.cap == self.policy.cap) else {
            // A previous tier's tail may still be in flight after a decision.
            // It remains valid for the overall performance panel.
            return self.policy.cap;
        };
        let total = spent_ns.iter().sum::<f64>() / 1e6;
        if !total.is_finite() || total <= 0. {
            return self.policy.cap;
        }
        // Count only the six warmup frames, regardless of match length.
        if self.warmed < 6 {
            self.warmed += 1;
            return self.policy.cap;
        }
        if options.trace {
            for ((sum, count), (time, present)) in self
                .means
                .iter_mut()
                .zip(&mut self.phase_frames)
                .zip(spent_ns.into_iter().zip(tags.present))
            {
                *sum += time / (1e6 * WINDOW as f64);
                *count += u8::from(present);
            }
        }
        if options.trace {
            self.effects[self.used] = spent_ns[Phase::BattleFx as usize] / 1e6;
        }
        self.frames[self.used] = total;
        self.used += 1;
        if self.used == WINDOW {
            self.frames.sort_by(f64::total_cmp);
            let p50 = self.frames[WINDOW / 2 - 1] * 0.5 + self.frames[WINDOW / 2] * 0.5;
            let p95 = self.frames[(95 * WINDOW).div_ceil(100) - 1];
            if options.trace {
                let [other, ground, water, foliage, objects, light, air, fx] = self.means;
                // Means are contributions per frame so they add to the total.
                // n_* counts frames with a marked region, once per frame even
                // across split encoders. Zero means that region was absent.
                let [
                    n_other,
                    n_ground,
                    n_water,
                    n_foliage,
                    n_objects,
                    n_light,
                    n_air,
                    n_fx,
                ] = self.phase_frames;
                let [width, height, tactical_w, tactical_h] = surface.extent;
                let total = self.means.iter().sum::<f64>();
                // Preserve the valid distribution so multiple windows can
                // be combined without taking a percentile of percentiles.
                log::info!("Landscape GPU sorted ms: {:?}", self.frames);
                if n_fx > 0 {
                    let mut sorted = self.effects;
                    sorted.sort_by(f64::total_cmp);
                    log::info!("BattleFX GPU sorted ms: {sorted:?}");
                }
                let separated = options.inside;
                log::info!(
                    "Landscape GPU: n={WINDOW} mean={total:.3} p50={p50:.3} p95={p95:.3} ground={ground:.3} water={water:.3} foliage={foliage:.3} objects={objects:.3} light={light:.3} air={air:.3} other={other:.3} water_split={separated} cap={} width={width} height={height} tactical_w={tactical_w} tactical_h={tactical_h} n_ground={n_ground} n_water={n_water} n_foliage={n_foliage} n_objects={n_objects} n_light={n_light} n_air={n_air} n_other={n_other} battle_fx={fx:.3} n_battle_fx={n_fx}",
                    surface.cap
                );
            }
            if let Some(target) = options.target_ms {
                let before = self.policy.cap;
                let cap = self.policy.adjust(p50, p95, target);
                if before != cap {
                    log::info!(
                        "Landscape budget: cap={cap} previous={before} target_ms={target:.2} p50={p50:.3} p95={p95:.3}"
                    );
                }
            }
            self.used = 0;
            self.means.fill(0.);
            self.phase_frames.fill(0);
        }
        self.policy.cap
    }
}

struct Policy {
    cap: u8,
    pressure: i8,
}

impl Default for Policy {
    fn default() -> Self {
        Self {
            cap: 100,
            pressure: 0,
        }
    }
}

impl Policy {
    fn adjust(&mut self, p50: f64, p95: f64, target: f64) -> u8 {
        // Lower the ceiling on sustained overload, recover more slowly and
        // only with headroom even for the expensive frames. A lone shader
        // compile or screenshot cannot trigger a reduction.
        self.pressure = if p50 > 1.08 * target {
            self.pressure.max(0) + 1
        } else if p95 < 0.76 * target {
            self.pressure.min(0) - 1
        } else {
            0
        };
        if self.pressure >= 2 || p50 > 1.75 * target {
            self.cap = match self.cap {
                100 => 72,
                72 => 52,
                52 => 36,
                _ => 22,
            };
            self.pressure = 0;
        } else if self.pressure <= -4 {
            self.cap = match self.cap {
                22 => 36,
                36 => 52,
                52 => 72,
                _ => 100,
            };
            self.pressure = 0;
        }
        self.cap
    }
}

#[cfg(all(test, tests_render_a_r))]
mod tests {
    use super::*;
    #[test]
    fn only_bounded_real_budgets_enable_the_limiter() {
        for v in ["", "NaN", "inf", "-30", "1.9", "1000", "0"] {
            assert_eq!(Options::target(v), None);
        }
        assert_eq!(Options::target(" 16.67 "), Some(16.67));
        assert!(!Options::default().enabled());
    }
    #[test]
    fn stable_pressure_is_required_and_is_reversible() {
        let mut policy = Policy::default();
        for _ in 0..9 {
            assert_eq!(policy.adjust(19., 30., 16.), 100);
            assert_eq!(policy.adjust(14., 40., 16.), 100);
        }
        for expected in [72, 52, 36, 22, 22] {
            policy.adjust(19., 20., 16.);
            assert_eq!(policy.adjust(19., 20., 16.), expected);
        }
        for _ in 0..10 {
            assert_eq!(policy.adjust(4., 13., 16.), 22);
        }
        for expected in [36, 52, 72, 100, 100] {
            for _ in 0..3 {
                policy.adjust(4., 9., 16.);
            }
            assert_eq!(policy.adjust(4., 9., 16.), expected);
        }
    }
    fn tagged(cap: u8) -> Tags {
        Tags {
            surface: Some(Surface {
                cap,
                extent: [1920, 1080, 1760, 1080],
            }),
            ..Default::default()
        }
    }

    fn fx_only(ms: f64) -> Spent {
        let mut sample = Spent::default();
        sample[Phase::BattleFx as usize] = ms * 1e6;
        sample
    }

    #[test]
    fn previous_tier_cannot_fill_a_new_window_on_reduction_or_recovery() {
        let mut history = History::default();
        let options = Options {
            target_ms: Some(10.),
            ..Default::default()
        };
        let slow = fx_only(20.);
        let fast = fx_only(4.);
        for _ in 0..6 + WINDOW {
            history.sample(options, &tagged(100), slow);
        }
        assert_eq!(history.policy.cap, 72);
        for _ in 0..6 {
            assert_eq!(history.sample(options, &tagged(100), slow), 72);
        }
        assert_eq!(history.used, 0);
        for _ in 0..4 * WINDOW - 1 {
            assert_eq!(history.sample(options, &tagged(72), fast), 72);
        }
        assert_eq!(history.sample(options, &tagged(72), fast), 100);
        assert_eq!(history.sample(options, &tagged(72), slow), 100);
        assert_eq!(history.used, 0);
        assert_eq!(history.warmed, 6);
    }

    #[test]
    fn phase_coverage_is_per_frame_even_with_several_spans() {
        let options = Options {
            trace: true,
            ..Default::default()
        };
        let mut history = History::default();
        let mut tags = tagged(100);
        let mut sample = Spent::default();
        sample[Phase::Ground as usize] = 1e6;
        tags.current = Phase::Ground;
        tags.begin(0);
        for _ in 0..7 {
            history.sample(options, &tags, sample);
        }
        tags.current = Phase::Objects;
        tags.begin(2);
        tags.begin(4);
        tags.current = Phase::Ground;
        tags.begin(6);
        sample[Phase::Objects as usize] = 2e6;
        history.sample(options, &tags, sample);
        assert_eq!(history.phase_frames[Phase::Ground as usize], 2);
        assert_eq!(history.phase_frames[Phase::Objects as usize], 1);
        assert_eq!(history.phase_frames[Phase::Water as usize], 0);
        assert_eq!(history.used, 2);
    }

    #[test]
    fn warmup_outliers_and_unmeasured_frames_do_not_lower_the_limit() {
        let mut log = History::default();
        let options = Options {
            target_ms: Some(10.),
            ..Default::default()
        };
        let tags = tagged(100);
        let mut trial = |ms| log.sample(options, &tags, fx_only(ms));
        for _ in 0..6 {
            assert_eq!(trial(300.), 100);
        }
        for i in 0..90 {
            assert_eq!(trial(0.), 100);
            assert_eq!(trial(if i % 12 == 0 { 150. } else { 8. }), 100);
        }
        for _ in 0..29 {
            assert_eq!(trial(20.), 100);
        }
        assert_eq!(trial(20.), 72);
    }
}
