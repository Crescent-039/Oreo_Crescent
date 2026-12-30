//! Four terrain horizon sectors spanning the map's solar arc. Bake once
//! into the physical control grid; view position, weather and time of day
//! are deliberately excluded. Cell width is sqrt(2)*30 world pixels, one
//! half-level corresponds to 7.5/cos(30) pixels of true elevation.
use super::{ResolvedTerrainGrid, centre_step};

const EMPTY: i16 = i16::MIN;
pub(in super::super) fn prepare(terrain: &ResolvedTerrainGrid, strength: u8) -> Option<Vec<u8>> {
    if strength == 0 {
        return None;
    }
    let w = terrain.width() as usize;
    let mut samples = vec![EMPTY; w * terrain.height() as usize];
    let mut lo = i16::MAX;
    let mut hi = i16::MIN;
    for c in terrain.iter() {
        let (x, y) = (c.rx as usize, c.ry as usize);
        if x >= w || y >= terrain.height() as usize {
            continue;
        }
        let z = 2 * i16::from(c.level as i8) + centre_step(c.slope_type) as i16;
        samples[y * w + x] = z;
        lo = lo.min(z);
        hi = hi.max(z);
    }
    (lo < hi).then(|| bake(&samples, w, strength))
}

fn bake(height: &[i16], w: usize, strength: u8) -> Vec<u8> {
    // Directions are in physical cell coordinates. Sector centres span
    // -67.5, -22.5, 22.5 and 67.5 degrees about the projected Y axis.
    const STEPS: [i32; 11] = [1, 2, 3, 4, 5, 6, 7, 8, 10, 12, 15];
    let h = height.len() / w;
    let rays = STEPS.map(|d| {
        let minor = (d as f32 * 0.41421356).round() as i32;
        let ratio = 0.20412415 / ((d * d + minor * minor) as f32).sqrt();
        (d, minor, ratio)
    });
    let mut pixels = vec![0u8; height.len() * 4];
    for (i, &z) in height.iter().enumerate() {
        if z == EMPTY {
            continue;
        }
        let x = (i % w) as i32;
        let y = (i / w) as i32;
        let mut slopes = [0f32; 4];
        for (d, b, r) in rays {
            for (lane, (px, py)) in [
                (x + b, y - d),
                (x - b, y - d),
                (x - d, y - b),
                (x - d, y + b),
            ]
            .into_iter()
            .enumerate()
            {
                if px < 0 || py < 0 || px >= w as i32 || py >= h as i32 {
                    continue;
                }
                let other = height[py as usize * w + px as usize];
                if other <= z {
                    continue;
                }
                // Half of a level of clearance rejects gently graded
                // ramps and suppresses self-shadow at the crest.
                let slope = (f32::from(other - z) - 0.75) * r;
                slopes[lane] = slopes[lane].max(slope);
            }
        }
        for (lane, rise) in slopes.into_iter().enumerate() {
            // Store a compressive response so far-off ridges retain
            // precision without a second texture lookup in the fragment.
            let gain = rise / (0.54 + rise);
            pixels[4 * i + lane] =
                (255. * gain * f32::from(strength.min(100)) / 100.).round() as u8;
        }
    }
    pixels
}

#[cfg(all(test, tests_render_a_r))]
mod tests {
    use super::*;
    #[test]
    fn ridge_occludes_only_the_correct_lighting_sectors() {
        let mut heights = vec![0; 17 * 17];
        let idx = 8 * 17 + 8;
        let at = 4 * idx;
        for x in 9..=11 {
            heights[4 * 17 + x] = 16;
        }
        let data = bake(&heights, 17, 100);
        assert!(data[at] > 125);
        assert_eq!(&data[at + 1..at + 4], &[0, 0, 0]);
        let reduced = bake(&heights, 17, 50);
        assert!(reduced[at].abs_diff(data[at] / 2) <= 1);
        heights[idx] = 16;
        assert_eq!(&bake(&heights, 17, 100)[at..at + 4], &[0; 4]);
    }
    #[test]
    fn map_edges_do_not_wrap_or_invent_an_ocean_wall() {
        let mut z = vec![-6; 16 * 8];
        z[4 * 16 - 1] = 22;
        z[2 * 16] = EMPTY;
        let data = bake(&z, 16, 100);
        assert_eq!(&data[4 * 4 * 16..4 * 4 * 16 + 4], &[0; 4]);
        assert_eq!(&data[4 * 2 * 16..4 * 2 * 16 + 4], &[0; 4]);
        assert!(bake(&z, 16, 0).iter().all(|&x| x == 0));
    }
}
