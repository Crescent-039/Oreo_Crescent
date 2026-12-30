//! Independent of albedo and of the alpha fields used for weather and coasts.
//! Grain height is in atlas texels. RG is its central difference, B is height,
//! and A measures short-range sky occlusion. Bake once on the repeating plane.
use super::{Biome, SIZE, Surface, hash, noise, rand};

const AREA: usize = (SIZE * SIZE) as usize;

fn index(x: i32, y: i32) -> usize {
    let wrap = |a: i32| a.rem_euclid(SIZE as i32) as usize;
    wrap(y) * SIZE as usize + wrap(x)
}

pub(super) fn enabled(style: &Surface) -> bool {
    style.relief != 0 && style.detail_budget > 30 && style.biome != Biome::Volcanic
}

// Small aggregates have a rounded crown. Larger fragments break along three
// planes, with one asymmetric bevel and a little displaced dirt at the foot.
// Wrap writes as well as reads so a fragment can straddle an atlas corner.
fn scatter(height: &mut [f32], x: i32, y: i32, seed: u32, shard: bool) {
    let (sin, cos) = (rand(x, y, seed) * std::f32::consts::PI).sin_cos();
    let size = rand(x, y, seed ^ 41);
    let radius = if shard {
        3.93 + 1.34 * size
    } else {
        1.68 + 0.64 * size
    };
    let aspect = 1.52 + 0.35 * rand(x, y, seed ^ 257);
    let tilt = rand(x, y, seed ^ 431);
    let top = radius * if shard { 0.20 } else { 0.14 };
    let limit = (1.28 * radius).ceil() as i32;
    for j in -limit..=limit {
        for i in -limit..=limit {
            let u = (i as f32 * cos - j as f32 * sin) / radius;
            let v = (i as f32 * sin + j as f32 * cos) * aspect / radius;
            let distance = if shard {
                u.abs().max(v.abs()).max((u + v * tilt).abs() * 0.81)
            } else {
                (u * u + v * v).sqrt()
            };
            if distance >= 1.28 {
                continue;
            }
            let cap = if shard {
                ((1.0 - distance) * 2.58).clamp(0.0, 1.0 - 0.28 * u + 0.14 * tilt * v)
            } else {
                (1.0 - distance * distance).max(0.0)
            };
            let foot = (1.0 - (distance - 1.0).abs() / 0.28).max(0.0);
            height[index(x + i, y + j)] += top * (cap - foot * 0.16);
        }
    }
}

fn bed(style: &Surface) -> Vec<f32> {
    let seed = hash(u32::from(style.seed) ^ 0xdd58_20a3);
    let mut height = Vec::with_capacity(AREA);
    for y in 0..SIZE {
        for x in 0..SIZE {
            let clod = noise(x, y, 8, seed);
            let grit = noise(x, y, 2, seed ^ 599);
            let pore = rand(x as i32, y as i32, seed ^ 437);
            height.push(clod * 0.21 + grit * 0.16 - (pore - 0.71).max(0.0) * 0.68);
        }
    }
    let fragments = u32::from(style.gravel) * 22;
    for k in 0..(8_600 + fragments) {
        let h = hash(k ^ seed);
        let x = h % SIZE;
        let y = (h >> 16) % SIZE;
        // Clustering leaves broad patches of undisturbed sediment.
        let patch = noise(x, y, 32, seed ^ 79);
        if patch + 0.46 * rand(x as i32, y as i32, seed ^ 131) > -0.26 {
            scatter(&mut height, x as i32, y as i32, h ^ seed, k < fragments);
        }
    }
    for z in &mut height {
        *z = z.clamp(-1.28, 1.28);
    }
    height
}

fn encode(height: &[f32], x: i32, y: i32) -> [u8; 4] {
    let z = height[index(x, y)];
    let mut sky = 0.;
    let mut sample = |dx, dy| {
        let h = height[index(x + dx, y + dy)];
        sky += (h - z).max(0.);
        h
    };
    let dx = sample(1, 0) - sample(-1, 0);
    let dy = sample(0, 1) - sample(0, -1);
    let mut rim = 0.;
    for (i, j) in [(2, 2), (-2, 2), (-2, -2), (2, -2)] {
        rim += (height[index(x + i, y + j)] - z).max(0.);
    }
    let signed = |delta: f32| (128. + delta).round() as u8;
    [
        signed(dx * 80.),
        signed(dy * 80.),
        signed(z * 96.),
        (sky * 111.0 + rim * 46.0).round() as u8,
    ]
}

pub(super) fn bake(style: &Surface) -> Vec<u8> {
    let height = bed(style);
    let mut data = Vec::with_capacity(AREA * 4);
    for y in 0..SIZE as i32 {
        for x in 0..SIZE as i32 {
            data.extend_from_slice(&encode(&height, x, y));
        }
    }
    data
}

#[cfg(all(test, tests_render_a_r))]
mod tests {
    use super::*;

    #[test]
    fn relief_respects_budget_and_keeps_basalt_fissures() {
        let mut style = Surface::default();
        assert!(enabled(&style));
        style.detail_budget = 30;
        assert!(!enabled(&style));
        style.detail_budget = 100;
        style.relief = 0;
        assert!(!enabled(&style));
        style.relief = 100;
        style.biome = Biome::Volcanic;
        assert!(!enabled(&style));
    }

    #[test]
    fn fragment_and_slope_wrap_across_all_four_edges() {
        let mut flat = vec![0.; AREA];
        assert_eq!(encode(&flat, 0, 0), [128, 128, 128, 0]);
        scatter(&mut flat, 0, 0, 51, true);
        assert!(flat[index(-1, -1)] > 0.);
        assert!(flat[index(1, 1)] > 0.);
        let n = SIZE as i32;
        for t in -7..=7 {
            for (x, y) in [(t, -1), (t, 0), (-1, t), (0, t)] {
                assert_eq!(encode(&flat, x, y), encode(&flat, x + n, y - n));
            }
        }
        let left = (flat[index(0, 0)] - flat[index(-2, 0)]) * 80.;
        let above = (flat[index(0, 0)] - flat[index(0, -2)]) * 80.;
        assert_eq!(encode(&flat, n - 1, 0)[0], (128. + left).round() as u8);
        assert_eq!(encode(&flat, 0, n - 1)[1], (128. + above).round() as u8);
        assert!(flat[index(0, 0)] > 0.);
    }

    #[test]
    fn seeded_sediment_is_repeatable_and_mips_lose_their_slope() {
        let mut style = Surface {
            seed: 1742,
            gravel: 18,
            ..Default::default()
        };
        let mut pixels = bake(&style);
        assert_eq!(pixels.len(), AREA * 4);
        assert!(pixels == bake(&style), "the seed must be reproducible");
        let mut high = 0;
        let mut deep = 0;
        for pixel in pixels.chunks_exact(4) {
            high += usize::from(pixel[2] >= 177);
            deep += usize::from(pixel[3] >= 95);
        }
        assert!((AREA / 500..AREA / 12).contains(&high));
        assert!((AREA / 500..AREA / 8).contains(&deep));
        style.seed += 1;
        assert!(pixels != bake(&style), "the seed must change the relief");
        let mut side = SIZE as usize;
        while side > 1 {
            super::super::minify(&mut pixels, side);
            side /= 2;
        }
        for &c in &pixels[..2] {
            assert!(c.abs_diff(128) <= 3);
        }
    }
}
