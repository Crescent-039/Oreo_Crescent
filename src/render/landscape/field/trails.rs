use super::{GROUND, GroundSample, ROAD};

// The generator reserves a clear shoulder around the physical road.
// Carry only the dirt weight across this small gap at a free end. Read
// the unmodified classifications so links cannot propagate through grass.
pub(super) fn join_trails(cells: &[GroundSample], w: usize, shape: &[u8], margins: &mut [u8]) {
    for (i, c) in cells.iter().enumerate() {
        if c.kind != ROAD || shape[i * 4 + 2] < 180 || c.bridge {
            continue;
        }
        for step in [1isize, -1, w as isize, -(w as isize)] {
            let mut j = i;
            for _ in 0..3 {
                let Some(next) = j.checked_add_signed(step) else {
                    break;
                };
                let Some(n) = cells.get(next) else {
                    break;
                };
                if (j % w).abs_diff(next % w) > 1
                    || n.kind != GROUND
                    || n.height != c.height
                    || n.blocked
                    || n.bridge
                    || n.slope != 0
                    || margins[next * 4] < 180
                {
                    break;
                }
                if n.vegetation == 0 {
                    loop {
                        margins[j * 4 + 2] = 0;
                        if j == i {
                            break;
                        }
                        j = j.wrapping_add_signed(-step);
                    }
                    break;
                }
                j = next;
            }
        }
    }
}

#[cfg(all(test, tests_render_a_r))]
#[test]
fn dirt_joins_free_ends_but_never_spans_protected_ground() {
    let mut cells = vec![
        GroundSample {
            kind: GROUND,
            vegetation: 130,
            ..Default::default()
        };
        8 * 5
    ];
    for i in [8, 16, 24] {
        cells[i].kind = ROAD;
        cells[i + 2].vegetation = 0;
    }
    cells[17].bridge = true;
    cells[25].blocked = true;
    let shape = vec![190; cells.len() * 4];
    let mut m = vec![255; shape.len()];
    join_trails(&cells, 8, &shape, &mut m);
    assert_eq!(m[9 * 4 + 2], 0);
    for i in [7, 17, 25] {
        assert_eq!(m[i * 4 + 2], 255);
    }
}
