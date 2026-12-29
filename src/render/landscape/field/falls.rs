//! Bind an authored transverse line to a real receiving pool. Orient the
//! lip towards the viewer (+x or +y), starting at the first open-water
//! cell. Reversing the endpoints does not reverse gravity.
use super::*;
use crate::map::landscape::{Feature, Surface};

#[derive(Clone, Copy)]
struct Lane {
    index: usize,
    level: i16,
    rise: f32,
    upstream: usize,
    downstream: usize,
}

fn sounding(cells: &[GroundSample], w: usize, x: i32, y: i32, vertical: bool) -> Option<Lane> {
    let at = |d: i32| {
        let (x, y) = if vertical { (x + d, y) } else { (x, y + d) };
        (x >= 0 && y >= 0 && (x as usize) < w && (y as usize) < cells.len() / w)
            .then(|| y as usize * w + x as usize)
    };
    let index = at(0)?;
    let level = cells[index].height;
    let mut downstream = 0;
    for step in 0..8 {
        let Some(i) = at(step) else { break };
        let c = cells[i];
        if c.kind != SEA || !c.mapped || c.bridge || c.blocked || c.height != level {
            break;
        }
        downstream += 1;
    }
    if downstream < 2 {
        return None;
    }
    let mut upstream = 0;
    let mut rise = 0f32;
    for step in 1..=9 {
        let Some(i) = at(-step) else { break };
        let c = cells[i];
        // A walkable sand LAT can be an authored dirt lane. Its ground
        // classification alone would let a spring grow through the road.
        if !c.mapped
            || !matches!(c.kind, SHORE | GROUND | ROCK)
            || (c.kind == GROUND && c.vegetation == 0)
            || c.cap
            || c.bridge
            || c.blocked
        {
            break;
        }
        upstream += 1;
        rise = rise.max(f32::from(c.height - level) + 0.5 * centre_step(c.slope) as f32);
    }
    (upstream >= 3).then_some(Lane {
        index,
        level,
        rise,
        upstream,
        downstream,
    })
}

/// Match the first continuous, level toe of an actual cliff. Only the
/// unbroken flat bank between it and the pool can carry ground-level runoff.
/// Else the original hillside spring still applies.
fn recessed_ledge(
    cells: &[GroundSample],
    lanes: &[Lane],
    stride: usize,
    level: i16,
) -> Option<(f32, f32, f32)> {
    let reach = lanes.iter().map(|lane| lane.upstream).min()?;
    for toe in 2..reach.saturating_sub(1) {
        let here = |lane: &Lane, d: usize| cells[lane.index - d * stride];
        let rise = here(lanes.first()?, toe + 1).height - level;
        if !(3..=6).contains(&rise) {
            continue;
        }
        let base = |c: GroundSample| c.height == level && c.slope == 0;
        let ledge = |c: GroundSample| c.kind == ROCK && c.height == level + rise && c.slope == 0;
        if !lanes.iter().all(|l| {
            (1..=toe).all(|d| base(here(l, d)))
                && here(l, toe).kind == ROCK
                && ledge(here(l, toe + 1))
                && ledge(here(l, toe + 2))
        }) {
            continue;
        }
        let setback = toe as f32 - 0.49;
        let mut back = toe + 2;
        while back < reach && lanes.iter().all(|l| ledge(here(l, back + 1))) {
            back += 1;
        }
        let head = (back as f32 - setback + 0.38).min(1.98 + f32::from(rise) * 0.62);
        return Some((setback, f32::from(rise), head));
    }
    None
}

/// Determine one continuous sheet per mark. Never bridge a road, a deck,
/// an island or two distinct water levels. The attributes match vs_falls:
/// centre xy, half width, axis, pool level, drop, source and tail lengths, toe setback.
pub(super) fn prepare(
    data: &mut [u8],
    cells: &mut [GroundSample],
    w: usize,
    style: &Surface,
) -> Vec<Ledge> {
    let mut ledges = Vec::new();
    let mut springs = Vec::new();
    for line in style.scenery.iter().filter(|v| v.kind == Feature::Falls) {
        let vertical = line.from[0] == line.to[0];
        let mut best: Vec<Lane> = Vec::new();
        let mut span: Vec<Lane> = Vec::new();
        // A stock transition tile can span two or three shore cells.
        // Allow the artist to mark either edge, but never open water.
        for step in [0, 1, -1, 2, -2, 3, -3] {
            span.clear();
            for [x, y] in line.cells() {
                let (x, y) = (i32::from(x), i32::from(y));
                let (x, y) = if vertical {
                    (x + step, y)
                } else {
                    (x, y + step)
                };
                let Some(sample) = sounding(cells, w, x, y, vertical) else {
                    span.clear();
                    continue;
                };
                if span.last().is_some_and(|prev| prev.level != sample.level) {
                    span.clear();
                }
                span.push(sample);
                if span.len() > best.len() {
                    best.clone_from(&span);
                }
            }
        }
        if best.len() < 2 {
            continue;
        }
        let first = best[0];
        let height = best.iter().map(|c| c.rise).sum::<f32>() / best.len() as f32;
        let half = best.len() as f32 * 0.5;
        // A low bank gets a rock spring. On a hillside the measured head
        // determines the acceleration, spray height and spread of the pool.
        let drop = height.clamp(1.65 + 0.30 * half.min(3.5), 6.);
        let clear = best.iter().map(|c| c.upstream).min().unwrap_or(3) as f32;
        let tail = best.iter().map(|c| c.downstream).min().unwrap_or(2) as f32;
        let stride = if vertical { 1 } else { w };
        let (setback, drop, head) = recessed_ledge(cells, &best, stride, first.level).unwrap_or((
            0.,
            drop,
            (1.98 + drop * 0.62).min(clear),
        ));
        let x = (first.index % w) as f32 + if vertical { 0.5 } else { half };
        let y = (first.index / w) as f32 + if vertical { half } else { 0.5 };
        let axis = if vertical { 1. } else { 0. };
        ledges.push([
            x,
            y,
            half,
            axis,
            f32::from(first.level),
            drop,
            head,
            tail,
            setback,
        ]);
        for lane in best {
            data[lane.index * 4 + 3] = SEA | ((10 + u8::from(vertical)) << 3);
            for d in 1..=((head + setback).ceil().min(clear) as usize) {
                springs.push(lane.index - d * stride);
            }
        }
        log::info!(
            "Landscape falls at {x},{y}, half width {half}, drop {drop:.2}, tail {tail}, setback {setback:.2}"
        );
    }
    // One spring must never invalidate a later sounding. Keep the original
    // planting exclusions for the forest percentile, then resolve the raised
    // silhouette separately on the final habitat plane.
    for i in springs {
        cells[i].blocked = true;
    }
    ledges
}

// Match the two lanes of geo_grain used by planted() in canopy.wgsl.
// Recover the foot in map axes, including the 29/14 pixel subcell jitter.
// Using the cell centre would cut a full extra row of trees at both sides.
fn root_offset(x: u32, y: u32, seed: u16) -> [f32; 2] {
    let sample = |a: u32, b: u32, first: bool| {
        let u = a.wrapping_mul(202_159);
        let v = b.wrapping_mul(369_211);
        let w = a.wrapping_mul(788_053);
        let (lane, gain) = if first {
            (u, 2_246_822_519)
        } else {
            (v, 3_266_489_917)
        };
        let hash = (u ^ v ^ w ^ (lane >> 13)).wrapping_mul(gain);
        (hash >> 16) as f32 / 65535.
    };
    let sx = f32::from(seed % 257) / 257.;
    let sy = f32::from(seed / 257) / 256.;
    let k = sample(
        y + 201 + (sy * 141.).round_ties_even() as u32,
        x + 345 + (sx * 141.).round_ties_even() as u32,
        true,
    )
    .min(0.99999);
    let n = sample(
        x + (sx * 300.).round_ties_even() as u32,
        y + (sy * 300.).round_ties_even() as u32,
        false,
    );
    let col = (k - n) * (29. / 60.);
    let row = (k + n - 1.) * (14. / 30.);
    [row + col, row - col]
}

// Intersect a projected foot with the feeder, free fall and near rock face
// of vs_falls. An elevation step shifts both map axes by half a cell. The
// lip can wander by 0.27 cells and rise by 0.13 levels. Keep that allowance
// local to the crest, not around the entire stream or the downstream mist.
fn covers(d: f32, q: f32, half: f32, drop: f32, head: f32) -> bool {
    const LIP: f32 = -1.21;
    const TOE: f32 = 0.10;
    const EDGE: f32 = 1.12;
    let source = -head - 0.54 * drop;
    let crest = LIP - 0.5 * drop;
    if d < source - 0.18 || d > TOE + 0.18 {
        return false;
    }
    let rear = EDGE + 0.46 * half;
    let flare = 0.54 * half;
    let along = ((d - source) / (crest - source - 0.335)).clamp(0., 1.);
    // Invert d = crest + (toe - lip) * t + drop * t² / 2.
    let run = TOE - LIP;
    let t = (((run * run + 2. * drop * (d - crest).max(0.)).sqrt() - run) / drop).min(1.);
    let shift = drop * (0.54 - 0.04 * along) * (1. - t * t);
    let pad = 0.18 + 0.22 * along * (1. - t);
    let radius = rear + flare * along;
    if (q + shift).abs() <= radius + pad {
        return true;
    }
    // The visible side joins the tapered top to its unraised footing.
    let length = head + LIP - 0.27;
    let face = if flare > length {
        // On a wide, short spring the rim projects past its own footing.
        (rear + d + head + (flare - length) * along).min(half + EDGE)
    } else {
        rear + flare * ((d + head) / length).clamp(0., 1.) + (d + head).min(0.)
    };
    d <= LIP + 0.27 && q > radius - shift && q <= face + pad
}

/// Cull natural roots after ranking. Leave real objects, water velocity,
/// the receiver height and all distant trees untouched.
pub(super) fn clear_roots(
    cells: &[GroundSample],
    w: usize,
    habitat: &mut [u8],
    ledges: &[Ledge],
    seed: u16,
) {
    if ledges.is_empty() || w == 0 {
        return;
    }
    let (low, high) = cells.iter().fold((i16::MAX, i16::MIN), |(lo, hi), c| {
        (lo.min(c.height), hi.max(c.height))
    });
    for &[cx, cy, half, axis, level, drop, head, _, setback] in ledges {
        let reach = (head + setback).max(half + 1.12) + 0.54 * drop + 1.;
        let back = reach + (level - f32::from(low)).max(0.) * 0.5;
        let front = reach + (f32::from(high) + 0.5 - level).max(0.) * 0.5;
        let window = |c: f32, n: usize| (c - back) as usize..((c + front).ceil() as usize).min(n);
        for y in window(cy, cells.len() / w) {
            for x in window(cx, w) {
                let i = y * w + x;
                let c = cells[i];
                let mask = &mut habitat[4 * i..4 * i + 4];
                let planted = crate::map::landscape::Tree::is_habitat(mask[1]);
                if !(planted || matches!(mask[1], 1 | 3 | 4))
                    || !matches!(c.kind, GROUND | SHORE)
                    || !c.mapped
                    || c.blocked
                    || c.bridge
                    || c.slope > 4
                {
                    continue;
                }
                let z = f32::from(c.height) - level + 0.5 * centre_step(c.slope) as f32;
                let [jx, jy] = if planted {
                    [0., 0.]
                } else {
                    root_offset(x as u32, y as u32, seed)
                };
                let u = x as f32 + 0.5 + jx - cx - 0.5 * z;
                let v = y as f32 + 0.5 + jy - cy - 0.5 * z;
                let (d, q) = if axis > 0. { (u, v) } else { (v, u) };
                if covers(d + setback, q, half, drop, head) {
                    if mask[1] == 4 {
                        mask[2..].fill(128); // inland species data, never a water current
                    }
                    mask[..2].fill(0);
                }
            }
        }
    }
}

#[cfg(all(test, tests_render_a_r))]
mod tests {
    use super::*;
    use crate::map::landscape::Scenery;

    fn slope(vertical: bool) -> Vec<GroundSample> {
        (0..22 * 22)
            .map(|i| {
                let d = if vertical { i % 22 } else { i / 22 };
                GroundSample {
                    mapped: true,
                    kind: match d {
                        0..8 => GROUND,
                        8..10 => SHORE,
                        _ => SEA,
                    },
                    vegetation: 130,
                    height: 2 + (7i16 - d as i16).clamp(0, 5),
                    ..Default::default()
                }
            })
            .collect()
    }

    fn prepare_one(cells: &mut [GroundSample], from: [u16; 2], to: [u16; 2]) -> Vec<Ledge> {
        let style = Surface {
            scenery: vec![Scenery {
                kind: Feature::Falls,
                from,
                to,
            }],
            ..Default::default()
        };
        let mut data: Vec<u8> = cells.iter().flat_map(|v| [0, 0, 0, v.kind]).collect();
        let ledges = prepare(&mut data, cells, 22, &style);
        for (c, t) in cells.iter().zip(data.chunks_exact(4)) {
            assert_eq!(t[3] & 7, c.kind);
            if t[3] >> 3 != 0 {
                assert_eq!(c.kind, SEA);
                assert!(!c.blocked && !c.bridge);
            }
        }
        ledges
    }

    #[test]
    fn falls_snap_to_the_pool_and_follow_the_high_bank() {
        let mut cells = slope(false);
        let a = prepare_one(&mut cells, [7, 8], [12, 8]);
        assert_eq!(a, prepare_one(&mut slope(false), [12, 10], [7, 10]));
        assert_eq!(a.len(), 1);
        assert_eq!(a[0][..6], [10., 10.5, 3., 0., 2., 5.]);
        assert!(cells[8 * 22 + 8].blocked && !cells[8 * 22 + 6].blocked);
        let b = prepare_one(&mut slope(true), [11, 12], [11, 7]);
        assert_eq!(b[0][..6], [10.5, 10., 3., 1., 2., 5.]);
    }

    #[test]
    fn neighbouring_springs_resolve_before_any_planting_exclusion() {
        let run = |xs: [u16; 2]| {
            let style = Surface {
                scenery: xs
                    .map(|x| Scenery {
                        kind: Feature::Falls,
                        from: [x, 10],
                        to: [x + 3, 10],
                    })
                    .to_vec(),
                ..Default::default()
            };
            let mut cells = slope(false);
            let mut data = vec![0; cells.len() * 4];
            let mut sites = prepare(&mut data, &mut cells, 22, &style);
            sites.sort_by(|a, b| a[0].total_cmp(&b[0]));
            assert_eq!(sites.len(), 2);
            assert!(sites.iter().all(|s| s[2] == 2.));
            let blocked: Vec<_> = cells.iter().map(|c| c.blocked).collect();
            (sites, blocked, data)
        };
        assert_eq!(run([7, 9]), run([9, 7]));
    }

    #[test]
    fn mistwater_projected_roots_clear_both_axes_but_leave_the_neighbours() {
        // Daytime views of the falls, mill and ford, with the authored seed.
        // These are physical root cells, not points in the projected atlas.
        let sites = [
            [156.5, 206.5, 3.5, 1., 0., 4.79, 4.95, 8., 0.],
            [386.5, 449.5, 2.5, 1., 0., 5.40, 5.33, 8., 0.],
            [219., 425.5, 2., 0., 0., 4.25, 4.62, 8., 0.],
        ];
        let w = 400;
        let mut cells = vec![GroundSample::default(); w * 460];
        let mut habitat = vec![0; cells.len() * 4];
        let roots = [
            (153, 202, true),
            (383, 446, true),
            (383, 445, true),
            (215, 422, true),
            (216, 422, true),
            (153, 211, false),
            (383, 453, false),
            (222, 422, false),
        ];
        for (x, y, _) in roots {
            let i = y * w + x;
            cells[i].mapped = true;
            cells[i].kind = GROUND;
            habitat[4 * i..4 * i + 4].copy_from_slice(&[225, 4, 175, 89]);
        }
        let [dx, dy] = root_offset(153, 202, 1742);
        assert!((30. * (dx - dy) + 3.145).abs() < 0.01);
        assert!((15. * (dx + dy) - 1.318).abs() < 0.01);
        clear_roots(&cells, w, &mut habitat, &sites, 1742);
        for (x, y, clear) in roots {
            let i = 4 * (y * w + x);
            let kept = [225, 4, 175, 89];
            let expected = if clear { [0, 0, 128, 128] } else { kept };
            assert_eq!(habitat[i..i + 4], expected, "root at {x},{y}");
        }
    }

    #[test]
    fn raised_and_lowered_roots_share_a_silhouette_without_changing_currents() {
        let w = 48;
        let mut cells = vec![GroundSample::default(); w * w];
        let mut habitat = vec![0; cells.len() * 4];
        let sites = [[30.5, 30.5, 1.5, 1., 0., 2.1, 3.28, 6., 0.]];
        for (x, y, level) in [(28, 30, 0), (40, 42, 24), (16, 18, -24)] {
            let i = y * w + x;
            cells[i].kind = SHORE;
            cells[i].mapped = true;
            cells[i].height = level;
            habitat[4 * i..4 * i + 4].copy_from_slice(&[174, 1, 93, 142]);
        }
        let pool = 30 * w + 30;
        cells[pool].kind = SEA;
        cells[pool].mapped = true;
        habitat[4 * pool..4 * pool + 4].copy_from_slice(&[181, 0, 245, 98]);
        clear_roots(&cells, w, &mut habitat, &sites, 1742);
        for (x, y) in [(28, 30), (40, 42), (16, 18)] {
            let i = y * w + x;
            assert_eq!(habitat[4 * i..4 * i + 4], [0, 0, 93, 142]);
            assert!(!cells[i].blocked);
        }
        assert_eq!(habitat[4 * pool..4 * pool + 4], [181, 0, 245, 98]);
    }

    #[test]
    fn recessed_rock_moves_the_sheet_but_leaves_the_pool_and_flat_bank_in_place() {
        for vertical in [false, true] {
            let mut map = slope(vertical);
            for (i, c) in map.iter_mut().enumerate() {
                let d = if vertical { i % 22 } else { i / 22 };
                c.height = if (5..=6).contains(&d) { 6 } else { 2 };
                if (5..=7).contains(&d) {
                    c.kind = ROCK;
                    c.rough = 255;
                }
            }
            let (start, end) = if vertical {
                ([10, 7], [10, 12])
            } else {
                ([7, 10], [12, 10])
            };
            let sites = prepare_one(&mut map.clone(), start, end);
            assert_eq!(sites.len(), 1);
            assert_eq!(sites, prepare_one(&mut map.clone(), end, start));
            assert_eq!(
                sites[0][..2],
                if vertical { [10.5, 10.] } else { [10., 10.5] }
            );
            assert_eq!(sites[0][2], 3.);
            assert_eq!(sites[0][5], 4.);
            assert!((sites[0][8] - 2.51).abs() < 0.001);
            assert!(sites[0][6] + sites[0][8] < 5.5);
            // One nonflat tile on the approach disqualifies a single
            // planar stream; no invented clearance across a road or ramp.
            map[if vertical { 22 * 10 + 8 } else { 22 * 8 + 10 }].slope = 1;
            assert_eq!(prepare_one(&mut map, start, end)[0][8], 0.);
        }
    }

    #[test]
    fn falls_cannot_jump_a_deck_or_join_two_water_levels() {
        let mut cells = slope(false);
        cells[10 * 22 + 9].bridge = true;
        let spans = prepare_one(&mut cells, [7, 10], [12, 10]);
        assert_eq!(spans[0][..3], [11.5, 10.5, 1.5]);
        let mut cells = slope(false);
        for (i, c) in cells.iter_mut().enumerate() {
            if i % 2 == 1 {
                c.height += 1;
            }
        }
        assert!(prepare_one(&mut cells, [7, 10], [12, 10]).is_empty());
        for c in &mut cells {
            c.kind = SEA;
            c.height = 0;
        }
        for row in [0, 10, 21, 25, 1023] {
            assert!(prepare_one(&mut cells, [8, row], [13, row]).is_empty());
        }
        let mut cells = slope(false);
        for c in &mut cells[9 * 22..10 * 22] {
            c.kind = ROAD;
        }
        let before = cells.iter().filter(|v| v.blocked).count();
        assert!(prepare_one(&mut cells, [7, 10], [12, 10]).is_empty());
        assert_eq!(before, cells.iter().filter(|v| v.blocked).count());

        // The third row inland is a dirt lane directly behind the two
        // shore rows. Leave its whole length free, whichever bank is used.
        for vertical in [true, false] {
            let mut cells = slope(vertical);
            for (i, c) in cells.iter_mut().enumerate() {
                if (if vertical { i % 22 } else { i / 22 }) == 7 {
                    c.vegetation = 0;
                }
            }
            let (a, b) = if vertical {
                ([10, 7], [10, 12])
            } else {
                ([7, 10], [12, 10])
            };
            assert!(prepare_one(&mut cells, a, b).is_empty());
            assert!(!cells.iter().any(|c| c.blocked));
        }
    }
}
