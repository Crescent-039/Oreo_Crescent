//! A willow carries weight on bowed scaffolds. The fine whips leaving
//! their tips turn towards gravity instead of filling a spherical crown.
use super::{GOLDEN, Pt, Seedling, TAU};

impl Seedling {
    pub(super) fn willow(&mut self, round: bool, form: usize) {
        let (shoulder, top, span, lean, fringe) = if round {
            [
                (31., 82., 34., 0., 15.),
                (32., 76.5, 44., 3., 11.5),
                (40., 89., 36.5, -2., 9.),
                (27., 71., 28., -3., 10.),
            ]
        } else {
            [
                (43., 103., 32., -2., 15.),
                (38., 102., 32., -12., 13.),
                (47., 116., 26., 4., 19.),
                (40., 101., 31., -5., 12.),
            ]
        }[form];
        // Keep the finest pendants one texel wide at the native zoom.
        let (shoulder, top, span, fringe) =
            (shoulder * 0.875, top * 0.878, span * 0.862, fringe * 0.87);
        let root = self.trunk(shoulder * 0.65, 2.03, false);
        let base = root.offset(lean * 0.54, 0., shoulder - root.2);
        self.bow(
            root,
            root.offset(lean * 0.18, 2., 8.),
            base,
            [2.16, 1.72],
            0.49,
        );
        let phase = self.random.range(0., TAU);
        let boughs = if round {
            19
        } else if form == 2 {
            13
        } else {
            17
        };
        // Thin filaments are translucent at the tips. Project farther
        // streamers first so a front leaflet covers only its own fraction.
        let mut pendants = Vec::with_capacity(12 * boughs);
        for i in 0..boughs {
            let yaw = phase + GOLDEN * i as f32 + self.random.range(-0.19, 0.19);
            let ring = (i as f32 + 0.5) / boughs as f32;
            let radius = span * (1. - ring * ring).sqrt() * self.random.range(0.83, 1.05);
            let peak =
                top - (1. - ring) * if round { 12. } else { 22. } + self.random.range(-4., 4.);
            let joint = Pt(lean, 0., peak - 7.).step(yaw, radius * 0.66, 0.);
            let bend = base.offset(lean * 0.42, 0., (peak - shoulder) * 0.86);
            self.bow(base, bend, joint, [1.55 - ring * 0.64, 0.77], 0.50);
            for j in 0..4 {
                let rot = yaw + (j as f32 - 1.5) * 0.54;
                let at = joint.step(
                    rot,
                    radius * self.random.range(0.21, 0.44),
                    self.random.range(1.6, 9.4),
                );
                self.bow(joint, joint.offset(0., 0., 9.), at, [0.82, 0.25], 0.49);
                // A handful of short folded leaves at the arch. Retain gaps
                // between joints so individual cascades cross the crown.
                let sun = (0.73 + 0.44 * ring - at.0 * 0.006) * self.random.range(0.64, 1.2);
                let size = self.random.range(2.68, 5.13);
                self.rosette(at, rot, size * 0.77, sun * 0.74, -0.22);
                // Separate short, sun-facing sprays where each bough turns.
                let tip = at.step(rot, 2.64, 2.1);
                self.flush(tip, size * 0.85, sun * 1.88, 0.76, 0.67);
                let flush = self.random.range(0.18, 0.96);
                let end = fringe + ring * self.random.range(2., 22.) + self.random.range(-5., 11.);
                for k in 0..if round { 3 } else { 2 } {
                    let angle = rot + (k as f32 - 1.) * 0.78;
                    let tx = at.step(
                        angle,
                        self.random.range(1.5, 4.9),
                        self.random.range(-2., 3.2),
                    );
                    self.limb(at, tx, 0.45, 0.19, false, [0.43, 0., 0.21]);
                    // The camera side of a long curtain still clears the root.
                    let low = (end + self.random.range(-6., 6.))
                        .max(tx.1 * 0.52 + 16.4)
                        .max(7.);
                    // Let adjacent whips part into unequal-length curtains.
                    let drape = self.random.range(0.55, 1.067);
                    let length = ((tx.2 - low) * drape).clamp(7., tx.2 - 3.);
                    pendants.push((tx, angle, length, sun, flush));
                }
            }
        }
        pendants.sort_by(|(a, ..), (b, ..)| a.1.total_cmp(&b.1));
        for (tx, angle, length, sun, flush) in pendants {
            self.whip(tx, angle, length, sun, flush);
        }
    }

    fn whip(&mut self, from: Pt, yaw: f32, len: f32, sun: f32, flush: f32) {
        let arc = self.random.range(2.13, 6.37);
        let phase = self.random.range(-3., 3.);
        // A sunlit edge and a shaded back run down the length of one shoot.
        let tone = sun * self.random.range(0.29, 2.04);
        // Some of the long stems are already lignified. Keep a tapered
        // continuation on the wood plane so a leafless willow still weeps.
        let mature = (phase + 3.7 * yaw).sin().max(0.);
        let reach = 0.26 + 0.68 * mature;
        let n = (len * 0.61).ceil() as i32;
        let mut a = from;
        for j in 1..=n {
            let t = j as f32 / n as f32;
            let curve = arc * (1. - (-7.9 * t).exp()) + 0.94 * (t * 5.4 + phase).sin();
            let b = from.step(yaw, curve, -t * len).offset(
                0.87 * (t * 8. + phase).sin(),
                0.85 * (t * 5. + phase).sin(),
                0.,
            );
            if t < 0.26 {
                self.limb(a, b, 0.38, 0.19, false, [0.49, 0., 0.05]);
            }
            let ridge = (phase + 0.52 * j as f32).sin();
            let light = tone * (1.32 - 0.74 * t + 0.10 * ridge) * self.random.range(0.88, 1.16);
            let core = if t >= 0.26 && t <= reach {
                0.18 + 0.51 * (reach - t)
            } else {
                0.
            };
            self.pendant(a, b, 0.70 - 0.39 * t, light, flush, core);
            // Successive pairs turn about the stem. Foreshortening
            // narrows the blade without breaking its hanging spine.
            let (depth, width) = (phase + j as f32 * 0.72).sin_cos();
            for side in [-1., 1.] {
                let front = side * width;
                let tilt = self.random.range(0.12, 0.51) * front;
                let size = self.random.range(1.79, 3.43);
                let blade = b.offset(0.86 * front, 0.44 * side * depth, -0.71);
                let lamina = 1.06 - 0.57 * front;
                self.blade(
                    blade,
                    [tilt, (1. - tilt * tilt).sqrt()],
                    size,
                    0.49 + 0.24 * front.abs(),
                    [light * lamina, flush, 0.11],
                );
            }
            a = b;
        }
    }

    // One continuous edge along the light-facing side, including the
    // short spans where a row of separate leaf tips would leave a gap.
    fn pendant(&mut self, a: Pt, b: Pt, r: f32, sun: f32, cohort: f32, core: f32) {
        let [x, y, z] = a.project();
        let [u, v, w] = b.project();
        let (dx, dy) = (u - x, v - y);
        let span = (dx * dx + dy * dy).max(0.01);
        for j in (y.min(v) - 1.5).ceil() as i32..=(y.max(v) + 1.5).floor() as i32 {
            for i in (x.min(u) - 1.5).ceil() as i32..=(x.max(u) + 1.5).floor() as i32 {
                let t = (((i as f32 - x) * dx + (j as f32 - y) * dy) / span).clamp(0., 1.);
                let (sx, sy) = (i as f32 - x - t * dx, j as f32 - y - t * dy);
                let distance = sx.hypot(sy);
                let cover = 0.64 + r - distance;
                let gloss = (0.88 - 0.42 * sx / r).clamp(0.48, 1.37);
                let depth = z + (w - z) * t;
                if core > 0. && distance < 0.78 {
                    self.pixel(
                        i,
                        j,
                        depth - 0.12,
                        [0.64 * gloss, 0., 0.23],
                        core * (1. - distance / 0.78),
                        false,
                    );
                }
                self.pixel(i, j, depth, [sun * gloss, cohort, 0.19], cover, true);
            }
        }
    }
}
