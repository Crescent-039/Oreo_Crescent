//! A stamp is specified in map cells, not sprite pixels. One committed shot
//! can create several animations (or none). A short spatial history prevents
//! those pictures from overwriting an authored brush, including a disabled one.
use super::{
    History, PAGE, Page, RES, Relief,
    strata::{self, Fade, Layer, Timers},
};
use crate::rules::terrain_impact::{ImpactKind, TerrainImpact};
use std::collections::{HashMap, VecDeque};

const PIXELS: usize = (PAGE * PAGE) as usize;
const MAX_PENDING: usize = 8192;
// Three maximum-size nuclear stamps or hundreds of normal brush heads.
// The cap includes cosmetic animation fallback, not just weapon events.
const TEXELS_PER_DRAW: usize = 192 * 1024;
const OVERRIDE_WINDOW: u32 = 96;
pub(super) const FOREVER: u32 = u32::MAX;

mod snapshot;
mod stencil;

#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
pub(crate) struct ImpactStyle {
    pub radius: f32,
    pub depth: f32,
    pub rim: f32,
    pub soot: f32,
    pub debris: f32,
    pub force: f32,
    heat: f32,
    glaze: f32,
    /// None inherits the map's default, Some(0) selects natural decay.
    lifetime: Option<i32>,
    kind: ImpactKind,
    rubble: bool,
}

impl ImpactStyle {
    pub(crate) fn for_weapon(
        kind: ImpactKind,
        damage: i32,
        spread: f32,
        cfg: TerrainImpact,
    ) -> Option<Self> {
        if cfg.enabled == Some(false) || damage <= 0 && cfg.enabled != Some(true) {
            return None;
        }
        use ImpactKind::*;
        let kind = match cfg.kind {
            Auto => kind,
            fixed => fixed,
        };
        let energy = (damage.clamp(0, 600) as f32 / 120.).sqrt();
        let spread = if spread.is_finite() {
            spread.clamp(0., 12.)
        } else {
            0.
        };
        // Radius includes the raised lip. Loose soil and ejecta reach farther.
        let [r, depth, rim, soot, debris, force, heat, glaze] = match kind {
            Bullet => [0.10, 0.21, 0.06, 0.59, 0.09, 0., 0.06, 0.],
            Explosive | Auto => [
                (0.24 + energy * 0.22 + spread * 0.05).min(0.72),
                0.49,
                0.36,
                0.79,
                0.54,
                0.40,
                0.38,
                0.,
            ],
            Artillery => [
                (0.66 + energy * 0.19 + spread * 0.09).min(1.34),
                0.75,
                0.56,
                0.86,
                0.73,
                0.79,
                0.62,
                0.,
            ],
            Bomb => [
                (0.92 + energy * 0.21 + spread * 0.19).min(2.52),
                0.91,
                0.76,
                0.94,
                0.94,
                0.95,
                0.81,
                0.,
            ],
            Fire => [
                (0.49 + spread * 0.26).min(2.65),
                0.,
                0.,
                0.90,
                0.06,
                0.57,
                0.93,
                0.,
            ],
            Laser => [
                (0.16 + energy * 0.09 + spread * 0.055).min(0.70),
                0.20,
                0.06,
                0.78,
                0.05,
                0.26,
                0.94,
                0.91,
            ],
            Nuclear => [
                (2.4 + spread * 0.42).min(7.),
                1.,
                0.65,
                1.,
                0.92,
                1.,
                1.,
                0.48,
            ],
        };
        Some(Self {
            radius: cfg.radius.unwrap_or(r),
            depth: cfg.depth.unwrap_or(depth),
            rim: cfg.rim_height.unwrap_or(rim),
            soot: cfg.scorch.unwrap_or(soot),
            debris: cfg.debris.unwrap_or(debris),
            force: cfg.vegetation_damage.unwrap_or(force),
            heat,
            glaze,
            kind,
            lifetime: cfg.lifetime,
            rubble: false,
        })
    }

    pub(crate) fn wreck(building: bool) -> Self {
        // A foundation is burned and fractured, without a false impact bowl
        // under every occupied cell. Vehicle wrecks leave a reflective stain.
        Self {
            radius: if building { 0.68 } else { 0.55 },
            depth: 0.,
            rim: 0.,
            soot: 0.75,
            debris: if building { 0.94 } else { 0.45 },
            force: 0.,
            heat: 0.24,
            glaze: if building { 0. } else { 0.95 },
            lifetime: None,
            kind: ImpactKind::Explosive,
            rubble: building,
        }
    }

    fn expiry(self, born: u32, retention: i32) -> u32 {
        let n = self.lifetime.unwrap_or(retention);
        match n {
            -1 => {
                if retention < 0 {
                    0
                } else {
                    FOREVER
                }
            }
            0 => {
                if retention < 0 {
                    FOREVER - 1
                } else {
                    0
                }
            }
            _ => born.saturating_add(n as u32).min(FOREVER - 2),
        }
    }

    fn expired(self, born: u32, now: u32, retention: i32) -> bool {
        let deadline = self.expiry(born, retention);
        deadline != 0 && deadline <= now
    }

    pub(crate) fn extent(&self) -> f32 {
        self.radius
            * if self.rubble {
                1.25
            } else if self.kind == ImpactKind::Nuclear {
                1.94
            } else {
                1.63
            }
    }
}

#[derive(Debug, Clone, Copy, serde::Serialize, serde::Deserialize)]
pub(crate) struct Brush {
    pub id: u64,
    pub xy: [i32; 2],
    pub style: ImpactStyle,
}

impl Brush {
    pub(super) fn fallback(id: u64, xy: [i32; 2], fire: bool) -> Self {
        let class = if fire {
            ImpactKind::Fire
        } else {
            ImpactKind::Explosive
        };
        Self {
            id,
            xy,
            style: ImpactStyle::for_weapon(class, 110, 0., TerrainImpact::default()).unwrap(),
        }
    }
}

#[derive(Default)]
pub(super) struct Shells {
    // Sub-cell tags cover the small jitter of the impact art. The queue
    // bounds memory even under a continuous barrage at a single point.
    latest: HashMap<[i32; 2], u32>,
    expiry: VecDeque<([i32; 2], u32)>,
    pending: VecDeque<(Brush, u32)>,
    last_sweep: Option<u32>,
}

impl Shells {
    pub(super) fn trim(&mut self, frame: u32) {
        while self.expiry.front().is_some_and(|&(_, f)| {
            self.expiry.len() > MAX_PENDING || frame.saturating_sub(f) > OVERRIDE_WINDOW
        }) {
            let (k, f) = self.expiry.pop_front().unwrap();
            if self.latest.get(&k) == Some(&f) {
                self.latest.remove(&k);
            }
        }
    }
}

#[derive(Default)]
pub(super) struct Aging {
    // Store deadlines only on pages with explicit overrides. 0 is natural
    // decay, MAX is permanent, MAX-1 is natural on a permanent map.
    deadlines: Option<Box<[u32; PIXELS]>>,
    piles: strata::Piles,
    next: Option<u32>,
    pub(super) thermal: bool,
    pub(super) natural: bool,
    last: Option<u32>,
    pub(super) scheduled: Option<u32>,
}

impl Aging {
    // Neighbouring pages share a phase so that most impacts cool as one.
    // Independent areas amortize their fading over different pictures.
    pub(super) fn phase([x, y]: [u32; 2]) -> u32 {
        hash((x >> 2) ^ ((y >> 2) << 16)) % 45
    }

    pub(super) fn schedule(
        &mut self,
        now: u32,
        key: [u32; 2],
        queue: &mut std::collections::BTreeSet<(u32, [u32; 2])>,
    ) {
        // An exact deadline can sleep for thousands of frames between
        // two hits. It must not advance a newly reactivated heat clock.
        if !self.thermal && !self.natural {
            self.last = None;
        }
        let last = if self.thermal || self.natural {
            *self.last.get_or_insert(now)
        } else {
            now
        };
        let mut at = self.next;
        if self.thermal || self.natural {
            let step = if self.thermal { 15 } else { 45 };
            let tick = last.saturating_add(step - (last % step + Self::phase(key)) % step);
            if tick > last {
                at = Some(at.map_or(tick, |d| d.min(tick)));
            }
        }
        if at != self.scheduled {
            if let Some(old) = self.scheduled.take() {
                queue.remove(&(old, key));
            }
            if let Some(t) = at {
                queue.insert((t, key));
            }
            self.scheduled = at;
        }
    }
}

// Integer hashing only. No RNG stream, no camera or floating clock in a footprint.
fn hash(mut h: u32) -> u32 {
    h ^= h >> 16;
    h = h.wrapping_mul(0x7feb352d);
    h ^= h >> 15;
    h = h.wrapping_mul(0x846ca68b);
    h ^ (h >> 16)
}

pub(super) fn byte(x: f32) -> u8 {
    (x * 255. + 0.5) as u8
}

impl History {
    pub(in crate::render::landscape) fn note_shot(&mut self, xy: [i32; 2], frame: u32) {
        let cell = xy.map(|v| v.div_euclid(128));
        if self.shells.latest.insert(cell, frame) != Some(frame) {
            self.shells.expiry.push_back((cell, frame));
            self.shells.trim(frame);
        }
    }

    pub(in crate::render::landscape) fn covered_by_shot(&self, xy: [i32; 2]) -> bool {
        if self.shells.latest.is_empty() {
            return false;
        }
        let [x, y] = xy.map(|v| v.div_euclid(128));
        (-1..=1).any(|j| (-1..=1).any(|i| self.shells.latest.contains_key(&[x + i, y + j])))
    }

    pub(in crate::render::landscape) fn queue(&mut self, brush: Brush, frame: u32) {
        let s = &mut self.shells;
        // A stationary overload can admit thousands of events on one tick.
        // One stable compaction suffices, even if every new hit is rejected.
        if s.pending.len() >= MAX_PENDING && s.last_sweep != Some(frame) {
            let retention = self.retention;
            s.pending
                .retain(|(b, born)| !b.style.expired(*born, frame, retention));
            s.last_sweep = Some(frame);
        }
        if s.pending.len() < MAX_PENDING {
            s.pending.push_back((brush, frame));
        }
    }

    pub(super) fn paint_pending(&mut self, wash: u32, terrain: Option<Relief<'_>>) {
        let mut left = TEXELS_PER_DRAW;
        while let Some(&(b, born)) = self.shells.pending.front() {
            // A stale entry never allocates, consumes a stamp budget or
            // delays a later stamp which may have only one frame to live.
            if b.style.expired(born, self.frame, self.retention) {
                self.shells.pending.pop_front();
                continue;
            }
            let cost = (2 * (b.style.extent() * RES as f32).ceil() as usize + 3).pow(2);
            if cost > left && left != TEXELS_PER_DRAW {
                break;
            }
            self.shells.pending.pop_front();
            self.stamp(b, born, wash, terrain);
            left = left.saturating_sub(cost);
        }
    }

    pub(super) fn stamp(&mut self, b: Brush, born: u32, wash: u32, terrain: Option<Relief<'_>>) {
        let style = b.style;
        let deadline = style.expiry(born, self.retention);
        if deadline != 0 && deadline <= self.frame {
            return;
        }
        let stencil = stencil::Stencil::new(b);
        let [x, y] = stencil.center();
        let span = (style.extent() * RES as f32).ceil().max(1.) as i32 + 1;
        let mut samples = [(0usize, Layer::default()); PAGE as usize];

        // Classify each physical cell only once, then reuse that row for
        // all eight sub-samples. Even the largest nuke spans < 36 cells.
        let start = (x - span).max(0);
        let end = (x + span).min(self.size[0] as i32 - 1);
        let first = start / RES as i32;
        let last = end / RES as i32;
        debug_assert!(last - first < 64);
        let mut row = -1;
        let mut mask = u64::MAX;
        for j in (y - span).max(0)..=(y + span).min(self.size[1] as i32 - 1) {
            let ry = j / RES as i32;
            if let Some(grid) = terrain
                && ry != row
            {
                row = ry;
                mask = 0;
                for rx in first..=last {
                    if grid.reached(b.xy, rx as u16, ry as u16) {
                        mask |= 1u64 << (rx - first);
                    }
                }
            }
            if mask == 0 {
                continue;
            }
            let mut left = start;
            while left <= end {
                let key = [left as u32 / PAGE, j as u32 / PAGE];
                let right = end.min(((key[0] + 1) * PAGE) as i32 - 1);
                let fade = (born < self.frame)
                    .then(|| Fade::between(key, born, self.frame, wash, self.retention < 0));
                let mut count = 0;
                let row_start = (j as u32 % PAGE) * PAGE;
                for i in left..=right {
                    if (mask >> (i / RES as i32 - first)) & 1 == 0 {
                        continue;
                    }
                    let mut paint = stencil.sample(i, j, deadline);
                    if let Some(f) = &fade {
                        paint = paint.aged(f);
                    }
                    if !paint.empty() {
                        samples[count] = ((row_start + i as u32 % PAGE) as usize, paint);
                        count += 1;
                    }
                }
                if count != 0 {
                    self.deposit_strip(key, &samples[..count], false);
                }
                left = right + 1;
            }
        }
        self.counts[if style.kind == ImpactKind::Fire { 2 } else { 1 }] += 1;
    }

    pub(super) fn touch(
        &mut self,
        x: i32,
        y: i32,
        ink: [u8; 4],
        extra: [u8; 4],
        expiry: u32,
        tread: bool,
    ) {
        if x < 0 || y < 0 || x as u32 >= self.size[0] || y as u32 >= self.size[1] {
            return;
        }
        let [x, y] = [x as u32, y as u32];
        let k = [x / PAGE, y / PAGE];
        let n = ((y % PAGE) * PAGE + x % PAGE) as usize;
        self.deposit_strip(
            k,
            &[(
                n,
                Layer {
                    ink,
                    film: extra,
                    until: expiry,
                },
            )],
            tread,
        );
    }

    // A row cut at page boundaries has one lifetime and one fade clock.
    // Resolve the map entries and update the clock once, not per texel.
    fn deposit_strip(&mut self, k: [u32; 2], samples: &[(usize, Layer)], tread: bool) {
        if self.pages.len() >= self.limit && !self.pages.contains_key(&k) {
            return;
        }
        let page = self.pages.entry(k).or_insert_with(Page::blank);
        let mut detail = self.finish.get_mut(&k);
        let mut added = None;
        let first = samples[0].1;
        let natural = first.natural(self.retention < 0);
        let thermal = samples
            .iter()
            .any(|(_, s)| s.film[1] != 0 || s.film[3] != 0);
        let mut clock = if natural || first.until != 0 || thermal {
            Some(self.clocks.entry(k).or_default())
        } else {
            self.clocks.get_mut(&k)
        };
        if let Some(age) = clock.as_deref_mut() {
            // Natural tracks can sleep across two 15-frame heat boundaries.
            // Starting a faster clock must not retroactively cool a new hit.
            if thermal && !age.thermal {
                age.last = Some(self.frame);
            }
            age.natural |= natural;
            age.thermal |= thermal;
            if first.timed() {
                age.next = Some(age.next.map_or(first.until, |f| f.min(first.until)));
            }
            age.schedule(self.frame, k, &mut self.due);
        }
        for &(n, add) in samples {
            debug_assert_eq!(add.until, first.until);
            let off = n * 4;
            let mut old = Layer {
                ink: page.rgba(off),
                film: detail.as_ref().map_or([0; 4], |p| p.rgba(off)),
                until: 0,
            };
            let result = if let Some(age) = clock.as_deref_mut() {
                old.until = age.deadlines.as_ref().map_or(0, |d| d[n]);
                let v = strata::add(&mut age.piles, n as u16, old, add, tread);
                if v.until != old.until {
                    age.deadlines.get_or_insert_with(|| Box::new([0; PIXELS]))[n] = v.until;
                }
                v
            } else {
                let mut active = old;
                active.deposit(add, tread);
                active
            };
            if result.ink != old.ink || (old.empty() && !page.changed && result.ink == [0; 4]) {
                page.write(off, result.ink, k, &mut self.dirty);
            }
            // A short-lived contribution may lose to the twelve active
            // layers. Only allocate a detail page for a surviving change.
            if result.film != old.film {
                let p = detail
                    .as_deref_mut()
                    .unwrap_or_else(|| added.get_or_insert_with(Page::blank));
                p.write(off, result.film, k, &mut self.film_dirty);
            }
        }
        if let Some(p) = added {
            self.finish.insert(k, p);
        }
    }

    /// Work is proportional to pages due now. An exact deadline never waits
    /// for a fade pass. A skipped draw advances all intervening steps at once.
    pub(super) fn decay(&mut self, frame: u32, wash: u32) {
        self.frame = frame;
        while let Some(&(at, key)) = self.due.first() {
            if at > frame {
                break;
            }
            self.due.pop_first();
            let Some(clock) = self.clocks.get_mut(&key) else {
                continue;
            };
            if clock.scheduled != Some(at) {
                continue;
            }
            clock.scheduled = None;
            let Some(page) = self.pages.get_mut(&key) else {
                continue;
            };
            let last = clock.last.replace(frame).unwrap_or(frame);
            let fade = Fade::between(key, last, frame, wash, self.retention < 0);
            let mut timers = Timers::default();
            let mut effects = self.finish.get_mut(&key);
            for index in 0..PIXELS {
                let off = index * 4;
                let old = Layer {
                    until: clock.deadlines.as_ref().map_or(0, |d| d[index]),
                    ink: page.rgba(off),
                    film: effects.as_ref().map_or([0; 4], |p| p.rgba(off)),
                };
                if old.empty() {
                    continue;
                }
                let value = timers.update(&mut clock.piles, index as u16, old, &fade);
                if old.until != value.until {
                    clock.deadlines.get_or_insert_with(|| Box::new([0; PIXELS]))[index] =
                        value.until;
                }
                if old.ink != value.ink {
                    page.write(off, value.ink, key, &mut self.dirty);
                }
                if old.film != value.film
                    && let Some(p) = effects.as_mut()
                {
                    p.write(off, value.film, key, &mut self.film_dirty);
                }
            }
            clock.natural = timers.natural;
            clock.thermal = timers.heat;
            clock.next = timers.next;
            if !timers.override_used {
                clock.deadlines = None;
            }
            clock.schedule(frame, key, &mut self.due);
            if clock.scheduled.is_none() {
                clock.last = None;
                if !timers.override_used && clock.piles.is_empty() {
                    self.clocks.remove(&key);
                }
            }
        }
    }
}

#[cfg(all(test, tests_render_a_r))]
mod tests {
    use super::*;
    use crate::map::landscape::Surface;
    use crate::render::landscape::Contact;

    fn brush(kind: ImpactKind, at: i32, lifetime: Option<i32>) -> Brush {
        Brush {
            id: 11,
            xy: [at, 16 * 256 + 16],
            style: ImpactStyle::for_weapon(
                kind,
                95,
                0.,
                TerrainImpact {
                    lifetime,
                    ..Default::default()
                },
            )
            .unwrap(),
        }
    }

    fn pixel(h: &History, x: usize, y: usize) -> [u8; 4] {
        let k = [x as u32 / PAGE, y as u32 / PAGE];
        let at = (y % 32 * 32 + x % 32) * 4;
        h.pages
            .get(&k)
            .map_or([0; 4], |p| p.data[at..at + 4].try_into().unwrap())
    }

    #[test]
    fn command_overrides_fallback_and_explicit_disable_masks_only_nearby_art() {
        let mut h = History::new([128; 2]);
        let s = Surface::default();
        let b = brush(ImpactKind::Laser, 4096, None);
        h.note_shot(b.xy, 1);
        h.queue(b, 1);
        h.note_shot([8192, 8192], 1);
        h.capture(
            1,
            &s,
            0,
            [
                Contact::Blast(99, b.xy),
                Contact::Blast(198, [8192, 8192]),
                Contact::Blast(22, [7100, 7168]),
            ]
            .into_iter(),
        );
        assert_eq!(h.counts, [0, 2, 0]);
        assert_eq!(pixel(&h, 256, 256), [0; 4]);
        assert!(
            h.finish
                .values()
                .any(|p| p.data.chunks_exact(4).any(|v| v[2] > 110))
        );
        assert!(
            ImpactStyle::for_weapon(
                ImpactKind::Nuclear,
                1000,
                8.,
                TerrainImpact {
                    enabled: Some(false),
                    ..Default::default()
                }
            )
            .is_none()
        );
        assert!(ImpactStyle::for_weapon(ImpactKind::Auto, -5, 0., Default::default()).is_none());
    }

    #[test]
    fn depth_rim_ejecta_and_progressive_excavation_are_independent() {
        let mut h = History::new([40, 40]);
        let s = Surface::default();
        let b = brush(ImpactKind::Artillery, 4112, None);
        h.queue(b, 8);
        h.capture(8, &s, 0, std::iter::empty());
        let centre = pixel(&h, 128, 128);
        assert!(centre[3] > 135 && centre[2] == 0);
        assert!(
            h.pages
                .values()
                .any(|p| p.data.chunks_exact(4).any(|v| v[2] > 80 && v[3] < 10))
        );
        assert!(
            h.finish
                .values()
                .any(|p| p.data.chunks_exact(4).any(|v| v[0] > 100))
        );
        assert_eq!(h.pages.len(), 4);
        h.queue(b, 9);
        h.capture(9, &s, 0, std::iter::empty());
        assert!(pixel(&h, 128, 128)[3] > centre[3]);
        let mut h = History::new([40; 2]);
        h.stamp(brush(ImpactKind::Fire, 4112, None), 0, 0, None);
        assert!(
            h.pages
                .values()
                .all(|p| p.data.chunks_exact(4).all(|v| v[2] == 0 && v[3] == 0))
        );
    }

    #[test]
    fn per_texel_retention_survives_weather_and_does_not_keep_embers_lit() {
        let mut h = History::new([1024; 2]);
        let s = Surface {
            retention: -1,
            ..Default::default()
        };
        let a = brush(ImpactKind::Laser, 4112, None);
        let b = brush(ImpactKind::Bullet, 4700, Some(9));
        h.queue(a, 100);
        h.queue(b, 100);
        h.capture(100, &s, 7, std::iter::empty());
        let keep = pixel(&h, 128, 128);
        assert_ne!(keep, [0; 4]);
        h.capture(108, &s, 7, std::iter::empty());
        assert_ne!(pixel(&h, 146, 128), [0; 4]);
        h.capture(109, &s, 7, std::iter::empty());
        assert_eq!(pixel(&h, 146, 128), [0; 4]);
        h.capture(60000, &s, 8, std::iter::empty());
        assert_eq!(pixel(&h, 128, 128), keep);
        assert!(
            h.finish
                .values()
                .all(|p| p.data.chunks_exact(4).all(|v| v[1] == 0 && v[3] == 0))
        );
        assert!(h.pages.len() <= 4);
    }

    #[test]
    fn permanent_paint_has_no_deadline_buffers_and_cools_down() {
        let mut h = History::new([1024; 2]);
        let s = Surface {
            retention: -1,
            ..Default::default()
        };
        h.queue(brush(ImpactKind::Artillery, 4112, None), 1);
        h.capture(1, &s, 0, std::iter::empty());
        let centre = pixel(&h, 128, 128);
        h.capture(2000, &s, 7, std::iter::empty());
        assert_eq!(centre, pixel(&h, 128, 128));
        assert!(
            h.clocks
                .values()
                .all(|a| a.deadlines.is_none() && !a.thermal)
        );
        let b = brush(ImpactKind::Bullet, 4700, Some(0));
        h.queue(b, 2001);
        h.capture(2001, &s, 0, std::iter::empty());
        assert_ne!(pixel(&h, 146, 128), [0; 4]);
        h.capture(20000, &s, 7, std::iter::empty());
        assert_eq!(pixel(&h, 146, 128), [0; 4]);
        assert_eq!(centre, pixel(&h, 128, 128));
    }

    #[test]
    fn inactive_tiles_sleep_and_distant_weathering_is_amortized() {
        let mut h = History::new([1024; 2]);
        h.frame = 30;
        for x in 0..32 {
            for y in 0..32 {
                h.touch(x * 256 + 3, y * 256 + 3, [120, 0, 0, 0], [0; 4], 0, true);
            }
        }
        assert_eq!(h.due.len(), 1024);
        let mut max_dirty = 0;
        for f in 31..=75 {
            while let Some(k) = h.dirty.pop() {
                h.pages.get_mut(&k).unwrap().changed = false;
            }
            h.decay(f, 0);
            max_dirty = max_dirty.max(h.dirty.len());
        }
        assert!(
            max_dirty > 0 && max_dirty < 64,
            "{max_dirty} banks due together"
        );
        assert!(h.pages.values().all(|p| p.data[396] < 128));
        h.decay(26000, 0);
        assert!(h.due.is_empty() && h.clocks.is_empty());
        let mut h = History::new([1024; 2]);
        h.retention = -1;
        for x in 0..32 {
            for y in 0..32 {
                h.touch(x * 256 + 3, y * 256 + 3, [133, 0, 0, 0], [0; 4], 0, true);
            }
        }
        assert!(h.due.is_empty() && h.clocks.is_empty());
        h.decay(100000, 8);
        assert!(h.pages.values().all(|p| p.data[396] >= 133));
    }

    #[test]
    fn foundation_has_one_world_space_burn_across_pages_and_keeps_its_open_court() {
        let mut h = History::new([16; 2]);
        let building = |x: i32, y: i32| Brush {
            id: 527,
            xy: [256 * x + 128, 256 * y + 128],
            style: ImpactStyle::wreck(true),
        };
        // A ring straddling two page boundaries. The centre is empty.
        for y in 3..=5 {
            for x in 3..=5 {
                if (x, y) != (4, 4) {
                    h.stamp(building(x, y), 5, 0, None);
                }
            }
        }
        let mut coal = std::collections::BTreeSet::new();
        for j in 24..48 {
            for i in 24..48 {
                let key = [i / PAGE, j / PAGE];
                let offset = (((j % PAGE) * PAGE + i % PAGE) * 4) as usize;
                let ink = h.pages[&key].rgba(offset);
                let film = h.finish[&key].rgba(offset);
                if (i / RES, j / RES) == (4, 4) {
                    if (34..38).contains(&i) && (34..38).contains(&j) {
                        assert_eq!((ink, film), ([0; 4], [0; 4]));
                    }
                    continue;
                }
                // Re-centre a tile on this sample. Interior coverage and
                // material must not depend on which tile contributed it.
                let reference = stencil::Stencil::new(Brush {
                    xy: [i, j].map(|v| v as i32 * 32 + 16),
                    ..building(3, 3)
                })
                .sample(i as i32, j as i32, 0);
                assert_eq!((ink, film), (reference.ink, reference.film));
                assert!(ink[1] > 90 && ink[2..] == [0, 0] && film[0] > 110 && film[2] == 0);
                coal.insert(ink[1]);
            }
        }
        assert!(coal.len() > 32);
    }

    #[test]
    fn large_barrage_is_split_over_draws_and_bounded_on_the_map_edge() {
        let mut h = History::new([1024; 2]);
        let s = Surface::default();
        for i in 0..21 {
            let mut b = brush(ImpactKind::Nuclear, 256 * i, None);
            b.style.radius = 8.;
            h.queue(b, 20);
        }
        h.capture(20, &s, 0, std::iter::empty());
        assert!(h.counts[1] > 0 && h.counts[1] < 21);
        for i in 21..32 {
            h.capture(i, &s, 0, std::iter::empty());
        }
        assert_eq!(h.counts[1], 21);
        assert!(h.pages.len() < 135);
    }

    #[test]
    fn mass_art_contacts_share_the_bounded_queue_with_authoritative_hits() {
        use super::super::MAX_DRAWN;
        let mut h = History::new([128; 2]);
        let s = Surface {
            scars: true,
            ..Default::default()
        };
        h.queue(brush(ImpactKind::Artillery, 4112, Some(-1)), 20);
        let animation = |id| Contact::Blast(id, [17 * 256, 17 * 256]);
        h.capture(20, &s, 0, (0..MAX_DRAWN as u64).map(animation));
        assert!(pixel(&h, 128, 128)[3] > 0);
        assert!(!h.shells.pending.is_empty());
        assert_eq!(h.counts[1] as usize + h.shells.pending.len(), MAX_PENDING);
        for frame in 21..65 {
            h.capture(frame, &s, 0, std::iter::empty());
        }
        assert_eq!(h.counts[1], MAX_PENDING as u64);
        assert!(h.shells.pending.is_empty());
    }

    #[test]
    fn expired_stamps_do_not_spend_a_draw_or_keep_a_full_queue_blocked() {
        let s = Surface {
            retention: 1,
            ..Default::default()
        };
        let mut heavy = brush(ImpactKind::Nuclear, 4112, None);
        heavy.style.radius = 8.;
        let mut h = History::new([48; 2]);
        h.retention(1);
        for _ in 0..12 {
            h.queue(heavy, 1);
        }
        h.capture(1, &s, 0, std::iter::empty());
        assert_eq!(h.counts[1], 3);
        heavy.style.lifetime = Some(2);
        h.queue(heavy, 2);
        h.capture(2, &s, 0, std::iter::empty());
        assert!(h.shells.pending.is_empty());
        assert_eq!(h.counts[1], 4);
        assert!(pixel(&h, 128, 128)[3] > 120);

        let permanent = brush(ImpactKind::Artillery, 4112, Some(-1));
        let mut h = History::new([48; 2]);
        h.retention(-1);
        h.queue(permanent, 1);
        for _ in 1..MAX_PENDING {
            h.queue(heavy, 1);
        }
        h.queue(brush(ImpactKind::Laser, 4212, Some(1)), 3);
        assert_eq!(h.shells.pending.len(), 2);
        assert_eq!(h.shells.pending[0].0.style.kind, ImpactKind::Artillery);
        assert_eq!(h.shells.pending[1].0.style.kind, ImpactKind::Laser);
    }

    #[test]
    fn lower_mass_treads_are_lighter_and_crossings_deepen() {
        let sweep = |weight: f32, runs: u32| {
            let mut h = History::new([40; 2]);
            for f in 0..=runs {
                h.begin_axles(f);
                h.axle(1, [4096 + (f % 2) as i32 * 128, 4096], weight);
            }
            h.pages
                .values()
                .flat_map(|p| p.data.chunks_exact(4))
                .map(|q| u32::from(q[0]))
                .sum::<u32>()
        };
        assert!(sweep(0.5, 1) < sweep(1.8, 1));
        assert!(sweep(1.8, 1) < sweep(1.8, 6));
    }
    #[test]
    fn fading_and_expiring_overlaps_restore_only_the_surviving_layer() {
        let at = 4112;
        for retention in [-1, 0, 90] {
            for reverse in [false, true] {
                for (long, short) in [
                    (ImpactKind::Artillery, ImpactKind::Bullet),
                    (ImpactKind::Bullet, ImpactKind::Bomb),
                ] {
                    let mut h = History::new([40; 2]);
                    let s = Surface {
                        retention,
                        ..Default::default()
                    };
                    let keep = brush(long, at, Some(-1));
                    let temporary = brush(short, at, Some(9));
                    let mut expected = History::new([40; 2]);
                    expected.queue(keep, 3);
                    let order = if reverse {
                        [temporary, keep]
                    } else {
                        [keep, temporary]
                    };
                    for event in order {
                        h.queue(event, 3);
                    }
                    for tick in [3, 11, 12, 6000] {
                        for surface in [&mut h, &mut expected] {
                            surface.capture(tick, &s, 3, std::iter::empty());
                        }
                        if tick == 3 {
                            assert!(h.clocks.values().any(|a| !a.piles.is_empty()));
                        }
                        if tick >= 12 {
                            assert_eq!(pixel(&h, 128, 128), pixel(&expected, 128, 128));
                            assert!(h.clocks.values().all(|a| a.piles.is_empty()));
                            for (key, page) in &expected.pages {
                                assert_eq!(page.data, h.pages[key].data, "ink at {key:?}");
                            }
                            for (key, page) in &expected.finish {
                                assert_eq!(page.data, h.finish[key].data, "finish at {key:?}");
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn new_heat_does_not_inherit_a_sleeping_tracks_clock() {
        let mut h = History::new([64; 2]);
        let s = Surface {
            retention: 20000,
            ..Default::default()
        };
        h.capture(1, &s, 0, std::iter::empty());
        h.touch(132, 130, [171, 0, 0, 0], [0; 4], 20001, true);
        assert_eq!(h.due.first().unwrap().0, 20001);
        h.queue(brush(ImpactKind::Artillery, 4112, None), 5000);
        h.capture(5000, &s, 0, std::iter::empty());
        h.capture(5001, &s, 0, std::iter::empty());
        assert!(h.finish[&[4, 4]].data[3] >= 244);
        h.capture(20200, &s, 0, std::iter::empty());
        assert_eq!(pixel(&h, 132, 130)[0], 0);
        assert!(pixel(&h, 128, 128)[3] > 100);
        h.capture(25000, &s, 0, std::iter::empty());
        assert_eq!(pixel(&h, 128, 128), [0; 4]);
    }

    #[test]
    fn fresh_heat_is_not_backdated_to_a_slow_natural_fade() {
        let mut h = History::new([64; 2]);
        let key = [0, 0];
        let origin = 45 - Aging::phase(key);
        let s = Surface {
            retention: 0,
            ..Default::default()
        };
        h.capture(origin, &s, 0, std::iter::empty());
        h.touch(5, 5, [145, 0, 0, 0], [0; 4], 0, true);
        // Tire tracks erode every 45 frames. A shot between the second
        // and third heat boundaries must see only the third boundary.
        h.capture(origin + 37, &s, 0, std::iter::empty());
        let initial = pixel(&h, 5, 5)[0];
        h.touch(1, 0, [0, 140, 0, 0], [0, 180, 0, 255], 0, false);
        h.capture(origin + 38, &s, 0, std::iter::empty());
        assert_eq!(h.finish[&key].rgba(4), [0, 180, 0, 255]);
        assert_eq!(pixel(&h, 5, 5)[0], initial);
        h.capture(origin + 45, &s, 0, std::iter::empty());
        assert_eq!(h.finish[&key].rgba(4), [0, 158, 0, 252]);
        assert_eq!(pixel(&h, 5, 5)[0], initial - 15);
    }

    #[test]
    fn delayed_upload_has_the_same_age_as_an_immediate_stamp() {
        for t in [41, 204, 2701, 12000] {
            for retention in [-1, 0, 1000] {
                let s = Surface {
                    retention,
                    ..Default::default()
                };
                let mut direct = History::new([40; 2]);
                let mut late = History::new([40; 2]);
                for h in [&mut direct, &mut late] {
                    h.queue(brush(ImpactKind::Bomb, 4112, None), 1);
                }
                direct.capture(1, &s, 2, std::iter::empty());
                for h in [&mut direct, &mut late] {
                    h.capture(t, &s, 2, std::iter::empty());
                }
                for (k, page) in &direct.pages {
                    if page.data.iter().any(|&v| v != 0) {
                        assert_eq!(page.data, late.pages[k].data);
                    }
                }
                for (k, page) in &late.pages {
                    if page.data.iter().any(|&v| v != 0) {
                        assert_eq!(page.data, direct.pages[k].data);
                    }
                }
                for (k, page) in &direct.finish {
                    if page.data.iter().any(|&v| v != 0) {
                        assert_eq!(page.data, late.finish[k].data);
                    }
                }
                if t == 12000 && retention >= 0 {
                    assert!(late.pages.is_empty());
                }
            }
        }
    }

    #[test]
    fn an_admitted_fire_inherits_the_disabled_brush_for_its_entire_lifetime() {
        let mut h = History::new([40; 2]);
        let s = Surface::default();
        h.note_shot([4096, 4096], 1);
        for f in 1..=226 {
            h.capture(f, &s, 0, std::iter::once(Contact::Fire(1, [4096, 4096])));
        }
        assert!(h.pages.is_empty());
        h.capture(227, &s, 0, std::iter::empty());
        assert!(h.masked.is_empty());
        h.capture(228, &s, 0, std::iter::once(Contact::Fire(2, [4096, 4096])));
        assert!(pixel(&h, 128, 128)[1] > 0);
    }

    #[test]
    fn hidden_animation_does_not_repaint_or_lose_an_explicit_disable() {
        let mut h = History::new([40; 2]);
        let s = Surface::default();
        h.note_shot([4096, 4096], 1);
        let burst = [
            Contact::Fire(41, [4096, 4096]),
            Contact::Blast(18, [6050, 6010]),
        ];
        h.capture_live(1, &s, 0, burst.into_iter(), None, |_| true);
        assert_eq!(h.counts, [0, 1, 0]);
        for tick in [2, 45, 95, 133] {
            h.capture_live(tick, &s, 0, std::iter::empty(), None, |id| {
                matches!(id, 41 | 18)
            });
        }
        assert!(h.shells.latest.is_empty());
        assert_eq!(h.masked.len(), 1);
        for tick in [135, 180] {
            h.capture_live(tick, &s, 0, burst.into_iter(), None, |_| true);
        }
        assert_eq!(h.counts, [0, 1, 0]);
        assert_eq!(pixel(&h, 128, 128), [0; 4]);
        h.capture_live(181, &s, 0, std::iter::empty(), None, |_| false);
        assert!(h.masked.is_empty() && h.effects.is_empty());
        h.capture(182, &s, 0, std::iter::once(Contact::Fire(42, [4096, 4096])));
        assert_eq!(h.counts, [0, 1, 1]);
    }

    #[test]
    fn rain_washes_marks_equally_when_an_axle_visits_before_the_draw() {
        use crate::render::{climate::Sample, landscape};
        let stroke = |tracks, rain| {
            let s = Surface {
                tracks,
                weathering: 80,
                ..Default::default()
            };
            let air = Some(Sample {
                fall: [rain, 0., 0., 0.],
                ..Default::default()
            });
            let mut h = History::new([32; 2]);
            h.touch(4, 4, [0, 200, 0, 0], [0; 4], 0, false);
            if tracks {
                h.advance_tracks(45, &s, air);
            }
            let wash = landscape::weathering_step(&s, landscape::climate(&s, 45), air);
            h.capture(45, &s, wash, std::iter::empty());
            pixel(&h, 4, 4)[1]
        };
        assert_eq!(stroke(true, 1.), stroke(false, 1.));
        assert_eq!(stroke(true, 0.), stroke(false, 0.));
        assert!(stroke(true, 1.) < stroke(true, 0.));
    }

    #[test]
    fn an_expired_tread_cannot_be_refreshed_before_a_skipped_draw() {
        fn stroke(skip: bool) -> u8 {
            let mut h = History::new([32; 2]);
            let s = Surface {
                retention: 1,
                ..Default::default()
            };
            h.advance_tracks(1, &s, None);
            h.touch(4, 4, [200, 0, 0, 0], [0; 4], 2, true);
            if !skip {
                h.capture(2, &s, 0, std::iter::empty());
            }
            h.advance_tracks(3, &s, None);
            h.touch(4, 4, [20, 0, 0, 0], [0; 4], 4, true);
            h.capture(3, &s, 0, std::iter::empty());
            pixel(&h, 4, 4)[0]
        }
        assert_eq!(stroke(false), 22);
        assert_eq!(stroke(true), stroke(false));
    }

    #[test]
    fn overlapping_fuses_are_bounded_and_cannot_displace_a_permanent_substrate() {
        let mut h = History::new([40; 2]);
        h.retention = -1;
        let permanent = [0, 61, 90, 0];
        h.touch(12, 12, permanent, [0; 4], 0, false);
        for stamp in 1..=1024 {
            h.touch(12, 12, [0, 200, 32, 100], [50, 90, 50, 100], stamp, false);
        }
        assert!(h.clocks[&[0, 0]].piles.values().all(|v| v.len() <= 12));
        h.decay(1023, 0);
        assert!(pixel(&h, 12, 12)[3] > 0);
        h.decay(1024, 0);
        assert_eq!(pixel(&h, 12, 12), permanent);
        assert!(h.due.is_empty());
    }
}
