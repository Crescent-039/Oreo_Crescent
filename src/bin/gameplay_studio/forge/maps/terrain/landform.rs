//! Compile continuous, seeded relief to physical scenario tiles. Keep the
//! stock pathfinder and the rendered shore on the same map.
use super::*;
use rmg::phases::{shore, water_finalize};

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Shape {
    #[default]
    Rolling,
    Ridges,
    Mesas,
    Dunes,
    Caldera,
    Fjord,
    Lagoon,
}

#[derive(Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct Landform {
    pub(super) shape: Shape,
    pub height: u8,
    pub wavelength: u8,
    pub erosion: u8,
    pub base_radius: u8,
    pub cliffs: u8,
    pub cuts: u8,
    pub river: Option<Channel>,
    pub(super) links: Vec<links::Link>,
    pub(super) features: Vec<features::Feature>,
    pub trees: u16,
    pub rocks: u16,
    pub spacing: u8,
}

impl Default for Landform {
    fn default() -> Self {
        Self {
            shape: Shape::Rolling,
            height: 4,
            wavelength: 28,
            erosion: 8,
            base_radius: 13,
            cliffs: 1,
            cuts: 0,
            river: None,
            links: Vec::new(),
            features: Vec::new(),
            trees: 96,
            rocks: 0,
            spacing: 2,
        }
    }
}

#[derive(Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Channel {
    width: u8,
    bend: u8,
    bridges: u8,
    approach: u8,
}

impl Default for Channel {
    fn default() -> Self {
        Self {
            width: 9,
            bend: 8,
            bridges: 2,
            approach: 11,
        }
    }
}

impl Landform {
    pub(in super::super) fn shaped(&self) -> bool {
        self.shape != Shape::Rolling
    }

    // New contour profiles allow scenery right up to a cliff. Both lanes
    // must keep their landings clear even for dense, unconnected groves.
    // Read the gate cap placed by Canvas::gates; never use a theater ID.
    pub(in super::super) fn protect_gates(
        &self,
        fixed: &mut BTreeSet<Point>,
        map: &MapFile,
        stock: &Catalog,
    ) {
        let base = stock.input.ids.slope_set_pieces;
        if self.shape == Shape::Rolling || self.cliffs == 0 || base < 0 {
            return;
        }
        for c in &map.cells {
            if c.sub_tile != 0 {
                continue;
            }
            let ns = match c.tile_index.checked_sub(base) {
                Some(1 | 5) => true,
                Some(2 | 8) => false,
                _ => continue,
            };
            for i in -2..=5 {
                for j in -3..=0 {
                    let (dx, dy) = if ns { (j, i) } else { (i, j) };
                    fixed.insert([
                        c.rx.saturating_add_signed(dx),
                        c.ry.saturating_add_signed(dy),
                    ]);
                }
            }
        }
    }

    pub(in super::super) fn validate(&self, s: &Recipe) -> Result<()> {
        ensure!(s.random.is_none(), "choose landform or random");
        let [w, h] = s.size.context("landform requires size")?;
        ensure!(
            s.players <= 8 && w.min(h) >= 64,
            "landform requires 2..8 players and at least 64x64"
        );
        ensure!(
            self.height <= 8 && (12..=80).contains(&self.wavelength) && self.erosion <= 24,
            "landform height 0..8, wavelength 12..80, erosion 0..24"
        );
        ensure!(
            (8..=16).contains(&self.base_radius) && self.cliffs <= 8 && self.cuts <= 8,
            "landform baseRadius 8..16, cliffs 0..8, cuts 0..8"
        );
        ensure!(
            self.trees <= 512 && self.rocks <= 256 && (1..=8).contains(&self.spacing),
            "landform trees 0..512, rocks 0..256, spacing 1..8"
        );
        ensure!(
            self.rocks == 0 || matches!(s.theater, Theater::Temperate),
            "rock overlays require TEMPERATE. Use surface.gravel for other theaters"
        );
        links::validate(&self.links)?;
        if let Some(r) = &self.river {
            ensure!(
                w.min(h) >= 96
                    && (5..=16).contains(&r.width)
                    && r.bend <= 36
                    && (6..=96).contains(&r.approach)
                    && (1..=3).contains(&r.bridges),
                "river requires 96x96 or larger, width 5..16, bend 0..36, bridges 1..3, approach 6..96"
            );
        }
        Ok(())
    }
}

impl Canvas<'_> {
    pub(super) fn channel(
        &mut self,
        s: &Recipe,
        form: &Landform,
        features: &features::Features,
    ) -> Result<()> {
        let lagoon = form.shape == Shape::Lagoon;
        if form.river.is_none() && !features.wet && !lagoon {
            return Ok(());
        }
        let fallback = Channel::default();
        let r = form.river.as_ref().unwrap_or(&fallback);
        ensure!(
            self.ids.water_base >= 0 && self.ids.shore >= 0,
            "theater lacks water or shoreline"
        );
        let size = s.size.context("missing size")?;
        let geometry =
            rmg::MapGeometry::for_interior(size).context("unsupported river dimensions")?;
        let (w, h) = geometry.map_size();
        let cx = (w + h) / 2;
        let cy = cx - 1;
        let across = i32::from(size[0].min(size[1]));
        // In a lagoon, put the outer bridges at the inlet and outlet.
        // River-only maps retain the original crossing locations.
        let span = if lagoon {
            across * 36 / 100
        } else {
            across / 5
        };
        let count = if form.river.is_some() {
            i32::from(r.bridges)
        } else {
            0
        };
        let rows = (0..count)
            .map(|i| cy + (2 * i + 1 - count) * span / (count - 1).max(1))
            .collect::<Vec<_>>();
        let width = i32::from(r.width);
        let radius = (across * 29 / 100).clamp(14, 116);
        let exclusion = i32::from(form.base_radius) + 4;
        // A thin neck or a river bisecting the island can leave no suitable
        // native corner piece. Re-carve only the bay, in a fixed order, with
        // fresh scratch and RNG. Never commit a half-tiled shore, move a
        // bridge, or change how an existing river recipe resolves.
        let banks = |salt: u16| {
            let mut grid = rmg::RmgGrid::from_geometry(geometry);
            let mut scratch = rmg::RmgScratch::from_geometry(geometry);
            scratch.enable_all_shores();
            let mut rng = rmg::RmgRng::new(s.seed ^ 0x2606);
            // Anchor a straight, wide, level reach around each bridge. Outside
            // the reach, warp both banks together and vary the width separately.
            for ((x, y), cell) in grid.cells_in_native_order_mut() {
                // The RMG grid defaults to level four. Studio's empty map,
                // bridge approaches and sea level share the zero datum.
                cell.level = 0;
                let d = rows.iter().map(|v| (y - v).abs()).min().unwrap_or(0);
                let fade = (d - 6).clamp(0, 12);
                let drift = relief::noise(0, y, 25, s.seed ^ 0x5c67) * i32::from(r.bend) * fade
                    / (12 * 1024);
                let extra = relief::noise(0, y, 14, s.seed ^ 0x38b1) * 3 * fade / (12 * 1024);
                let inlet = if form.shape == Shape::Fjord {
                    let arms = relief::noise(7, y, 23, s.seed ^ 0xe510);
                    (arms + 725).max(0) * width * fade / (1024 * 16)
                } else {
                    0
                };
                let left = cx - width / 2 + drift - inlet / 2;
                let river = count > 0 && (left..left + (width + extra + inlet).max(5)).contains(&x);
                // Smoothly join a straight bridge reach to the wind-carved rim.
                // Linear widening would cut two long triangles out of the lake.
                let gap = (d - 6).clamp(0, 18);
                let mouth =
                    width / 2 + 3 * radius * gap * gap * (54 - 2 * gap) / (2 * 18 * 18 * 18);
                let bay = lagoon
                    && (count == 0 || (d > 6 && (x - cx - drift).abs() < mouth))
                    && relief::lagoon(x - cx, y - cy, radius, s.seed ^ salt)
                    && self.map.waypoints.values().all(|p| {
                        let u = (x - i32::from(p.rx)).abs();
                        let v = (y - i32::from(p.ry)).abs();
                        u.max(v) > exclusion
                    });
                // Keep all bridge lanes and their abutments free of custom
                // features, including island cuts across a lagoon mouth.
                let approach = count > 0
                    && d <= 6
                    && (x - cx).abs() <= width / 2 + i32::from(r.approach) + 2;
                let wet = match features.get(x, y).water {
                    _ if approach => river,
                    0 => river || bay,
                    v => v > 0,
                };
                cell.tile = if wet {
                    self.ids.water_base
                } else {
                    self.ids.clear
                };
            }
            let mut context = shore::ShoreCtx {
                grid: &mut grid,
                scratch: &mut scratch,
                ids: &self.ids,
                blocks: &self.stock.templates,
                rng: &mut rng,
            };
            shore::run(&mut context, 0, true).then_some((grid, scratch, rng))
        };
        let salts = [0, 0x713a, 0x399f, 0x9d31, 0x57a2];
        let (mut grid, mut scratch, mut rng) = salts
            .into_iter()
            .take(if lagoon { salts.len() } else { 1 })
            .find_map(banks)
            .context("cannot tile both banks. Try a different seed or smaller bend")?;
        water_finalize::run(
            &mut grid,
            &mut scratch,
            &self.ids,
            &self.stock.templates,
            &mut rng,
        );
        self.op += 1;
        for (k, c) in self.map.cells.iter_mut().enumerate() {
            let Some(t) = grid.get(c.rx.into(), c.ry.into()) else {
                continue;
            };
            if !self.ids.is_clear(t.tile) {
                c.tile_index = t.tile;
                c.z = t.level;
                c.sub_tile = t.sub_tile;
                self.used[k] = self.op;
            }
        }
        for row in rows {
            self.op += 1;
            let reach = width / 2 + i32::from(r.approach);
            ensure!(
                cx > reach && cx + reach < w + h,
                "bridge approach outside map"
            );
            self.road(&Road {
                from: [(cx - reach) as u16, row as u16],
                to: [(cx + reach) as u16, row as u16],
                bridge: true,
            })
            .with_context(|| format!("bridge at {cx},{row}"))?;
        }
        Ok(())
    }

    pub(super) fn highlands(
        &mut self,
        s: &Recipe,
        form: &Landform,
        features: &features::Features,
    ) -> Result<()> {
        let w = (self.map.header.width + self.map.header.height) as usize + 2;
        let mut open = vec![false; w * w];
        let cell = |x: i32, y: i32| y as usize * w + x as usize;
        let peak = form.height.max(4) as i8;
        for (&(x, y), &i) in &self.cells {
            if self.used[i] == 0
                && self.field.contains_geometry_packed(x, y)
                && self.field.contains_height_aware_packed(x, y, peak, 0)
            {
                open[cell(x, y)] = true;
            }
        }
        let mut protected = layout::reservations(s, self.stock)?;
        for p in self.map.waypoints.values() {
            let (x, y) = (i32::from(p.rx), i32::from(p.ry));
            let r = i32::from(form.base_radius);
            protected.push([x - r, y - r, x + r, y + r]);
        }
        for (&(x, y), &i) in &self.cells {
            if self.used[i] != 0 || self.decks.contains(&i) {
                protected.push([x - 1, y - 1, x + 1, y + 1]);
            }
        }
        for [l, t, r, b] in protected {
            for y in t.max(0)..=b.min(w as i32 - 1) {
                for x in l.max(0)..=r.min(w as i32 - 1) {
                    open[cell(x, y)] = false
                }
            }
        }
        if features.data.iter().any(|v| v.trail) {
            let tile = self.ids.sand;
            ensure!(
                tile >= 0
                    && self
                        .stock
                        .block(tile)
                        .is_ok_and(|t| t.width == 1 && t.height == 1),
                "trails require a sand LAT in this theater"
            );
            self.op += 1;
            for (i, v) in features.data.iter().enumerate() {
                if v.trail && open[i] {
                    self.set((i % w) as i32, (i / w) as i32, tile, 0, 0)?;
                    open[i] = false;
                }
            }
        }
        self.scarps(&mut open, w, form)?;
        let mut heights = relief::sculpt(w, &open, form, self.seed, &features.data);
        if form.shaped() && form.height != 0 {
            for p in self.map.waypoints.values() {
                relief::foothills(&mut heights, w, [p.rx, p.ry], form.base_radius, self.seed);
            }
            relief::limit(&mut heights, w);
        }
        self.op += 1;
        let candidates = [self.ids.rough, self.ids.green, self.ids.sand].map(|id| {
            if id < 0
                || !self
                    .stock
                    .block(id)
                    .is_ok_and(|b| b.width == 1 && b.height == 1)
            {
                -1
            } else {
                id
            }
        });
        for y in 1..w as i32 - 1 {
            for x in 1..w as i32 - 1 {
                let i = cell(x, y);
                if !open[i] {
                    continue;
                }
                let (z, tilt) = relief::cell(&heights, w, i);
                if tilt != 0 {
                    self.slope(x, y, tilt, z)?;
                    continue;
                }
                // Real ground classes survive export. Only substitute flat
                // LAT tiles. Let the common transition sweep join the edges.
                let wet = relief::noise(x, y, 15, self.seed ^ 0x99bd);
                let tile = if z >= 3 && wet < -420 {
                    candidates[0]
                } else if wet > 480 {
                    candidates[1]
                } else if wet < -580 && z <= 1 && features.data.is_empty() {
                    candidates[2]
                } else {
                    -1
                };
                if tile >= 0 {
                    self.set(x, y, tile, 0, z)?;
                } else if z > 0 {
                    self.slope(x, y, 0, z)?;
                }
            }
        }
        self.op += 1;
        self.links(s, &form.links)
    }

    fn scarps(&mut self, open: &mut [bool], w: usize, form: &Landform) -> Result<()> {
        let count = form.cliffs;
        let cuts = form.cuts;
        // Explicit authored cuts own the rim. Other shaped maps use mesas.
        let shaped = form.shaped() && cuts == 0;
        if count == 0 {
            return Ok(());
        }
        // A prefix count makes the unsuccessful search bounded even when
        // nearly the entire map is occupied by an author's reservations.
        let mut prefix = vec![0u32; w * w];
        let mut choices = vec![];
        for y in 1..w - 1 {
            for x in 1..w - 1 {
                let i = y * w + x;
                prefix[i] = prefix[i - 1] + prefix[i - w] - prefix[i - w - 1] + u32::from(!open[i]);
                if x < 20 || y < 20 || !open[i] {
                    continue;
                }
                let q = relief::key(x as i32, y as i32, self.seed ^ 0x50cc);
                let (a, b) = if shaped {
                    (24 + (q % 12) as usize, 24 + (q / 12 % 12) as usize)
                } else if cuts != 0 {
                    (28 + (q % 23) as usize, 27 + (q / 23 % 15) as usize)
                } else {
                    (20 + (q % 6) as usize, 20 + (q / 6 % 6) as usize)
                };
                if x <= a || y <= b {
                    continue;
                }
                let n = prefix[i] + prefix[i - a - w * b] - prefix[i - a] - prefix[i - w * b];
                if n == 0 {
                    let elevation = relief::noise(x as i32, y as i32, 27, self.seed);
                    // Prefer a generous footprint, but let compact rock spurs
                    // fit through the gaps left by roads, starts and rivers.
                    let size_bias = if shaped { (a + b) as i32 * 24 } else { 0 };
                    // A summit planted in the centre would erase the crater.
                    let rim_penalty = if form.shape == Shape::Caldera {
                        let dx = (x - a / 2).abs_diff(w / 2);
                        let dy = (y - b / 2).abs_diff(w / 2);
                        let margin = usize::from(form.wavelength) + a.max(b) / 2;
                        70 * margin.saturating_sub((dx * dx + dy * dy).isqrt()) as i32
                    } else {
                        0
                    };
                    choices.push((
                        std::cmp::Reverse(elevation + size_bias - rim_penalty),
                        q,
                        x + 1 - a,
                        y + 1 - b,
                        x,
                        y,
                    ));
                }
            }
        }
        choices.sort_unstable();
        let mut left = count;
        let mut shoulders = Vec::new();
        for (_, q, l, t, r, b) in choices {
            if (t..=b).any(|y| open[y * w + l..=y * w + r].contains(&false)) {
                continue;
            }
            self.op += 1;
            let ramps = if q & 0x1000 != 0 {
                [Side::W, Side::E]
            } else {
                [Side::N, Side::S]
            };
            let bounds = [l as i32 + 4, t as i32 + 4, r as i32 - 4, b as i32 - 4];
            if shaped {
                self.mesa(bounds, ramps, (q >> 16) as u16, form)?;
                // Exclude the whole box from later stamping. Release its
                // unused corners for the erosion pass only after all cliffs
                // have been placed, retaining a flat buffer for the toes.
                for y in t..=b {
                    for x in l..=r {
                        let free = (y - 1..=y + 1).all(|v| {
                            (x - 1..=x + 1).all(|u| {
                                self.cells
                                    .get(&(u as i32, v as i32))
                                    .is_some_and(|&k| self.used[k] == 0)
                            })
                        });
                        if free {
                            shoulders.push(y * w + x);
                        }
                    }
                }
            } else if cuts == 0 {
                self.plateau(bounds, &ramps)?;
            } else {
                let passes = ramps.map(|side| massif::Pass {
                    side,
                    lanes: if matches!(side, Side::N | Side::E) {
                        2
                    } else {
                        3 + (q % 2) as u8
                    },
                    shift: 0,
                });
                self.massif(bounds, 1, cuts, &passes)?;
            }
            for y in t..=b {
                open[y * w + l..=y * w + r].fill(false);
            }
            left -= 1;
            if left == 0 {
                for i in shoulders {
                    open[i] = true;
                }
                return Ok(());
            }
        }
        bail!("no room for {left} of {count} cliff plateaus. Reduce cliffs or increase size")
    }
}
