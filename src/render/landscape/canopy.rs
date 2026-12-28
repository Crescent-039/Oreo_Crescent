//! Procedural botanical atlas. Build each crown in 3-D, project at the
//! battlefield angle, keep bare branches separate from seasonal foliage.
//! Red = incident light, green = leaf cohort, blue = snow retention.
//! The wood plane reuses green for leafless broken timber. Two more
//! planes retain projected distance and shading normals for each surface.
//! All attributes are stored with coverage, for filtered subpixel twigs.
mod fracture;

use std::f32::consts::TAU;
const SIDE: usize = 128;
pub(super) const SIZE: u32 = 1024;
const AREA: usize = SIDE * SIDE;
const LAYERS: u32 = 4;
const PLANE: usize = (SIZE * SIZE) as usize;

struct Noise(u32);

impl Noise {
    fn sample(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        ((self.0 >> 8) as f32) * (1.0 / 16777216.0)
    }
    fn range(&mut self, a: f32, b: f32) -> f32 {
        a + (b - a) * self.sample()
    }
}

#[derive(Debug, Clone, Copy)]
struct BranchPoint(f32, f32, f32);
impl BranchPoint {
    fn step(self, angle: f32, r: f32, dz: f32) -> Self {
        Self(
            self.0 + angle.cos() * r,
            self.1 + angle.sin() * r,
            self.2 + dz,
        )
    }
    fn project(self) -> [f32; 3] {
        [
            64. + self.0,
            119. + self.1 * 0.46 - self.2 * 0.888,
            self.1 * 0.888 + self.2 * 0.46,
        ]
    }
}

struct Seedling {
    random: Noise,
    pixels: Vec<[u8; 4]>,
    depth: Vec<f32>,
}

impl Seedling {
    fn new(n: u32) -> Self {
        Seedling {
            random: Noise((n + 182).wrapping_mul(0x63d83595)),
            pixels: vec![[0; 4]; 2 * AREA],
            depth: vec![f32::NEG_INFINITY; 2 * AREA],
        }
    }
    fn pixel(&mut self, x: i32, y: i32, z: f32, attr: [f32; 3], coverage: f32, leaf: bool) {
        if !(2..126).contains(&x) || !(2..126).contains(&y) || coverage < 0.04 {
            return;
        }
        let i = usize::from(leaf) * AREA + y as usize * SIDE + x as usize;
        if self.depth[i] > z {
            return;
        }
        self.depth[i] = z;
        let v = &mut self.pixels[i];
        let covered = coverage.min(1.);
        let a = covered * 255.;
        for c in 0..4 {
            let value = if c == 3 { 1. } else { attr[c].clamp(0., 1.) };
            v[c] = (value * a + (1. - covered) * v[c] as f32).round() as u8;
        }
    }

    fn limb(
        &mut self,
        a: BranchPoint,
        b: BranchPoint,
        r: f32,
        tip: f32,
        leaf: bool,
        attr: [f32; 3],
    ) {
        let [x, y, z] = a.project();
        let [u, v, w] = b.project();
        let steps = (u - x).hypot(v - y).ceil().max(1.) as i32;
        for i in 0..=steps {
            let t = i as f32 / steps as f32;
            let px = x + (u - x) * t;
            let py = y + (v - y) * t;
            let depth = z + (w - z) * t;
            let radius = r + (tip - r) * t;
            let l = (radius + 0.9).ceil() as i32;
            for dy in -l..=l {
                for dx in -l..=l {
                    let (xx, yy) = (px.round() as i32 + dx, py.round() as i32 + dy);
                    let sx = xx as f32 - px;
                    let sy = yy as f32 - py;
                    let cov = radius + 0.55 - sx.hypot(sy);
                    if cov < 0.03 {
                        continue;
                    }
                    let gloss =
                        (0.81 - 0.33 * (sx + sy) / (radius + 0.2)) * self.random.range(0.89, 1.12);
                    self.pixel(
                        xx,
                        yy,
                        depth,
                        [gloss * attr[0], attr[1], attr[2] + 0.25 * (-sy).max(0.)],
                        cov,
                        leaf,
                    );
                }
            }
        }
    }

    /// Individual light-catching leaf sprays distributed over an ellipsoid.
    /// Screen coordinates never enter the random stream.
    fn spray(&mut self, p: BranchPoint, r: f32, ratio: f32, light: f32, cohort: f32) {
        let [x, y, z] = p.project();
        let n = (r * r * 1.98 * ratio) as usize + 13;
        for _ in 0..n {
            let theta = self.random.sample() * TAU;
            let radial = self.random.sample().sqrt();
            let dx = radial * theta.cos();
            let dy = radial * theta.sin();
            let front = (1. - radial * radial).max(0.).sqrt();
            let sx = x + dx * r;
            let sy = y + dy * r * ratio;
            let d = z + r * front * 0.62 + self.random.range(-1.4, 1.4);
            let sun = (-dx * 0.49 - dy * 0.85 + 0.23 * front).clamp(-1., 1.);
            let lux = (0.57 + 0.32 * sun) * light * self.random.range(0.64, 1.29);
            let snow = (0.40 + sun * 0.61 + self.random.range(-0.2, 0.21)).clamp(0., 1.);
            let cohort = cohort + self.random.range(-0.16, 0.16);
            let size = self.random.range(0.47, 1.46);
            for a in -1..=1 {
                for b in -1..=1 {
                    let px = sx.round() as i32 + a;
                    let py = sy.round() as i32 + b;
                    let dist = (px as f32 - sx).hypot((py as f32 - sy) * 1.24);
                    self.pixel(px, py, d, [lux, cohort, snow], size + 0.53 - dist, true);
                }
            }
        }
    }
    fn broadleaf(&mut self, willow: bool, shrub: bool) {
        let stem = BranchPoint(0., 0., 0.);
        let r = if shrub {
            0.66
        } else if willow {
            0.78
        } else {
            1.0
        };
        let angle = self.random.sample() * TAU;
        let fork = stem.step(angle, 4., if shrub { 9. } else { 28. });
        let foot = stem.step(angle, 0.5, 8.);
        self.limb(stem, foot, 3.6, 2.65, false, [0.54, 0., 0.05]);
        self.limb(foot, fork, 2.7, 2.35, false, [0.51, 0., 0.08]);
        for i in 0..7 {
            let v = stem.step(angle + i as f32 * 2.4, 7.5, 0.);
            self.limb(v, foot, 0.43, 1.55, false, [0.43, 0., 0.13]);
        }
        let mut top = fork;
        for i in 0..13 {
            let q = i as f32 / 13.;
            let phase = angle + i as f32 * 2.40 + self.random.range(-0.2, 0.2);
            let joint = top.step(phase, 1.65, 3.8 * r);
            self.limb(
                top,
                joint,
                2.3 - 1.5 * q,
                2.2 - 1.5 * q,
                false,
                [0.55, 0., 0.1],
            );
            top = joint;
            let span = self.random.range(0.76, 1.10) * r * (1. - 0.64 * q);
            let outer = joint.step(phase, 21. * span, 10. * r);
            self.limb(joint, outer, 1.78 - q, 0.84, false, [0.50, 0., 0.24]);
            for k in 0..4 {
                let turn = phase + (k as f32 - 1.5) * 0.53;
                let end = outer.step(turn, 14. * span, self.random.range(7.0, 18.5) * r);
                let bark = if willow { 0.70 } else { 0.48 };
                self.limb(outer, end, 0.8, 0.37, false, [bark, 0., 0.31]);
                for j in 0..3 {
                    let tip = end.step(
                        turn + 1.1 * (j as f32 - 1.),
                        7.2 * span,
                        self.random.range(-5., 12.) * r,
                    );
                    self.limb(end, tip, 0.48, 0.15, false, [bark, 0., 0.20]);
                    let lux = (0.64 + 0.30 * q + 0.16 * (tip.1 - tip.0) / 42.)
                        * self.random.range(0.82, 1.14);
                    let cluster = self.random.range(6.7, 12.4) * r;
                    let tone = self.random.sample();
                    self.spray(tip, cluster, 0.82, lux, tone);
                    if willow && j == 1 {
                        let hang = tip.step(turn, 1.5, -self.random.range(8., 21.));
                        self.limb(tip, hang, 1.4, 0.43, true, [lux * 0.68, tone, 0.14]);
                        self.spray(hang, 2.4, 2., lux * 0.9, tone);
                    }
                }
            }
        }
    }
    fn conifer(&mut self, thin: bool) {
        let stem = BranchPoint(0., 0., 0.);
        let tip = stem.step(0., 0., 119.);
        self.limb(stem, tip, 2.75, 0.48, false, [0.42, 0., 0.05]);
        let phase = self.random.sample() * TAU;
        for i in 0..17 {
            let q = i as f32 / 17.;
            let start = BranchPoint(0., 0., 22. + q * 97.);
            let spread = if thin { 24. } else { 36. };
            for j in 0..9 {
                let a =
                    phase + 1.66 * i as f32 + j as f32 * TAU / 9. + self.random.range(-0.22, 0.22);
                let length = spread * self.random.range(0.65, 1.11) * (1. - q).powf(0.82);
                let v = start.step(a, length, -length * 0.31);
                self.limb(start, v, 0.86, 0.15, false, [0.35, 0., 0.28]);
                for k in 1..=6 {
                    let t = k as f32 / 6.;
                    let l = length * t;
                    let p = start.step(a, l, -l * 0.46 + t * t * 6.);
                    let shade = 0.47 + 0.32 * q + 0.32 * t - 0.20 * a.cos();
                    let tone = self.random.sample();
                    self.spray(p, 3.4 + 2.4 * (1. - t), 0.61, shade, tone);
                    if k % 2 == 0 {
                        let twig = p.step(a + 1., 3., 5.);
                        self.limb(p, twig, 1.69, 0.3, true, [0.72 * shade, tone, 0.66]);
                    }
                }
            }
        }
        self.spray(tip, 2.19, 1.78, 1.11, 0.7);
    }
    fn tuft(&mut self, reed: bool) {
        for _ in 0..125 {
            let rot = self.random.sample() * TAU;
            let stem = BranchPoint(0., 0., 0.).step(rot, self.random.range(0., 16.), 8.);
            let n = if reed { 84. } else { 60. };
            let h = self.random.range(21., n);
            let m = stem.step(rot, 8., 0.7 * h);
            let tip = m.step(rot, self.random.range(1.8, 18.), 0.30 * h);
            let color = [self.random.range(0.34, 0.93), self.random.sample(), 0.31];
            self.limb(stem, m, 1.81, 1.31, true, color);
            self.limb(m, tip, 1.35, 0.21, true, color);
            if self.random.sample() < 0.12 {
                self.limb(
                    tip,
                    tip.step(rot, 1.5, if reed { 13. } else { 4. }),
                    2.8,
                    1.7,
                    false,
                    [0.95, 0., 0.84],
                );
            }
        }
    }

    /// The front sample is measured along the view ray, in atlas pixels.
    /// Store each distance biased by 64 and scaled by 1/160 alongside
    /// its own coverage. Empty texels and the *other* seasonal surface
    /// must never pull the depth towards the back at a mip transition.
    fn relief(&self, i: usize) -> [u8; 4] {
        let surface = |index: usize| {
            let a = self.pixels[index][3];
            let value = ((self.depth[index] + 64.) / 160.).clamp(0., 1.);
            [(value * f32::from(a)).round() as u8, a]
        };
        let [branch, wood] = surface(i);
        let [leaf, cover] = surface(i + AREA);
        [branch, wood, leaf, cover]
    }

    // Pixel-centred differences only within the same projected sheet.
    // At a silhouette, a missing neighbour or a gap of many branches is
    // a boundary, never an infinitely steep wall. Store covered normals to
    // preserve the result under mip filtering and seasonal gaps.
    fn normals(&self, i: usize) -> [u8; 4] {
        let mut packed = [0u8; 4];
        for layer in 0..2 {
            let at = layer * AREA + i;
            let a = f32::from(self.pixels[at][3]);
            if a == 0. {
                continue;
            }
            let z = self.depth[at];
            let dz = |j: usize| {
                let d = self.depth[j] - z;
                if d.is_finite() && d.abs() < 5.5 {
                    d.clamp(-2.4, 2.4)
                } else {
                    0.
                }
            };
            let leaf = layer == 1;
            let x = i % SIDE;
            let y = i / SIDE;
            let width = if leaf { 37. } else { 9. };
            let bulge = ((x as f32 - 64.) / width).clamp(-0.88, 0.88);
            let dx = (dz(at - 1) - dz(at + 1)) * 0.52 + bulge * if leaf { 0.65 } else { 0.84 };
            let dy = (dz(at + SIDE) - dz(at - SIDE)) * 0.46
                + if leaf {
                    ((68. - y as f32) / 44.).clamp(-0.46, 0.70)
                } else {
                    0.
                };
            let factor = 0.5 / (dx * dx + dy * dy + 1.).sqrt();
            packed[layer * 2] = ((0.5 + dx * factor) * a).round() as u8;
            packed[layer * 2 + 1] = ((0.5 + dy * factor) * a).round() as u8;
        }
        packed
    }

    fn grow(index: usize) -> Self {
        let mut v = Self::new(index as u32);
        match index / 8 {
            0 | 1 => v.broadleaf(index >= 8, false),
            2 | 3 => v.conifer(index >= 24),
            4 => v.broadleaf(false, true),
            5 => v.tuft(false),
            6 => v.tuft(true),
            _ => v.tuft(false),
        }
        v
    }
}

pub(super) fn layers() -> Vec<u8> {
    let mut atlas = vec![0u8; PLANE * 4 * LAYERS as usize];
    for tile in 0..64 {
        let sapling = Seedling::grow(tile);
        // The last three rows are tufts, which never occlude a body.
        if tile < 40 {
            let start = PLANE * 2 + tile / 8 * SIDE * SIZE as usize + tile % 8 * SIDE;
            for i in 0..AREA {
                let at = (start + i / SIDE * SIZE as usize + i % SIDE) * 4;
                atlas[at..at + 4].copy_from_slice(&sapling.relief(i));
                let normals = at + PLANE * 4;
                atlas[normals..normals + 4].copy_from_slice(&sapling.normals(i));
            }
        }
        for layer in 0..2 {
            for y in 0..SIDE {
                let row = layer * AREA + y * SIDE;
                let offset =
                    PLANE * layer + (tile / 8 * SIDE + y) * SIZE as usize + tile % 8 * SIDE;
                atlas[offset * 4..(offset + SIDE) * 4]
                    .copy_from_slice(bytemuck::cast_slice(&sapling.pixels[row..row + SIDE]));
            }
        }
    }
    fracture::pack(&mut atlas[..PLANE * 4]);
    atlas
}

pub(super) fn texture(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    active: bool,
) -> wgpu::TextureView {
    let side = if active { SIZE } else { 1 };
    let levels = if active { 5 } else { 1 };
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Seasonal foliage, broken timber and projected depth"),
        size: wgpu::Extent3d {
            width: side,
            height: side,
            depth_or_array_layers: if active { LAYERS } else { 2 },
        },
        mip_level_count: levels,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    if active {
        let raw = layers();
        for (layer, plane) in raw.chunks_exact(PLANE * 4).enumerate() {
            let mut data = plane.to_vec();
            for mip in 0..levels {
                let width = side >> mip;
                queue.write_texture(
                    wgpu::TexelCopyTextureInfo {
                        texture: &tex,
                        mip_level: mip,
                        origin: wgpu::Origin3d {
                            x: 0,
                            y: 0,
                            z: layer as u32,
                        },
                        aspect: wgpu::TextureAspect::All,
                    },
                    &data,
                    wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(width * 4),
                        rows_per_image: None,
                    },
                    wgpu::Extent3d {
                        width,
                        height: width,
                        depth_or_array_layers: 1,
                    },
                );
                super::materials::minify(&mut data, width as usize);
            }
        }
    }
    tex.create_view(&Default::default())
}

#[cfg(all(test, tests_render_a_r))]
mod tests {
    use super::*;
    #[test]
    fn wood_and_leaves_retain_independent_filtered_depths() {
        let mut tree = Seedling::new(0);
        let at = 7 * SIDE + 5;
        assert_eq!(tree.relief(at), [0; 4]);
        tree.pixel(5, 7, -4., [1.; 3], 0.5, false);
        tree.pixel(5, 7, 56., [1.; 3], 0.75, true);
        tree.pixel(5, 7, 10., [1.; 3], 1., true);
        let [b, ba, l, la] = tree.relief(at);
        assert_eq!((ba, la), (128, 191));
        let decode = |d: u8, a: u8| 160. * f32::from(d) / f32::from(a) - 64.;
        assert!((decode(b, ba) + 4.).abs() < 1.);
        assert!((decode(l, la) - 56.).abs() < 1.);
        let mut cell = [tree.relief(at), [0; 4], [0; 4], [0; 4]].concat();
        super::super::materials::minify(&mut cell, 2);
        assert!((decode(cell[0], cell[1]) + 4.).abs() < 2.);
        assert!((decode(cell[2], cell[3]) - 56.).abs() < 2.);
    }

    #[test]
    fn bare_branches_and_seasonal_canopies_are_separate() {
        for k in [0, 8, 16, 24, 32, 40, 48] {
            let tree = Seedling::grow(k);
            assert!(tree.pixels[..AREA].iter().any(|p| p[3] > 120));
            assert!(tree.pixels[AREA..].iter().filter(|p| p[3] >= 80).count() > 120);
            assert!(
                tree.pixels
                    .iter()
                    .enumerate()
                    .all(|(i, p)| i % SIDE >= 2 || p[3] == 0)
            );
            assert_eq!(tree.pixels, Seedling::grow(k).pixels);
        }
    }
}
