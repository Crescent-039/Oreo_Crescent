//! Alternate, unevenly spaced lateral boughs. Old pines keep dead
//! stubs low on the bole and carry their living weight in a high crown.
//! Spruce retain long drooping skirts. Fir tips sweep up into the light.
use super::{BranchPoint as Pt, Seedling, TAU};

impl Seedling {
    pub(super) fn conifer(&mut self, index: usize) {
        let pine = (20..24).contains(&index);
        let fir = index >= 28;
        let height = self.random.range(104., 119.);
        let crown = if pine {
            self.random.range(0.36, 0.53)
        } else {
            self.random.range(0.14, 0.29)
        };
        let width = match index {
            16..=19 => self.random.range(28., 35.),
            20..=23 => self.random.range(25., 31.),
            24..=27 => self.random.range(18., 26.),
            _ => self.random.range(24., 29.),
        };
        let angle = self.random.range(0., TAU);
        let radius = if pine { 2.65 } else { 2.12 };
        let mut pole = self.trunk(11., radius, false);
        let lean = self.random.range(0.05, 0.26);
        let n = match index {
            20..=23 => 43,
            24..=27 => 63,
            _ => 68,
        };
        for j in 1..=n {
            let t = j as f32 / n as f32;
            let yaw = angle + j as f32 * 2.39996 + self.random.range(-0.39, 0.39);
            let mut joint = pole.step(yaw, 0.29, (height - 11.) / n as f32);
            joint.0 += lean * angle.cos() * 0.52;
            let r = radius * (0.76 - 0.66 * t);
            self.limb(
                pole,
                joint,
                r + 0.064,
                r,
                false,
                [if pine { 0.59 } else { 0.40 }, 0., 0.09],
            );
            pole = joint;
            if pole.2 < height * crown || self.random.sample() < 0.11 {
                if self.random.sample() < 0.51 {
                    let stub = pole.step(
                        yaw,
                        self.random.range(2.4, 8.5),
                        self.random.range(-2.7, 2.4),
                    );
                    self.limb(pole, stub, 0.74, 0.20, false, [0.41, 0., 0.27]);
                }
                continue;
            }
            let q = ((pole.2 / height - crown) / (1. - crown)).clamp(0., 1.);
            let shape = if pine {
                (1. - q).powf(0.52) * (0.69 + 0.40 * (q * 4.).sin())
            } else {
                (1. - q).powf(0.77) * (0.96 + 0.155 * (q * 27. + angle).cos())
            };
            let len = (shape * width * self.random.range(0.57, 1.23)).max(1.5);
            let rise = if pine {
                0.31
            } else if fir {
                -0.08
            } else {
                -0.46
            };
            let inclination = rise + self.random.range(-0.22, 0.18) + q * 0.34;
            let lift = self.random.range(1.1, 4.1);
            let light = (0.61 + 0.37 * q - 0.18 * yaw.cos()) * self.random.range(0.76, 1.24);
            let cohort = self.random.sample();
            let mut branch = pole;
            let steps = (len * 0.32) as i32 + 3;
            for k in 1..=steps {
                let f = k as f32 / steps as f32;
                let hook = lift * f * f;
                let end = pole.step(yaw, f * len, inclination * f * len + hook);
                self.limb(
                    branch,
                    end,
                    0.73 - f * 0.43,
                    0.64 - f * 0.43,
                    false,
                    [0.42, 0., 0.24],
                );
                branch = end;
                if f < 0.28 && pine {
                    continue;
                }
                let size = self.random.range(1.98, 3.28) * (1.03 - 0.32 * f);
                let sun = light * (0.80 + f * 0.4);
                let side = if k % 2 == 0 { 1. } else { -1. };
                let rot = yaw + side * 1.15;
                let droop = if pine || fir { 1.45 } else { -2.2 };
                let tip = end.step(
                    rot,
                    size * self.random.range(0.71, 1.52),
                    droop + self.random.range(-1.63, 1.72),
                );
                self.limb(end, tip, 0.68, 0.15, true, [sun * 0.40, cohort, 0.21]);
                self.spray(tip, rot, size, 0.33, sun, cohort);
                // Keep a tapered silhouette with separated side sprays.
                // Needle tips trail down on older spruce branches.
                if f > 0.62 {
                    let tip2 = tip.step(yaw, 2.54, droop * 1.16);
                    self.limb(tip, tip2, 1.04, 0.075, true, [sun * 0.56, cohort, 0.36]);
                }
                self.spray(end, yaw, size * 0.81, 0.57, sun, cohort);
            }
        }
        self.spray(pole, angle, 2.45, 1.42, 1.20, 0.8);
    }
}
