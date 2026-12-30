//! Irregular leaders with secondary forks. Mature trees, riverside
//! willows, light-barked pioneers and scrub share the same four planes.
use super::{BranchPoint as Pt, Seedling, TAU};

impl Seedling {
    pub(super) fn deciduous(&mut self, index: usize) {
        let scrub = index >= 32;
        let willow = (8..12).contains(&index);
        let birch = (12..16).contains(&index);
        let size = if scrub { 0.65 } else { 1. };
        let spread = if birch {
            0.63
        } else if willow {
            1.05
        } else {
            1.
        };
        let height = if scrub {
            5.
        } else if birch {
            36.
        } else {
            self.random.range(15., 29.)
        };
        let trunk = if scrub {
            1.85
        } else if birch {
            2.10
        } else {
            self.random.range(2.65, 3.54)
        };
        let root = self.trunk(height, trunk, birch);
        let base = self.random.range(0., TAU);
        let count = if scrub {
            9
        } else if birch {
            7
        } else {
            10
        };
        // Broken rotational symmetry at the first fork. A few of the
        // competing leaders fail early, leaving gaps and dry side branches.
        let mut pole = root;
        for i in 0..count {
            let t = i as f32 / (count - 1) as f32;
            let yaw = base + 2.39996 * i as f32 + self.random.range(-0.52, 0.52);
            let r = trunk * (0.63 - 0.40 * t);
            let bark = if birch { 0.80 } else { 0.53 };
            let rise = if birch { 7.88 } else { 4.92 };
            let next = pole.step(yaw, self.random.range(0.70, 3.2) * size, rise * size);
            self.limb(pole, next, r, r * 0.88, false, [bark, 0., 0.05]);
            pole = next;
            let span = (1. - t * 0.62) * spread * size * self.random.range(0.81, 1.15);
            let lift = if scrub {
                15.
            } else if willow {
                12.
            } else {
                18.
            };
            let joint = pole.step(yaw, 10. * span, self.random.range(0.19, 0.66) * lift * size);
            let outer = joint.step(
                yaw + self.random.range(-0.48, 0.48),
                11. * span,
                lift * size * self.random.range(0.22, 0.73),
            );
            self.limb(pole, joint, r * 0.86, r * 0.62, false, [bark, 0., 0.16]);
            self.limb(
                joint,
                outer,
                r * 0.69,
                r * 0.37,
                false,
                [bark * 0.91, 0., 0.24],
            );
            for j in 0..5 {
                let start = if j % 2 == 1 { joint } else { outer };
                let angle = yaw + 0.63 * (j as f32 - 2.) + self.random.range(-0.35, 0.35);
                let remote = start.step(
                    angle,
                    self.random.range(7.3, 16.) * span,
                    self.random.range(3., 14.) * size,
                );
                self.limb(
                    start,
                    remote,
                    0.76 * size,
                    0.33,
                    false,
                    [bark * 0.87, 0., 0.17],
                );
                if t < 0.49 && self.random.sample() < 0.19 {
                    continue;
                }
                let flush = self.random.sample();
                let shade = (0.72 + t * 0.34 - remote.0 * 0.006) * self.random.range(0.77, 1.17);
                let radius = self.random.range(4.2, 7.5) * size;
                let crown = Pt(remote.0, remote.1, remote.2.min(102.));
                for k in 0..4 {
                    let rot = angle + (k as f32 - 1.5) * 1.13;
                    let tip = crown.step(
                        rot,
                        self.random.range(3.9, 9.) * size,
                        self.random.range(-3.1, 8.1) * size,
                    );
                    self.limb(remote, tip, 0.34, 0.11, false, [0.45, 0., 0.27]);
                    let tilt = self.random.range(-0.29, 0.74);
                    self.spray(tip, rot, radius, tilt, shade, flush);
                    if willow && k % 2 == 0 {
                        self.hang(tip, rot, shade, flush);
                    }
                }
            }
        }
    }

    fn hang(&mut self, mut start: Pt, angle: f32, shade: f32, flush: f32) {
        let n = self.random.range(3., 7.) as usize;
        for _ in 0..n {
            let end = start.step(
                angle,
                self.random.range(-1., 1.65),
                -self.random.range(2., 4.5),
            );
            if end.2 < 7. {
                break;
            }
            self.limb(start, end, 0.64, 0.39, true, [shade * 0.43, flush, 0.07]);
            self.spray(end, angle, 1.94, -1.2, shade * 0.85, flush);
            start = end;
        }
    }
}
