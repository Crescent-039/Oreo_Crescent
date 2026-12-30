//! Cell-centred terrain data. The shader samples the categorical channel
//! with textureLoad and interpolates the continuous channels independently.
pub(super) mod horizon;
use crate::map::landscape::Surface;
use crate::map::resolved_terrain::{ResolvedTerrainCell, ResolvedTerrainGrid};
use crate::map::rmg::TileIds;
use crate::map::theater::{TheaterData, TilesetBounds};
use crate::render::tile_atlas::in_tileset;
use crate::rules::terrain_rules::LandType;

mod relief;
mod vents;
mod watershed;

pub(super) fn geology_planes(style: &Surface) -> u32 {
    if style.geology_strength() == 0 {
        0
    } else {
        3 + u32::from(style.vent_strength() > 0)
    }
}

// Values are shared with landscape.wgsl. No "special" terrain is repainted
// simply because its gameplay land type happens to be Clear.
/// Immutable vertex attributes for one matched spring: site, grade
/// and the length of the flat apron between a recessed cliff and water.
pub(super) type Ledge = [f32; 9];
mod falls;
mod habitat;
mod parcels;
mod passes;
mod scarps;
mod slopes;
mod trails;
const PRESERVE: u8 = 0;
const GROUND: u8 = 1;
const ROCK: u8 = 2;
const ROAD: u8 = 3;
const SHORE: u8 = 4;
const SEA: u8 = 5;
const PAVEMENT: u8 = 6;
const DIRT: u8 = 7;

#[derive(Clone, Copy, Default)]
struct GroundSample {
    kind: u8,
    height: i16,
    slope: u8,
    rough: u8,
    vegetation: u8,
    pass: u8,
    parcel: u8,
    cap: bool,
    mapped: bool,
    blocked: bool,
    bridge: bool,
}

impl GroundSample {
    // A ramp and its edge fixups can carry the impassable Rock land
    // type. Their sloping surface still belongs to the hillside. Keep
    // the mineral fraction, occupancy, waterfall and habitat inputs
    // intact. Multi-cell caps and flat outcrops keep their rock art.
    fn material_kind(self) -> u8 {
        if self.kind == ROCK && (1..=16).contains(&self.slope) && !self.cap {
            GROUND
        } else {
            self.kind
        }
    }
}

#[derive(Clone, Copy)]
struct WaterTiles {
    open: Option<TilesetBounds>,
    shore: Option<TilesetBounds>,
}

fn classify(c: &ResolvedTerrainCell, ids: &TileIds, water: WaterTiles, name: &str) -> GroundSample {
    let tile = c.final_tile_index;
    let belongs = |set| u16::try_from(tile).is_ok_and(|id| in_tileset(set, id));
    let land = c.land_type;
    let is = |t: LandType| land == t.as_index();
    let named = |key: &str| name.contains(key);
    let kind = if named("bridge")
        || named("waterfall")
        || named("water cliff")
        || named("watercliff")
        || named("sea cliff")
        || named("seawall")
        || is(LandType::Ice)
    {
        PRESERVE
    } else if belongs(water.open) {
        SEA
    } else if is(LandType::Beach) || belongs(water.shore) || named("shore") || named("beach") {
        SHORE
    } else if is(LandType::Water) || named("water") {
        // Unrecognised water-bearing structures retain their TMP artwork.
        PRESERVE
    } else if named("tunnel") || named("rail") || is(LandType::Railroad) || is(LandType::Tunnel) {
        PRESERVE
    } else if named("dirt road") || named("dirtroad") || named("dirt path") || named("trail") {
        DIRT
    } else if (ids.is_open_ground(tile) || named(" lat") || named("lat ")) && !named("pave") {
        // SnowyRock and Clear/Rough are LAT blends. Their gameplay tags
        // are not an instruction to draw a rock cliff or an asphalt panel.
        GROUND
    } else if is(LandType::Road)
        || ids.is_paved_road(tile)
        || ids.is_paved_road_end(tile)
        || named("road")
        || named("highway")
    {
        ROAD
    } else if ids.is_misc_pave(tile)
        || ids.is_pave(tile)
        || named("pave")
        || named("concrete")
        || named("parking")
    {
        PAVEMENT
    } else if named("cliff") || named("rock") || is(LandType::Rock) {
        ROCK
    } else if ids.is_open_ground(tile)
        || c.slope_type != 0
        || c.accepts_smudge
        || is(LandType::Rough)
        || named("grass")
        || named("rough")
        || named("clear")
        || named("slope")
        || named("snow")
        || named("ramp")
        || named("sand")
    {
        GROUND
    } else {
        PRESERVE
    };
    let rough = if kind == ROCK {
        255
    } else if is(LandType::Rough) || tile == ids.rough || named("rough") {
        188
    } else {
        0
    };
    let vegetation = if ids.is_sand_lat(tile) || is(LandType::Beach) {
        0
    } else if ids.is_green_lat(tile) || named("grass") {
        255
    } else {
        130
    };
    GroundSample {
        kind,
        height: i16::from(c.level as i8),
        slope: c.slope_type,
        rough,
        vegetation,
        pass: 0,
        parcel: 0,
        cap: ids.slope_set_pieces >= 0
            && tile >= ids.slope_set_pieces
            && tile - ids.slope_set_pieces < 10,
        mapped: true,
        // A low deck keeps the original water or sand tile underneath.
        // Save a separate exclusion, without cutting the flow field in half.
        bridge: c.has_bridge_deck || c.bridge_layer.is_some() || c.is_wood_bridge_repair_tile,
        blocked: c.terrain_object_occupation.is_some()
            || c.overlay_blocks
            || is(LandType::Tiberium)
            || is(LandType::Wall),
    }
}

/// Chamfer distances (64 per cell) from a class and its complement. A
/// half-cell zero crossing makes widths independent of the raster scale.
fn distance(cells: &[GroundSample], w: usize, inside: impl Fn(u8) -> bool) -> Vec<u8> {
    transform(cells, w, |c| Some(inside(c.kind)))
}

// Only a pair of classified neighbours can seed a distance. In particular,
// the void outside the backing diamond is neither a beach nor an ocean.
fn transform(
    cells: &[GroundSample],
    w: usize,
    inside: impl Fn(&GroundSample) -> Option<bool>,
) -> Vec<u8> {
    let mut d = vec![255u8; cells.len()];
    for (i, c) in cells.iter().enumerate() {
        let Some(s) = inside(c) else { continue };
        let boundary = |j| inside(&cells[j]) == Some(!s);
        if (i % w > 0 && boundary(i - 1))
            || (i % w + 1 < w && boundary(i + 1))
            || (i >= w && boundary(i - w))
            || (i + w < cells.len() && boundary(i + w))
        {
            d[i] = 32;
        }
    }
    // Two raster sweeps over an aligned rectangular buffer, never wrap at x=0.
    for _ in 0..2 {
        for i in 0..d.len() {
            let mut v = d[i];
            if i % w > 0 {
                v = v.min(d[i - 1].saturating_add(64));
            }
            if i >= w {
                v = v.min(d[i - w].saturating_add(64));
                if i % w > 0 {
                    v = v.min(d[i - w - 1].saturating_add(91));
                }
                if i % w + 1 < w {
                    v = v.min(d[i - w + 1].saturating_add(91));
                }
            }
            d[i] = v;
        }
        d.reverse();
    }
    for (v, c) in d.iter_mut().zip(cells) {
        let x = (*v / 2).min(127);
        *v = if inside(c).unwrap_or(false) {
            128 - x
        } else {
            128 + x
        };
    }
    d
}

fn coastline(cells: &[GroundSample], w: usize) -> Vec<u8> {
    let mut coast = transform(cells, w, |c| c.mapped.then_some(c.kind == SEA));
    // Bilinear lookups along a map edge include up to one neighbouring
    // background texel. Extend the mapped value into just this apron.
    for (i, c) in cells.iter().enumerate() {
        if !c.mapped {
            let mut total = 0;
            let mut count = 0;
            for j in [i.wrapping_sub(w), i + w, i.wrapping_sub(1), i + 1] {
                if j < cells.len() && cells[j].mapped && (i % w).abs_diff(j % w) <= 1 {
                    total += u32::from(coast[j]);
                    count += 1;
                }
            }
            if count > 0 {
                coast[i] = (total / count) as u8;
            }
        }
    }
    coast
}

// A short horizon for directional relief, an occlusion term for hollows,
// and a low-pass distance field for soft transitions on stair-stepped banks.
// These need no per-frame pass or extra samples from neighbouring cells.
// Height of the centre ray of a real TMP. Lower triangles retain a
// flat foot, upper triangles have a flat brow, and half steps (17..20)
// shift the sheet without tilting it. Unit = half a terrain level.
fn centre_step(slope: u8) -> i32 {
    match slope {
        1..=4 | 17..=20 => 1,
        9..=16 => 2,
        _ => 0,
    }
}

fn shape_at(cells: &[GroundSample], coast: &[u8], w: usize, i: usize) -> [u8; 5] {
    let h = cells.len() / w;
    let neighbor = |dx: i32, dy: i32| {
        let x = (i % w) as i32 + dx;
        let y = (i / w) as i32 + dy;
        if x < 0 || y < 0 || x >= w as i32 || y >= h as i32 {
            return i;
        }
        let j = y as usize * w + x as usize;
        if cells[j].kind == PRESERVE { i } else { j }
    };
    let sample = |x, y| {
        let c = cells[neighbor(x, y)];
        f32::from(c.height) + centre_step(c.slope) as f32 * 0.5
    };
    let mut slope = [0f32; 2];
    let mut bend = 0.0;
    let center = sample(0, 0);
    for (d, weight) in [(1, 0.49), (2, 0.36), (4, 0.15)] {
        let dx = sample(d, 0) - sample(-d, 0);
        let dy = sample(0, d) - sample(0, -d);
        slope[0] += dx * weight / (2 * d) as f32;
        slope[1] += dy * weight / (2 * d) as f32;
        let valley = sample(d, 0) + sample(-d, 0) + sample(0, d) + sample(0, -d) - 4.0 * center;
        bend += (valley / d as f32).clamp(-1.6, 1.6) * weight;
    }
    // Preserve both components instead of baking a single sun azimuth.
    // These signed, linearly interpolable quantities replace the old
    // gradient magnitude, fixed light and positive-only valley bytes.
    let encode = |v: f32| (128. + v * 84.).round().clamp(1., 255.) as u8;
    // Give bends a broad continuous contour while keeping the centre of
    // one-cell spits and inlets on the correct side of the waterline.
    let raw = i32::from(coast[i]);
    let mut edge = 0;
    if (1..255).contains(&raw) {
        for y in -2i32..=2 {
            for x in -2i32..=2 {
                edge += i32::from(coast[neighbor(x, y)]) * (3 - x.abs()) * (3 - y.abs());
            }
        }
        edge = ((edge + 40) / 81).clamp(raw - 15, raw + 15);
    } else {
        edge = raw;
    }
    let paved = |x, y| matches!(cells[neighbor(x, y)].kind, ROAD | PAVEMENT | SHORE | SEA);
    // Feather only actual ends of wide strips. A longitudinally
    // continuous carriageway retains both curbs and lane markings.
    let ends = |dx, dy| {
        // A bridge includes a clear abutment between the last road tile
        // and the shore. Do not paint the live approach as a dead end.
        if (1..=4).any(|d| matches!(cells[neighbor(d * dx, d * dy)].kind, SHORE | SEA)) {
            return 0;
        }
        let adjacent = |i| paved(i * dx, i * dy);
        let transverse = |i| paved(i * dy, i * dx);
        if !transverse(1) && !transverse(-1) {
            return 0;
        }
        if !adjacent(1)
            && adjacent(-1)
            && adjacent(-2)
            && adjacent(-3)
            && !paved(dx + dy, dy + dx)
            && !paved(dx - dy, dy - dx)
        {
            190
        } else if adjacent(1)
            && !adjacent(2)
            && adjacent(-1)
            && adjacent(-2)
            && adjacent(-3)
            && !paved(dx * 2 + dy, dy * 2 + dx)
            && !paved(dx * 2 - dy, dy * 2 - dx)
        {
            60
        } else {
            0
        }
    };
    let end = if cells[i].kind == ROAD {
        [ends(1, 0), ends(-1, 0), ends(0, -1), ends(0, 1)]
            .into_iter()
            .max()
            .unwrap_or(0)
    } else {
        0
    };
    [
        encode(slope[1]),
        edge as u8,
        end,
        encode(bend),
        encode(slope[0]),
    ]
}

/// Project continuous control values onto the same plane as world-anchored
/// albedo. Under a four-level cliff, two adjacent screen pixels may belong
/// to TMPs four half-cells apart. Sampling the unprojected control grid at
/// either tile therefore leaves a diamond-shaped cut in snow and relief.
///
/// Every map diagonal (x - y constant) projects to a vertical line. Walk
/// from back to front, filling gaps at downslopes and keeping the nearer
/// segment over a fold. Source and destination centres are in quarter cells.
/// Material IDs and any outcrop tags stay at their physical addresses.
fn project(data: &mut [u8], cells: &[GroundSample], w: usize) -> Option<Vec<u8>> {
    if cells.iter().all(|c| c.height == 0 && c.slope == 0) {
        return None;
    }
    // A negative level projects toward the viewer. A flat cell at
    // level zero may then have to overwrite that earlier, hidden sample.
    let below_zero = cells.iter().any(|c| c.height < 0);
    let mut faces = scarps::Scarps::new(cells, w);
    let h = cells.len() / w;
    let plane = cells.len() * 4;
    let lanes = data.len() / cells.len();
    let original = data.to_vec();
    let shift = |c: GroundSample| -2 * i32::from(c.height) - centre_step(c.slope);
    for (i, &cell) in cells.iter().enumerate() {
        let x = i % w;
        let y = i / w;
        if x + 1 == w || y + 1 == h {
            continue;
        }
        let next = i + w + 1;
        let lo = shift(cell);
        let hi = 4 + shift(cells[next]);
        let stationary = !below_zero && lo == 0 && hi == 4;
        if hi <= lo || (stationary && faces.is_none()) {
            continue;
        }
        let first = (-(-lo).div_euclid(4)).max(-(x.min(y) as i32));
        let last = hi.div_euclid(4).min(((w - 1 - x).min(h - 1 - y)) as i32);
        for offset in first..=last {
            let dst = (i as i32 + offset * (w + 1) as i32) as usize;
            let a = hi - offset * 4;
            let b = offset * 4 - lo;
            if let Some(faces) = &mut faces {
                faces.sample(i, next, dst, a, b);
            }
            if stationary {
                continue;
            }
            // The geology field uses the same projection as the other
            // continuous controls. Never interpolate the categorical ID.
            for lane in (0..lanes).filter(|&v| v != 3) {
                let base = lane / 4 * plane + lane % 4;
                let left = i32::from(original[base + i * 4]);
                let right = i32::from(original[base + next * 4]);
                data[base + dst * 4] = ((a * left + b * right + (a + b) / 2) / (a + b)) as u8;
            }
        }
    }
    faces.and_then(|f| f.finish(cells, w, data))
}

// Alpha is categorical. The low three bits remain the physical material.
// Profile 1 preserves detached rocks. Profiles 2 and above are scenery.
fn apply_scenery(data: &mut [u8], cells: &mut [GroundSample], w: usize, style: &super::Surface) {
    use crate::map::landscape::Feature;
    for line in &style.scenery {
        let code = match line.kind {
            Feature::Rail => 1u8,
            Feature::Drain => 2,
            Feature::Hedge => 3,
            Feature::Quay => 4,
            Feature::Falls => continue, // Resolve the complete ledge against the water below.
        } * 2
            + u8::from(line.from[0] == line.to[0]);
        for [x, y] in line.cells() {
            let (x, y) = (usize::from(x), usize::from(y));
            if x >= w || y >= cells.len() / w {
                continue;
            }
            let i = y * w + x;
            let c = &mut cells[i];
            let valid = match line.kind {
                Feature::Quay => matches!(c.kind, GROUND | SHORE | PAVEMENT),
                _ => matches!(c.kind, GROUND | PAVEMENT | DIRT),
            };
            if !valid || c.bridge || c.cap || c.slope != 0 || c.blocked {
                continue;
            }
            data[i * 4 + 3] = c.kind | (code << 3);
            // Keep generated crowns off the siding and out of ditches.
            if c.kind != SEA {
                c.blocked = true;
            }
        }
    }
}

/// The fourth plane is only sampled by opted-in flow and plants.
pub(super) fn planes(style: &super::Surface) -> u32 {
    if style.current == 0 && !style.has_vegetation() {
        3
    } else {
        4
    }
}

pub(super) fn build(
    terrain: &ResolvedTerrainGrid,
    theater: &TheaterData,
    style: &super::Surface,
    outlines: &super::canopy::Outlines,
) -> (Vec<u8>, Vec<Ledge>, Option<Vec<u8>>, Vec<u8>) {
    let geology = style.geology_strength() > 0;
    let ids = TileIds::resolve(theater);
    let water = WaterTiles {
        open: theater.water_surface_tiles(),
        shore: theater.water_transition_sets()[0],
    };
    let w = usize::from(terrain.width());
    let h = usize::from(terrain.height());
    let mut cells = vec![GroundSample::default(); w * h];
    let names: Vec<String> = (0..theater.lookup.bounds().len())
        .map(|i| {
            theater
                .lookup
                .set_name(i as u16)
                .unwrap_or("")
                .to_ascii_lowercase()
        })
        .collect();
    let mut counts = [0usize; 8];
    for c in terrain.iter() {
        let name = c
            .tileset_index
            .and_then(|i| names.get(usize::from(i)))
            .map_or("", String::as_str);
        let mut cell = classify(c, &ids, water, name);
        if style.crop_rows > 0
            && cell.kind == GROUND
            && cell.slope == 0
            && ids.is_green_lat(c.final_tile_index)
            && !cell.bridge
            && !cell.cap
        {
            cell.parcel = parcels::CANDIDATE;
        }
        let i = usize::from(c.ry) * w + usize::from(c.rx);
        if let Some(dest) = cells.get_mut(i) {
            *dest = cell;
            counts[cell.kind as usize] += 1;
        }
    }
    let fields = if style.crop_rows > 0 {
        parcels::prepare(&mut cells, w)
    } else {
        0
    };
    if style.slope_contrast > 0 {
        passes::mark(&mut cells, w);
    }
    let coast = coastline(&cells, w);
    let roads = distance(&cells, w, |k| k == ROAD || k == DIRT || k == PAVEMENT);
    let natural = distance(&cells, w, |k| k == PRESERVE);
    let mut data = Vec::with_capacity(w * h * 4 * (3 + 2 * usize::from(geology)));
    data.resize(w * h * 12, 0);
    let (surface, other) = data.split_at_mut(w * h * 4);
    let (margins, shape) = other.split_at_mut(w * h * 4);
    for (i, c) in cells.iter().enumerate() {
        let [dy, shore, terminal, bend, dx] = shape_at(&cells, &coast, w, i);
        let level = (128 + c.height).clamp(0, 255) as u8;
        // Road ends and off-road passes are disjoint. Reserve a two-cell
        // apron around road strips to avoid tinting through their curbs.
        let cut = if roads[i] > 200 { c.pass } else { 0 };
        shape[i * 4..i * 4 + 4].copy_from_slice(&[dy, shore, terminal.max(cut), bend]);
        surface[i * 4..i * 4 + 4].copy_from_slice(&[level, dx, c.rough, c.material_kind()]);
        // Only the material blend uses this compressed range. Natural
        // woodland density still sees its original vegetation value.
        let cover = if style.crop_rows == 0 {
            c.vegetation
        } else if c.parcel != 0 {
            c.parcel
        } else {
            c.vegetation.min(149)
        };
        margins[i * 4..i * 4 + 4].copy_from_slice(&[coast[i], roads[i], cover, natural[i]]);
    }
    if style.wear > 0 {
        trails::join_trails(&cells, w, shape, margins);
    }
    slopes::antialias(surface, shape, w);
    if geology {
        relief::append_relief(&mut data, &cells, w);
        watershed::append(&mut data, &cells, w);
    }
    // The same projected sample owns soil, rock, hydrography and the cliff
    // silhouette. Keep the unprojected habitat plane at its existing index.
    let scarps = project(&mut data, &cells, w);
    let mut strata = data.split_off(w * h * 12);
    apply_scenery(&mut data, &mut cells, w, style);
    if style.wear > 0 {
        trails::mark_wheelways(&cells, &coast, w, &mut data[..w * h * 4]);
    }
    let falls = falls::prepare(&mut data, &mut cells, w, style);
    if planes(style) == 4 {
        habitat::extend(&mut data, &cells, &coast, &roads, w, style);
        if style.has_trees() && style.slope_contrast > 0 {
            passes::clear_sight(&cells, w, &mut data[w * h * 12..], &style.trees, outlines);
        }
        if !falls.is_empty() && style.has_vegetation() {
            falls::clear_roots(&cells, w, &mut data[w * h * 12..], &falls, style.seed);
        }
    }
    if log::log_enabled!(log::Level::Debug) {
        let throats = cells.iter().filter(|c| c.pass == 255).count();
        log::debug!("Landscape accents: {fields} field cells, {throats} ramp lanes");
    }
    // Cliff faces and vent paths are already in projected coordinates.
    if geology {
        relief::append_faces(&mut strata, &cells, w);
    }
    if style.vent_strength() > 0 {
        vents::append(&mut strata, &cells, w, style.seed);
    }
    debug_assert_eq!(data.len(), w * h * 4 * planes(style) as usize);
    debug_assert_eq!(strata.len(), w * h * 4 * geology_planes(style) as usize);
    log::info!(
        "Landscape map {w}x{h} [protected,ground,rock,road,shore,water,paved,dirt] {counts:?}"
    );
    (data, falls, scarps, strata)
}

#[cfg(all(test, tests_render_a_r))]
mod tests {
    use super::*;
    #[test]
    fn short_and_extended_art_sets_do_not_bleed_into_the_next_family() {
        use crate::map::theater::RmgTileKeys;
        let ids = TileIds::from_keys(&RmgTileKeys {
            water_set: Some(401),
            shore_pieces: Some(520),
            ..Default::default()
        });
        let mut c = ResolvedTerrainCell::clear_for_test(1, 1);
        let mut sample = |tile, count| {
            c.final_tile_index = tile;
            let water = WaterTiles {
                open: Some(TilesetBounds { start: 401, count }),
                shore: Some(TilesetBounds {
                    start: 520,
                    count: 2,
                }),
            };
            classify(&c, &ids, water, "plain").kind
        };
        assert_eq!(sample(403, 3), SEA);
        assert_ne!(sample(404, 3), SEA);
        assert_ne!(sample(401, 0), SEA);
        assert_eq!(sample(419, 19), SEA);
        assert_eq!(sample(521, 3), SHORE);
        assert_ne!(sample(522, 3), SHORE);
        assert_ne!(sample(65536 + 401, 1), SEA);
    }

    #[test]
    fn signed_edge_distance_is_continuous_and_does_not_wrap() {
        let mut cells = vec![GroundSample::default(); 7 * 5];
        for row in cells.chunks_exact_mut(7) {
            for c in &mut row[..2] {
                c.kind = ROAD;
            }
        }
        let d = distance(&cells, 7, |k| k == ROAD);
        for row in d.chunks_exact(7) {
            assert_eq!(row, [80, 112, 144, 176, 208, 240, 255]);
        }
    }

    #[test]
    fn sea_does_not_meet_a_false_beach_at_the_map_edge() {
        let mut samples = vec![GroundSample::default(); 9 * 9];
        let tile = |kind| GroundSample {
            kind,
            mapped: true,
            ..Default::default()
        };
        for row in samples.chunks_exact_mut(9) {
            row[1..5].fill(tile(SEA));
            row[5..8].fill(tile(GROUND));
        }
        let coast = coastline(&samples, 9);
        assert_eq!(&coast[36..45], &[16, 16, 48, 80, 112, 144, 176, 208, 208]);
        samples[40] = tile(GROUND);
        let coast = coastline(&samples, 9);
        let smoothed = shape_at(&samples, &coast, 9, 40)[1];
        assert!(smoothed > 128 && smoothed < 144);
    }

    #[test]
    fn dirt_at_a_free_end_but_no_gap_at_a_bridge_abutment() {
        let mut cells = vec![
            GroundSample {
                kind: GROUND,
                ..Default::default()
            };
            20 * 20
        ];
        for row in cells.chunks_exact_mut(20).skip(8).take(3) {
            for c in &mut row[4..14] {
                c.kind = ROAD;
            }
            row[15].kind = SHORE; // 14 is the clear bridge abutment
            row[16].kind = SEA;
        }
        let d = distance(&cells, 20, |k| k == SEA);
        for y in 8..=10 {
            let amount = |x: usize| shape_at(&cells, &d, 20, y * 20 + x)[2];
            assert!(amount(4) > amount(5));
            assert_eq!(amount(8), 0);
            assert_eq!(amount(12), 0);
            assert_eq!(amount(13), 0);
        }
    }

    #[test]
    fn single_cell_ramp_encodes_both_aspects_and_a_single_brow() {
        for slope in 0..=20 {
            let height = crate::util::lepton::ground_height_leptons(0, slope, 128, 128).unwrap();
            assert_eq!(centre_step(slope) * 52, height, "slope {slope}");
        }
        for slope in 1..=4 {
            let w = 17;
            let mut samples = vec![
                GroundSample {
                    kind: GROUND,
                    ..Default::default()
                };
                w * w
            ];
            for (i, c) in samples.iter_mut().enumerate() {
                let d = match slope {
                    1 => i % w,
                    2 => i / w,
                    3 => 16 - i % w,
                    _ => 16 - i / w,
                };
                c.height = i16::from(d > 8);
                c.slope = if d == 8 { slope } else { 0 };
            }
            let coast = vec![255; w * w];
            let at = |d: i32| {
                let direction = match slope {
                    1 => 1,
                    2 => 17,
                    3 => -1,
                    _ => -17,
                };
                shape_at(&samples, &coast, w, (144 + d * direction) as usize)
            };
            let along = if slope % 2 == 1 { 4 } else { 0 };
            assert_eq!(at(0)[4 - along], 128);
            assert!((i32::from(at(0)[along]) - 128) * if slope <= 2 { 1 } else { -1 } > 20);
            assert!(at(-1)[3] > 142 && at(1)[3] < 114);
            assert_eq!(at(0)[3], 128);
            assert_eq!(at(6)[along], 128);
        }
    }

    #[test]
    fn projected_ledge_interpolates_control_values_but_keeps_physical_types() {
        let w = 11;
        let mut cells = vec![GroundSample::default(); w * 8];
        let mut data = vec![0; cells.len() * 12];
        for (i, c) in cells.iter_mut().enumerate() {
            c.kind = if i / w < 5 { ROCK } else { GROUND };
            c.height = if i / w < 5 { 4 } else { 0 };
            data[i * 4] = if c.height == 4 { 220 } else { 10 };
            data[i * 4 + 3] = c.kind;
        }
        project(&mut data, &cells, w);
        let at = |d: usize| data[d * (w + 1) * 4];
        assert_eq!([at(2), at(3), at(4), at(5)], [220, 150, 80, 10]);
        for (i, c) in cells.iter().enumerate() {
            assert_eq!(data[i * 4 + 3], c.kind);
        }
    }
}
