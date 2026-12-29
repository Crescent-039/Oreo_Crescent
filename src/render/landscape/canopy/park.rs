//! Four independently seeded growth habits per garden family. Branches,
//! leaves, snow catchments and view-ray depth all share one coordinate frame.
//! Only the bark plane's unused green channel carries a flower mask.
mod crowns;
mod fronds;
mod needles;
mod willow;

use super::{AREA, BranchPoint as Pt, SIDE, Seedling, TAU};
const GOLDEN: f32 = 2.399_963;

impl Pt {
    fn towards(self, q: Self, t: f32) -> Self {
        Self(
            self.0 + (q.0 - self.0) * t,
            self.1 + (q.1 - self.1) * t,
            self.2 + (q.2 - self.2) * t,
        )
    }
    fn offset(self, x: f32, y: f32, z: f32) -> Self {
        Self(self.0 + x, self.1 + y, self.2 + z)
    }
}

impl Seedling {
    pub(super) fn park(&mut self, slot: usize) {
        let family = slot / 4 + 1;
        let form = slot % 4;
        match family {
            1..=5 | 13 | 15 => self.broad_crown(family, form),
            6 | 10 | 11 => self.spire(family, form),
            7 | 14 => self.pine_table(family == 14, form),
            8 | 9 => self.willow(family == 9, form),
            12 | 16 => self.fronds(family == 16, form),
            _ => unreachable!(),
        }
    }

    // Curvature is in world space. Even a bare leader keeps the same
    // bifurcation and the same depth when its last flush has dropped.
    fn bow(&mut self, a: Pt, elbow: Pt, b: Pt, radii: [f32; 2], tone: f32) {
        let mut prev = a;
        let mut r = radii[0];
        for i in 1..=4 {
            let t = i as f32 * 0.25;
            let p = a.towards(elbow, t).towards(elbow.towards(b, t), t);
            let radius = radii[0] + t * (radii[1] - radii[0]);
            let light = tone * self.random.range(0.84, 1.12);
            self.limb(prev, p, r, radius, false, [light, 0., 0.08 + 0.12 * t]);
            r = radius;
            prev = p;
        }
    }

    /// A leafy spray around a short secondary fork, with a shared date
    /// of leaf drop. Neighboring fans meet but retain separate lighting.
    fn rosette(&mut self, p: Pt, yaw: f32, radius: f32, light: f32, tilt: f32) {
        let cohort = self.random.range(0.12, 1.);
        for j in 0..5 {
            let angle = yaw + j as f32 * GOLDEN;
            let span = if j == 0 {
                0.
            } else {
                self.random.range(0.45, 1.09) * radius
            };
            let lift = self.random.range(-0.61, 0.78);
            let tip = p.step(angle, span, radius * (lift + tilt * 0.37));
            self.limb(p, tip, 0.47, 0.12, false, [0.47, 0., 0.24]);
            let size = radius * self.random.range(0.46, 0.89);
            let sun = light * (1. + 0.22 * lift - 0.11 * angle.cos());
            let pitch = tilt + self.random.range(-0.35, 0.46);
            self.spray(tip, angle, size, pitch, sun, cohort);
        }
    }

    /// Emphasise the lit ridges between real sprays and the step into
    /// the recess behind each leaflet. Operate before mip generation, in
    /// atlas space: the texture stays with its branch as the camera moves.
    pub(super) fn leaf_relief(&mut self) {
        let leaves = &mut self.pixels[AREA..];
        let distance = &self.depth[AREA..];
        let sun = |p: &[u8; 4]| f32::from(p[0]) / f32::from(p[3].max(1));
        let source = leaves.iter().map(sun).collect::<Vec<_>>();
        for (i, texel) in leaves.iter_mut().enumerate() {
            let a = f32::from(texel[3]);
            if a == 0. {
                continue;
            }
            // The two-texel gutter is transparent. Give the sunward side
            // slightly more weight, and leave isolated tips intact.
            let mut edge = 0.;
            let mut relief = 0.;
            for (n, w) in [
                (i - 1, 0.30),
                (i + 1, 0.19),
                (i - SIDE, 0.33),
                (i + SIDE, 0.18),
            ] {
                if distance[n].is_finite() {
                    edge += w * (source[i] - source[n]);
                    relief += w * ((distance[i] - distance[n]) * 0.56).clamp(-1., 1.);
                }
            }
            let value = source[i] + 0.68 * edge + 0.17 * relief;
            texel[0] = (a * value.clamp(0.035, 1.)).round() as u8;
        }
    }

    // A cluster grows on the front of a leafy twig. Bake coverage, not RGB:
    // at smaller scales petals, their host and the holes align at every mip.
    pub(super) fn blossoms(&mut self) {
        let mut occupied = Vec::<(i32, i32)>::new();
        for _ in 0..530 {
            let x = self.random.range(10., 118.) as i32;
            let y = self.random.range(6., 113.) as i32;
            let i = (y * SIDE as i32 + x) as usize;
            let host = self.pixels[AREA + i];
            if host[3] < 164
                || host[0] < 71
                || occupied
                    .iter()
                    .any(|&(u, v)| (u - x).pow(2) + (v - y).pow(2) < 35)
            {
                continue;
            }
            occupied.push((x, y));
            let z = self.depth[AREA + i];
            let yaw = self.random.range(0., TAU);
            let buds = self.random.range(3., 8.) as usize;
            for j in 0..buds {
                let (s, c) = (yaw + j as f32 * GOLDEN).sin_cos();
                let radius = self.random.range(0.62, 1.56);
                let reach = if j == 0 {
                    0.
                } else {
                    self.random.range(1.0, 3.8)
                };
                let u = x as f32 + reach * c;
                let v = y as f32 + reach * s * 0.85;
                for dy in -2..=2 {
                    for dx in -2..=2 {
                        let (px, py) = (u.round() as i32 + dx, v.round() as i32 + dy);
                        let index = (py * SIDE as i32 + px) as usize;
                        let a = self.pixels[AREA + index][3];
                        if a == 0 || (self.depth[AREA + index] - z).abs() > 10. {
                            continue;
                        }
                        let d = (px as f32 - u).hypot(py as f32 - v);
                        let amount = (radius + 0.42 - d).clamp(0., 1.) * f32::from(a);
                        let texel = &mut self.pixels[index][1];
                        *texel = (*texel).max(amount.round() as u8);
                    }
                }
            }
        }
    }
}
