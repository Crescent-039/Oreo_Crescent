//! A broad crown grows on tiers of scaffold branches. Each scaffold carries
//! secondary forks and fine leafy shoots. Let daylight through between tiers
//! and keep the actual branch skeleton when a flush has dropped.
use super::{GOLDEN, Pt, Seedling, TAU};

struct Habit {
    width: f32,
    height: f32,
    first: f32,
    girth: f32,
    lean: f32,
    shoots: usize,
}

impl Habit {
    fn select(family: usize, form: usize) -> Self {
        // Reach of lateral branches, leader, first fork as a fraction of
        // height, stem diameter, prevailing bend and shoots per branch.
        let (width, height, first, girth, lean, shoots) = match family {
            1 => [
                (38., 99., 0.29, 5.2, -2., 18),
                (34., 91., 0.21, 5.4, 4., 17),
                (41., 86., 0.30, 5., -9., 16),
                (37.6, 103., 0.26, 5.6, 2., 22),
            ],
            2 => [
                (26., 90., 0.18, 3.6, 0., 14),
                (19.5, 90., 0.22, 3.2, 2., 16),
                (29., 84., 0.21, 3.7, -4., 13),
                (25., 82., 0.26, 4., 1., 18),
            ],
            3 => [
                (36., 90., 0.28, 4.3, 3., 17),
                (28., 79., 0.24, 3.8, -3., 16),
                (36., 94., 0.26, 4.4, -1., 20),
                (40., 89., 0.27, 4.7, 8., 16),
            ],
            4 => [
                (29., 85., 0.28, 4., 0., 25),
                (27., 68., 0.21, 3.6, 1., 27),
                (24., 93., 0.27, 3.8, -2., 25),
                (29.5, 90., 0.26, 4.2, 3., 24),
            ],
            5 => [
                (37., 77., 0.257, 4., 0., 27),
                (31.6, 71., 0.222, 4., -2., 25),
                (30., 81., 0.25, 3.8, 2., 21),
                (36., 73., 0.23, 4.3, -5., 22),
            ],
            7 => [
                (33., 112., 0.44, 4.2, -2., 14),
                (36., 101., 0.41, 4.6, 8., 13),
                (27.3, 102., 0.448, 3.7, -4., 14),
                (37., 115., 0.51, 5., -7., 15),
            ],
            13 => [
                (20., 105., 0.35, 3.4, -4., 12),
                (19., 92., 0.30, 3.1, 6., 14),
                (22., 110., 0.42, 3.2, 9., 15),
                (19., 99., 0.34, 3., -8., 13),
            ],
            15 => [
                (36., 82., 0.27, 9.2, 2., 17),
                (34., 87., 0.32, 8.6, -7., 15),
                (35., 72., 0.25, 8.8, 3., 18),
                (34., 94., 0.31, 9.6, -4., 16),
            ],
            _ => unreachable!(),
        }[form];
        Self {
            width,
            height,
            first,
            girth,
            lean,
            shoots,
        }
    }
}

impl Seedling {
    pub(super) fn broad_crown(&mut self, family: usize, form: usize) {
        let h = Habit::select(family, form);
        let pine = family == 7;
        let pale = family == 13;
        let veteran = family == 15;
        let split = matches!((family, form), (1, 1) | (2, 2) | (7, 2) | (13, 0 | 3)) || veteran;
        let stems = if pale && form == 1 || veteran && (form == 0 || form == 2) {
            3
        } else if split {
            2
        } else {
            1
        };
        let first = h.height * h.first;
        let r = h.girth * 0.5;
        let base = self.trunk(
            if stems > 1 {
                if pine || pale { 3. } else { first * 0.41 }
            } else {
                first * 0.74
            },
            r,
            pale,
        );
        let phase = self.random.range(0., TAU);
        let bark = if pale {
            0.94
        } else if veteran {
            0.45
        } else {
            0.64
        };
        let fan = if pine {
            0.33
        } else if family <= 3 || pale || veteran {
            0.34
        } else {
            0.39
        };
        let dz = match family {
            4 | 5 => 0.23,
            7 => 0.125,
            13 => 0.19,
            15 => 0.18,
            _ => 0.16,
        };
        let gap = if pale {
            13.
        } else if veteran {
            12.
        } else if pine {
            6.
        } else {
            4.
        };
        let tiers = match family {
            2 | 13 => [
                (5, 0.19, 0.44, 0.33),
                (6, 0.48, 0.60, 0.36),
                (6, 0.80, 0.62, 0.39),
            ],
            4 => [
                (6, 0.26, 0.55, 0.39),
                (6, 0.54, 0.59, 0.40),
                (4, 0.76, 0.38, 0.42),
            ],
            5 => [
                (7, 0.25, 0.61, 0.39),
                (6, 0.54, 0.56, 0.41),
                (4, 0.76, 0.34, 0.41),
            ],
            7 => [
                (5, 0.15, 0.65, 0.37),
                (5, 0.48, 0.54, 0.34),
                (4, 0.74, 0.40, 0.32),
            ],
            15 => [
                (7, 0.27, 0.61, 0.38),
                (6, 0.54, 0.55, 0.41),
                (5, 0.74, 0.46, 0.37),
            ],
            _ => [
                (6, 0.27, 0.63, 0.37),
                (6, 0.55, 0.55, 0.36),
                (4, 0.79, 0.35, 0.37),
            ],
        };
        for stem in 0..stems {
            let side = stem as f32 - (stems - 1) as f32 * 0.5;
            let spread = if stems == 1 {
                0.
            } else {
                gap * side * 2. / (stems - 1) as f32
            };
            let height = h.height
                - if stem == 0 {
                    0.
                } else {
                    self.random.range(3., 13.)
                };
            let live = height - first;
            let wobble = if veteran {
                3.6
            } else if family == 4 {
                0.63
            } else {
                1.46
            };
            let pole = |f: f32| {
                let lift = (f - base.2 / height) / (1. - base.2 / height);
                Pt(
                    base.0 * (1. - lift)
                        + h.lean * f.powf(1.35)
                        + spread * (lift * 2.2).clamp(0., 1.)
                        + wobble * (7. * f).sin() * (std::f32::consts::PI * f).sin(),
                    base.1 * (1. - lift) + wobble * 0.72 * (12.4 * f).sin() * f + side * lift * 3.,
                    height * f,
                )
            };
            let mut a = base;
            let mut radius = r * 0.86 / (stems as f32).sqrt();
            for j in 1..=13 {
                let t = j as f32 / 13.;
                let b = pole(base.2 / height + (0.90 - base.2 / height) * t);
                let narrow = r * 0.85 * (1. - 0.86 * t) / (stems as f32).sqrt();
                self.limb(a, b, radius, narrow, false, [bark, 0., 0.09]);
                if pale && j % 3 == 0 {
                    self.limb(
                        a,
                        a.offset(0.37, 0., 0.41),
                        radius + 0.20,
                        radius,
                        false,
                        [0.21, 0., 0.08],
                    );
                }
                a = b;
                radius = narrow;
            }
            for (tier, (count, elev, reach, size)) in tiers
                .into_iter()
                .chain([(1, 1. - dz * 0.64, 0., 0.32)])
                .enumerate()
            {
                for i in 0..count {
                    let yaw = phase
                        + tier as f32 * 1.52
                        + i as f32 * TAU / count as f32
                        + self.random.range(-0.16, 0.16);
                    let spare = stems > 1 && count > 1;
                    if spare
                        && ((stems == 2 && yaw.cos() * side < -0.085)
                            || (stems == 3 && (yaw.cos() * 1.45).round() != side))
                    {
                        continue;
                    }
                    let q = elev
                        + if count == 1 {
                            0.
                        } else {
                            self.random.range(-0.068, 0.068)
                        };
                    let extent = reach * h.width * self.random.range(0.85, 1.11);
                    let x = extent * yaw.cos() + spread + h.lean * (0.53 + q * 0.50);
                    let y = extent * yaw.sin() * self.random.range(0.86, 1.03);
                    let z =
                        first + live * q + x * h.lean * 0.015 + if family == 5 { 7. } else { 0. };
                    let bud = Pt(x, y, z);
                    let origin = pole(
                        (z / height - if pine { 0.10 } else { 0.30 }).clamp(h.first * 0.76, 0.85),
                    );
                    let hinge = origin.towards(bud, 0.64).offset(
                        self.random.range(-1.6, 1.6),
                        self.random.range(-1.3, 1.3),
                        if pine { -1. } else { -2. },
                    );
                    let joint = h.girth * if veteran { 0.30 } else { 0.23 };
                    self.bow(origin, hinge, bud, [joint, 0.26], bark * 0.91);
                    let horizontal = h.width * size * self.random.range(0.88, 1.09);
                    let depth = live * dz * self.random.range(0.77, 1.16);
                    let plume = (horizontal * 2. + depth) * fan / 3.;
                    let season = self.random.range(0.13, 0.98);
                    for shoot in 0..h.shoots {
                        let az = shoot as f32 * GOLDEN + form as f32;
                        let rise = self.random.range(-0.78, 1.);
                        let length = self.random.range(0.48, 1.05);
                        let radial = horizontal * length * (1. - rise * rise).sqrt();
                        let twig = bud.step(az, radial, depth * rise * length);
                        let fork = bud.towards(twig, 0.61);
                        self.limb(hinge, fork, 0.48, 0.23, false, [bark * 0.9, 0., 0.15]);
                        self.limb(fork, twig, 0.28, 0.08, false, [bark * 0.78, 0., 0.1]);
                        let grade = (0.67 + 0.47 * q + 0.156 * rise - 0.0036 * x)
                            * self.random.range(0.74, 1.27);
                        let cohort = 0.46 * season + 0.54 * self.random.range(0.08, 1.);
                        for j in 0..if family <= 2 || pine { 6 } else { 7 } {
                            let a = yaw + GOLDEN * j as f32;
                            let lift = self.random.range(-1., 1.);
                            let size = self.random.range(0.39, 1.15) * plume;
                            let end = twig.step(
                                a,
                                size * (1. - lift * lift).sqrt(),
                                if pine {
                                    size * lift * 0.36 + 0.68
                                } else {
                                    size * lift
                                },
                            );
                            if j < 3 {
                                self.limb(fork, end, 0.24, 0.06, false, [bark * 0.75, 0., 0.04]);
                            }
                            let leaf_size = self.random.range(0.54, 0.87) * plume;
                            self.flush(
                                end,
                                leaf_size,
                                grade * (1. + 0.17 * lift),
                                cohort,
                                if pine { 0.61 } else { 1. },
                            );
                        }
                    }
                }
            }
        }
    }
}
