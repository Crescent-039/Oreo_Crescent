//! Let the theater's own cliff assembler dress a weathered silhouette.
//! The sandbox grid is local to one hill. Its RNG never affects a scenario.
use super::landform::Shape;
use super::*;

fn inside(u: i32, v: i32, across: i32, length: i32, seed: u16) -> bool {
    // u is across the access ramps. Keep a straight ledge for both pairs
    // of end pieces, with space for a natural transition at either end.
    let d = (2 * u - across).abs();
    if d <= 11 {
        return true;
    }
    let side = if 2 * u < across { seed } else { seed ^ 0xc04e };
    let skew = i32::from((side >> 4) % 7) - 3;
    let end = (2 * v - length + skew).abs();
    let taper = (end - length / 3).max(0);
    let flute = (relief::noise(0, v, 6, side) + 1024) * (across - 10) / 5700;
    let setback = (taper * (across - 10) / length + flute).min(across - 12);
    d + setback < across
}

impl Canvas<'_> {
    pub(super) fn mesa(
        &mut self,
        [l, t, r, b]: [i32; 4],
        ramps: [Side; 2],
        seed: u16,
        form: &Landform,
    ) -> Result<()> {
        let base = i32::from(self.ids.cliffs.cliff_set.context("theater lacks cliffs")?);
        let ns = ramps.contains(&Side::N);
        let geometry = rmg::MapGeometry::for_interior([64, 64]).context("invalid cliff grid")?;
        let (w, h) = geometry.map_size();
        let cx = (l + r + 1) / 2;
        let cy = (t + b + 1) / 2;
        let dx = (w + h) / 2 - cx;
        let dy = (w + h) / 2 - cy - 1;
        let mut grid = rmg::RmgGrid::from_geometry(geometry);
        for ((x, y), cell) in grid.cells_in_native_order_mut() {
            let (x, y) = (x - dx, y - dy);
            let elevated = (l + 1..r).contains(&x)
                && (t + 1..b).contains(&y)
                && if ns {
                    inside(x - l, y - t, r - l, b - t, seed)
                } else {
                    inside(y - t, x - l, b - t, r - l, seed)
                };
            cell.tile = self.ids.clear;
            cell.level = if elevated { 4 } else { 0 };
        }
        ensure!(
            rmg::phases::materialize_cliffs(
                &mut grid,
                &mut rmg::RmgScratch::from_geometry(geometry),
                &self.ids,
                &self.stock.templates,
                &mut rmg::RmgRng::new(seed),
                1
            ),
            "unsupported cliff contour at {cx},{cy}"
        );
        // The edge assembler can select a two-cell run crossing a gate.
        // Convert the surviving half to its single-cell theater equivalent.
        for y in t..=b + 1 {
            for x in l..=r + 1 {
                let c = grid
                    .get(x + dx, y + dy)
                    .context("cliff exceeds scratch grid")?;
                if self.ids.is_clear(c.tile) {
                    if c.level != 0 {
                        self.slope(x, y, 0, c.level)?;
                    }
                    continue;
                }
                let k = c.sub_tile as usize;
                let block = self.stock.block(c.tile)?;
                let sub = block
                    .subtiles
                    .get(k)
                    .copied()
                    .flatten()
                    .context("missing cliff subtile")?;
                let datum = c
                    .level
                    .checked_sub(sub.height)
                    .context("invalid cliff datum")?;
                let piece = c.tile - base + 1;
                let split = if ns && matches!(piece,5..=7 | 23..=25) {
                    let a = x - (k as i32 % block.width);
                    (a == cx - 5 || a == cx + 3).then_some(if piece <= 7 { 8 } else { 26 })
                } else if !ns && matches!(piece,15..=17 | 35..=37) {
                    let a = y - (k as i32 / block.width);
                    (a == cy - 5 || a == cy + 3).then_some(if piece <= 17 { 18 } else { 38 })
                } else {
                    None
                };
                if let Some(one) = split {
                    let part = if ns {
                        k / block.width as usize
                    } else {
                        k % block.width as usize
                    };
                    self.set(x, y, base + one - 1, part, datum)?;
                } else {
                    self.set(x, y, c.tile, k, datum)?;
                }
            }
        }
        // Raised spurs on glacial and folded ranges. Use the same shared
        // corner convention as the valley floor. A two-cell inset stops a
        // sloping corner meeting a fixed-height cliff or gate piece.
        if form.height > 4 && matches!(form.shape, Shape::Fjord | Shape::Ridges) {
            let mut crown = vec![0; ((r - l + 2) * (b - t + 2)) as usize];
            let stride = (r - l + 2) as usize;
            let idx = |x: i32, y: i32| ((y - t) as usize) * stride + (x - l) as usize;
            let u = cx + i32::from(seed % 7) - 3;
            let v = cy + i32::from((seed >> 6) % 7) - 3;
            for y in t + 2..b {
                for x in l + 2..r {
                    let safe = (y - 2..=y + 1).all(|j| {
                        (x - 2..=x + 1).all(|i| {
                            grid.get(i + dx, j + dy)
                                .is_some_and(|c| self.ids.is_clear(c.tile) && c.level == 4)
                        })
                    });
                    if safe {
                        let d = (x - u).pow(2) + (y - v).pow(2);
                        let ripple = relief::noise(x, y, 6, seed) / 58;
                        crown[idx(x, y)] = if d + ripple < 6 {
                            (form.height - 4).min(2)
                        } else if d + ripple < 25 {
                            1
                        } else {
                            0
                        };
                    }
                }
            }
            relief::limit(&mut crown, stride);
            for y in t + 1..b {
                for x in l + 1..r {
                    let (z, slope) = relief::cell(&crown, stride, idx(x, y));
                    if z + slope > 0 {
                        self.slope(x, y, slope, z + 4)?;
                    }
                }
            }
        }
        self.gates([l, t, r, b], ramps)
    }
}
