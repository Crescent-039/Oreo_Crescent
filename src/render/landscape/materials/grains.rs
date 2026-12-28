//! Periodic, world-scale microstructure. Add it before the normal and
//! mip chain are derived. No image assets or per-frame grain synthesis.
use super::{Biome, SIZE, Surface, fissures, hash, noise, rand};

fn paint(pixels: &mut [u8], x: i32, y: i32, delta: [f32; 3], opacity: f32) {
    let ix = x.rem_euclid(SIZE as i32) as usize;
    let iy = y.rem_euclid(SIZE as i32) as usize;
    let at = (iy * SIZE as usize + ix) * 4;
    for (lane, d) in delta.into_iter().enumerate() {
        pixels[at + lane] = (f32::from(pixels[at + lane]) + d * opacity)
            .round()
            .clamp(0., 255.) as u8;
    }
}

// A blade is two to five atlas texels long. Stems in the same clump
// agree on moisture, bending direction, and whether the tips have dried.
fn meadow(data: &mut [u8], seed: u32, gain: f32) {
    for i in 0..14_000 {
        let h = hash(i + seed.wrapping_shr(3));
        let x = (h & 511) as i32;
        let y = ((h >> 9) & 511) as i32;
        let wind = noise(x as u32, y as u32, 32, seed ^ 913);
        let field = noise(x as u32, y as u32, 16, seed ^ 352);
        let dry = field + rand(x, y, seed) * 0.51 > 0.46;
        let straw = if dry { [57., 35., 18.] } else { [18., 29., 5.] };
        let contrast = gain * (0.72 + 0.23 * field);
        for blade in 0..(2 + ((h >> 22) & 3)) as i32 {
            let side = rand(x + blade, y, seed ^ 0x24);
            let angle = 0.61 * wind + side * 0.76;
            let (dx, dy) = angle.sin_cos();
            let len = 2 + ((h >> (18 + blade)) & 3) as i32;
            let root = x + (side * 2.8).round() as i32;
            let start = y + ((h >> 27) & 1) as i32;
            paint(data, root, start, [-28., -33., -21.], contrast);
            for step in 1..len {
                let px = root + (dx * step as f32).round() as i32;
                let py = start - (dy * step as f32).round() as i32;
                let weight = step as f32 / len as f32;
                paint(data, px + 1, py, [-9., -10., -6.], contrast * (1. - weight));
                paint(data, px, py, straw, contrast * weight);
            }
        }
    }
}

pub(super) fn enrich(data: &mut [u8], style: &Surface, layer: usize, seed: u32) {
    let gain = f32::from(style.relief) * 0.01;
    if gain == 0. || style.biome == Biome::Volcanic {
        return;
    }
    if layer == 0 {
        if matches!(style.biome, Biome::Meadow | Biome::Coast | Biome::Tundra) {
            meadow(data, seed, gain);
        }
        return;
    }
    for y in 0..SIZE {
        for x in 0..SIZE {
            let coarse = noise(x, y, 32, seed ^ 175);
            let fine = rand(x as i32, y as i32, seed ^ 742);
            let patch = noise(x, y, 8, seed ^ 112);
            let band = (y as f32 * 24. + x as f32 * 7.) * (std::f32::consts::TAU / SIZE as f32)
                + coarse * 2.1
                + patch * 0.65;
            let value = match layer {
                1 if matches!(style.biome, Biome::Coast | Biome::Badlands) => {
                    let wave = band.sin();
                    6. * wave + 4. * (2. * band + 0.7).sin() + fine * 4.
                }
                1 => {
                    let u = x as f32 * 4. + 7. * coarse + 2. * patch;
                    let v = y as f32 * 4. + 4. * patch + fine;
                    let line = fissures(u, v, seed);
                    let breaks = (0.43 + coarse + 0.32 * patch).clamp(0., 1.);
                    (5. - 26. * (1. - line * 5.).max(0.)) * breaks
                }
                2 => {
                    let seam = band.sin().abs();
                    let layer = 1. - (seam * 5.).min(1.);
                    (0.55 + coarse * 0.53) * (4. - 17. * layer + 4. * fine)
                }
                _ => {
                    // Wind crust with sparse, stable crystals.
                    let ridge = (band * 2. + patch).sin();
                    2.2 * ridge
                        + if fine > 0.958 {
                            15. * (0.83 + 0.5 * coarse)
                        } else {
                            0.
                        }
                }
            };
            paint(data, x as i32, y as i32, [value; 3], gain);
        }
    }
}

#[cfg(all(test, tests_render_a_r))]
#[test]
fn fine_detail_wraps_and_cannot_change_the_control_channels() {
    let mut a = vec![117u8; (SIZE * SIZE * 4) as usize];
    paint(&mut a, -1, SIZE as i32, [2., 3., 4.], 1.);
    assert_eq!(
        &a[(4 * SIZE - 4) as usize..(4 * SIZE) as usize],
        &[119, 120, 121, 117]
    );
    let mut b = a.clone();
    let mut s = Surface {
        relief: 0,
        ..Default::default()
    };
    enrich(&mut a, &s, 0, 0);
    assert_eq!(a, b);
    s.relief = 75;
    enrich(&mut a, &s, 0, 124);
    assert_ne!(a, b);
    enrich(&mut b, &s, 0, 124);
    assert_eq!(a, b);
    assert!(a.chunks_exact(4).all(|p| p[3] == 117));
}
