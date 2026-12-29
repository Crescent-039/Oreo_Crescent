//! Branch architecture at atlas build time. A shoot is a small, tilted
//! spray of overlapping leaflets, not one lit ball. Leaves in the same
//! flush share a shedding date. Their depth stays in the original frame.
use super::{AREA, BranchPoint as Pt, SIDE, Seedling, TAU};

impl Seedling {
    // Pairs of pinnae along arching fronds. The central rachis and buds share
    // the low-plant layer (no raised depth or interaction with movement).
    pub(super) fn fern(&mut self) {
        for shoot in 0..13 {
            let yaw = shoot as f32 * 2.39996 + self.random.range(-0.23, 0.23);
            let reach = self.random.range(19., 48.);
            let height = self.random.range(18., 44.);
            let base = Pt(0., 0., 3.);
            let mut a = base;
            let tint = self.random.range(0.47, 0.84);
            for pair in 1..=10 {
                let t = pair as f32 * 0.1;
                let b = base.step(yaw, reach * t * t, height * t * (2.62 - 1.90 * t));
                self.limb(a, b, 1.54 - t, 1.45 - t, true, [tint, 0.72, 0.46]);
                for side in [-1., 1.] {
                    let angle = yaw + side * (1.21 - t * 0.29);
                    let l = 2. + 8.7 * (t * 3.1).sin();
                    let c = b.step(angle, l * 0.75, l * 0.23);
                    self.leaflet(
                        c,
                        [angle.cos(), angle.sin()],
                        l * 0.72,
                        1.25 + (1. - t) * 0.88,
                        [tint * (0.81 + t * 0.38), 0.75, 0.48],
                    );
                }
                a = b;
            }
        }
    }

    pub(super) fn trunk(&mut self, height: f32, radius: f32, pale: bool) -> Pt {
        let origin = Pt(0., 0., 0.);
        let yaw = self.random.range(0., TAU);
        let shade = if pale { 0.82 } else { 0.48 };
        let mut a = origin;
        // Fill the trunk collar before projecting the buttress tips. A thin
        // nearer root can otherwise reserve the centre depth with fractional
        // coverage and leave a pinhole in front of the thicker bole.
        let collar = (radius * 0.72).ceil() as i32;
        for y in -collar..=collar {
            for x in -collar..=collar {
                let dist = (x as f32).hypot(1.65 * y as f32);
                self.pixel(
                    64 + x,
                    119 + y,
                    0.,
                    [shade * 0.64, 0., 0.04],
                    radius * 0.72 + 0.5 - dist,
                    false,
                );
            }
        }
        // Short buttress roots. Keep the exact anchor for occlusion and falls.
        for j in 0..5 {
            // Keep the longest buttress of an old oak inside the exposed
            // soil between the root anchor and the lower atlas gutter.
            let r = (self.random.range(1.4, 2.7) * radius).min(10.5);
            let root = origin.step(yaw + j as f32 * 2.4, r, 0.);
            self.limb(
                root,
                Pt(0., 0., radius),
                0.16,
                radius * 0.45,
                false,
                [0.39, 0., 0.06],
            );
        }
        for j in 0..5 {
            let t = j as f32 * 0.2;
            let b = a.step(
                yaw + self.random.range(-1.45, 1.45),
                height * self.random.range(0.008, 0.052),
                height * 0.20,
            );
            let bark = shade * self.random.range(0.81, 1.12);
            self.limb(
                a,
                b,
                radius * (1. - 0.38 * t),
                radius * (0.87 - 0.32 * t),
                false,
                [bark, 0., 0.03],
            );
            a = b;
        }
        a
    }

    // Paint an oblique leaf blade. The pointed tips survive minification
    // only as subpixel coverage. Never dither in screen or camera space.
    pub(super) fn leaflet(
        &mut self,
        p: Pt,
        axis: [f32; 2],
        reach: f32,
        width: f32,
        tone: [f32; 3],
    ) {
        let [u, v, z] = p.project();
        let r = (reach + 0.54).ceil() as i32;
        for y in v.round() as i32 - r..=v.round() as i32 + r {
            for x in u.round() as i32 - r..=u.round() as i32 + r {
                let dx = x as f32 - u;
                let dy = y as f32 - v;
                let along = (dx * axis[0] + dy * axis[1]) / reach;
                let cross = (dy * axis[0] - dx * axis[1]) / width;
                let a = 0.52 + width * (1. - (along * along + cross * cross).sqrt());
                if a > 0.04 {
                    let [l, g, s] = tone;
                    self.pixel(x, y, z, [l * (1. - dy * 0.14 - dx * 0.08), g, s], a, true);
                }
            }
        }
    }

    pub(super) fn spray(
        &mut self,
        p: Pt,
        yaw: f32,
        radius: f32,
        tilt: f32,
        light: f32,
        cohort: f32,
    ) {
        let n = (radius * radius * 1.93) as usize + 9;
        let base = self.random.range(-0.28, 0.28);
        let (sy, cx) = yaw.sin_cos();
        for _ in 0..n {
            // A slightly folded fan. The lower leaflets are darker.
            let t = self.random.sample().sqrt();
            let (a, b) = self.random.range(0., TAU).sin_cos();
            let along = t * a;
            let cross = t * b * (0.80 + 0.17 * along);
            let dx = along * cx - cross * sy;
            let dy = along * sy + cross * cx;
            let dz =
                (1. - t * t) * 0.47 + along * tilt + cross * base + self.random.range(-0.48, 0.38);
            let pos = Pt(p.0 + radius * dx, p.1 + radius * dy, p.2 + radius * dz);
            let sun = (0.52 + 0.31 * dz - 0.18 * dx - 0.09 * dy).clamp(0.13, 0.91);
            let l = sun * light * self.random.range(0.69, 1.24);
            let fall = cohort + self.random.range(-0.12, 0.12);
            let snow = sun - 0.19 + dz * 0.22 + self.random.range(-0.12, 0.19);
            let (y, x) = (yaw + base + self.random.range(-0.92, 0.92)).sin_cos();
            let reach = self.random.range(0.94, 1.87);
            let width = self.random.range(0.51, 0.97);
            self.leaflet(pos, [x, y], reach, width, [l, fall, snow]);
        }
    }

    // A coarse sky visibility integral in the projected depth layer. A
    // high branch that covers another shades its recesses and prevents
    // snow accumulating there. Never shadow from the far side of a gap.
    pub(super) fn skylight(&mut self) {
        for i in AREA..2 * AREA {
            let z = self.depth[i];
            if !z.is_finite() {
                continue;
            }
            let y = (i - AREA) / SIDE;
            let x = i % SIDE;
            let mut blocked = 0.;
            for &(dx, dy, w) in &[
                (-3, 1, 0.13),
                (3, 1, 0.10),
                (-2, 3, 0.16),
                (2, 4, 0.11),
                (-6, 6, 0.13),
                (6, 7, 0.08),
                (-3, 10, 0.11),
                (1, 13, 0.08),
                (-9, 12, 0.10),
            ] {
                if y < dy || !(0..SIDE as i32).contains(&(x as i32 + dx)) {
                    continue;
                }
                let at = (i as i32 + dx) as usize - dy * SIDE;
                let dz = self.depth[at] - z;
                let cover = self.pixels[at][3] as f32 / 255.;
                blocked += w * cover * ((dz + dy as f32 * 0.84 + 0.7) * 0.29).clamp(0., 1.);
            }
            let texel = &mut self.pixels[i];
            let open = 1. - blocked;
            texel[0] = ((texel[0] as f32 * (0.58 + 0.64 * open)).round() as u8).min(texel[3]);
            texel[2] = (texel[2] as f32 * (0.40 + 0.60 * open)).round() as u8;
        }
    }
}
