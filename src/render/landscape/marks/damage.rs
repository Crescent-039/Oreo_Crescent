//! A stamp is specified in map cells, not sprite pixels. One committed shot
//! can create several animations (or none). A short spatial history prevents
//! those pictures from overwriting an authored brush, including a disabled one.
use super::{BYTES, History, PAGE, Page, RES};
use crate::rules::terrain_impact::{ImpactKind, TerrainImpact};
use std::collections::{HashMap, VecDeque};

const PIXELS: usize = (PAGE * PAGE) as usize;
const MAX_PENDING: usize = 8192;
const TEXELS_PER_DRAW: usize = 262144;
const OVERRIDE_WINDOW: u32 = 96;
const FOREVER: u32 = u32::MAX;

#[derive(Clone, Copy, Debug)]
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
            Bullet => [0.10, 0.18, 0.04, 0.42, 0.09, 0., 0.06, 0.],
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

#[derive(Debug, Clone, Copy)]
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
    next: Option<u32>,
    pub(super) thermal: bool,
    pub(super) natural: bool,
    last: Option<u32>,
    scheduled: Option<u32>,
}

impl Aging {
    // Neighbouring pages share a phase so that most impacts cool as one.
    // Independent areas amortize their fading over different pictures.
    fn phase([x, y]: [u32; 2]) -> u32 {
        hash((x >> 2) ^ ((y >> 2) << 16)) % 45
    }

    pub(super) fn schedule(
        &mut self,
        now: u32,
        key: [u32; 2],
        queue: &mut std::collections::BTreeSet<(u32, [u32; 2])>,
    ) {
        let last = *self.last.get_or_insert(now);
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
        if self.shells.pending.len() < MAX_PENDING {
            self.shells.pending.push_back((brush, frame));
        }
    }

    pub(super) fn paint_pending(&mut self) {
        let mut left = TEXELS_PER_DRAW;
        while let Some(&(b, born)) = self.shells.pending.front() {
            let cost = (2 * (b.style.extent() * RES as f32).ceil() as usize + 3).pow(2);
            if cost > left && left != TEXELS_PER_DRAW {
                break;
            }
            self.shells.pending.pop_front();
            self.stamp(b, born);
            left = left.saturating_sub(cost);
        }
    }

    fn expiry(&self, style: ImpactStyle, born: u32) -> u32 {
        let n = style.lifetime.unwrap_or(self.retention);
        match n {
            -1 => {
                if self.retention < 0 {
                    0
                } else {
                    FOREVER
                }
            }
            0 => {
                if self.retention < 0 {
                    FOREVER - 1
                } else {
                    0
                }
            }
            _ => born.saturating_add(n as u32).min(FOREVER - 2),
        }
    }

    pub(super) fn stamp(&mut self, b: Brush, born: u32) {
        let style = b.style;
        let deadline = self.expiry(style, born);
        if deadline != 0 && deadline <= self.frame {
            return;
        }
        let [x, y] = b.xy.map(|v| v as f32 * (RES as f32 / 256.));
        // The smallest strike has sub-texel energy but cannot disappear
        // through a four-way boundary between samples.
        let r = (style.radius * RES as f32).max(0.92);
        let span = (style.extent() * RES as f32).ceil().max(1.) as i32 + 1;
        let mix = hash(
            (b.id as u32) ^ (b.id >> 32) as u32 ^ (b.xy[0] as u32).rotate_left(7) ^ b.xy[1] as u32,
        );
        let angle = (mix & 1023) as f32 * (std::f32::consts::TAU / 1024.);
        let (sn, cs) = angle.sin_cos();
        let squeeze = 0.88 + (mix >> 20) as f32 * (0.19 / 4095.);
        let nuclear = style.kind == ImpactKind::Nuclear;
        let cooling = self.frame.saturating_sub(born) as f32 / 200.;
        for j in (y as i32 - span).max(0)..=(y as i32 + span).min(self.size[1] as i32 - 1) {
            for i in (x as i32 - span).max(0)..=(x as i32 + span).min(self.size[0] as i32 - 1) {
                let (a, c) = ((i as f32 + 0.5 - x) / r, (j as f32 + 0.5 - y) / r);
                let (u, v) = (cs * a + sn * c, (cs * c - sn * a) * squeeze);
                let d2 = u * u + v * v;
                if d2 > 4.3 {
                    continue;
                }
                let inv = 1. / d2.max(0.001).sqrt();
                let (co, si) = (u * inv, v * inv);
                let h = hash(mix ^ (i as u32).wrapping_mul(991) ^ (j as u32).wrapping_mul(3943));
                let grain = (h & 255) as f32 / 255.;
                let speck = (h >> 24) as f32 / 255.;
                // Distort the rim coherently. Harmonics are polynomial in the
                // unit radial vector, keeping the fan seamless at +/-pi.
                let c3 = co * (4. * co * co - 3.);
                let s3 = si * (3. - 4. * si * si);
                let s6 = 2. * c3 * s3;
                let ray = (1. - 2. * s6 * s6).abs().powi(5);
                let warp = 1. + 0.088 * c3 + 0.048 * s6 + (grain - 0.5) * 0.15;
                let d = if style.rubble {
                    a.abs().max(c.abs()) * (1. + 0.18 * (grain - 0.5))
                } else {
                    d2.sqrt() * warp
                };
                let core = (1. - d * d * 1.49).clamp(0., 1.);
                let wall = (1. - ((d - 0.89) * 4.2).powi(2)).max(0.);
                let plume = (1. - (d - 0.75).max(0.) * 1.14).max(0.) * (0.35 + 0.65 * ray);
                let soot = ((1.32 - d) * 1.21).clamp(0., 1.);
                let shock = if nuclear {
                    (1. - ((d - 1.49) * 4.1).abs()).max(0.)
                } else {
                    0.
                };
                let ash = style.soot * (0.89 + grain * 0.11) * (soot + plume * 0.23 + 0.54 * shock);
                let pit = style.depth * core * (0.92 + grain * 0.08);
                let rim = style.rim * wall * (0.60 + 0.6 * speck);
                let scatter = if style.rubble {
                    soot * (0.67 + grain * 0.45)
                } else {
                    plume * (0.42 + 0.63 * speck) + 0.38 * wall
                };
                let hot = (style.heat * (0.18 + 0.82 * speck.powi(4)) * (core + wall * 0.33)
                    - cooling)
                    .max(0.);
                let ink = [0, byte(ash), byte(rim), byte(pit)];
                let finish = [
                    byte(style.debris * scatter),
                    byte(hot),
                    byte(style.glaze * core),
                    byte(soot.max(shock)),
                ];
                if ink == [0; 4] && finish == [0; 4] {
                    continue;
                }
                self.touch(i, j, ink, finish, deadline, false);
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
        if self.pages.len() >= self.limit && !self.pages.contains_key(&k) {
            return;
        }
        let page = self.pages.entry(k).or_insert_with(|| Page {
            data: Box::new([0; BYTES]),
            changed: false,
        });
        let n = ((y % PAGE) * PAGE + x % PAGE) as usize;
        let off = n * 4;
        let data = &mut page.data[off..off + 4];
        let old = [data[0], data[1], data[2], data[3]];
        if tread {
            // A well travelled route widens to the underlying soil. Smooth
            // increments instead of repeatedly drawing a maximum mask.
            let a = ink[0] as u16;
            data[0] = data[0]
                .max(ink[0])
                .saturating_add(((255 - u16::from(data[0])) * a / 2048) as u8);
        } else {
            let interior = ink[3] as u16;
            data[0] = data[0].saturating_sub(ink[3]);
            data[1] = data[1].max(ink[1]);
            data[3] = data[3]
                .max(ink[3])
                .saturating_add((interior * u16::from(data[3]) / 1860) as u8);
            // A newer bowl excavates the intervening rim instead of stacking
            // several complete bright target rings on top of one another.
            data[2] = ((u16::from(data[2].max(ink[2])) * (255 - u16::from(data[3]))) / 255) as u8;
        }
        let mut changed = old != data;
        if extra != [0; 4] {
            let layer = self.finish.entry(k).or_insert_with(|| Box::new([0; BYTES]));
            for (p, v) in layer[off..off + 4].iter_mut().zip(extra) {
                changed |= v > *p;
                *p = (*p).max(v);
            }
        }
        if !page.changed && changed {
            page.changed = true;
            self.dirty.push(k);
        }
        let natural = expiry == FOREVER - 1 || (expiry == 0 && self.retention >= 0);
        if natural || expiry != 0 || extra[1] != 0 || extra[3] != 0 || self.clocks.contains_key(&k)
        {
            let age = self.clocks.entry(k).or_default();
            age.thermal |= extra[1] != 0 || extra[3] != 0;
            age.natural |= natural;
            if expiry != 0 || age.deadlines.is_some() {
                let deadlines = age.deadlines.get_or_insert_with(|| Box::new([0; PIXELS]));
                // Do not let a wheel erase an existing permanent crater.
                if !tread || old[1..] == [0; 3] {
                    deadlines[n] = expiry;
                    if (1..FOREVER - 1).contains(&expiry) {
                        age.next = Some(age.next.map_or(expiry, |f| f.min(expiry)));
                    }
                }
            }
            age.schedule(self.frame, k, &mut self.due);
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
            let shift = u64::from(Aging::phase(key));
            let since = |p: u64| {
                ((u64::from(frame) + shift) / p)
                    .saturating_sub((u64::from(last) + shift) / p)
                    .min(256) as u32
            };
            let steps = since(15);
            let cycles = since(45);
            let fade = [15, 3, 3, 2].map(|v| ((v + wash) * cycles).min(255) as u8);
            let hot = ((22 + 2 * wash) * steps).min(255) as u8;
            let exposed = ((3 + wash) * steps).min(255) as u8;
            let mut natural = false;
            let mut overrides = false;
            let mut effects = self.finish.get_mut(&key);
            let mut changed = false;
            let mut next = FOREVER;
            let mut active = false;
            let mut deadlines = clock.deadlines.as_mut();
            for (idx, texel) in page.data.chunks_exact_mut(4).enumerate() {
                let due = deadlines.as_ref().map_or(0, |d| d[idx]);
                let off = 4 * idx;
                let finish = effects.as_mut().map(|p| &mut p[off..off + 4]);
                if due != 0 && due < FOREVER - 1 {
                    if due <= frame {
                        texel.fill(0);
                        if let Some(q) = finish {
                            q.fill(0);
                        }
                        if let Some(a) = deadlines.as_mut() {
                            a[idx] = 0;
                        }
                        changed = true;
                        continue;
                    }
                    next = next.min(due);
                }
                let can_fade = due == 0 && self.retention >= 0 || due == FOREVER - 1;
                let fades = cycles != 0 && can_fade;
                overrides |= due != 0;
                if fades {
                    for (p, f) in texel.iter_mut().zip(fade) {
                        changed |= *p != 0;
                        *p = p.saturating_sub(f);
                    }
                }
                natural |= can_fade && *texel != [0; 4];
                if let Some(q) = finish {
                    let old = [q[0], q[1], q[2], q[3]];
                    if fades {
                        q[0] = q[0].saturating_sub(fade[1]);
                        q[2] = q[2].saturating_sub(fade[2]);
                    }
                    q[1] = q[1].saturating_sub(hot);
                    q[3] = q[3].saturating_sub(exposed);
                    active |= q[1] != 0 || q[3] != 0;
                    natural |= can_fade && (q[0] != 0 || q[2] != 0);
                    changed |= old != q;
                }
            }
            clock.natural = natural;
            clock.thermal = active;
            clock.next = (next != FOREVER).then_some(next);
            if !overrides {
                clock.deadlines = None;
            }
            clock.schedule(frame, key, &mut self.due);
            if clock.scheduled.is_none() {
                clock.last = None;
                if !overrides {
                    self.clocks.remove(&key);
                }
            }
            if changed && !page.changed {
                page.changed = true;
                self.dirty.push(key);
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
                .any(|p| p.chunks_exact(4).any(|v| v[2] > 110))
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
                .any(|p| p.chunks_exact(4).any(|v| v[0] > 100))
        );
        assert_eq!(h.pages.len(), 4);
        h.queue(b, 9);
        h.capture(9, &s, 0, std::iter::empty());
        assert!(pixel(&h, 128, 128)[3] > centre[3]);
        let mut h = History::new([40; 2]);
        h.stamp(brush(ImpactKind::Fire, 4112, None), 0);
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
                .all(|p| p.chunks_exact(4).all(|v| v[1] == 0 && v[3] == 0))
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
}
