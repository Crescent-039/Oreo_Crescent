//! Select a sparse set of overflowing ledges in map space. The footprint
//! includes the upper feeder, the full vertical drop and the receiving fan.
//! A camera shift therefore never restarts an eruption at the screen edge.
use super::{GROUND, GroundSample, ROCK};

fn rank(x: usize, y: usize, seed: u16) -> u32 {
    let k = (x as u32).wrapping_mul(0x85eb_ca6b)
        ^ (y as u32).wrapping_mul(0x9e37_79b9)
        ^ u32::from(seed).wrapping_mul(0x7feb_352d);
    let k = (k ^ (k >> 17)).wrapping_mul(0x846c_a68b);
    k ^ (k >> 16)
}

fn channel(c: GroundSample) -> bool {
    matches!(c.kind, GROUND | ROCK) && !c.ramp_cap
}

pub(super) fn append(data: &mut Vec<u8>, cells: &[GroundSample], w: usize, seed: u16) {
    let mut candidates = Vec::new();
    let rows = cells.len() / w;
    for (i, &a) in cells.iter().enumerate() {
        let (x, y) = (i % w, i / w);
        if x < 2 || y < 2 || x + 3 >= w || y + 3 >= rows || !channel(a) || a.slope != 0 {
            continue;
        }
        let b = cells[i + w + 1];
        if !channel(b)
            || b.slope != 0
            || (b.kind != ROCK && a.kind != ROCK)
            || !(3..=14).contains(&(a.height - b.height))
        {
            continue;
        }
        if (y - 1..=y + 2).all(|r| {
            cells[r * w + x - 1..=r * w + x + 2]
                .iter()
                .all(|&c| channel(c))
        }) {
            candidates.push((rank(x, y, seed), i));
        }
    }
    // Neighbour suppression avoids regular spacing and keeps the two
    // coordinate systems of adjacent falls from meeting mid-stream.
    candidates.sort_unstable();
    let start = data.len();
    data.resize(start + cells.len() * 4, 0);
    let out = &mut data[start..];
    let mut occupied = vec![false; cells.len()];
    for (key, i) in candidates {
        if occupied[i] {
            continue;
        }
        let x = i % w;
        let y = i / w;
        let radius = 8 + (key % 4) as usize;
        for j in y.saturating_sub(radius)..=(y + radius).min(rows - 1) {
            occupied[j * w + x.saturating_sub(radius)..=j * w + (x + radius).min(w - 1)].fill(true);
        }
        let top = -0.5 * cells[i].height as f32;
        let span = 1. + 0.5 * (cells[i].height - cells[i + w + 1].height) as f32;
        let phase = ((key >> 8) & 255) as f32 / 255.;
        let first = (top.floor() as i32 - 6).max(-(x.min(y) as i32) - 3);
        let last = (top + span).ceil() as i32 + 7;
        for dy in first..=last {
            let Some(v) = y.checked_add_signed(dy as isize).filter(|&v| v < rows) else {
                continue;
            };
            for dx in dy - 4..=dy + 4 {
                let Some(u) = x.checked_add_signed(dx as isize).filter(|&u| u < w) else {
                    continue;
                };
                // In this projected plane both coordinate units are 30px.
                let across = (dx - dy) as f32;
                let down = (dx + dy) as f32 * 0.5 - top;
                let t = down / span;
                let taper = (3.75 - across.abs())
                    .min((t + 0.91) * 2.07)
                    .min((2.34 - t) * 1.6)
                    .clamp(0., 1.);
                let j = (v * w + u) * 4;
                let alpha = (255. * taper).round() as u8;
                if alpha <= out[j + 3] {
                    continue;
                }
                let encode = |a: f32| (a.clamp(0., 1.) * f32::from(alpha)).round() as u8;
                out[j..j + 4].copy_from_slice(&[
                    encode(0.5 + across / 8.),
                    encode(0.25 + t * 0.25),
                    encode(phase),
                    alpha,
                ]);
            }
        }
    }
}

#[cfg(all(test, tests_render_a_r))]
mod tests {
    use super::*;
    #[test]
    fn outlets_cover_the_whole_drop_without_flooding_access_lanes() {
        let w = 48;
        let mut field = (0..w * w)
            .map(|i| GroundSample {
                kind: if i % w == 22 { ROCK } else { GROUND },
                height: if i % w <= 22 { 4 } else { 0 },
                ..Default::default()
            })
            .collect::<Vec<_>>();
        let paint = |field: &[GroundSample], seed| {
            let mut pixels = vec![];
            append(&mut pixels, field, w, seed);
            pixels
        };
        let pixels = paint(&field, 42);
        assert_eq!(pixels, paint(&field, 42));
        assert_ne!(pixels, paint(&field, 23));
        let channel = |x: usize, y: usize| &pixels[(y * w + x) * 4..(y * w + x + 1) * 4];
        let y = (3..w - 3)
            .find(|y| channel(22, *y)[0] == 128 && channel(22, *y)[3] == 255)
            .unwrap();
        assert!(channel(20, y - 2)[1].abs_diff(64) < 2);
        assert!(channel(23, y + 1)[1].abs_diff(128) < 2);
        for row in field.chunks_mut(w) {
            row[22].ramp_cap = true;
        }
        assert!(paint(&field, 42).iter().all(|v| *v == 0));
    }
}
