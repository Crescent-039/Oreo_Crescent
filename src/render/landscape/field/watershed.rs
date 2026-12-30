//! Visual-only catchment approximation. Work in the original cell grid,
//! never in screen space, so rotating the view or scrolling cannot steer a
//! drainage line. No particles, CPU ticks, or writes to the game map.
use super::relief::{elevation, half_levels, sample, signed};
use super::{GROUND, GroundSample, PRESERVE, SEA};

const DIRS: [(i32, i32); 8] = [
    (-1, 0),
    (0, -1),
    (1, 0),
    (0, 1),
    (-1, -1),
    (-1, 1),
    (1, -1),
    (1, 1),
];

fn offset(w: usize, n: usize, i: usize, dx: i32, dy: i32) -> Option<usize> {
    let x = (i % w).checked_add_signed(dx as isize)?;
    let y = (i / w).checked_add_signed(dy as isize)?;
    (x < w && y < n / w).then_some(y * w + x)
}

fn runoff(cells: &[GroundSample], w: usize) -> Vec<f32> {
    // Quantized half-levels form a DAG. A strict drop and weighted fan-out
    // avoid tie-breaking streaks. Flats retain water rather than feeding it
    // sideways across the entire map. Water and protected art are sinks.
    // Signed level -128..127 plus a ramp rise of 0..2 half-levels.
    let mut order = vec![Vec::new(); 513];
    let mut water = vec![0.0_f32; cells.len()];
    for (i, c) in cells.iter().enumerate() {
        if !matches!(c.kind, SEA | PRESERVE) {
            let level = (half_levels(*c) + 256).clamp(0, 512);
            order[level as usize].push(i as u32);
        }
    }
    for i in order.iter().rev().flatten().copied() {
        let i = i as usize;
        let z = elevation(cells[i]);
        let mut total = 0.;
        let mut flow = [(i, 0.); 8];
        for (k, (dx, dy)) in DIRS.into_iter().enumerate() {
            let Some(j) = offset(w, cells.len(), i, dx, dy) else {
                continue;
            };
            if cells[j].kind == PRESERVE {
                continue;
            }
            let drop = z - elevation(cells[j]);
            if drop > 0. {
                let weight = drop * drop * if k < 4 { 1. } else { 0.5 };
                flow[k] = (j, weight);
                total += weight;
            }
        }
        if total > 0. {
            let share = (1. + 0.92 * water[i]) / total;
            for (j, weight) in flow {
                if weight > 0. {
                    water[j] += share * weight;
                }
            }
        }
    }
    water
}

fn gate_lanes(cells: &[GroundSample], w: usize) -> Vec<u8> {
    let mut access = vec![0; cells.len()];
    for (i, c) in cells.iter().enumerate() {
        if c.slope == 0 || c.kind != GROUND || c.cap {
            continue;
        }
        // Only slopes next to an actual theater ramp cap count; contour
        // slopes on the open plain should not be turned into roads.
        if !DIRS
            .iter()
            .any(|&(dx, dy)| sample(cells, w, i, dx, dy).cap)
        {
            continue;
        }
        for dy in -2i32..=2 {
            for dx in -2i32..=2 {
                let Some(j) = offset(w, cells.len(), i, dx, dy) else {
                    continue;
                };
                let weight = match dx * dx + dy * dy {
                    0 => 255,
                    1 => 166,
                    2 => 104,
                    4 => 66,
                    5 => 36,
                    _ => 0,
                };
                access[j] = access[j].max(weight);
            }
        }
    }
    access
}

pub(super) fn append(data: &mut Vec<u8>, cells: &[GroundSample], w: usize) {
    let water = runoff(cells, w);
    let lanes = gate_lanes(cells, w);
    for (i, &c) in cells.iter().enumerate() {
        if matches!(c.kind, PRESERVE | SEA) {
            data.extend_from_slice(&[0, 0, 128, 0]);
            continue;
        }
        let z = elevation(c);
        let mut prominence = 0.;
        let mut basin = 0.;
        for (dx, dy) in DIRS {
            let h = |d| elevation(sample(cells, w, i, d * dx, d * dy)) - z;
            let near = h(6);
            let mid = h(14);
            let far = h(26);
            prominence -= 0.54 * near + 0.32 * mid + 0.14 * far;
            basin += (0.86 * near).max(mid).max(far * 0.75).clamp(0., 4.);
        }
        let catchment = water[i] / (water[i] + 2.6);
        data.extend_from_slice(&[
            lanes[i],
            (catchment * 255.).round() as u8,
            signed(prominence / 32.),
            (basin * (255. / 32.)).round() as u8,
        ]);
    }
}

#[cfg(all(test, tests_render_a_r))]
mod tests {
    use super::*;

    #[test]
    fn a_valley_collects_flow_without_wrap_or_slope_roads() {
        let w = 17usize;
        let mut c = vec![
            GroundSample {
                kind: GROUND,
                ..Default::default()
            };
            w * w
        ];
        for (i, p) in c.iter_mut().enumerate() {
            p.height = (i % w).abs_diff(8) as i16;
            p.slope = 102;
        }
        let a = runoff(&c, w);
        assert!(a[8 * w + 8] > 9. && a[8 * w + 4] < a[8 * w + 7]);
        assert_eq!(a[8 * w], 0.);
        assert!(gate_lanes(&c, w).iter().all(|&k| k == 0));
        c[8 * w].cap = true;
        let g = gate_lanes(&c, w);
        assert_eq!(g[8 * w + 1], 255);
        assert_eq!(g[8 * w - 1], 0);
        assert_eq!(g[8 * w + 4], 0);
        let mut p = Vec::new();
        append(&mut p, &c, w);
        let k = 4 * (8 * w + 8);
        assert!(p[k + 1] > 170 && p[k + 2] < 128 && p[k + 3] > 120);
    }

    #[test]
    fn mirrored_ramps_receive_upstream_water_before_passing_it_on() {
        for height in [-128, 0, 127] {
            let channel = |slopes: [u8; 3]| {
                let cells = slopes.map(|slope| GroundSample {
                    kind: GROUND,
                    slope,
                    height,
                    ..Default::default()
                });
                let mut data = Vec::new();
                append(&mut data, &cells, 3);
                [data[1], data[5], data[9]]
            };
            assert_eq!(channel([0, 1, 10]), [108, 71, 0]);
            assert_eq!(channel([9, 3, 0]), [0, 71, 108]);
        }
    }

    #[test]
    fn a_flat_reservation_adds_no_water_or_rim() {
        let mut c = vec![
            GroundSample {
                kind: GROUND,
                ..Default::default()
            };
            16 * 16
        ];
        c[128] = GroundSample {
            height: 9,
            ..Default::default()
        };
        let mut p = Vec::new();
        append(&mut p, &c, 16);
        assert!(p.chunks_exact(4).all(|s| s == [0, 0, 128, 0]));
    }
}
