//! Seamless, seedable material data. These four tiles contain relief, not
//! a picture of the map. They share the existing filtered material array.
use super::{SIZE, hash, noise, rand};

const N: usize = SIZE as usize;
const AREA: usize = N * N;

fn ix(x: i32, y: i32) -> usize {
    let wrap = |v: i32| (v as usize) & (N - 1);
    wrap(y) * N + wrap(x)
}
fn clamp(v: f32) -> f32 {
    v.clamp(0., 1.)
}
fn byte(v: f32) -> u8 {
    (v * 255.).round() as u8
}
fn smooth(v: f32) -> f32 {
    let u = clamp(v);
    u * u * (3. - 2. * u)
}

pub(super) fn detail(seed: u16, index: usize) -> Vec<u8> {
    let salt = hash(u32::from(seed) ^ 0x319d_723b);
    match index {
        4 => erosion(salt),
        5 => plates(salt ^ 0x75ba_d39f),
        6 => talus(salt ^ 0x45a1_cf1b),
        _ => meadow(salt ^ 0x73c1_2bed),
    }
}

// Independent octaves of warped sediment, broken contours and a smooth
// noise pair. UVs rotate in the shader so large expanses have no common tile.
fn erosion(seed: u32) -> Vec<u8> {
    let mut pixels = Vec::with_capacity(AREA * 4);
    for y in 0..SIZE {
        for x in 0..SIZE {
            let a = noise(x, y, 64, seed);
            let b = noise(x, y, 32, seed ^ 1);
            let mid = noise(x, y, 16, seed ^ 2);
            let s = noise(x, y, 8, seed ^ 3);
            let t = noise(x, y, 4, seed ^ 4);
            let u = noise(x, y, 2, seed ^ 5);
            let bend = (a * 13. + mid * 4. + s * 1.3 + t * 0.6).round() as i32;
            let twist = (b * 12. + s * 2.8 + mid * 2. + u * 0.4).round() as i32;
            let xx = (x as i32 + bend).rem_euclid(SIZE as i32) as u32;
            let yy = (y as i32 + twist).rem_euclid(SIZE as i32) as u32;
            let broad = noise(xx, yy, 32, seed ^ 8);
            let medium = noise(xx, yy, 16, seed ^ 9);
            let grit = noise(xx, yy, 4, seed ^ 10);
            let deep = (1. - broad.abs()).powi(2);
            let ridges = deep * (0.71 + 0.27 * (1. - medium.abs()) + 0.11 * grit) + 0.09 * s;
            let folds = broad * 0.75 + medium * 0.48 + grit * 0.19 + u * 0.11;
            pixels.extend_from_slice(&[
                byte(0.5 + 0.40 * (a + 0.46 * b + 0.25 * mid + 0.1 * t)),
                byte(0.5 + 0.36 * folds),
                byte(ridges),
                byte(0.5 + 0.39 * (mid + 0.58 * s + 0.34 * t + 0.22 * u)),
            ]);
        }
    }
    pixels
}

// Convex facets on either side of a fractured joint, with per-block dip.
// All edge distances and occlusion are evaluated once, not per fragment.
fn plates(seed: u32) -> Vec<u8> {
    let mut heights = vec![0f32; AREA];
    let mut pixels = vec![0u8; AREA * 4];
    const BLOCKS: i32 = 13;
    let freq = BLOCKS as f32 / SIZE as f32;
    let sites: Vec<[f32; 5]> = (0..BLOCKS * BLOCKS)
        .map(|i| {
            let r = |n| rand(i % BLOCKS, i / BLOCKS, seed ^ n);
            [0.5 + 0.375 * r(0), 0.5 + 0.375 * r(1), r(2), r(3), r(4)]
        })
        .collect();
    for y in 0..SIZE {
        for x in 0..SIZE {
            let n = |s, t| noise(x, y, s, seed ^ t);
            let s = n(4, 7);
            let t = n(2, 8);
            let a = (x as f32 + n(32, 9) * 4.3 + n(8, 10) * 1.4 + s * 0.74 + t * 0.32) * freq;
            let b =
                (y as f32 + n(32, 11) * 4.3 + n(8, 12) * 1.4 + n(4, 13) * 0.68 + n(2, 14) * 0.27)
                    * freq;
            let mut best = 100f32;
            let mut second = 100f32;
            let mut site = [0.; 5];
            let l = a.floor() as i32;
            let k = b.floor() as i32;
            for j in k - 1..=k + 1 {
                for i in l - 1..=l + 1 {
                    let pos =
                        sites[(j.rem_euclid(BLOCKS) * BLOCKS + i.rem_euclid(BLOCKS)) as usize];
                    let dx = a - (i as f32 + pos[0]);
                    let dy = b - (j as f32 + pos[1]);
                    let d = dx * dx + dy * dy;
                    if d < best {
                        second = best;
                        best = d;
                        site = [dx, dy, pos[2], pos[3], pos[4]];
                    } else {
                        second = second.min(d);
                    }
                }
            }
            let [u, v, z, gx, gy] = site;
            let gap = (second.sqrt() - best.sqrt()).max(0.);
            let face = 0.66 + z * 0.13 + (gx * u + gy * v) * 0.20
                - 0.2 * best
                - 0.11 * (u * 0.73 + v * 0.52 + z * 0.16).abs();
            let web = (1. - smooth(gap / 0.14)) * 0.145 + (1. - smooth(gap / 0.048)) * 0.115;
            let i = (y * SIZE + x) as usize;
            heights[i] = face - web + 0.029 * n(8, 16) + 0.019 * s + 0.012 * t;
            pixels[i * 4 + 1] = byte(heights[i]);
            pixels[i * 4 + 2] = byte(gap * 1.7);
            pixels[i * 4 + 3] = byte(0.5 + 0.42 * z + 0.06 * s);
        }
    }
    for i in 0..AREA {
        let x = (i % N) as i32;
        let y = (i / N) as i32;
        let d = |u: i32, v: i32| heights[ix(x + u, y + v)] - heights[i];
        let mut light = 0.;
        let mut occ = 0.;
        let mut shadow = 0.0f32;
        for step in [1, 2, 4, 8] {
            let a = d(-step, 0);
            let b = d(step, 0);
            let c = d(0, -step);
            let e = d(0, step);
            let scale = 1. / step as f32;
            light += ((b - a) * 0.72 + (e - c) * 0.91) * scale;
            occ += (a + b + c + e).max(0.) * scale;
            shadow = shadow.max(d(-step, -(step + 1) / 2) - 0.034 * step as f32);
        }
        pixels[i * 4] = byte(
            0.524 + 0.31 * (light * 4.3).clamp(-1., 1.)
                - 0.21 * clamp(occ * 1.9)
                - 0.185 * clamp(shadow * 7.),
        );
    }
    pixels
}

struct Stream(u32);
impl Stream {
    fn unit(&mut self) -> f32 {
        self.0 = hash(self.0.wrapping_add(0x9e3779b9));
        (self.0 >> 8) as f32 / 16_777_216.
    }
    fn skew(&mut self) -> f32 {
        self.unit() * 2. - 1.
    }
}

// Stamp stones in clusters. Each is an asymmetrical convex chip with a
// change of plane, a bevel, a contact shadow and a longer cast shadow.
fn talus(seed: u32) -> Vec<u8> {
    let mut rng = Stream(seed);
    let mut out = vec![0u8; AREA * 4];
    let mut zbuf = vec![0f32; AREA];
    for _ in 0..510 {
        let x = rng.unit() * SIZE as f32;
        let y = rng.unit() * SIZE as f32;
        let group = 2. + 10.5 * rng.unit().powi(3);
        let count = 4 + (group * 2.6) as u32;
        for j in 0..count {
            let len = rng.unit() * group * 3.7;
            let r = if j == 0 {
                group
            } else {
                0.85 + (0.18 + 0.26 * rng.unit()) * group * rng.unit().powi(2)
            };
            let cx = if j == 0 { x } else { x + rng.skew() * len };
            let cy = if j == 0 {
                y
            } else {
                y + 0.73 * rng.skew() * len
            };
            let stretch = 0.51 + 0.34 * rng.unit();
            let skew = rng.skew() * 0.49;
            let bevel = 0.16 + rng.unit() * 0.38;
            let split = rng.skew() * 0.52;
            let face = rng.skew() * 0.24;
            let base = 0.63 + 0.35 * rng.unit();
            let max = (r * 1.61).ceil() as i32 + 1;
            for q in -max..=max {
                for p in -max..=max {
                    let x = cx.floor() as i32 + p;
                    let y = cy.floor() as i32 + q;
                    let u = (x as f32 - cx) / r;
                    let v = (y as f32 - cy) / r;
                    let a = u + skew * v;
                    let b = v / stretch;
                    let stone = |a: f32, b: f32| {
                        a.abs()
                            .max(b.abs())
                            .max(0.74 * (a + b * 0.88).abs())
                            .max(0.81 * (b - 0.94 * a).abs())
                    };
                    let edge = 1. - stone(a, b);
                    let oc = clamp(1.36 - stone(a - 0.37, b - 0.38)) * 0.76;
                    if edge < -0.46 && oc == 0. {
                        continue;
                    }
                    let i = ix(x, y);
                    let dst = &mut out[4 * i..4 * i + 4];
                    dst[3] = dst[3].max(byte(oc.max(clamp(1.28 - stone(a, b)) * 0.83)));
                    let alpha = clamp(0.5 + edge * r);
                    let h = (0.9 + edge + 0.2 * a - 0.15 * b) * r * alpha;
                    if h <= zbuf[i] {
                        continue;
                    }
                    zbuf[i] = h;
                    let lit = if edge < bevel {
                        if a + b < -0.05 {
                            1.25 - 0.27 * b
                        } else {
                            0.59 - 0.21 * a
                        }
                    } else if a + b * 0.53 > split {
                        0.88 + face
                    } else {
                        1.15 + face
                    };
                    let v =
                        clamp((lit - 0.17 * b - 0.12 * a) * base * 0.59 + 0.048 * rand(x, y, seed));
                    dst[0] = byte(alpha * v);
                    dst[1] = byte(alpha * clamp(0.53 - 0.58 * b + 0.15 * split));
                    dst[2] = byte(alpha);
                }
            }
        }
    }
    out
}

// Fine, sparse herbaceous ground cover, drawn in projected pixels. Only
// the local climate decides which patches flower or dry out. No tree data.
fn meadow(seed: u32) -> Vec<u8> {
    let mut s = Stream(seed);
    let mut out = vec![0u8; AREA * 4];
    for _ in 0..2950 {
        let cx = s.unit() * SIZE as f32;
        let cy = s.unit() * SIZE as f32;
        let size = 1.5 + s.unit().powi(2) * 4.2;
        let bend = s.skew() * 0.64;
        let flower = s.unit() < 0.18;
        let light = 0.45 + s.skew() * 0.13;
        for j in 0..(5 + (size * 2.) as usize) {
            let x = cx + s.skew() * size * 0.91;
            let y = cy + s.skew() * size * 0.47;
            let blade = size * (0.48 + 0.82 * s.unit());
            let count = blade.ceil() as i32;
            let angle = (x - cx) / size * 0.69 + bend + s.skew() * 0.67;
            let value = light + s.skew() * 0.14;
            for k in 0..=count {
                let f = k as f32 / count as f32;
                let a = x + angle * f * blade * 0.82;
                let b = y - f * blade * (1. - angle.abs() * f * 0.21);
                let dot = flower && j < 3 && k == count;
                let shade = ix(a.floor() as i32 + (f * 2.) as i32 + 1, y.floor() as i32);
                out[4 * shade + 3] = out[4 * shade + 3].max(byte(0.52 - 0.23 * f));
                let tint = clamp(value + 0.43 * f - 0.22);
                for l in 0..2 {
                    let u = a.floor() as i32 + l;
                    let w = clamp(1. - (a - u as f32).abs() + if dot { 0.3 } else { 0. })
                        * (1. - f * 0.24);
                    let i = ix(u, b.round() as i32);
                    let p = &mut out[4 * i..4 * i + 4];
                    if byte(w) > p[1] || dot {
                        p[0] = byte(tint * w);
                        p[1] = byte(w);
                    }
                    if dot {
                        p[2] = byte(w);
                    }
                }
            }
        }
    }
    out
}

#[cfg(all(test, tests_render_a_r))]
mod tests {
    use super::*;
    #[test]
    fn generated_relief_is_periodic_seeded_and_filters_to_one_texel() {
        assert_eq!(ix(-1, 4), ix(N as i32 - 1, 4));
        assert_eq!(ix(17, -11), ix(17, N as i32 - 11));
        for layer in 4..8 {
            let mut a = detail(5871, layer);
            assert_eq!(a.len(), 4 * AREA);
            assert_eq!(a, detail(5871, layer));
            assert_ne!(a, detail(1207, layer));
            for level in 1..super::super::LEVELS {
                super::super::minify(&mut a, N >> (level - 1));
            }
            assert_eq!(a.len(), 4);
            assert!(a.iter().all(|&v| v > 0 && v < 255), "{layer} {a:?}");
        }
    }
}
