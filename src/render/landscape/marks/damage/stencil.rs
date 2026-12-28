//! Per-impact shape and sub-texel paint. Projection, ageing and page
//! residency are handled by the caller once per affected strip.
use super::{Brush, ImpactKind, ImpactStyle, Layer, RES, byte, hash};

pub(super) struct Stencil {
    style: ImpactStyle,
    x: f32,
    y: f32,
    r: f32,
    mix: u32,
    sn: f32,
    cs: f32,
    squeeze: f32,
    nuclear: bool,
}

impl Stencil {
    pub(super) fn new(b: Brush) -> Self {
        let style = b.style;
        let [x, y] = b.xy.map(|v| v as f32 * (RES as f32 / 256.));
        // The smallest strike has sub-texel energy but cannot disappear
        // through a four-way boundary between samples.
        let r = (style.radius * RES as f32).max(0.92);
        // Every occupied cell of one foundation shares a material field.
        // Weapon impacts and individual vehicles still vary with position.
        let source = (b.id as u32) ^ (b.id >> 32) as u32;
        let mix = if style.rubble {
            hash(source ^ 0x75e1_f8b3)
        } else {
            hash(source ^ (b.xy[0] as u32).rotate_left(7) ^ b.xy[1] as u32)
        };
        let angle = (mix & 1023) as f32 * (std::f32::consts::TAU / 1024.);
        let (sn, cs) = angle.sin_cos();
        let squeeze = 0.88 + (mix >> 20) as f32 * (0.19 / 4095.);
        let nuclear = style.kind == ImpactKind::Nuclear;

        Self {
            style,
            x,
            y,
            r,
            mix,
            sn,
            cs,
            squeeze,
            nuclear,
        }
    }
    pub(super) fn center(&self) -> [i32; 2] {
        [self.x as i32, self.y as i32]
    }

    // One patch of scorched concrete cut by the actual, possibly hollow,
    // foundation. The distance to the contributing cell only clips the
    // fringe. Inside the footprint every term is in world coordinates.
    fn foundation(&self, i: i32, j: i32, distance: f32, deadline: u32) -> Layer {
        if distance >= 1.24 {
            return Layer::default();
        }
        let tx = i as f32 + 0.5;
        let ty = j as f32 + 0.5;
        let x = self.cs * tx + self.sn * ty;
        let y = self.cs * ty - self.sn * tx;
        let scorch = patch(self.mix, x * 0.073, y * 0.093);
        let mass = patch(self.mix ^ 0x9c12_a1b5, x * 0.217, y * 0.204);
        let grit = grain(self.mix ^ 0xd81f_51a9, i, j);
        // A full cell spans 8 texels. The outside sample centre is 3.5
        // texels from its centre. It and every interior sample are opaque.
        let fringe = (distance - 0.655) / (0.205 + 0.19 * mass + 0.135 * grit);
        let cover = 1. - ease(fringe.clamp(0., 1.));
        let ash = self.style.soot * (0.54 + 0.48 * scorch + 0.14 * mass + 0.19 * grit);
        let chunks = self.style.debris * (0.57 + 0.43 * mass + 0.25 * grit);
        let heat = self.style.heat * (0.18 + 0.82 * grit.powi(4)) * scorch;
        Layer {
            ink: [0, byte(cover * ash), 0, 0],
            film: [
                byte(cover * chunks),
                byte(cover * heat),
                0,
                byte(cover * (0.68 + 0.32 * scorch)),
            ],
            until: deadline,
        }
    }

    #[inline]
    pub(super) fn sample(&self, i: i32, j: i32, deadline: u32) -> Layer {
        let Self {
            style,
            x,
            y,
            r,
            mix,
            sn,
            cs,
            squeeze,
            nuclear,
        } = *self;
        let (a, c) = ((i as f32 + 0.5 - x) / r, (j as f32 + 0.5 - y) / r);
        if style.rubble {
            return self.foundation(i, j, a.abs().max(c.abs()), deadline);
        }
        let (u, v) = (cs * a + sn * c, (cs * c - sn * a) * squeeze);
        let d2 = u * u + v * v;
        if d2 > 4.3 {
            return Layer::default();
        }
        let inv = 1. / d2.max(0.001).sqrt();
        let (co, si) = (u * inv, v * inv);
        let h = hash(mix ^ (i as u32).wrapping_mul(991) ^ (j as u32).wrapping_mul(3943));
        let grain = (h & 255) as f32 / 255.;
        let speck = (h >> 24) as f32 / 255.;
        // Distort the rim coherently. Harmonics are polynomial in the
        // unit radial vector, keeping the fan seamless at +/-pi.
        let c3 = co * (4. * co * co - 3.);
        let s3 = si * (3. - 4. * si * si);
        let s6 = 2. * c3 * s3;
        let ray = (1. - 2. * s6 * s6).abs().powi(5);
        let warp = 1.
            + 0.057 * c3
            + 0.041 * s6
            + 0.046 * (s3 * co + c3 * si)
            + 0.026 * (c3 * si - s3 * co)
            + (grain - 0.5) * 0.18;
        let d = d2.sqrt() * warp;
        let core = (1. - d * d * 1.49).clamp(0., 1.);
        let wall = (1. - ((d - 0.89) * 4.2).powi(2)).max(0.);
        let plume = (1. - (d - 0.75).max(0.) * 1.14).max(0.) * (0.35 + 0.65 * ray);
        let soot = ((1.32 - d) * 1.21).clamp(0., 1.);
        let shock = if nuclear {
            (1. - ((d - 1.49) * 4.1).abs()).max(0.)
        } else {
            0.
        };
        let ash = style.soot * (0.89 + grain * 0.11) * (soot + plume * 0.23 + 0.54 * shock);
        let pit = style.depth * core * (0.92 + grain * 0.08);
        let rim = style.rim * wall * (0.60 + 0.6 * speck);
        let scatter = plume * (0.33 + 0.75 * speck) + 0.38 * wall;
        let hot = style.heat * (0.18 + 0.82 * speck.powi(4)) * (core + wall * 0.33);
        let ink = [0, byte(ash), byte(rim), byte(pit)];
        let finish = [
            byte(style.debris * scatter),
            byte(hot),
            byte(style.glaze * core),
            byte(soot.max(shock)),
        ];
        Layer {
            ink,
            film: finish,
            until: deadline,
        }
    }
}

fn ease(t: f32) -> f32 {
    t * t * (3. - 2. * t)
}

fn grain(seed: u32, i: i32, j: i32) -> f32 {
    (hash(seed ^ (i as u32).wrapping_mul(991) ^ (j as u32).wrapping_mul(3943)) & 255) as f32 / 255.
}

fn patch(seed: u32, x: f32, y: f32) -> f32 {
    let (x0, y0) = (x.floor(), y.floor());
    let (i, j) = (x0 as i32, y0 as i32);
    let f = ease(x - x0);
    let line = |r| grain(seed, i, r) * (1. - f) + grain(seed, i + 1, r) * f;
    let g = ease(y - y0);
    line(j) * (1. - g) + line(j + 1) * g
}
