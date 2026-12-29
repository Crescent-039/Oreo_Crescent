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

/// A cart lane is a narrow, straight stretch of bare, level ground with
/// intact shoulders. Match the transverse span in both directions. No
/// grid is allocated and the paint never changes a cell's land type,
/// roots or route cost. Profiles 5..11 share the existing scenery byte.
pub(super) fn mark_wheelways(cells: &[GroundSample], coast: &[u8], w: usize, surface: &mut [u8]) {
    let h = cells.len() / w;
    let eligible = |i: usize| {
        let c = cells[i];
        c.mapped
            && c.kind == GROUND
            && c.vegetation == 0
            && c.parcel == 0
            && c.slope == 0
            && c.pass == 0
            && !c.cap
            && !c.blocked
            && !c.bridge
            && coast[i] >= 208
    };
    for i in 0..cells.len() {
        if !eligible(i) || surface[4 * i + 3] != GROUND {
            continue;
        }
        let (x, y) = (i % w, i / w);
        let height = cells[i].height;
        let profile = |vertical: bool| {
            let step = |dx: isize, dy: isize| {
                let (u, v) = if vertical { (dy, dx) } else { (dx, dy) };
                let x = x.checked_add_signed(u)?;
                let y = y.checked_add_signed(v)?;
                (x < w && y < h).then_some(y * w + x)
            };
            let matches = |j: usize| eligible(j) && cells[j].height == height;
            let shoulder = |dir: isize| {
                for d in 1..=3 {
                    let j = step(0, dir * d)?;
                    let c = cells[j];
                    if !matches(j) {
                        // A planted verge or a paved kerb is a boundary,
                        // even if occupied. It never becomes a wheelway.
                        // Exclude cuts, coastal sand and open fields.
                        return (c.mapped
                            && ((c.kind == GROUND && c.vegetation > 0)
                                || c.kind == super::PAVEMENT)
                            && c.height == height
                            && !c.bridge
                            && !c.cap
                            && c.slope == 0
                            && coast[j] >= 208)
                            .then_some(d - 1);
                    }
                }
                None
            };
            let left = shoulder(-1)?;
            let right = shoulder(1)?;
            let motif = match (left, right) {
                (0, 0) => 5,
                (1, 1) => 6,
                (2, 2) => 7,
                (0, 1) => 8,
                (1, 0) => 9,
                (1, 2) => 10,
                (2, 1) => 11,
                _ => return None,
            };
            // Reject square clearings and broken runs. On an even-width
            // lane both central cells must have a matching neighbour.
            let n = left.max(right) + 1;
            let other = right - left;
            for d in 1..=n {
                for dx in [-d, d] {
                    if !matches(step(dx, 0)?) || (other != 0 && !matches(step(dx, other)?)) {
                        return None;
                    }
                }
            }
            Some(motif * 2 + u8::from(vertical))
        };
        if let Some(code) = profile(false).or_else(|| profile(true)) {
            surface[i * 4 + 3] |= code << 3;
        }
    }
}

#[cfg(all(test, tests_render_a_r))]
#[test]
fn wheelways_follow_both_axes_preserve_authored_lines_and_avoid_the_coast() {
    let w = 17;
    let midpoint = w * 8 + 8;
    let lawn = GroundSample {
        mapped: true,
        kind: GROUND,
        vegetation: 130,
        ..Default::default()
    };
    let mut coast = vec![255; w * w];
    let mut field = vec![lawn; w * w];
    let render = |cells: &[GroundSample], shore: &[u8]| {
        let mut data = vec![GROUND; cells.len() * 4];
        // A line painted earlier is never overwritten, even if its
        // exclusion flag is not set on the corresponding ground sample.
        data[(midpoint + 1) * 4 + 3] = GROUND | (6 << 3);
        mark_wheelways(cells, shore, w, &mut data);
        assert!(data.chunks_exact(4).all(|p| p[3] & 7 == GROUND));
        assert_eq!(data[(midpoint + 1) * 4 + 3] >> 3, 6);
        data[midpoint * 4 + 3] >> 3
    };
    for (l, r, motif) in [
        (0, 0, 5),
        (1, 1, 6),
        (2, 2, 7),
        (0, 1, 8),
        (1, 0, 9),
        (1, 2, 10),
        (2, 1, 11),
        (3, 3, 0),
        (0, 2, 0),
    ] {
        for vertical in [true, false] {
            field.fill(lawn);
            for along in 1..16 {
                for across in 8 - l..=8 + r {
                    let i = if vertical {
                        along * w + across
                    } else {
                        across * w + along
                    };
                    field[i].vegetation = 0;
                }
            }
            let expected = if motif == 0 {
                0
            } else {
                motif * 2 + u8::from(vertical)
            };
            assert_eq!(render(&field, &coast), expected);
        }
    }
    field.fill(lawn);
    for i in midpoint - 6..=midpoint + 6 {
        field[i].vegetation = 0;
    }
    assert_eq!(render(&field, &coast), 10);
    field[midpoint - w].blocked = true;
    field[midpoint + w].kind = super::PAVEMENT;
    field[midpoint + w].vegetation = 0;
    assert_eq!(render(&field, &coast), 10);
    coast[midpoint + w] = 0;
    assert_eq!(render(&field, &coast), 0);
    coast[midpoint + w] = 255;
    for cell in [
        GroundSample {
            bridge: true,
            ..field[midpoint]
        },
        GroundSample {
            slope: 3,
            ..field[midpoint]
        },
        GroundSample {
            parcel: 200,
            ..field[midpoint]
        },
        GroundSample {
            blocked: true,
            ..field[midpoint]
        },
        GroundSample {
            pass: 200,
            ..field[midpoint]
        },
        GroundSample {
            height: 1,
            ..field[midpoint]
        },
    ] {
        field[midpoint + 1] = cell;
        assert_eq!(render(&field, &coast), 0);
    }
    field[midpoint + 1] = field[midpoint];
    coast[midpoint] = 200;
    assert_eq!(render(&field, &coast), 0);
    field.fill(GroundSample {
        vegetation: 0,
        ..lawn
    });
    coast.fill(255);
    assert_eq!(render(&field, &coast), 0);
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
