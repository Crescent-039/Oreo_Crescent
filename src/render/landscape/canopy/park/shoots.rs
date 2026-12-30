//! A short shoot carries a fan of folded blades. Shade the facets in
//! branch space so the flecks follow the parent shoot even in a storm.
use super::{GOLDEN, Pt, Seedling, TAU};

impl Seedling {
    pub(super) fn flush(&mut self, tip: Pt, size: f32, light: f32, age: f32, slim: f32) {
        let phase = self.random.range(0., TAU);
        let season = age + self.random.range(-0.11, 0.11);
        let count = if slim < 0.7 { 13 } else { 10 };
        for j in 0..count {
            let theta = phase + GOLDEN * j as f32 + self.random.range(-0.46, 0.46);
            let reach = size * self.random.range(0.63, 1.18);
            let rise = self.random.range(-0.65, 0.84);
            let offset = size * 0.41;
            let from = tip.offset(
                self.random.range(-offset, offset),
                self.random.range(-offset, offset),
                self.random.range(-offset, offset),
            );
            let to = from.step(theta, reach, reach * rise);
            let [a, b, _] = from.project();
            let [x, y, _] = to.project();
            let length = (x - a).hypot(y - b).max(0.36);
            let wide = reach * slim * self.random.range(0.21, 0.51);
            let tilt = self.random.range(-0.94, 0.94);
            // Dot of the blade's folded face with a high, leftward key.
            // Near edge-on leaves receive only skylight and transmitted sun.
            let (sn, cs) = theta.sin_cos();
            let facing = (0.76 + 0.58 * (rise * cs - tilt * sn) - 0.26 * (rise * sn + tilt * cs))
                / (1. + rise * rise + tilt * tilt).sqrt();
            let sun = (0.19 + 0.62 * facing.abs()) * self.random.range(0.67, 1.14);
            let tone = [
                sun * light,
                season,
                (0.14 + 0.59 * facing + 0.16 * rise).max(0.),
            ];
            let p = from.towards(to, 0.53).offset(0., 0., reach * 0.09);
            self.blade(
                p,
                [(x - a) / length, (y - b) / length],
                length * 0.55,
                wide,
                tone,
            );
        }
    }

    pub(super) fn blade(
        &mut self,
        p: Pt,
        [dx, dy]: [f32; 2],
        half: f32,
        width: f32,
        tone: [f32; 3],
    ) {
        let [u, v, z] = p.project();
        let r = (half.max(width) + 0.68).ceil() as i32;
        for y in v.round() as i32 - r..=v.round() as i32 + r {
            for x in u.round() as i32 - r..=u.round() as i32 + r {
                let (a, b) = (x as f32 - u, y as f32 - v);
                let s = (a * dx + b * dy) / half;
                let w = (b * dx - a * dy) / width;
                let cover = 0.53 + width.min(half) * (1. - s.abs() - w.abs());
                if cover > 0.04 {
                    let side = if w >= 0. { 1.10 } else { 0.88 };
                    self.pixel(x, y, z, [tone[0] * side, tone[1], tone[2]], cover, true);
                }
            }
        }
    }
}
