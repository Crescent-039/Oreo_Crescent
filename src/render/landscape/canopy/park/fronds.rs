//! Cycads carry opposing pairs of stiff leaflets on an arched spine.
//! Palms split a folded, pleated fan at the end of a long petiole.
use super::{GOLDEN, Pt, Seedling, TAU};

impl Seedling {
    pub(super) fn fronds(&mut self, tall: bool, form: usize) {
        let (height, spread, lean, double) = if tall {
            [
                (78., 34., -3., false),
                (69., 37., 16., false),
                (86., 27., -7., true),
                (50., 37., 4., false),
            ]
        } else {
            [
                (16.5, 40., 0., false),
                (13.5, 34., 0., false),
                (33., 33., 4., false),
                (11., 25.5, 0., true),
            ]
        }[form];
        let foot = self.trunk(4., if tall { 3.3 } else { 5.6 }, false);
        let phase = self.random.range(0., TAU);
        for shoot in 0..if double { 2 } else { 1 } {
            let side = if !double {
                0.
            } else if shoot == 0 {
                -1.
            } else {
                1.
            };
            let h = height * if shoot == 0 { 1. } else { 0.73 };
            let dx = lean + side * if tall { 15. } else { 11. };
            let mut pole = foot;
            let n = (h / 3.) as usize;
            for i in 1..=n {
                let f = i as f32 / n as f32;
                let r = if tall {
                    3.13 - 0.90 * f
                } else {
                    3.87 + 0.8 * (f * std::f32::consts::PI).sin()
                };
                let b = Pt(dx * f * (1.68 - 0.68 * f), side * 3. * f, 4. + (h - 4.) * f);
                self.limb(
                    pole,
                    b,
                    r + 0.39,
                    r - 0.20,
                    false,
                    [if i % 2 == 0 { 0.65 } else { 0.49 }, 0., 0.1],
                );
                pole = b;
            }
            let leaves = if tall {
                19
            } else if double {
                18
            } else {
                31
            };
            for j in 0..leaves {
                let q = (j as f32 + 0.5) / leaves as f32;
                let angle = phase + side + j as f32 * GOLDEN + self.random.range(-0.21, 0.21);
                let length = spread * (1. - q.powf(2.8)).sqrt() * self.random.range(0.88, 1.06);
                let tone = (0.60 + 0.51 * q - angle.cos() * 0.17) * self.random.range(0.79, 1.16);
                let lift = if tall { 31. * q - 10. } else { 22. * q + 5. };
                let tip = pole.step(angle, length, lift);
                let elbow = pole.step(angle, length * 0.53, 16. + 17. * q);
                let mut prev = pole;
                for k in 1..=12 {
                    let f = k as f32 / 12.;
                    let p = pole.towards(elbow, f).towards(elbow.towards(tip, f), f);
                    self.limb(
                        prev,
                        p,
                        1.03 - f * 0.54,
                        1. - f * 0.65,
                        true,
                        [tone * 0.81, 0.75, 0.26],
                    );
                    if !tall && k >= 2 {
                        for s in [-1., 1.] {
                            let yaw = angle + s * (1.25 - 0.56 * f);
                            let span = (f * 3.13).sin() * 7.24 + 1.66;
                            let to = p.step(yaw, span, span * (0.65 - f * 1.1));
                            self.limb(
                                p,
                                to,
                                1.01,
                                0.13,
                                true,
                                [tone * (0.707 + s * 0.098), 0.76, 0.41],
                            );
                        }
                    }
                    prev = p;
                }
                if tall {
                    let hand = pole
                        .towards(elbow, 0.56)
                        .towards(elbow.towards(tip, 0.56), 0.56);
                    for blade in -9..=9 {
                        let f = blade as f32 / 9.;
                        let yaw = angle + f * 1.26;
                        let length = self.random.range(13.2, 19.6) * (1. - f * f * 0.29);
                        let head = hand.step(yaw, length * (1. - 0.62 * q), length * (q - 0.50));
                        let joint = hand.towards(head, 0.57).offset(0., 0., 5.2);
                        let light = tone * if blade % 2 == 0 { 0.59 } else { 0.94 };
                        self.limb(hand, joint, 0.64, 1.57, true, [light, 0.72, 0.58]);
                        self.limb(joint, head, 1.49, 0.11, true, [light * 0.78, 0.71, 0.32]);
                    }
                }
            }
        }
    }
}
