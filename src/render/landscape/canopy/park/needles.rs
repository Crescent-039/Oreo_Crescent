//! Spruces, redwoods and swamp cypress carry tiered sprays along the whole
//! leader. An umbrella pine retains only a broad, exposed table of boughs.
use super::{GOLDEN, Pt, Seedling, TAU};

impl Seedling {
    pub(super) fn spire(&mut self, family: usize, form: usize) {
        let (top, first, radius, lean, whorls) = match family {
            6 => [
                (104., 14., 29., 0., 18),
                (94., 15., 25., -2., 18),
                (69., 12., 17.6, 0., 17),
                (116., 15., 27., 2., 19),
            ],
            10 => [
                (117., 22., 22.1, 0., 17),
                (123., 27., 17.8, 2., 16),
                (98., 17., 22.3, -1., 19),
                (111., 26., 26., -3., 15),
            ],
            11 => [
                (104., 26., 28.2, 2., 18),
                (94., 23., 30.5, -2., 19),
                (111., 32., 26.5, 0., 19),
                (107., 33., 33., 6., 16),
            ],
            _ => unreachable!(),
        }[form];
        let spruce = family == 6;
        let long = family == 10;
        let mut stem = self.trunk(first, if family == 11 { 2.45 } else { 2.14 }, false);
        let axis = stem;
        let mut yaw = self.random.range(0., TAU);
        for h in 0..whorls {
            let t = h as f32 / whorls as f32;
            let base = axis.offset(lean * t, 0., (top - first) * t);
            let r = 1.9 - 1.59 * t;
            self.limb(stem, base, r + 0.19, r, false, [0.57, 0., 0.09]);
            stem = base;
            let taper = if long { 0.87 } else { 0.73 };
            let spread = radius * (1. - t).powf(taper) * (1. - 0.21 * t * t * t);
            let arms = if spruce { 9 } else { 8 - (3. * t) as i32 };
            yaw += GOLDEN;
            for k in 0..arms {
                let rot = yaw + (k as f32 + self.random.range(-0.23, 0.23)) * TAU / arms as f32;
                let len = spread * self.random.range(0.55, 1.18);
                let sag = if spruce {
                    self.random.range(0.02, 0.32)
                } else {
                    self.random.range(-0.14, 0.23)
                };
                let bend = if spruce { 0.16 } else { 0.127 };
                let sun = (0.69 + t * 0.38 - rot.cos() * 0.13) * self.random.range(0.67, 1.32);
                let cohort = self.random.range(0.12, 0.98);
                let mut branch = base;
                for j in 1..=5 {
                    let f = j as f32 / 5.;
                    let drop = bend * f.powi(4) - sag * f * (1.70 - 0.65 * f);
                    let mut p = base.step(rot, len * f, len * drop);
                    // The nearest skirt of a low spruce just grazes the
                    // ground without protruding past the collar gutter.
                    let collar = if spruce { 9.2 } else { 16.2 };
                    p.2 = p.2.max(collar + 0.54 * p.1);
                    self.limb(
                        branch,
                        p,
                        0.82 - f * 0.58,
                        0.68 - f * 0.55,
                        false,
                        [0.53, 0., 0.2],
                    );
                    branch = p;
                    let size = (1.50 + 0.085 * len).clamp(1.46, 3.76) * (1. - 0.29 * t * t * t);
                    for side in [-1., 1.] {
                        let width = (len * 0.30).clamp(2.5, 7.9) * (1. - f * 0.56);
                        let elbow = p.step(
                            rot + side * 0.96,
                            1.21 * width,
                            self.random.range(-1.8, 2.54) + if spruce { -1.9 + f } else { 0.95 },
                        );
                        let grade = sun * (0.85 + 0.28 * f);
                        self.limb(p, elbow, 0.44, 0.11, true, [grade * 0.65, cohort, 0.29]);
                        for g in 0..3 {
                            let lift = if spruce {
                                self.random.range(-1.37, 0.42)
                            } else {
                                self.random.range(0.34, 1.72)
                            };
                            let node = p.towards(elbow, 0.46 * g as f32);
                            let c = node.offset(0., 0., lift);
                            let reach = size * self.random.range(0.74, 1.18);
                            self.flush(c, reach, grade * (1. + 0.12 * lift), cohort, 0.73);
                            let needle = node.step(
                                rot + side * self.random.range(0.15, 1.86),
                                reach * 0.72,
                                reach
                                    * if spruce {
                                        self.random.range(-1.35, -0.25)
                                    } else {
                                        self.random.range(-0.65, 1.17)
                                    },
                            );
                            self.limb(node, needle, 0.43, 0.04, true, [grade * 0.48, cohort, 0.20]);
                        }
                    }
                }
            }
        }
        let leader = axis.offset(lean, 0., top - first);
        self.limb(stem, leader, 0.59, 0.23, false, [0.56, 0., 0.15]);
        for i in 0..11 {
            let tuft = leader.offset(0., 0., i as f32 * 0.47 - 4.7);
            self.flush(tuft, 2.60 - i as f32 * 0.13, 1.2, 0.82, 0.62);
        }
    }

    pub(super) fn umbrella(&mut self, form: usize) {
        let (height, spread, depth, lean, fork) = [
            (92., 38., 25., 3., false),
            (84., 33., 21., -12., false),
            (103., 30., 34., 5., true),
            (75., 38., 24., -2., true),
        ][form];
        let base = self.trunk(if fork { 8. } else { 19. }, 3.15, false);
        let yaw = self.random.range(0., TAU);
        for side in 0..if fork { 2 } else { 1 } {
            let s = if !fork {
                0.
            } else if side == 0 {
                -1.
            } else {
                1.
            };
            let h = height - side as f32 * 13.;
            let ox = lean + s * 9.;
            let pole = Pt(ox * 0.79, base.1 + s * 3., h - depth - 7.);
            let elbow = base.towards(pole, 0.55).offset(
                if form == 1 { -lean * 0.68 } else { s * 2. },
                2.,
                1.,
            );
            self.bow(
                base,
                elbow,
                pole,
                [if fork { 1.86 } else { 2.65 }, 1.56],
                0.64,
            );
            let mut stem = pole;
            let arms = if fork { 9 } else { 16 };
            for i in 0..arms {
                let q = i as f32 / arms as f32;
                let rot = yaw + s + GOLDEN * i as f32 + self.random.range(-0.21, 0.21);
                let point = pole.offset(ox * 0.21 * q, 0., depth * q);
                self.limb(stem, point, 1.7 - q, 1.56 - q, false, [0.59, 0., 0.21]);
                stem = point;
                let reach = spread * self.random.range(0.67, 1.09) * (1. - q).powf(0.47);
                let shelf = h - depth * q * 0.37 - self.random.range(0., 10.);
                let arm = stem.step(rot, reach * 0.70, (shelf - stem.2) * 0.52);
                let bend = stem.step(rot, reach * 0.39, -2.);
                self.bow(stem, bend, arm, [1.24 - q * 0.49, 0.68], 0.54);
                let light = self.random.range(0.82, 1.15) * (0.78 + q * 0.35);
                for k in 0..4 {
                    let angle = rot + (k as f32 - 1.5) * 0.65;
                    let len = reach * self.random.range(0.18, 0.43);
                    let tip = arm.step(angle, len, shelf - arm.2 + self.random.range(-3., 3.));
                    self.limb(arm, tip, 0.76, 0.27, false, [0.48, 0., 0.22]);
                    let size = self.random.range(4.4, 6.7);
                    self.rosette(tip, angle, size, light - tip.0 * 0.007, 0.25);
                }
            }
            let p = stem.offset(0., 0., 7.);
            self.limb(stem, p, 0.86, 0.27, false, [0.54, 0., 0.23]);
            self.rosette(p, yaw, 6.1, 1.15, 0.39);
        }
    }
}
