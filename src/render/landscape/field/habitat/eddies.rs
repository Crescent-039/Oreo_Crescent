//! Bend the outlet field around fixed piers and occupied water at upload.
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
    if before && after && along % 5 != 2 {
        return false;
    }
    // Pick one centreline also for a two-cell deck.
    let left = deck(x.wrapping_sub(dy), y.wrapping_sub(dx));
    let right = deck(x + dy, y + dx);
    left == right || (!left && !deck(x + dy * 2, y + dx * 2))
}

pub(super) fn bend(cells: &[GroundSample], w: usize, flow: &mut [[u8; 2]], s: &Surface) -> Vec<u8> {
    let mut energy = vec![0; cells.len()];
    if s.current == 0 || s.water_motion == 0 {
        return energy;
    }
    let direction = (s.current as f32).signum();
    let weight = f32::from(s.water_motion) * 0.01;
    let mut supports = vec![];
    for (i, c) in cells.iter().enumerate() {
        if (c.kind == SEA && c.blocked && !c.bridge) || (c.bridge && support(cells, w, i)) {
            let [a, b] = flow[i].map(|v| (f32::from(v) - 128.) / 118.);
            let speed = a.hypot(b);
            if speed > 0.10 {
                supports.push((i, a / speed * direction, b / speed * direction));
            }
        }
    }
    for (i, dx, dy) in supports {
        let (x, y) = (i % w, i / w);
        for v in y.saturating_sub(5)..=(y + 5).min(cells.len() / w - 1) {
            for u in x.saturating_sub(5)..=(x + 5).min(w - 1) {
                let j = v * w + u;
                if cells[j].kind != SEA {
                    continue;
                }
                let (a, b) = (u as f32 - x as f32, v as f32 - y as f32);
                let z = a * dx + b * dy;
                if !(-1.75..4.55).contains(&z) {
                    continue;
                }
                let q = b * dx - a * dy;
                let width = 1.53 + 0.13 * z;
                let cross = (1. - (q / width).powi(2)).max(0.);
                let wake = cross * (1. - (z / if z < 0. { 1.75 } else { 4.55 }).powi(2));
                let e = (wake * 255.).round() as u8;
                if e <= energy[j] {
                    continue;
                }
                energy[j] = e;
                // Accelerate the shoulders, then fold inward and slow in
                // the lee. Sign is restored in the shader for reverse rivers.
                let push = weight * wake;
                let side = q * (0.56 - z * 0.73).clamp(-0.81, 1.06) * push;
                let along = 1. - 0.91 * push * (1. - q.abs()).max(0.);
                let [vx, vy] = flow[j].map(|v| (f32::from(v) - 128.) / 118.);
                flow[j] = [
                    vx * along - side * dy * direction,
                    vy * along + side * dx * direction,
                ]
                .map(|v| (128. + v * 118.).round().clamp(1., 255.) as u8);
            }
        }
    }
    energy
}

#[cfg(all(test, tests_render_a_r))]
mod tests {
    use super::*;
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
        cells[c + 2].kind = GROUND;
        let initial = vec![[246, 128]; 169];
        for d in [-1, 0, 1] {
            let mut flow = initial.clone();
            let style = Surface {
                current: d * 71,
                ..Default::default()
            };
            let r = bend(&cells, 13, &mut flow, &style);
            assert_eq!(flow[c + 2], initial[c + 2]);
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
