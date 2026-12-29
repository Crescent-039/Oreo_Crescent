//! A four-level bench follows a discrete contour. Stamp every turn from
//! occupancy, keeping the actual TMP heights, cliff land type and ramp lanes.
use super::*;

#[derive(Deserialize, Clone, Copy)]
#[serde(deny_unknown_fields)]
pub(in super::super) struct Pass {
    pub(super) side: Side,
    #[serde(default = "two")]
    pub(super) lanes: u8,
    #[serde(default)]
    pub(super) shift: i8,
}

pub(super) fn two() -> u8 {
    2
}
pub(super) fn one() -> u8 {
    1
}
pub(super) fn cuts() -> u8 {
    4
}

#[derive(Clone, Copy)]
struct Gate {
    side: Side,
    first: i32,
    end: i32,
}

impl Gate {
    fn guards(self, along: i32, pad: i32) -> bool {
        (self.first - 3 - pad..self.end + 3 + pad).contains(&along)
    }
}

struct Bench {
    rect: [i32; 4],
    gates: Vec<Gate>,
    high: Vec<bool>,
}

impl Bench {
    fn make(rect: [i32; 4], passes: &[Pass], cuts: i32, tier: i32, seed: u16) -> Result<Self> {
        let [l, t, r, b] = rect;
        let (w, h) = (r - l + 1, b - t + 1);
        ensure!(
            w.min(h) >= 16 && w.max(h) <= 192,
            "massif bench must span 16..192 cells after tier inset"
        );
        let mut gates = vec![];
        let mut sides = BTreeSet::new();
        for pass in passes {
            ensure!(
                sides.insert(pass.side) && (1..=6).contains(&pass.lanes),
                "massif needs distinct passes, each 1..6 lanes"
            );
            let (a, z) = if matches!(pass.side, Side::N | Side::S) {
                (l, r)
            } else {
                (t, b)
            };
            let lanes = i32::from(pass.lanes);
            let clearance = (z - a + 1 - lanes) / 2 - 6;
            let shift = i32::from(pass.shift);
            ensure!(
                shift.abs() <= clearance,
                "pass leaves no landing beyond its caps"
            );
            // Offset successive gates. The flat shelf in between is never
            // less than four cells wide even with the deepest gully.
            let turn = if tier % 2 == 0 {
                0
            } else if matches!(pass.side, Side::E | Side::N) {
                3
            } else {
                -3
            };
            let first = (a + z + 1 - lanes) / 2 + (shift + turn).clamp(-clearance, clearance);
            gates.push(Gate {
                side: pass.side,
                first,
                end: first + lanes,
            });
        }
        let mut profile = Self {
            rect,
            gates,
            high: vec![false; (w * h) as usize],
        };
        // Round off the four corners with multi-cell steps. Vary the cut
        // independently, but clamp it before a landing or another corner.
        let mut corners = [0; 4];
        for (idx, (x, y)) in [(l, t), (r, t), (l, b), (r, b)].into_iter().enumerate() {
            let mut radius = (3 + relief::key(x, y, seed) % ((cuts + 2) as u32)) as i32;
            radius = radius.min(w.min(h) / 3).min(10);
            for gate in &profile.gates {
                let d = if matches!(gate.side, Side::N | Side::S) {
                    x
                } else {
                    y
                };
                radius = radius.min((gate.first - d).abs().min((gate.end - 1 - d).abs()) - 4);
            }
            corners[idx] = radius.max(2);
        }
        // Carve variable-depth reentrants in long faces. Aligned runs
        // avoid single-cell teeth and leave a straight landing at each pass.
        let wall = |side: Side, a: i32, z: i32, key: u16, cross: Option<(&[i32], &[i32])>| {
            let mut row = vec![0; (z - a + 1) as usize];
            // Leave the lanes on either adjacent side a straight route
            // inland, plus room for the cliff edge and a flat shoulder.
            let mut limit = cuts.min(w.min(h) / 4);
            for gate in &profile.gates {
                let gap = match (side, gate.side) {
                    (Side::N, Side::E | Side::W) => gate.first - t,
                    (Side::S, Side::E | Side::W) => b + 1 - gate.end,
                    (Side::W, Side::N | Side::S) => gate.first - l,
                    (Side::E, Side::N | Side::S) => r + 1 - gate.end,
                    _ => continue,
                };
                limit = limit.min(gap - 2);
            }
            let mut i = a + corners.iter().max().copied().unwrap_or(2) + 2;
            let last = z - (i - a) + 1;
            while i + 3 <= last {
                let hash = relief::key(i, z, seed ^ key);
                let end = (i + 3 + (hash % 5) as i32).min(last);
                let mut depth = ((hash >> 6) as i32 % (cuts + 1)).min(limit);
                // A narrow corner can be cut off by two deep gullies.
                // Fit each east/west run to the actual north/south cuts,
                // leaving at least two rows or columns between their tips.
                if let Some((north, south)) = cross {
                    for d in 0..depth + 2 {
                        let col = if side == Side::W { d } else { w - 1 - d } as usize;
                        if north[col] + 2 > i - a || south[col] + 2 > z + 1 - end {
                            depth = (d - 2).max(0);
                            break;
                        }
                    }
                }
                if !profile
                    .gates
                    .iter()
                    .any(|g| g.side == side && (i..end).any(|d| g.guards(d, 2)))
                {
                    row[(i - a) as usize..(end - a) as usize].fill(depth);
                }
                i = end;
            }
            row
        };
        let north = wall(Side::N, l, r, 0x2579, None);
        let south = wall(Side::S, l, r, 0xae65, None);
        let cross = Some((north.as_slice(), south.as_slice()));
        let west = wall(Side::W, t, b, 0x9971, cross);
        let east = wall(Side::E, t, b, 0x81a3, cross);
        for y in t..=b {
            for x in l..=r {
                let (u, v) = (x - l, y - t);
                let (dx, dy) = (u.min(r - x), v.min(b - y));
                let corner = corners[usize::from(u > r - x) + 2 * usize::from(v > b - y)];
                let keep = 2 * (dx / 2 + dy / 2) >= corner - 1
                    && v >= north[u as usize]
                    && b - y >= south[u as usize]
                    && u >= west[v as usize]
                    && r - x >= east[v as usize];
                profile.high[(v * w + u) as usize] = keep;
            }
        }
        Ok(profile)
    }

    fn top(&self, x: i32, y: i32) -> bool {
        let [l, t, r, b] = self.rect;
        (l..=r).contains(&x)
            && (t..=b).contains(&y)
            && self.high[((y - t) * (r - l + 1) + (x - l)) as usize]
    }

    // Single-cell faces are the exact transition fallback. Adjacent runs
    // below use one of the theater's wider variants.
    fn piece(&self, x: i32, y: i32) -> i32 {
        let high = |u, v| self.top(x + u, y + v);
        if !high(0, 0) {
            // A lone NW corner needs a foot. At an inside turn the north
            // and west faces share this low cell, but only one subtile can
            // survive. Stamp the full-height foot after both half faces.
            return match (high(-1, -1), high(0, -1), high(-1, 0)) {
                (true, false, false) | (_, true, true) => 12,
                _ => 0,
            };
        }
        match (!high(0, -1), !high(1, 0), !high(0, 1), !high(-1, 0)) {
            (true, false, false, true) => 29,
            (true, true, false, false) => 22,
            (false, false, true, true) => 2,
            // Deep cuts can leave a one-cell neck. Its front edges still
            // need faces even when the opposite edges are exposed too.
            (_, true, true, _) => 9,
            (_, true, false, _) => 18,
            (_, false, true, _) => 8,
            (true, false, false, false) => 26,
            (false, false, false, true) => 38,
            _ if !high(-1, -1) => 33,
            _ if !high(1, -1) => 40,
            _ if !high(-1, 1) => 39,
            _ if !high(1, 1) => 34,
            _ => 0,
        }
    }
}

impl Canvas<'_> {
    pub(super) fn massif(
        &mut self,
        mut rect: [i32; 4],
        tiers: u8,
        cuts: u8,
        passes: &[Pass],
    ) -> Result<()> {
        ensure!(
            (1..=3).contains(&tiers) && (1..=8).contains(&cuts) && (1..=4).contains(&passes.len()),
            "massif expects tiers 1..3, cuts 1..8 and 1..4 passes"
        );
        let cliff = i32::from(self.ids.cliffs.cliff_set.context("theater lacks cliffs")?);
        for tier in 0..tiers {
            let profile = Bench::make(rect, passes, cuts.into(), tier.into(), self.seed)?;
            let [l, t, r, b] = rect;
            let level = tier * 4;
            for y in t..=b {
                for x in l..=r {
                    if profile.top(x, y) {
                        self.slope(x, y, 0, level + 4)?;
                    }
                }
            }
            let mut paired = BTreeSet::new();
            for y in t..=b + 1 {
                for x in l..=r + 1 {
                    if paired.contains(&(x, y)) {
                        continue;
                    }
                    let mut piece = profile.piece(x, y);
                    if piece == 0 {
                        continue;
                    }
                    if matches!(piece, 8 | 18 | 26 | 38) {
                        let dx = i32::from(matches!(piece, 8 | 26));
                        let dy = 1 - dx;
                        if profile.piece(x + dx, y + dy) == piece {
                            piece = piece - 3 + self.variant(x, y, 3);
                            paired.insert((x + dx, y + dy));
                        }
                    } else if matches!(piece, 9 | 12) {
                        piece += self.variant(x, y, 3);
                    } else if piece == 29 {
                        piece += self.variant(x, y, 2);
                    }
                    self.stamp(x, y, cliff + piece - 1, level)?;
                }
            }
            for g in profile.gates {
                self.open_pass(rect, g.side, g.first, g.end, level)?;
            }
            let inset = i32::from(cuts) + 8;
            rect = [l + inset, t + inset, r - inset, b - inset];
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_cliff_foot_covers_both_faces_without_replacing_straights() {
        let foot = |nw, n, w| {
            let bench = Bench {
                rect: [0, 0, 1, 1],
                gates: vec![],
                high: vec![nw, n, w, false],
            };
            bench.piece(1, 1)
        };
        for nw in [true, false] {
            assert_eq!(foot(nw, true, true), 12);
            assert_eq!(foot(nw, true, false), 0);
            assert_eq!(foot(nw, false, true), 0);
        }
        assert_eq!(foot(true, false, false), 12);
        assert_eq!(foot(false, false, false), 0);
    }

    #[test]
    fn narrow_ridges_keep_their_visible_cliff_faces() {
        let ridge = |north_south, east_west| {
            let mut high = vec![false; 9];
            high[4] = true;
            high[1] = north_south;
            high[7] = north_south;
            high[3] = east_west;
            high[5] = east_west;
            let bench = Bench {
                rect: [0, 0, 2, 2],
                gates: vec![],
                high,
            };
            bench.piece(1, 1)
        };
        assert_eq!(ridge(true, false), 18);
        assert_eq!(ridge(false, true), 8);
        assert_eq!(ridge(false, false), 9);
    }

    fn check_bench(bench: &Bench) {
        let [l, t, r, b] = bench.rect;
        let mut seen = BTreeSet::new();
        let mut todo = vec![((l + r) / 2, (t + b) / 2)];
        while let Some((x, y)) = todo.pop() {
            if bench.top(x, y) && seen.insert((x, y)) {
                todo.extend([(x - 1, y), (x + 1, y), (x, y - 1), (x, y + 1)]);
            }
        }
        assert_eq!(seen.len(), bench.high.iter().filter(|&&h| h).count());
        assert!(!bench.top(l, t) && !bench.top(r, b));
        for gate in &bench.gates {
            let at = |i, d| match gate.side {
                Side::N => (i, t + d),
                Side::S => (i, b - d),
                Side::E => (r - d, i),
                Side::W => (l + d, i),
            };
            for i in gate.first - 3..gate.end + 3 {
                for d in 0..4 {
                    let (x, y) = at(i, d);
                    assert!(bench.top(x, y));
                }
            }
            let span = match gate.side {
                Side::N | Side::S => b - t + 1,
                Side::E | Side::W => r - l + 1,
            };
            for i in gate.first..gate.end {
                for d in 2..=span / 2 {
                    let (x, y) = at(i, d);
                    assert!(bench.top(x, y));
                    assert_eq!(bench.piece(x, y), 0);
                }
            }
        }
    }

    #[test]
    fn deep_cuts_keep_offset_passes_and_support_the_next_tier() -> Result<()> {
        let passes = [
            Pass {
                side: Side::N,
                lanes: 2,
                shift: -9,
            },
            Pass {
                side: Side::S,
                lanes: 2,
                shift: 9,
            },
        ];
        // The NE spur used to be a separate twelve-cell island.
        let bench = Bench::make([120, 120, 151, 151], &passes, 8, 0, 1)?;
        assert!(bench.top(148, 120));
        check_bench(&bench);
        // A lower tier must support the upper footprint, the two-cell
        // ramp overhang and a four-cell shelf all the way around it.
        let base = Bench::make([104, 104, 167, 167], &passes, 8, 0, 1)?;
        for y in 114..=157 {
            for x in 114..=157 {
                assert!(base.top(x, y));
                assert_eq!(base.piece(x, y), 0);
            }
        }
        Ok(())
    }

    #[test]
    fn contours_have_unbroken_landings_and_no_disconnected_teeth() -> Result<()> {
        let passes = [Side::N, Side::E, Side::S, Side::W].map(|side| Pass {
            side,
            lanes: 3,
            shift: 1,
        });
        for seed in 0..72 {
            let b = Bench::make([30, 40, 94, 89], &passes, 8, seed as i32 % 3, seed)?;
            check_bench(&b);
        }
        assert!(Bench::make([0, 0, 15, 15], &passes, 4, 0, 5).is_err());
        Ok(())
    }
}
