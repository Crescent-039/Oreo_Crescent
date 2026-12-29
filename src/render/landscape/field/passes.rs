//! Relief markers for the navigable cut between a pair of cliff shoulders.
//! They never modify cells in the simulation, ore, movement costs or height.
use super::{GROUND, GroundSample};

// The ramp between two shoulders is normally two lanes wide. Accept
// hand-authored wider passages, but not arbitrary parallel mountain ranges.
pub(super) fn mark(cells: &mut [GroundSample], width: usize) {
    if width == 0 {
        return;
    }
    for a in 0..cells.len() {
        if !cells[a].cap {
            continue;
        }
        cells[a].blocked = true;
        for step in [1, width] {
            let mut tilted = false;
            for k in 1..=7 {
                let b = a + k * step;
                if b >= cells.len() || (step == 1 && a / width != b / width) {
                    break;
                }
                let cell = cells[b];
                if cell.cap {
                    if tilted {
                        for j in 1..k {
                            let i = a + j * step;
                            cells[i].pass = 255;
                            cells[i].blocked = true;
                            // A short taper into both approaches. Stop before
                            // painted roads; they use this lane for end caps.
                            let along = if step == 1 { width } else { 1 };
                            for sign in [-1isize, 1] {
                                for (n, value) in [(1, 176), (2, 65)] {
                                    let Some(x) = i.checked_add_signed(n * sign * along as isize)
                                    else {
                                        break;
                                    };
                                    if x >= cells.len() || (along == 1 && i / width != x / width) {
                                        break;
                                    }
                                    let next = &mut cells[x];
                                    if next.kind != GROUND || next.cap || next.bridge {
                                        break;
                                    }
                                    next.pass = next.pass.max(value);
                                    next.blocked = true;
                                }
                            }
                        }
                    }
                    break;
                }
                if cell.kind != GROUND || cell.bridge {
                    break;
                }
                tilted |= cell.slope != 0;
            }
        }
    }
}

/// A 2D gap in a forest is not enough on the back face of a hill.
/// Walk toward the camera in isometric diagonals. An adult crown can
/// cover a lane from as far as six 15-pixel steps below it, especially
/// when the tree is rooted on the higher landing. Keep low cover there.
/// This changes only the adult-tree strength in the presentation plane.
pub(super) fn clear_sight(cells: &[GroundSample], w: usize, habitat: &mut [u8]) {
    if w == 0 {
        return;
    }
    let level = |c: GroundSample| 2 * i32::from(c.height) + super::centre_step(c.slope);
    for (i, &pass) in cells.iter().enumerate() {
        if pass.pass < 176 {
            continue;
        }
        let x = i % w;
        let y = i / w;
        // A six-level change across the opening may project a higher
        // landing over the cut. Jitter adds up to one diagonal of reach.
        for dx in 0usize..=6 {
            for dy in dx.saturating_sub(1)..=dx + 1 {
                if dx + dy == 0 || x + dx >= w {
                    continue;
                }
                let root = (y + dy) * w + x + dx;
                let Some(&c) = cells.get(root) else { continue };
                if c.kind != GROUND || c.slope != 0 || c.bridge || c.blocked {
                    continue;
                }
                let at = 2 * (dx + dy) as i32 + level(pass) - level(c);
                if (-1..=12).contains(&at) {
                    // A named root stores its scale, not forest density, in R.
                    if crate::map::landscape::Tree::is_habitat(habitat[root * 4 + 1]) {
                        habitat[root * 4 + 1] = 0;
                    }
                    habitat[root * 4] = 0;
                }
            }
        }
    }
}

#[cfg(all(test, tests_render_a_r))]
mod tests {
    use super::*;
    #[test]
    fn paired_shoulders_open_only_the_sloped_lane_in_both_orientations() {
        for step in [1, 11] {
            let mut cells = vec![
                GroundSample {
                    kind: GROUND,
                    ..Default::default()
                };
                121
            ];
            for i in [60 - step, 60 + 2 * step] {
                cells[i].cap = true;
            }
            mark(&mut cells, 11);
            assert!(cells.iter().all(|c| c.pass == 0));
            cells[60].slope = 2;
            let along = if step == 1 { 11 } else { 1 };
            cells[60 - along].kind = super::super::ROAD;
            mark(&mut cells, 11);
            assert_eq!(cells[60].pass, 255);
            assert!(cells[60 + step].blocked);
            assert_eq!(cells[60 + along].pass, 176);
            assert_eq!(cells[60 + 2 * along].pass, 65);
            assert_eq!(cells[60 - along].pass, 0);
            assert_eq!(cells[60 - step].pass, 0);
        }
    }
    #[test]
    fn no_wrap_or_crossing_an_intervening_water_cell() {
        let mut cells = vec![
            GroundSample {
                kind: GROUND,
                slope: 3,
                ..Default::default()
            };
            32
        ];
        for i in [1, 4, 6, 9] {
            cells[i].cap = true;
        }
        cells[3].kind = super::super::SEA;
        cells[5].bridge = true;
        mark(&mut cells, 8);
        assert!(cells.iter().all(|c| c.pass == 0));
    }

    #[test]
    fn high_foreground_trees_can_cover_a_low_pass_across_several_cells() {
        let mut cells = vec![
            GroundSample {
                kind: GROUND,
                ..Default::default()
            };
            13 * 13
        ];
        let at = |x: usize, y: usize| y * 13 + x;
        cells[at(2, 2)].pass = 255;
        cells[at(7, 7)].height = 5;
        cells[at(3, 4)].height = -5;
        cells[at(4, 3)].bridge = true;
        cells[at(12, 11)].pass = 255;
        let mut habitat = vec![219; cells.len() * 4];
        clear_sight(&cells, 13, &mut habitat);
        for (x, y) in [(7, 7), (3, 3), (4, 4), (12, 12)] {
            assert_eq!(
                &habitat[at(x, y) * 4..at(x, y) * 4 + 4],
                &[0, 219, 219, 219]
            );
        }
        for (x, y) in [(1, 1), (8, 8), (2, 5), (3, 4), (4, 3), (0, 12)] {
            assert_eq!(habitat[at(x, y) * 4], 219);
        }
    }
}
