//! Shape the drainage field at upload. No river cross sections on the GPU.
//! R is otherwise unused on open water, so ripple energy costs no atlas.
//! No dynamic object, pathing, visibility or simulation state is sampled.
use super::*;

fn support(cells: &[GroundSample], w: usize, i: usize) -> bool {
    let deck = |x: usize, y: usize| x < w && y < cells.len() / w && cells[y * w + x].bridge;
    let (x, y) = (i % w, i / w);
    // A long deck is not a dam. Sample its midline with spaced supports,
    // retaining the small abutments and single-cell wrecks at the ends.
    let length = |dx: usize, dy: usize| {
        (1usize..=4)
            .map(|r| {
                usize::from(deck(x + dx * r, y + dy * r))
                    + usize::from(deck(x.wrapping_sub(dx * r), y.wrapping_sub(dy * r)))
            })
            .sum::<usize>()
    };
    let (dx, dy, along) = if length(0, 1) > length(1, 0) {
        (0, 1, y)
    } else {
        (1, 0, x)
    };
    let before = deck(x.wrapping_sub(dx), y.wrapping_sub(dy));
    let after = deck(x + dx, y + dy);
    // The stock low deck uses a four-cell repeat along the crossing.
    if before && after && along % 4 != 2 {
        return false;
    }
    // Pick one centreline also for a two-cell deck.
    let left = deck(x.wrapping_sub(dy), y.wrapping_sub(dx));
    let right = deck(x + dy, y + dx);
    left == right || (!left && !deck(x + dy * 2, y + dx * 2))
}

// Follow the line between two cell centres. Both endpoints are already
// in bounds. At exact corners require at least one open orthogonal edge,
// so two touching banks cannot couple otherwise separate river channels.
fn continuous(cells: &[GroundSample], w: usize, i: usize, j: usize) -> bool {
    let z = cells[i].height;
    let wet = |index: usize| cells[index].kind == SEA && cells[index].height == z;
    let (x, y) = (i % w, i / w);
    let (u, v) = (j % w, j / w);
    let (dx, dy) = (x.abs_diff(u), y.abs_diff(v));
    let sx = if u >= x { 1isize } else { -1 };
    let sy = if v >= y { w as isize } else { -(w as isize) };
    let (mut k, mut a, mut b) = (i, 0, 0);
    while a < dx || b < dy {
        let tx = (2 * a + 1) * dy;
        let ty = (2 * b + 1) * dx;
        if tx == ty && !wet(k.wrapping_add_signed(sx)) && !wet(k.wrapping_add_signed(sy)) {
            return false;
        }
        if tx <= ty {
            k = k.wrapping_add_signed(sx);
            a += 1;
        }
        if tx >= ty {
            k = k.wrapping_add_signed(sy);
            b += 1;
        }
        if !wet(k) {
            return false;
        }
    }
    true
}

fn velocity(pair: [u8; 2]) -> [f32; 2] {
    pair.map(|v| (f32::from(v) - 128.) / 118.)
}

fn pack(pair: [f32; 2]) -> [u8; 2] {
    pair.map(|v| (128. + v * 118.).round().clamp(1., 255.) as u8)
}

// The beach distance saturates after four cells, so it cannot distinguish
// a river centre from a lake. Walk across the local tangent to sound both
// banks. At the edge of the map there is no fictitious opposite bank.
fn clearance(cells: &[GroundSample], w: usize, i: usize, nx: f32, ny: f32) -> f32 {
    let (x, y) = ((i % w) as i32, (i / w) as i32);
    let step = nx.abs().max(ny.abs()).recip();
    let dx = nx * step;
    let dy = ny * step;
    let wet = |c: GroundSample| c.kind == SEA && c.height == cells[i].height;
    let (mut px, mut py) = (x, y);
    for k in 1..=16 {
        let d = k as f32;
        let u = x + (dx * d).round() as i32;
        let v = y + (dy * d).round() as i32;
        if u < 0 || v < 0 || u as usize >= w || v as usize >= cells.len() / w {
            break;
        }
        let c = cells[v as usize * w + u as usize];
        if !c.mapped && c.kind == PRESERVE {
            break;
        }
        // Each step moves at most one cell per axis. As in continuous(),
        // a diagonal needs an open edge at the same water level.
        if !wet(c)
            || (u != px
                && v != py
                && !wet(cells[py as usize * w + u as usize])
                && !wet(cells[v as usize * w + px as usize]))
        {
            return ((d - 0.5) * step).min(16.);
        }
        (px, py) = (u, v);
    }
    16.
}

// Sample the original tangent on both sides of this reach. Stop at a
// bank rather than taking the derivative through a spit or narrow island.
fn deflection(
    cells: &[GroundSample],
    w: usize,
    source: &[[u8; 2]],
    i: usize,
    [dx, dy]: [f32; 2],
    sign: f32,
) -> f32 {
    let (x, y) = ((i % w) as i32, (i / w) as i32);
    let mut j = i;
    for k in 1..=3 {
        let d = sign * k as f32;
        let u = x + (dx * d).round() as i32;
        let v = y + (dy * d).round() as i32;
        if u < 0 || v < 0 || u as usize >= w || v as usize >= cells.len() / w {
            break;
        }
        let next = v as usize * w + u as usize;
        if !continuous(cells, w, j, next) {
            break;
        }
        j = next;
    }
    let [vx, vy] = velocity(source[j]);
    dx * vy - dy * vx
}

fn cross_sections(
    cells: &[GroundSample],
    w: usize,
    coast: &[u8],
    flow: &mut [[u8; 2]],
    energy: &mut [u8],
    weight: f32,
) {
    let source = flow.to_vec();
    for (i, c) in cells.iter().enumerate() {
        if c.kind != SEA {
            continue;
        }
        let [vx, vy] = velocity(source[i]);
        let initial = vx.hypot(vy);
        if initial < 0.075 {
            continue;
        }
        let (dx, dy) = (vx / initial, vy / initial);
        let left = clearance(cells, w, i, dy, -dx);
        let right = clearance(cells, w, i, -dy, dx);
        let width = left + right;
        let lateral = (left - right) / width;
        let ahead = deflection(cells, w, &source, i, [dx, dy], 1.);
        let behind = deflection(cells, w, &source, i, [dx, dy], -1.);
        let turn = ((ahead - behind) * 1.28).clamp(-1., 1.);
        // Overtake the inner sand bar along the scoured outside bank.
        // The width limit leaves even a one-cell channel with a moving core.
        let outside = -lateral * turn;
        let depth = ((128. - f32::from(coast[i])) / 32.).max(0.);
        let depth_ratio = (depth / (width * 0.42).clamp(0.65, 3.5)).min(1.);
        let drag = 0.43 + 0.57 * (depth_ratio + 0.21 * outside).clamp(0., 1.);
        let constriction = 1. / (1. + (width / 13.).powi(2));
        let discharge = (0.48 + 0.72 * constriction) * drag * (1. + 0.41 * outside);
        let speed = initial + weight * ((initial * discharge).min(1.06) - initial);
        flow[i] = pack([dx * speed, dy * speed]);
        // Only strong shear or a tight riffle aerates. Do not wash out a
        // quiet lake with a field of uniform foam.
        let shear = (turn.abs() * (0.13 + 0.58 * outside.max(0.))
            + constriction.powi(3) * (0.15 + 0.27 * (1. - depth_ratio)))
            * initial;
        energy[i] = (255. * shear.min(0.68)).round() as u8;
    }
}

pub(super) fn bend(
    cells: &[GroundSample],
    w: usize,
    coast: &[u8],
    flow: &mut [[u8; 2]],
    s: &Surface,
) -> Vec<u8> {
    let mut energy = vec![0; cells.len()];
    if s.current == 0 || s.water_motion == 0 {
        return energy;
    }
    let direction = (s.current as f32).signum();
    let weight = f32::from(s.water_motion) * 0.01;
    if s.shore_detail != 0 {
        cross_sections(cells, w, coast, flow, &mut energy, weight);
    }
    let mut supports = vec![];
    for (i, c) in cells.iter().enumerate() {
        if (c.kind == SEA && c.blocked && !c.bridge) || (c.bridge && support(cells, w, i)) {
            let [a, b] = velocity(flow[i]);
            let speed = a.hypot(b);
            if speed > 0.10 {
                supports.push((i, a / speed * direction, b / speed * direction, speed));
            }
        }
    }
    if supports.is_empty() {
        return energy;
    }
    // Overlapping wakes use the strongest support once, even when the
    // weaker one was visited first.
    let undisturbed = flow.to_vec();
    for (i, dx, dy, speed) in supports {
        let reach = 3.25 + speed * 2.11;
        let (x, y) = (i % w, i / w);
        for v in y.saturating_sub(5)..=(y + 5).min(cells.len() / w - 1) {
            for u in x.saturating_sub(5)..=(x + 5).min(w - 1) {
                let j = v * w + u;
                if cells[j].kind != SEA {
                    continue;
                }
                let (a, b) = (u as f32 - x as f32, v as f32 - y as f32);
                let z = a * dx + b * dy;
                if !(-1.75..reach).contains(&z) {
                    continue;
                }
                let q = b * dx - a * dy;
                let width = 1.53 + 0.16 * z;
                // Opposed lobes peel off behind a support. The surface
                // shader advects their texture, but their cores stay fixed.
                let q = q * (1. - 0.31 * (1. - (z - 2.28).abs()).max(0.));
                let cross = (1. - (q / width).powi(2)).max(0.);
                let wake = cross * (1. - (z / if z < 0. { 1.75 } else { reach }).powi(2));
                let e = (wake * 255.).round() as u8;
                if e <= energy[j] || !continuous(cells, w, i, j) {
                    continue;
                }
                energy[j] = e;
                // Accelerate the shoulders, then fold inward and slow in
                // the lee. Sign is restored in the shader for reverse rivers.
                let push = weight * wake;
                let side = q * (0.56 - z * 0.73).clamp(-0.81, 1.06) * push;
                let shoulder = (1. - (q.abs() - 1.07).abs() * 1.54).max(0.);
                let recirculate = (1. - (z - 1.75).abs() * 0.76).max(0.);
                let slow = (0.91 + 0.84 * recirculate) * (1. - q.abs()).max(0.);
                let along = 1. + push * (0.49 * shoulder - slow);
                let [vx, vy] = velocity(undisturbed[j]);
                flow[j] = pack([
                    vx * along - side * dy * direction,
                    vy * along + side * dx * direction,
                ]);
            }
        }
    }
    energy
}

#[cfg(all(test, tests_render_a_r))]
mod tests {
    use super::*;
    fn straight(w: usize, half: usize) -> Vec<GroundSample> {
        (0..w * w)
            .map(|i| GroundSample {
                mapped: true,
                kind: if (i / w).abs_diff(w / 2) <= half {
                    SEA
                } else {
                    GROUND
                },
                ..Default::default()
            })
            .collect()
    }

    #[test]
    fn narrows_accelerate_and_depth_slows_the_banks() {
        let w = 41;
        let center = w * (w / 2) + w / 2;
        let run = |half| {
            let cells = straight(w, half);
            let mut flow = vec![[246, 128]; w * w];
            let mut shear = vec![0; cells.len()];
            cross_sections(&cells, w, &coastline(&cells, w), &mut flow, &mut shear, 1.);
            (flow, shear)
        };
        let (lake, quiet) = run(17);
        let (river, riffles) = run(3);
        assert!(river[center][0] > lake[center][0] + 42);
        assert!(riffles[center] > quiet[center] + 12);
        assert!(river[center][0] > river[center + 3 * w][0] + 32);
        assert_eq!(river[center + 3 * w], river[center - 3 * w]);
        assert_eq!(river[center + 4 * w], [246, 128]);
        assert_eq!(riffles[center + 4 * w], 0);
    }

    #[test]
    fn outside_bend_overtakes_the_inside_and_swaps_on_a_mirrored_reach() {
        let w = 23;
        let cells = straight(w, 5);
        let coast = coastline(&cells, w);
        let center = w * (w / 2) + w / 2;
        for sign in [1., -1.] {
            let mut flow: Vec<_> = (0..w * w)
                .map(|i| pack([0.91, ((i % w) as f32 - 11.) * 0.12 * sign]))
                .collect();
            let mut shear = vec![0; cells.len()];
            cross_sections(&cells, w, &coast, &mut flow, &mut shear, 1.);
            let left = center - 3 * w;
            let right = center + 3 * w;
            assert_eq!(flow[left][0] > flow[right][0], sign > 0.);
            assert_eq!(shear[left] > shear[right], sign > 0.);
            assert_eq!(flow[left][1], 128);
        }
    }

    #[test]
    fn current_stops_at_a_spit_and_the_map_edge_is_not_a_bank() {
        let w = 13;
        let mut cells = straight(w, 6);
        cells[7 * w].kind = GROUND;
        let i = 6 * w + w - 1;
        assert_eq!(clearance(&cells, w, i, 1., 0.), 16.);
        cells[i - 3].kind = ROCK;
        assert_eq!(clearance(&cells, w, i, -1., 0.), 2.5);
        let mut flow = vec![[246, 128]; w * w];
        let style = Surface {
            current: 98,
            water_motion: 0,
            ..Default::default()
        };
        let calm = bend(&cells, w, &coastline(&cells, w), &mut flow, &style);
        assert!(calm.iter().all(|&v| v == 0));
        assert!(flow.iter().all(|&v| v == [246, 128]));
    }

    #[test]
    fn width_stops_at_a_closed_diagonal_after_an_open_step() {
        let w = 13;
        let start = 6 * w + 6;
        let mut cells = straight(w, 6);
        let n = std::f32::consts::FRAC_1_SQRT_2;
        let width = |map: &[GroundSample]| clearance(map, w, start, -n, n);
        let first = start + w - 1;
        cells[first - 1].kind = ROCK;
        assert_eq!(width(&cells), 16.);
        cells[first + w].height = 1;
        assert!((width(&cells) - 1.5 / n).abs() < 1e-5);
        cells[first + w].kind = GROUND;
        assert!((width(&cells) - 1.5 / n).abs() < 1e-5);
        cells[first - 1].kind = SEA;
        assert_eq!(width(&cells), 16.);

        // The unmapped apron still ends the ray without inventing a bank.
        cells[first].kind = PRESERVE;
        cells[first].mapped = false;
        assert_eq!(width(&cells), 16.);
    }

    #[test]
    fn wakes_do_not_cross_islands_water_levels_or_closed_diagonals() {
        let w = 13;
        let c = w * 6 + 6;
        let style = Surface {
            current: 95,
            water_motion: 100,
            shore_detail: 0,
            ..Default::default()
        };
        for barrier in [SEA, GROUND] {
            let mut cells = straight(w, 6);
            cells[c].bridge = true;
            let mut flow = vec![[246, 128]; w * w];
            for y in 0..w {
                cells[y * w + 8].kind = barrier;
                cells[y * w + 8].height = 1;
            }
            let energy = bend(&cells, w, &[0; 169], &mut flow, &style);
            assert_eq!(energy[c], 255);
            assert!(energy[c + 1] > 0);
            for y in 0..w {
                for x in 8..13 {
                    let i = y * w + x;
                    assert_eq!((flow[i], energy[i]), ([246, 128], 0));
                }
            }
        }
        let mut cells = straight(w, 6);
        for p in [c - 1, c - w] {
            cells[p].kind = GROUND;
        }
        assert!(!continuous(&cells, w, c, c - 2 * w - 2));
        assert!(!continuous(&cells, w, c - 2 * w - 2, c));
        assert!(continuous(&cells, w, c, c + 3 * w + 1));
        assert!(continuous(&cells, w, c, 12 * w + 12));
        assert!(continuous(&cells, w, c, c));
        cells[c - 1].kind = SEA;
        assert!(continuous(&cells, w, c, c - w - 1));
    }

    #[test]
    fn isolated_pier_divides_and_reverses_without_touching_land() {
        let mut cells = vec![
            GroundSample {
                kind: SEA,
                ..Default::default()
            };
            169
        ];
        let c = 6 * 13 + 6;
        cells[c].bridge = true;
        cells[c + 26].kind = GROUND;
        let initial = vec![[246, 128]; 169];
        for d in [-1, 0, 1] {
            let mut flow = initial.clone();
            let style = Surface {
                current: d * 71,
                ..Default::default()
            };
            let r = bend(&cells, 13, &[1; 169], &mut flow, &style);
            assert_eq!(flow[c + 26], initial[c + 26]);
            if d == 0 {
                assert_eq!(flow, initial);
                assert!(r.iter().all(|v| *v == 0));
                continue;
            }
            assert_eq!(r[c], 255);
            assert!(flow[c][0] < 185);
            assert_eq!(r[c + 3] > r[c - 3], d > 0);
            assert_eq!(flow[c - 13][1] < 128, d > 0);
            assert_eq!(flow[c + 13][1] > 128, d > 0);
        }
    }
}
