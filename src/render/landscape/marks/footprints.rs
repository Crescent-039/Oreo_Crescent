//! Axle endpoints are measured on the ground in grid space. Retain a tangent
//! for one tick so the inner and outer tread turn around the same patch.
use super::damage::byte;
use super::{History, MAX_STAMPS, RES};

impl History {
    pub(in crate::render::landscape) fn last_visit(&self) -> Option<u32> {
        self.last_axles
    }
    pub(in crate::render::landscape) fn retention(&mut self, n: i32) {
        self.retention = n;
    }

    pub(in crate::render::landscape) fn begin_axles(&mut self, frame: u32) {
        if self.last_axles == Some(frame) {
            return;
        }
        if self.last_axles.and_then(|f| f.checked_add(1)) != Some(frame) {
            self.current.clear();
        }
        std::mem::swap(&mut self.vehicles, &mut self.current);
        self.current.clear();
        self.last_axles = Some(frame);
        self.budget = MAX_STAMPS;
        self.frame = frame;
    }

    #[cfg(test)]
    pub(in crate::render::landscape) fn axle(&mut self, id: u64, xy: [i32; 2], weight: f32) {
        self.axle_profile(id, xy, weight, false);
    }
    pub(in crate::render::landscape) fn axle_profile(
        &mut self,
        id: u64,
        xy: [i32; 2],
        weight: f32,
        tyre: bool,
    ) {
        if self.current.contains_key(&id) {
            return;
        }
        let b = xy.map(|v| v as f32 * (RES as f32 / 256.));
        let Some(&(a, previous)) = self.vehicles.get(&id) else {
            self.current.insert(id, (b, [0.; 2]));
            return;
        };
        let [dx, dy] = [b[0] - a[0], b[1] - a[1]];
        let d = dx.hypot(dy);
        if !(0.025..=12.).contains(&d) {
            self.current
                .insert(id, (b, if d <= 0.025 { previous } else { [0.; 2] }));
            return;
        }
        let mut normal = [-dy / d, dx / d];
        if normal[0] * previous[0] + normal[1] * previous[1] < 0. {
            normal = normal.map(|x| -x);
        }
        self.current.insert(id, (b, normal));
        let from = if previous == [0.; 2] {
            normal
        } else {
            previous
        };
        let mass = weight.clamp(0.4, 2.0);
        let width = if tyre {
            1.11 + 0.28 * mass
        } else {
            1.22 + 0.34 * mass
        };
        let turn = (normal[0] - from[0]).hypot(normal[1] - from[1]) * width;
        let steps = ((d + turn) * 1.32).ceil().max(1.) as usize;
        if self.budget < steps {
            return;
        }
        self.budget -= steps;
        let expiry = match self.retention {
            -1 | 0 => 0,
            n => self.frame.saturating_add(n as u32),
        };
        for k in 1..=steps {
            let t = k as f32 / steps as f32;
            let n = [
                from[0] * (1. - t) + t * normal[0],
                from[1] * (1. - t) + t * normal[1],
            ];
            let r = width / n[0].hypot(n[1]).max(0.5);
            for side in [-r, r] {
                let x = a[0] + t * dx + n[0] * side - 0.5;
                let y = a[1] + t * dy + n[1] * side - 0.5;
                let (u, v) = (x.floor() as i32, y.floor() as i32);
                for i in u..=u + 1 {
                    for j in v..=v + 1 {
                        let q = (x - i as f32).hypot(y - j as f32);
                        // The tangent is shared by both tracks. Keep the
                        // existing ink, expiry and sparse sample footprint.
                        // A tyre draws a fine continuous line. A tracked
                        // vehicle stamps transverse plates with narrow gaps.
                        let alpha = if tyre {
                            byte((0.84 + 0.045 * mass - q).max(0.) * (0.39 + 0.18 * mass))
                        } else {
                            let section =
                                ((i as f32 * n[1] - j as f32 * n[0]) * 0.42).fract().abs();
                            let plate = 1. - 0.34 * (1. - ((section - 0.5).abs() * 5.).min(1.));
                            byte((1.01 + 0.09 * mass - q).max(0.) * (0.37 + 0.26 * mass) * plate)
                        };
                        if alpha != 0 {
                            self.touch(i, j, [alpha, 0, 0, 0], [0; 4], expiry, true);
                        }
                    }
                }
            }
        }
        self.counts[0] += 1;
    }
}
