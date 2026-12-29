//! Grove, avenue, lime, park, flowering, birch and veteran oak.
//! Grow competing leaders first and fill out their branch tips.
//! A narrow habit limits the length of a bough, never the width of a leaf.
use super::{GOLDEN, Pt, Seedling, TAU};

struct Habit {
    base: f32,
    top: f32,
    radius: f32,
    lean: f32,
    forks: usize,
    roundness: f32,
}

impl Habit {
    fn select(family: usize, form: usize) -> Self {
        // Clear stem, last fork, typical horizontal reach, prevailing lean,
        // number of competing leaders, taper towards the two limits.
        let (base, top, radius, lean, forks, roundness) = match family {
            1 => [
                (36., 101., 39., -4., 1, 0.40),
                (31., 92., 34., 3., 2, 0.39),
                (34., 98., 33., -14., 1, 0.45),
                (31., 103., 35., 4., 1, 0.34),
            ],
            2 => [
                (35., 105., 21., 1., 1, 0.52),
                (32., 111., 15., -2., 1, 0.34),
                (36., 98., 20., 1., 2, 0.45),
                (41., 109., 22., 5., 1, 0.59),
            ],
            3 => [
                (40., 97., 32., -3., 1, 0.43),
                (32., 89., 24., -4., 1, 0.62),
                (34., 104., 27., 9., 1, 0.43),
                (31., 96., 28., -12., 2, 0.50),
            ],
            4 => [
                (29., 91., 30., 0., 1, 0.48),
                (22., 74., 26., 1., 1, 0.37),
                (28., 106., 22., 0., 1, 0.48),
                (29., 94., 27., -2., 1, 0.50),
            ],
            5 => [
                (31., 87., 35., 0., 1, 0.50),
                (27., 95., 29., -4., 2, 0.54),
                (32., 105., 25., 6., 1, 0.53),
                (31., 86., 32., 0., 2, 0.46),
            ],
            13 => [
                (46., 112., 14., -3., 2, 0.41),
                (39., 97., 13., 5., 3, 0.48),
                (51., 115., 17., 8., 1, 0.58),
                (43., 101., 14., -9., 2, 0.60),
            ],
            15 => [
                (29., 85., 31., 0., 3, 0.30),
                (34., 89., 30., -9., 2, 0.19),
                (30., 74., 31., 5., 3, 0.33),
                (38., 99., 30., -5., 2, 0.26),
            ],
            _ => unreachable!(),
        }[form];
        Self {
            base,
            top,
            radius,
            lean,
            forks,
            roundness,
        }
    }
}

impl Seedling {
    pub(super) fn broad_crown(&mut self, family: usize, form: usize) {
        let h = Habit::select(family, form);
        let pale = family == 13;
        let veteran = family == 15;
        let regular = family == 4;
        let radius = if pale {
            2.3
        } else if veteran {
            5.3
        } else {
            2.6 + h.radius * 0.032
        };
        let clear = if pale {
            6.
        } else if veteran {
            11.
        } else if h.forks > 1 {
            h.base * 0.47
        } else {
            h.base * 0.78
        };
        let trunk = self.trunk(clear, radius, pale);
        let azimuth = self.random.range(0., TAU);
        let bark = if pale {
            0.95
        } else if veteran {
            0.39
        } else {
            0.54
        };
        let shoot = if pale {
            4.65
        } else if regular {
            5.7
        } else {
            5.1 + h.radius * 0.047
        };
        let split = if pale {
            15.
        } else if veteran {
            11.
        } else {
            h.radius * 0.30
        };
        for f in 0..h.forks {
            let s = (f as f32 - (h.forks - 1) as f32 * 0.5) * if h.forks == 2 { 1.65 } else { 1. };
            let x = split * s;
            let top = h.top
                - if f > 0 {
                    self.random.range(5., 20.)
                } else {
                    0.
                };
            let shoulder = Pt(x * 0.69 + h.lean * 0.25, s * 3., h.base - 4.);
            let knee = trunk.offset(
                x * 0.24,
                self.random.range(-4., 4.),
                (shoulder.2 - clear) * 0.70,
            );
            let mut r = radius / (h.forks as f32).sqrt() * 0.86;
            self.bow(trunk, knee, shoulder, [r * 1.14, r], bark);
            let mut pole = shoulder;
            let branches = if pale {
                13
            } else if h.forks == 1 {
                19
            } else {
                12
            };
            let phase = azimuth + f as f32 * GOLDEN;
            for i in 0..branches {
                let q = (i as f32 + 0.55) / branches as f32;
                let yaw = phase + i as f32 * GOLDEN + self.random.range(-0.29, 0.29);
                let waver = if veteran {
                    3.2
                } else if regular {
                    0.41
                } else {
                    1.6
                };
                let height = h.base + (top - h.base) * q;
                let leader = Pt(
                    x + (0.27 + 0.73 * q) * h.lean + yaw.cos() * waver,
                    s * 4. + yaw.sin() * waver,
                    height - 6.,
                );
                let end = r * (1. - 0.74 / (branches - i) as f32);
                self.limb(pole, leader, r, end, false, [bark, 0., 0.08]);
                if pale && i % 3 == 0 {
                    self.limb(
                        pole,
                        pole.offset(0.4, 0., 0.6),
                        r + 0.22,
                        r,
                        false,
                        [0.22, 0., 0.08],
                    );
                }
                pole = leader;
                r = end;
                let profile = (4. * q * (1. - q)).powf(h.roundness);
                let spread = h.radius
                    * profile
                    * if regular {
                        1.
                    } else {
                        self.random.range(0.83, 1.08)
                    };
                let elbow = leader.step(yaw, spread * 0.48, if veteran { 2.6 } else { 5. });
                let width = (r * 0.73).max(0.68);
                self.limb(
                    leader,
                    elbow,
                    width,
                    width * 0.68,
                    false,
                    [bark * 0.93, 0., 0.19],
                );
                let twigs = if pale {
                    3
                } else if veteran {
                    4
                } else {
                    5
                };
                let cohort = self.random.range(0.80, 1.16);
                for j in 0..twigs {
                    let side = (j as f32 / (twigs - 1) as f32 - 0.5) * 1.51;
                    let rot = yaw + side + self.random.range(-0.17, 0.17);
                    let reach = spread
                        * if j == 1 {
                            0.60
                        } else {
                            self.random.range(0.85, 1.05)
                        };
                    let dz = self.random.range(-3., 7.)
                        + if veteran { (side * 4.).cos() * 4. } else { 1. };
                    // Outside boughs stop below the leader. This also leaves
                    // breathing room for the far side of a tall broad crown.
                    let dome = top + 1. - reach * 0.18;
                    let tip = leader.step(rot, reach, (6. + dz).min(dome - leader.2));
                    let hook =
                        elbow
                            .towards(tip, 0.54)
                            .offset(0., 0., if pale { 2.2 } else { -2.4 });
                    self.bow(elbow, hook, tip, [width * 0.62, 0.22], bark * 0.87);
                    let light = (0.70 + 0.48 * q - tip.0 * 0.0066 - tip.1 * 0.0026) * cohort;
                    if veteran && i < 6 && self.random.sample() < 0.30 {
                        continue;
                    }
                    let size = shoot * self.random.range(0.80, 1.15);
                    self.rosette(tip, rot, size, light, if pale { -0.65 } else { 0.31 });
                }
            }
            let finial = pole.offset(0., 0., 6.);
            self.limb(pole, finial, 0.74, 0.24, false, [bark, 0., 0.14]);
            self.rosette(finial, phase, shoot, 1.21, 0.64);
        }
    }
}
