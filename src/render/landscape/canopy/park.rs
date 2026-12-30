//! Four independently seeded growth habits per garden family. Branches,
//! leaves, snow catchments and view-ray depth all share one coordinate frame.
//! Only the bark plane's unused green channel carries a flower mask.
mod crowns;
mod fronds;
mod needles;
mod shoots;
mod willow;

use super::{AREA, BranchPoint as Pt, SIDE, Seedling, TAU};
const GOLDEN: f32 = 2.399_963;

// Each named cultivar gets a stable, deliberately selected growth seed.
// Separate generations by a whole atlas so no two forms share a stream.
pub(super) fn seed(index: usize) -> u32 {
    const SERIES: [[u8; 4]; 12] = [
        [39, 34, 16, 21],
        [0, 25, 0, 6],
        [27, 3, 34, 4],
        [22, 3, 33, 11],
        [19, 32, 0, 21],
        [34, 1, 10, 29],
        [15, 4, 19, 30],
        [57, 29, 58, 54],
        [40, 26, 36, 22],
        [36, 6, 29, 8],
        [30, 12, 12, 16],
        [64, 26, 19, 9],
    ];
    let generation = index
        .checked_sub(64)
        .and_then(|n| SERIES.get(n / 4))
        .map_or(0, |row| row[index % 4]);
    index as u32 + 128 * u32::from(generation)
}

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
            1..=5 | 7 | 13 | 15 => self.broad_crown(family, form),
            6 | 10 | 11 => self.spire(family, form),
            14 => self.umbrella(form),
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

    /// Relief at two scales. A recessed twig receives less sky than
    /// the fan in front of it. Blades within a fan still catch glints.
    /// Bake before mip generation so the pattern moves with the shoot.
    pub(super) fn leaf_relief(&mut self, family: usize) {
        // Collect snow on exposed upper edges of the wood. Low twigs
        // remain visible when the last leaf falls, without whitening the trunk.
        let (wood, leaves) = self.pixels.split_at_mut(AREA);
        for i in SIDE * 2..AREA {
            let alpha = wood[i][3];
            if alpha == 0 {
                continue;
            }
            let sky = 1. - f32::from(wood[i - SIDE][3]) * 0.003;
            let open = 1. - f32::from(wood[i - 2 * SIDE][3]) / 255.;
            let catch = 0.43 * sky * open + 0.14 * sky;
            wood[i][2] = wood[i][2].max((f32::from(alpha) * catch).round() as u8);
        }
        let distance = &self.depth[AREA..];
        let sun = |p: &[u8; 4]| f32::from(p[0]) / f32::from(p[3].max(1));
        let source = leaves.iter().map(sun).collect::<Vec<_>>();
        let (fine, facet, spray) = match family {
            8 | 9 => (0.51, 0.14, 0.20),
            10 => (0.84, 0.188, 0.208),
            5 | 7 => (0.25, 0.107, 0.199),
            12 | 16 => (0.46, 0.12, 0.10),
            6 | 11 | 14 => (0.16, 0.08, 0.18),
            3 => (0.20, 0.085, 0.171),
            _ => (0.15, 0.073, 0.203),
        };
        for (i, texel) in leaves.iter_mut().enumerate() {
            let a = f32::from(texel[3]);
            if a == 0. {
                continue;
            }
            // The two-texel gutter is transparent. Keep isolated tips intact.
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
            let x = (i % SIDE) as i32;
            let y = (i / SIDE) as i32;
            let mut ridge = 0.;
            for (dx, dy, w) in [
                (-4, -1, 0.18),
                (-2, -4, 0.21),
                (1, -3, 0.17),
                (4, -2, 0.11),
                (-4, 3, 0.105),
                (-1, 4, 0.09),
                (2, 3, 0.07),
                (4, 1, 0.065),
            ] {
                if !(0..SIDE as i32).contains(&(x + dx)) || !(0..SIDE as i32).contains(&(y + dy)) {
                    continue;
                }
                let j = (y + dy) as usize * SIDE + (x + dx) as usize;
                if distance[j].is_finite() {
                    ridge += w * ((distance[i] - distance[j]) * 0.21).clamp(-1., 1.);
                }
            }
            let mut value = source[i] + fine * edge + facet * relief + spray * ridge;
            if matches!(family, 1..=5 | 7 | 10 | 11 | 13 | 15) {
                // Narrow bands of reflected light break up the lower branches.
                // Dark cavities remain dark even below a bright upper tier.
                let lower = ((y as f32 - 42.) / 51.).clamp(0., 1.);
                value += lower * (0.068 * edge + 0.047 * ridge + 0.03 * relief);
            }
            if matches!(family, 8 | 9) {
                // Give the glints a vertical grain. Preserve gaps underneath
                // each whip and catch a highlight on the sunny edge.
                // Exposed arch tips receive light from the sky while
                // hanging shoots cross progressively more cast shade.
                let shade = ((y as f32 - 56.) / 52.).clamp(-0.6, 1.);
                value -= 0.036 * shade;
                let delta = |j: usize| {
                    if distance[j].is_finite() {
                        source[i] - source[j]
                    } else {
                        0.
                    }
                };
                value += 0.18 * delta(i - 1) + 0.13 * delta(i + 1)
                    - 0.14 * (delta(i - SIDE) + delta(i + SIDE));
            }
            texel[0] = (a * value.clamp(0.035, 1.)).round() as u8;
        }
    }

    // Upright racemes emerge from a branch. Each shares the twig's
    // autumn cohort. A few buds can break the silhouette at the tip.
    pub(super) fn blossoms(&mut self) {
        let mut occupied = Vec::<(i32, i32)>::new();
        for _ in 0..396 {
            let x = self.random.range(10., 118.) as i32;
            let y = self.random.range(14., 113.) as i32;
            let i = (y * SIDE as i32 + x) as usize;
            let host = self.pixels[AREA + i];
            if host[3] < 162
                || host[0] < 60
                || occupied
                    .iter()
                    .any(|&(u, v)| (u - x).pow(2) + (v - y).pow(2) < 48)
            {
                continue;
            }
            occupied.push((x, y));
            let z = self.depth[AREA + i];
            let lean = self.random.range(-1.86, 1.86);
            let length = self.random.range(3.54, 6.8);
            let buds = self.random.range(5., 9.) as usize;
            let phase = self.random.range(0., TAU);
            let cohort = f32::from(host[1]) / f32::from(host[3]);
            for j in 0..buds {
                let t = j as f32 / (buds - 1) as f32;
                let (s, c) = (phase + j as f32 * GOLDEN).sin_cos();
                let wide = 1. - t * 0.70;
                let r = self.random.range(0.68, 1.31) * (1. - 0.36 * t);
                let u = x as f32 + lean * t + c * wide * 1.94;
                let v = y as f32 - t * length + s * 0.48;
                for dy in -2..=2 {
                    for dx in -2..=2 {
                        let (px, py) = (u.round() as i32 + dx, v.round() as i32 + dy);
                        if !(2..126).contains(&py) || !(2..126).contains(&px) {
                            continue;
                        }
                        let index = (py * SIDE as i32 + px) as usize;
                        if self.depth[AREA + index] > z + 3.5 + t * 3. {
                            continue;
                        }
                        let dist = (px as f32 - u).hypot(py as f32 - v);
                        let cov = (r + 0.58 - dist).clamp(0., 1.);
                        if cov < 0.06 {
                            continue;
                        }
                        let incident =
                            (0.44 + 0.42 * t - 0.18 * (px as f32 - u) + 0.09 * s).clamp(0.18, 0.92);
                        self.pixel(px, py, z + 1. + t * 3., [incident, cohort, 0.18], cov, true);
                        let cover = self.pixels[AREA + index][3];
                        let amount = (cov * 255.).round() as u8;
                        let texel = &mut self.pixels[index][1];
                        *texel = (*texel).max(amount.min(cover));
                    }
                }
            }
        }
    }
}
