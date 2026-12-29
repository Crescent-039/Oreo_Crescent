//! Route authored waypoints over the final raised terrain. Leave original
//! road, bridge and slope templates intact. Only single-cell ground can
//! receive a dirt or stone surface.
use super::*;
use std::cmp::Reverse;
use std::collections::BinaryHeap;

#[derive(Deserialize, Clone, Copy)]
#[serde(rename_all = "camelCase")]
enum Finish {
    Dirt,
    Stone,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Link {
    through: Vec<Point>,
    surface: Finish,
    #[serde(default = "three")]
    width: u8,
}
fn three() -> u8 {
    3
}

pub(super) fn validate(links: &[Link]) -> Result<()> {
    ensure!(
        links.len() <= 32 && links.iter().map(|v| v.through.len()).sum::<usize>() <= 128,
        "provide at most 32 links with 128 waypoints in total"
    );
    for link in links {
        ensure!(
            matches!(link.width, 1 | 3 | 5)
                && (2..=16).contains(&link.through.len())
                && link.through.windows(2).all(|p| p[0] != p[1]),
            "links need 2..16 distinct consecutive points and width 1, 3 or 5"
        );
    }
    Ok(())
}

#[derive(Clone, Copy, Default)]
struct Bed {
    height: u8,
    slope: u8,
    fee: u8,
    paint: bool,
}

struct Survey {
    beds: Vec<Bed>,
    pitch: usize,
    distance: Vec<u32>,
    touched: Vec<usize>,
    parent: Vec<usize>,
    work: usize,
}

impl Survey {
    fn linked(&self, i: usize, j: usize) -> bool {
        let a = self.beds[i];
        let b = self.beds[j];
        b.fee != 0 && survey::edge_matches(i, j, (a.height, a.slope), (b.height, b.slope))
    }

    fn locate(&self, [x, y]: Point) -> Result<usize> {
        let (x, y) = (x as usize, y as usize);
        ensure!(
            x < self.pitch && y < self.pitch && self.beds[y * self.pitch + x].fee > 0,
            "link waypoint {x},{y} is off map, reserved or blocked"
        );
        Ok(y * self.pitch + x)
    }

    fn route(&mut self, from: Point, to: Point) -> Result<Vec<usize>> {
        let source = self.locate(from)?;
        let target = self.locate(to)?;
        let w = self.pitch;
        // Costs from nodes that were queued, even if not expanded, must
        // also be discarded. Short links need not clear the whole map.
        for j in self.touched.drain(..) {
            self.distance[j] = u32::MAX;
        }
        self.touched.push(source);
        self.distance[source] = 0;
        self.parent[source] = source;
        let mut open = BinaryHeap::from([Reverse((0u32, 0u32, source))]);
        let estimate = |i: usize| {
            let dx = (i % w).abs_diff(target % w) as u32;
            let dy = (i / w).abs_diff(target / w) as u32;
            8 * dx.max(dy) + 3 * dx.min(dy)
        };
        while let Some(Reverse((_, cost, i))) = open.pop() {
            if cost != self.distance[i] {
                continue;
            }
            self.work = self
                .work
                .checked_sub(1)
                .context("link routing budget exceeded")?;
            if i == target {
                let mut path = vec![i];
                let mut cursor = i;
                while cursor != source {
                    cursor = self.parent[cursor];
                    path.push(cursor);
                    ensure!(path.len() <= 2048, "link exceeds 2048 cells");
                }
                return Ok(path);
            }
            let old = i as isize - self.parent[i] as isize;
            let start = self.beds[i];
            for dy in -1isize..=1 {
                for dx in -1isize..=1 {
                    if dx == 0 && dy == 0 {
                        continue;
                    }
                    let d = dx + dy * w as isize;
                    let Some(j) = i.checked_add_signed(d) else {
                        continue;
                    };
                    let Some(&next) = self.beds.get(j) else {
                        continue;
                    };
                    if next.fee == 0
                        || (j % w).abs_diff(i % w) > 1
                        || start.height.abs_diff(next.height) > 1
                    {
                        continue;
                    }
                    let diagonal = dx != 0 && dy != 0;
                    if diagonal {
                        // A diagonal cannot cut the corner of a building,
                        // a cliff face, a bank, or the foot of a pass.
                        let a = (i as isize + dx) as usize;
                        let b = (i as isize + dy * w as isize) as usize;
                        if ![a, b]
                            .into_iter()
                            .all(|via| self.linked(i, via) && self.linked(via, j))
                        {
                            continue;
                        }
                    } else if !self.linked(i, j) {
                        continue;
                    }
                    let turn = if old != 0 && old != d { 7 } else { 0 };
                    let grade = u32::from(start.height.abs_diff(next.height)) * 15;
                    let traverse = if diagonal {
                        u32::from(next.fee) * 14 / 10
                    } else {
                        u32::from(next.fee)
                    };
                    let g = cost + traverse + grade + turn;
                    if g < self.distance[j] {
                        if self.distance[j] == u32::MAX {
                            self.touched.push(j);
                        }
                        self.distance[j] = g;
                        self.parent[j] = i;
                        open.push(Reverse((g + estimate(j), g, j)));
                    }
                }
            }
        }
        bail!("no dry route from {from:?} to {to:?}. Provide a bridge or move the waypoint")
    }
}

impl Canvas<'_> {
    pub(super) fn links(&mut self, s: &Recipe, links: &[Link]) -> Result<()> {
        if links.is_empty() {
            return Ok(());
        }
        validate(links)?;
        let w = (self.map.header.width + self.map.header.height) as usize + 2;
        let mut beds = vec![Bed::default(); w * w];
        for (index, c) in self.map.cells.iter().enumerate() {
            let (x, y) = (i32::from(c.rx), i32::from(c.ry));
            if !self.field.contains_geometry_packed(x, y) {
                continue;
            }
            let tile = c.tile_index;
            let deck = self.decks.contains(&index);
            let existing = deck || self.ids.is_paved_road(tile) || self.ids.is_pave(tile);
            let (land, slope) = self.stock.terrain(c)?;
            let flat = self.ids.is_open_ground(tile) && slope == 0;
            let ramp = self.ids.ramp_base >= 0
                && (self.ids.ramp_base..self.ids.ramp_base + 20).contains(&tile)
                && (1..=4).contains(&slope);
            if !existing && !flat && !ramp {
                continue;
            }
            if !deck && !self.stock.ground(land).0 {
                continue;
            }
            let fee = if existing {
                8
            } else if ramp {
                31
            } else if self.ids.is_sand_lat(tile) {
                10
            } else {
                14 + ((relief::noise(x, y, 12, self.seed ^ 0x2171) + 1024) / 350).clamp(0, 6) as u8
            };
            beds[y as usize * w + x as usize] = Bed {
                height: c.z,
                slope,
                fee,
                paint: flat && !deck,
            };
        }
        let mut keep = layout::reservations(s, self.stock)?;
        // A single road shoulder can split a parcel into disconnected
        // pieces and let the forest replace the crop. Protect both widths.
        for patch in &s.terrain {
            if let Patch::Cropland { rect } = *patch {
                keep.push(bounds(rect)?);
            }
        }
        for p in self.map.waypoints.values() {
            let [x, y] = [i32::from(p.rx), i32::from(p.ry)];
            keep.push([x - 11, y - 11, x + 11, y + 11]);
        }
        for [l, t, r, b] in keep {
            for y in t.max(0)..=b.min(w as i32 - 1) {
                for x in l.max(0)..=r.min(w as i32 - 1) {
                    beds[y as usize * w + x as usize] = Bed::default();
                }
            }
        }
        let mut survey = Survey {
            beds,
            pitch: w,
            touched: Vec::new(),
            distance: vec![u32::MAX; w * w],
            parent: vec![0; w * w],
            work: 2_000_000,
        };
        let mut painted = vec![0u8; w * w];
        for (id, link) in links.iter().enumerate() {
            let material = match link.surface {
                Finish::Stone => 2,
                Finish::Dirt => 1,
            };
            let radius = isize::from(link.width / 2);
            for ends in link.through.windows(2) {
                let path = survey
                    .route(ends[0], ends[1])
                    .with_context(|| format!("links[{id}]"))?;
                for i in path {
                    let ax = (i % w) as isize;
                    let ay = (i / w) as isize;
                    self.lanes.insert([ax as u16, ay as u16]);
                    let center = survey.beds[i];
                    for dy in -radius..=radius {
                        for dx in -radius..=radius {
                            let (x, y) = (ax + dx, ay + dy);
                            if dx * dx + dy * dy > radius * radius + radius / 2
                                || x < 0
                                || y < 0
                                || x >= w as isize
                                || y >= w as isize
                            {
                                continue;
                            }
                            let j = y as usize * w + x as usize;
                            let bed = &mut survey.beds[j];
                            if !bed.paint || bed.height != center.height || center.slope != 0 {
                                continue;
                            }
                            painted[j] = painted[j].max(material);
                            bed.fee = 10;
                        }
                    }
                }
            }
        }
        for (i, kind) in painted.into_iter().enumerate() {
            if kind == 0 {
                continue;
            }
            let [x, y] = [(i % w) as i32, (i / w) as i32];
            let tile = if kind == 2 {
                self.ids.pave
            } else {
                self.ids.sand
            };
            ensure!(
                tile >= 0
                    && self
                        .stock
                        .block(tile)
                        .is_ok_and(|b| b.width == 1 && b.height == 1),
                "missing single-cell link material"
            );
            let slot = self.index(x, y)?;
            // The survey admitted only clear terrain, without a structure
            // or resource reservation. A path may traverse a raised bench.
            self.lanes.insert([x as u16, y as u16]);
            self.used[slot] = self.op;
            self.set(x, y, tile, 0, survey.beds[i].height)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn roads_need_matching_edges_and_cannot_switch_sides_of_a_ramp() {
        let mut s = Survey {
            pitch: 12,
            beds: vec![
                Bed {
                    fee: 14,
                    ..Bed::default()
                };
                144
            ],
            touched: Vec::new(),
            distance: vec![u32::MAX; 144],
            parent: vec![0; 144],
            work: 2048,
        };
        let i = 5 * 12 + 5;
        s.beds[i].height = 1;
        assert!(s.route([4, 5], [5, 5]).is_err());
        assert!(s.route([4, 4], [5, 5]).is_err());
        s.beds[i - 1].slope = 3;
        assert!(s.route([3, 5], [5, 5]).is_err());
        s.beds[i - 1].slope = 1;
        assert_eq!(s.route([3, 5], [5, 5]).unwrap(), vec![i, i - 1, i - 2]);
        let path = s.route([4, 4], [5, 5]).unwrap();
        assert!(path.contains(&(i - 2)) && path.len() >= 4);
    }

    #[test]
    fn follows_an_existing_bridge_and_never_cuts_a_blocked_corner() {
        let mut s = Survey {
            pitch: 12,
            beds: vec![
                Bed {
                    fee: 14,
                    ..Bed::default()
                };
                144
            ],
            touched: Vec::new(),
            distance: vec![u32::MAX; 144],
            parent: vec![0; 144],
            work: 1024,
        };
        for y in 0..12 {
            s.beds[12 * y + 6].fee = 0;
        }
        assert!(s.route([2, 2], [10, 2]).is_err());
        s.beds[12 * 7 + 6].fee = 8;
        let path = s.route([2, 2], [10, 2]).unwrap();
        assert!(path.contains(&(12 * 7 + 6)));
        assert_eq!(path, s.route([2, 2], [10, 2]).unwrap());
        for i in [0, 1, 2, 12, 14, 24, 25] {
            s.beds[i].fee = 0;
        }
        assert!(s.route([1, 1], [2, 2]).is_err());
        assert!(s.route([0, 12], [10, 9]).is_err());
        s.work = 0;
        assert!(s.route([2, 2], [10, 8]).is_err());
    }
}
