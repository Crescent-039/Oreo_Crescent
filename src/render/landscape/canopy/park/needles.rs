//! Whorled spruce, deciduous redwood and swamp cypress, and mature pines
//! whose lower branches have died back below a high, irregular table.
use super::{GOLDEN, Pt, Seedling, TAU};

impl Seedling {
    pub(super) fn spire(&mut self, family: usize, form: usize) {
        let (top, clear, radius, lean, whorls) = match family {
            6 => [
                (111., 35., 32., -3., 14),
                (101., 32., 31., 2., 12),
                (73., 25., 19., -1., 10),
                (122., 36., 32., -2., 16),
            ],
            10 => [
                (115., 33., 25., -2., 17),
                (124., 28., 17., 4., 18),
                (104., 22., 21., -3., 15),
                (112., 37., 29., 3., 13),
            ],
            11 => [
                (95., 27., 31., 0., 13),
                (85., 24., 35., -3., 12),
                (108., 30., 27., 3., 14),
                (104., 32., 36., -5., 11),
            ],
            _ => unreachable!(),
        }[form];
        let spruce = family == 6;
        let flared = family == 11;
        let mut stem = self.trunk(clear, if flared { 3.77 } else { 2.62 }, false);
        let axis = stem;
        let mut yaw = self.random.range(0., TAU);
        for h in 0..whorls {
            let t = h as f32 / whorls as f32;
            let base = axis.offset(lean * t, 0., (top - clear) * t);
            let r = 2.18 - 1.89 * t;
            self.limb(stem, base, r + 0.19, r, false, [0.51, 0., 0.09]);
            stem = base;
            let taper = if flared {
                0.81
            } else if spruce {
                0.87
            } else {
                0.68
            };
            let skirt = if !spruce && h == 0 { 0.71 } else { 1. };
            let spread = radius * (1. - t).powf(taper) * skirt * self.random.range(0.88, 1.09);
            let n = if h > whorls - 3 {
                5
            } else if flared {
                9
            } else {
                7
            };
            yaw += GOLDEN;
            for k in 0..n {
                let rot = yaw + k as f32 * TAU / n as f32 + self.random.range(-0.33, 0.33);
                let len = spread * self.random.range(0.65, 1.19);
                let bend = if spruce {
                    -0.24
                } else if flared {
                    0.02
                } else {
                    0.20
                };
                let up = bend + self.random.range(-0.18, 0.11) + t * 0.19;
                let light = (0.66 + t * 0.44 - rot.cos() * 0.19) * self.random.range(0.76, 1.21);
                let flush = self.random.range(0.11, 1.);
                let mut branch = base;
                let n = (len / 3.) as usize + 3;
                let hook = if spruce {
                    1.8
                } else if flared {
                    3.8
                } else {
                    2.5
                };
                // The underside of the skirt rises over the buttress
                // roots. Leave room for pendulous shoots on the outer tips.
                let up = if spruce {
                    up.max((0.49 * len + 12.0 - base.2 - hook) / len)
                } else {
                    up
                };
                for j in 1..=n {
                    let f = j as f32 / n as f32;
                    let p = base.step(rot, len * f, len * f * up + hook * f * f);
                    self.limb(
                        branch,
                        p,
                        0.86 - f * 0.52,
                        0.70 - f * 0.57,
                        false,
                        [0.48, 0., 0.23],
                    );
                    branch = p;
                    let size = self.random.range(1.82, 3.28) * (1. - 0.35 * t);
                    let angle = rot + if j % 2 == 0 { 1.28 } else { -1.28 };
                    let down = if spruce { -1. } else { 0.35 };
                    let tip = p.step(angle, size * 1.15, down * size);
                    let l = light * (0.71 + 0.53 * f);
                    self.limb(p, tip, 1.17, 0.16, true, [l * 0.51, flush, 0.26]);
                    self.spray(tip, angle, size, down, l, flush);
                    self.spray(p, rot, size, 0.38, l * 0.94, flush);
                    if j == n && spruce && t < 0.62 {
                        let tail = tip.offset(0., 0., -size * 1.5);
                        self.limb(tip, tail, 1.31, 0.07, true, [l * 0.63, flush, 0.18]);
                    }
                }
            }
        }
        let leader = axis.offset(lean, 0., top - clear);
        self.limb(stem, leader, 0.77, 0.26, false, [0.54, 0., 0.15]);
        self.spray(leader, yaw, 2.93, 1.17, 1.14, 0.83);
    }

    pub(super) fn pine_table(&mut self, umbrella: bool, form: usize) {
        let (height, spread, depth, lean, fork) = if umbrella {
            [
                (92., 38., 25., 3., false),
                (84., 33., 21., -12., false),
                (103., 30., 34., 5., true),
                (75., 38., 24., -2., true),
            ]
        } else {
            [
                (109., 30., 49., -2., false),
                (99., 30., 39., 11., false),
                (95., 22., 42., 0., true),
                (112., 30., 46., -6., false),
            ]
        }[form];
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
            let ox = lean + if umbrella { s * 9. } else { s * 13. };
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
                let reach = spread
                    * self.random.range(0.67, 1.09)
                    * if umbrella {
                        (1. - q).powf(0.47)
                    } else {
                        0.65 + 0.32 * (q * 4.58).sin()
                    };
                let shelf = if umbrella {
                    h - depth * q * 0.37 - self.random.range(0., 10.)
                } else {
                    stem.2 + self.random.range(4., 12.)
                };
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
