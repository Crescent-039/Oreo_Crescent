//! Short-lived, viewer-local puffs and pressure fronts. No map marks,
//! save state, entity components or gameplay RNG. Geometry is reconstructed
//! in the vertex stage from a committed position, velocity and birth tick.
use super::{Contact, Surface};
use std::collections::{HashMap, VecDeque};

pub(super) const KICKS: usize = 112;
pub(super) const BURSTS: usize = 12;
pub(super) const FLOATS: usize = 4 + BURSTS * 4 + KICKS * 8;
const LIFE: u32 = 21;
const PULSE: u32 = 27;
const SEEN_LIMIT: usize = 4096;

#[derive(Clone, Copy)]
struct Puff {
    at: [f32; 3],
    dir: [f32; 2],
    kind: f32,
    energy: f32,
    time: u32,
}
#[derive(Default)]
pub(super) struct Transit {
    now: HashMap<u64, [i32; 2]>,
    last: HashMap<u64, [i32; 2]>,
    puffs: VecDeque<Puff>,
    blast: VecDeque<([f32; 2], u32)>,
    seen: HashMap<u64, u32>,
    limit: usize,
    elapsed: u32,
}

impl Transit {
    pub(super) fn begin(&mut self, s: &Surface, frame: u32, previous: Option<u32>) {
        let dt = previous.and_then(|k| frame.checked_sub(k));
        if dt.is_none() {
            self.puffs.clear();
            self.blast.clear();
            self.seen.clear();
        }
        self.elapsed = dt.unwrap_or(0);
        self.puffs.retain(|a| frame.saturating_sub(a.time) < LIFE);
        self.blast
            .retain(|&(_, birth)| frame.saturating_sub(birth) < PULSE);
        self.seen
            .retain(|_, birth| frame.saturating_sub(*birth) < 96);
        std::mem::swap(&mut self.now, &mut self.last);
        self.now.clear();
        if !(1..=4).contains(&self.elapsed) {
            self.last.clear();
        }
        self.limit = if s.contact_fx == 0 {
            0
        } else {
            12 + (KICKS - 12) * usize::from(s.detail_budget) / 100
        };
    }

    pub(super) fn observe(&mut self, contact: Contact, frame: u32) {
        if self.limit == 0 {
            return;
        }
        let (id, xy, level, kind, down) = match contact {
            Contact::Blast(id, [x, y]) | Contact::Splash(id, [x, y, _]) => {
                // Never let a long volley grow the duplicate filter
                // without bound. Seen animations still refresh their TTL.
                if self.seen.len() >= SEEN_LIMIT && !self.seen.contains_key(&id) {
                    return;
                }
                if self.seen.insert(id, frame).is_none() {
                    let at = [x as f32 / 256., y as f32 / 256.];
                    if !self.blast.iter().any(|&([a, b], t)| {
                        frame.saturating_sub(t) < 4 && (at[0] - a).abs() + (at[1] - b).abs() < 0.71
                    }) {
                        if self.blast.len() == BURSTS {
                            self.blast.pop_front();
                        }
                        self.blast.push_back((at, frame));
                    }
                }
                return;
            }
            Contact::Wheels(id, xy, level, tyre) => (id, xy, level, if tyre { 1. } else { 0. }, 0.),
            Contact::Downwash(id, xy, level, power) => (id, xy, level, 2., power),
            _ => return,
        };
        if self.now.insert(id, xy).is_some() {
            return;
        }
        // Stagger emissions by stable identity so a whole column doesn't
        // start and stop in one tick. An occluded vehicle leaves no trail.
        let Some(start) = self.last.get(&id) else {
            return;
        };
        let d = [
            xy[0] as f32 - start[0] as f32,
            xy[1] as f32 - start[1] as f32,
        ];
        let distance = d[0].hypot(d[1]);
        if distance > 112. * self.elapsed as f32 || (distance < 2. && down <= 0.) {
            return;
        }
        let step = if down > 0. { 3 } else { 4 };
        if (frame.wrapping_add(id as u32)) % step >= self.elapsed {
            return;
        }
        let velocity = distance / self.elapsed.max(1) as f32;
        let speed = (velocity / 22.).clamp(0., 1.);
        let energy = if down > 0. {
            down
        } else {
            (0.18 + 0.82 * speed) * if kind == 1. { 0.82 } else { 1. }
        };
        if energy <= 0.015 || self.puffs.len() >= self.limit {
            return;
        }
        let dir = d.map(|q| q / distance.max(1.));
        self.puffs.push_back(Puff {
            at: [xy[0] as f32 / 256., xy[1] as f32 / 256., level],
            dir,
            kind,
            energy,
            time: frame,
        });
    }

    pub(super) fn count(&self) -> u32 {
        self.puffs.len() as u32
    }
    pub(super) fn impulses(&self) -> usize {
        self.blast.len()
    }
    pub(super) fn write(&self, out: &mut [f32], frame: u32) {
        debug_assert_eq!(out.len(), FLOATS);
        out[0] = self.impulses() as f32;
        out[1] = self.count() as f32;
        for (i, ([x, y], birth)) in self.blast.iter().enumerate() {
            let age = frame.saturating_sub(*birth) as f32 / (PULSE - 1) as f32;
            let a = 4 + i * 4;
            out[a..a + 4].copy_from_slice(&[*x, *y, age, age * 7.6]);
        }
        for (i, puff) in self.puffs.iter().enumerate() {
            let age = frame.saturating_sub(puff.time) as f32 / (LIFE - 1) as f32;
            let a = 4 + BURSTS * 4 + i * 8;
            let [x, y, z] = puff.at;
            out[a..a + 8].copy_from_slice(&[
                x,
                y,
                z,
                age,
                puff.dir[0],
                puff.dir[1],
                puff.kind,
                puff.energy,
            ]);
        }
    }
}

#[cfg(all(test, tests_render_a_r))]
mod tests {
    use super::*;
    #[test]
    fn puffs_need_displacement_and_never_bridge_a_hidden_tick() {
        let mut p = Transit::default();
        let style = Surface::default();
        let move_to = |p: &mut Transit, t: u32, x: i32| {
            p.begin(&style, t, t.checked_sub(1));
            p.observe(Contact::Wheels(0, [x, 150], 1., true), t);
        };
        for frame in 1..=4 {
            move_to(&mut p, frame, 48);
        }
        assert_eq!(p.count(), 0);
        for frame in 5..=8 {
            move_to(&mut p, frame, 48 + frame as i32 * 6);
        }
        assert_eq!(p.count(), 1);
        assert_eq!(p.puffs[0].kind, 1.);
        assert_eq!(p.puffs[0].dir, [1., 0.]);
        p.begin(&style, 9, Some(8));
        move_to(&mut p, 10, 95);
        move_to(&mut p, 11, 95);
        move_to(&mut p, 12, 2096);
        assert_eq!(p.count(), 1);
        p.begin(&style, 38, Some(12));
        assert_eq!(p.count(), 0);
        p.observe(Contact::Downwash(0, [400, 100], 0., 0.63), 38);
        assert_eq!(p.count(), 0);
        p.begin(&style, 39, Some(38));
        p.observe(Contact::Downwash(0, [400, 100], 0., 0.63), 39);
        assert_eq!(p.count(), 1);
        assert_eq!(p.puffs[0].kind, 2.);
    }

    #[test]
    fn one_animation_is_one_wave_and_rewind_clears_air() {
        let mut p = Transit::default();
        let s = Surface::default();
        let mut trace = [0.; FLOATS];
        for t in 0u32..=42 {
            p.begin(&s, t, t.checked_sub(1));
            p.observe(Contact::Blast(13, [3880, 5152]), t);
            p.write(&mut trace, t);
            assert_eq!(trace[0], if t < PULSE { 1. } else { 0. });
        }
        for i in 0..1500 {
            p.observe(Contact::Blast(i, [i as i32 * 500, 645]), 42);
        }
        assert_eq!(p.impulses(), BURSTS);
        p.begin(&s, 2, Some(42));
        assert_eq!(p.impulses(), 0);
        p.observe(Contact::Blast(13, [3880, 5152]), 2);
        assert_eq!(p.impulses(), 1);
    }

    #[test]
    fn shock_front_budget_survives_an_extreme_volley() {
        let mut t = Transit::default();
        t.begin(&Surface::default(), 10, Some(9));
        for n in 0..SEEN_LIMIT + 100 {
            t.observe(Contact::Blast(n as u64, [256 * n as i32, 0]), 10);
        }
        assert_eq!(t.seen.len(), SEEN_LIMIT);
        assert_eq!(t.impulses(), BURSTS);
        t.begin(&Surface::default(), 128, Some(10));
        assert!(t.seen.is_empty());
        assert_eq!(t.impulses(), 0);
    }
    #[test]
    fn crowd_limit_and_disabled_layer() {
        for budget in [0, 48, 100] {
            for gain in [0, 100] {
                let s = Surface {
                    detail_budget: budget,
                    contact_fx: gain,
                    ..Default::default()
                };
                let mut p = Transit::default();
                for t in 0u32..2 {
                    p.begin(&s, t, t.checked_sub(1));
                    for i in 0..2000 {
                        p.observe(Contact::Wheels(i, [t as i32 * 11, 225], 0., false), t);
                    }
                }
                let want = if gain == 0 {
                    0
                } else {
                    12 + usize::from(budget)
                };
                assert_eq!(p.puffs.len(), want);
                let mut trace = [0.; FLOATS];
                p.write(&mut trace, 1);
                assert_eq!(trace[1], want as f32);
                assert!(trace.iter().all(|q| q.is_finite()));
            }
        }
    }
}
