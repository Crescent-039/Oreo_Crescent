//! A willow carries weight on bowed scaffolds. The fine whips leaving
//! their tips turn towards gravity instead of filling a spherical crown.
use super::{GOLDEN, Pt, Seedling, TAU};

impl Seedling {
    pub(super) fn willow(&mut self, round: bool, form: usize) {
        let (shoulder, top, span, lean, fringe) = if round {
            [
                (31., 79., 36., 0., 12.),
                (32., 72., 42., 3., 11.),
                (40., 91., 35., -2., 7.),
                (27., 65., 31., -3., 6.),
            ]
        } else {
            [
                (46., 96., 29., -2., 11.),
                (39., 97., 30., -13., 10.),
                (50., 104., 24., 4., 24.),
                (44., 92., 33., 7., 9.),
            ]
        }[form];
        let root = self.trunk(shoulder * 0.69, 3.6, false);
        let base = root.offset(lean * 0.54, 0., shoulder - root.2);
        self.bow(
            root,
            root.offset(lean * 0.18, 2., 8.),
            base,
            [2.68, 2.1],
            0.49,
        );
        let phase = self.random.range(0., TAU);
        let boughs = if !round && form == 2 { 13 } else { 19 };
        for i in 0..boughs {
            let yaw = phase + GOLDEN * i as f32 + self.random.range(-0.19, 0.19);
            let ring = (i as f32 + 0.5) / boughs as f32;
            let radius = span * (1. - ring * ring).sqrt() * self.random.range(0.83, 1.05);
            let peak =
                top - (1. - ring) * if round { 14. } else { 25. } + self.random.range(-4., 4.);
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
                let sun = (0.76 + 0.37 * ring - at.0 * 0.008) * self.random.range(0.78, 1.16);
                let size = self.random.range(4.2, 6.1);
                self.rosette(at, rot, size, sun, -0.21);
                for k in 0..3 {
                    let angle = rot + (k as f32 - 1.) * 0.86;
                    let tx = at.step(
                        angle,
                        self.random.range(2., 6.),
                        self.random.range(-1.6, 2.3),
                    );
                    self.limb(at, tx, 0.47, 0.17, false, [0.46, 0., 0.21]);
                    let low =
                        fringe + ring * self.random.range(6., 25.) + self.random.range(-5., 16.);
                    // Clear the ground even on the camera side of the crown.
                    let low = low.max((tx.1 + 7.) * 0.52).max(4.);
                    let drape = self.random.range(0.63, 1.04);
                    let length = ((tx.2 - low) * drape).clamp(7., tx.2 - 3.);
                    self.whip(tx, angle, length, sun);
                }
            }
        }
    }

    fn whip(&mut self, from: Pt, yaw: f32, len: f32, sun: f32) {
        let arc = self.random.range(1.9, 8.5);
        let flush = self.random.range(0.11, 1.);
        let phase = self.random.range(-3., 3.);
        let tone = sun * self.random.range(0.55, 1.20);
        let n = (len * 0.56).ceil() as i32;
        let mut a = from;
        for j in 1..=n {
            let t = j as f32 / n as f32;
            let curve = arc * (1. - (-6.9 * t).exp()) + 1.53 * (t * 5.4 + phase).sin();
            let b = from
                .step(yaw, curve, -t * len)
                .offset(1.12 * (t * 9. + phase).sin(), 0., 0.);
            // The top of the pendant spray is a real woody twig; the long
            // green streamers vanish in winter and when the tree is felled.
            if t < 0.29 {
                self.limb(a, b, 0.38, 0.19, false, [0.49, 0., 0.05]);
            }
            let l = tone * (0.82 - 0.37 * t) * self.random.range(0.76, 1.22);
            self.limb(
                a,
                b,
                0.94 - t * 0.49,
                0.80 - t * 0.49,
                true,
                [l, flush, 0.09],
            );
            let side = if j % 2 == 0 { 1. } else { -1. };
            let blade = b.offset(side * 0.8, 0.2, -1.1);
            let tilt = self.random.range(0.11, 0.56) * side;
            self.leaflet(
                blade,
                [tilt, (1. - tilt * tilt).sqrt()],
                2.41,
                0.66,
                [l * 1.16, flush, 0.18],
            );
            a = b;
        }
    }
}
