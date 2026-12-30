//! Relief markers for the navigable cut between a pair of cliff shoulders.
//! They never modify cells in the simulation, ore, movement costs or height.
use super::super::canopy::Outlines;
use super::{GROUND, GroundSample};
use crate::map::landscape::Tree;
use std::collections::BTreeSet;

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
/// Named specimens have no jitter. Test their exact planted silhouette
/// instead of applying the adult forest's fixed six-step exclusion.
pub(super) fn clear_sight(
    cells: &[GroundSample],
    w: usize,
    habitat: &mut [u8],
    trees: &[Tree],
    outlines: &Outlines,
) {
    if w == 0 {
        return;
    }
    let level = |c: GroundSample| 2 * i32::from(c.height) + super::centre_step(c.slope);
    let project =
        |x: usize, y: usize, c: GroundSample| (x as i32 - y as i32, 2 * (x + y) as i32 - level(c));
    let mut lanes = BTreeSet::new();
    for (i, &pass) in cells.iter().enumerate() {
        if pass.pass < 176 {
            continue;
        }
        let x = i % w;
        let y = i / w;
        if !trees.is_empty() {
            lanes.insert(project(x, y, pass));
        }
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
                if (-1..=12).contains(&at) && !Tree::is_habitat(habitat[root * 4 + 1]) {
                    habitat[root * 4] = 0;
                }
            }
        }
    }
    if lanes.is_empty() {
        return;
    }
    for tree in trees {
        let [x, y] = tree.at.map(usize::from);
        if x >= w || y >= cells.len() / w {
            continue;
        }
        let i = y * w + x;
        let mask = &mut habitat[4 * i..4 * i + 4];
        if mask[1] != tree.habitat() {
            continue;
        }
        let (col, row) = project(x, y, cells[i]);
        // Index after projection so even trees on distant terraces count.
        let (radius, reach) = Outlines::window(tree);
        if (-radius..=radius).any(|dx| {
            let x = col + dx;
            lanes
                .range((x, row - reach)..=(x, row + 2))
                .any(|&(_, r)| outlines.covers(tree, dx, row - r))
        }) {
            mask[..2].fill(0);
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
    fn planted_pass_uses_actual_foliage_scale_and_projected_height() {
        let outlines = Outlines::sample();
        let mut cells = vec![
            GroundSample {
                kind: GROUND,
                ..Default::default()
            };
            16 * 16
        ];
        cells[2 * 16 + 2].pass = 255;
        let mut check = |x: u16, y: u16, height: i16, id: &str, scale: u8, hidden: bool| {
            let tree = Tree {
                id: id.parse().unwrap(),
                at: [x, y],
                scale,
            };
            let i = usize::from(y * 16 + x);
            cells[i].height = height;
            let mut plane = vec![0u8; cells.len() * 4];
            let root = [scale, tree.habitat(), 178, 66];
            plane[4 * i..4 * i + 4].copy_from_slice(&root);
            clear_sight(&cells, 16, &mut plane, &[tree], &outlines);
            let expected = if hidden { [0, 0, 178, 66] } else { root };
            assert_eq!(
                plane[4 * i..4 * i + 4],
                expected,
                "{id} {scale}% at {x},{y} level {height}"
            );
        };
        check(6, 6, 0, "GWT10B", 150, true);
        // The 119 px leader reaches the inner edge of a lane at 120 px.
        check(6, 6, 0, "GWT10B", 100, true);
        check(6, 6, 0, "GWT10B", 75, false);
        check(5, 5, 0, "GWT12B", 50, false);
        check(3, 3, 0, "GWT12B", 150, true);
        check(6, 8, 0, "GWT10B", 150, false);
        check(9, 9, 0, "GWT10B", 150, false);
        check(12, 12, 12, "GWT10B", 150, true);
        check(12, 12, 12, "GWT12B", 150, false);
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
        clear_sight(&cells, 13, &mut habitat, &[], &Outlines::default());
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
