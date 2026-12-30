//! Map-sized controls, generated once per terrain load. Coordinates are in
//! game cells until projection. This data describes light and material only.
use super::{GroundSample, PRESERVE, ROCK, SEA};

pub(super) fn half_levels(c: GroundSample) -> i32 {
    2 * i32::from(c.height) + super::centre_step(c.slope)
}

pub(super) fn elevation(c: GroundSample) -> f32 {
    half_levels(c) as f32 * 0.5
}

pub(super) fn sample(cells: &[GroundSample], w: usize, i: usize, dx: i32, dy: i32) -> GroundSample {
    let x = (i % w) as i32 + dx;
    let y = (i / w) as i32 + dy;
    if x < 0 || x >= w as i32 || y < 0 || y >= (cells.len() / w) as i32 {
        return cells[i];
    }
    let c = cells[y as usize * w + x as usize];
    if c.kind == PRESERVE { cells[i] } else { c }
}

pub(super) fn signed(x: f32) -> u8 {
    (128.0 + x.clamp(-1.0, 1.0) * 127.0).round() as u8
}

pub(super) fn append_relief(data: &mut Vec<u8>, cells: &[GroundSample], w: usize) {
    data.reserve(12 * cells.len());
    for (i, &c) in cells.iter().enumerate() {
        if matches!(c.kind, PRESERVE | SEA) {
            data.extend_from_slice(&[128, 128, 128, 0]);
            continue;
        }
        let z = elevation(c);
        let h = |x, y| elevation(sample(cells, w, i, x, y)) - z;
        let mut dx = 0.;
        let mut dy = 0.;
        let mut ridge = 0.;
        let mut shade = 0.0_f32;
        // The quantized height is part of the game's rules. Estimate the
        // visual normal on three supports, never change a ramp or its Z.
        for (n, k) in [(1, 0.43), (2, 0.37), (4, 0.20)] {
            let (l, r, t, b) = (h(-n, 0), h(n, 0), h(0, -n), h(0, n));
            let inv = k / (2 * n) as f32;
            dx += (r - l) * inv;
            dy += (b - t) * inv;
            ridge -= (r + l + b + t) * inv * 0.82;
            let rise = l.max(r).max(t).max(b);
            shade = shade.max((rise / (n as f32) - 0.15) * 0.11);
        }
        // The shadow fan opens towards the sun. Two neighbouring probes
        // keep the umbra soft at breaks in a cliff and along the water.
        for n in [1, 2, 3, 4, 5, 7, 9, 12] {
            let j = -(n + 2) / 5;
            let light = h(-n, j) * 0.54 + h(-n, j - 1) * 0.23 + h(-n, j + 1) * 0.23;
            let penumbra = (light - 0.53 * n as f32) / (1.28 + n as f32 * 0.19);
            shade = shade.max(penumbra);
        }
        data.extend_from_slice(&[
            signed(dx * 0.82),
            signed(dy * 0.82),
            signed(ridge),
            (shade * 255.).round() as u8,
        ]);
    }
}

/// Rasterize each drop along the viewing ray. The signed distance to the
/// centre of the wall is continuous past the crest and foot, even on cells
/// drawn by a separate TMP. The fourth channel measures profile confidence.
/// Outcrops are restricted to real rock steps. Smooth slopes, piers and
/// successive steps of a ramp cannot become vertical cliffs.
pub(super) fn append_faces(data: &mut Vec<u8>, cells: &[GroundSample], w: usize) {
    let start = data.len();
    data.resize(start + cells.len() * 4, 0);
    let out = &mut data[start..];
    let rows = cells.len() / w;
    for (i, &a) in cells.iter().enumerate() {
        let x = i % w;
        let y = i / w;
        if x + 1 >= w || y + 1 >= rows || matches!(a.kind, PRESERVE | SEA) {
            continue;
        }
        let b = cells[i + w + 1];
        if (a.kind != ROCK && b.kind != ROCK) || matches!(b.kind, PRESERVE | SEA) {
            continue;
        }
        let za = elevation(a);
        let zb = elevation(b);
        let drop = za - zb;
        if drop < 2.5 || a.slope != 0 || b.slope != 0 {
            continue;
        }
        let across = elevation(sample(cells, w, i, 0, 1)) - elevation(sample(cells, w, i, 1, 0));
        let side = signed(across / drop);
        let top = -za * 0.5;
        let foot = 1. - zb * 0.5;
        let mid = 0.5 * (top + foot);
        let first = ((top - 3.).floor() as i32).max(-(x.min(y) as i32));
        let last = ((foot + 4.).ceil() as i32).min((w - x - 1).min(rows - y - 1) as i32);
        for k in first..=last {
            let p = k as f32;
            let offset = ((i as i32 + k * (w + 1) as i32) as usize) * 4;
            let confidence = (1.0 - (top - p).max((p - foot) * 0.75).max(0.) / 3.).clamp(0., 1.);
            let mask = (confidence * 255.).round() as u8;
            if mask == 0 || mask < out[offset + 3] {
                continue;
            }
            // Premultiply by confidence, including the two biased signed
            // channels. Absent neighbours cannot rotate a corner or move a lip.
            let encode = |v: u8| ((u16::from(v) * u16::from(mask) + 127) / 255) as u8;
            out[offset..offset + 4].copy_from_slice(&[
                encode(signed((p - mid) / 8.0)),
                encode(((foot - top) * 16.).round() as u8),
                encode(side),
                mask,
            ]);
        }
    }
}

#[cfg(all(test, tests_render_a_r))]
mod tests {
    use super::super::GROUND;
    use super::*;
    fn ledge() -> Vec<GroundSample> {
        (0..24 * 24)
            .map(|i| {
                let x = i % 24;
                GroundSample {
                    kind: if x == 12 { ROCK } else { GROUND },
                    height: if x <= 12 { 4 } else { 0 },
                    mapped: true,
                    ..Default::default()
                }
            })
            .collect()
    }
    #[test]
    fn cliff_spans_both_tmps_and_casts_shadow_down_sun() {
        let cells = ledge();
        let mut p = Vec::new();
        append_faces(&mut p, &cells, 24);
        let at = |x: usize| &p[4 * (x + 24 * 10)..4 * (x + 24 * 10) + 4];
        assert_eq!(at(1), [0; 4]);
        assert_eq!(at(18), [0; 4]);
        for i in 10..=13 {
            assert_eq!(&at(i)[1..], &[48, 255, 255]);
            assert!(at(i)[0] < at(i + 1)[0] || i == 13);
        }
        assert!(at(14)[3] > at(16)[3]);
        let mut shade = Vec::new();
        append_relief(&mut shade, &cells, 24);
        assert!(shade[4 * (14 + 24 * 10) + 3] > 210);
        assert_eq!(shade[4 * (7 + 24 * 10) + 3], 0);
    }
    #[test]
    fn preserves_slopes_and_void_without_row_wrap() {
        for k in [GROUND, PRESERVE, SEA, ROCK] {
            let mut cells = ledge();
            for c in &mut cells {
                if c.kind == ROCK {
                    c.kind = k;
                    c.slope = if k == ROCK { 102 } else { 0 };
                }
            }
            let mut p = Vec::new();
            append_faces(&mut p, &cells, 24);
            assert!(p.iter().all(|&x| x == 0));
        }
        let mut cells = ledge();
        cells.fill(GroundSample {
            kind: GROUND,
            height: 4,
            ..Default::default()
        });
        for r in cells.chunks_mut(24) {
            r[0].height = 0;
            r[23].kind = ROCK;
        }
        let mut p = Vec::new();
        append_faces(&mut p, &cells, 24);
        assert!(p.iter().all(|&x| x == 0));
    }
}
