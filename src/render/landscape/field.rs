//! Cell-centred terrain data. The shader samples the categorical channel
//! with textureLoad and interpolates the continuous channels independently.
use crate::map::landscape::Surface;
use crate::map::resolved_terrain::{ResolvedTerrainCell, ResolvedTerrainGrid};
use crate::map::rmg::TileIds;
use crate::map::theater::{TheaterData, TilesetBounds};
use crate::render::tile_atlas::in_tileset;
use crate::rules::terrain_rules::LandType;

mod relief;
mod vents;
mod watershed;

pub(super) fn layers(style: &Surface) -> u32 {
    if style.geology_strength() == 0 {
        3
    } else {
        6 + u32::from(style.vent_strength() > 0)
    }
}

// Values are shared with landscape.wgsl. No "special" terrain is repainted
// simply because its gameplay land type happens to be Clear.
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
    mapped: bool,
    ramp_cap: bool,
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
        slope: if c.slope_type == 0 { 0 } else { 102 },
        rough,
        vegetation,
        mapped: true,
        ramp_cap: ids.slope_set_pieces >= 0
            && tile >= ids.slope_set_pieces
            && tile - ids.slope_set_pieces < 10,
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
fn shape_at(cells: &[GroundSample], coast: &[u8], w: usize, i: usize) -> [u8; 4] {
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
        f32::from(c.height) + if c.slope != 0 { 0.5 } else { 0.0 }
    };
    let mut slope = [0f32; 2];
    let mut occlusion = 0.0;
    let center = sample(0, 0);
    for (d, weight) in [(1, 0.60), (2, 0.32), (4, 0.08)] {
        let dx = sample(d, 0) - sample(-d, 0);
        let dy = sample(0, d) - sample(0, -d);
        slope[0] += dx * weight / (2 * d) as f32;
        slope[1] += dy * weight / (2 * d) as f32;
        let valley = sample(d, 0) + sample(-d, 0) + sample(0, d) + sample(0, -d) - 4.0 * center;
        occlusion += valley.clamp(0.0, 6.0) * weight;
    }
    // Sun from the upper left. Restrained contrast preserves the light
    // grid, which will add actual local, time-of-day and fog lighting.
    let lux = (1.0 + 0.29 * slope[0] + 0.06 * slope[1] - 0.045 * occlusion).clamp(0.61, 1.32);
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
        (lux * 128.0).round() as u8,
        edge as u8,
        end,
        (occlusion.min(3.0) * 85.0) as u8,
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
/// The category byte is deliberately left at its original physical address.
fn project(data: &mut [u8], cells: &[GroundSample], w: usize) {
    if cells.iter().all(|c| c.height == 0 && c.slope == 0) {
        return;
    }
    let h = cells.len() / w;
    let plane = cells.len() * 4;
    let lanes = data.len() / cells.len();
    let original = data.to_vec();
    let shift = |c: GroundSample| -2 * i32::from(c.height) - i32::from(c.slope != 0);
    for (i, &cell) in cells.iter().enumerate() {
        let x = i % w;
        let y = i / w;
        if x + 1 == w || y + 1 == h {
            continue;
        }
        let next = i + w + 1;
        let lo = shift(cell);
        let hi = 4 + shift(cells[next]);
        if hi <= lo || (lo == 0 && hi == 4) {
            continue;
        }
        let first = (-(-lo).div_euclid(4)).max(-(x.min(y) as i32));
        let last = hi.div_euclid(4).min(((w - 1 - x).min(h - 1 - y)) as i32);
        for offset in first..=last {
            let dst = (i as i32 + offset * (w + 1) as i32) as usize;
            let a = hi - offset * 4;
            let b = offset * 4 - lo;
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
}

pub(super) fn build(
    terrain: &ResolvedTerrainGrid,
    theater: &TheaterData,
    style: &Surface,
) -> Vec<u8> {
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
        let cell = classify(c, &ids, water, name);
        let i = usize::from(c.ry) * w + usize::from(c.rx);
        if let Some(dest) = cells.get_mut(i) {
            *dest = cell;
            counts[cell.kind as usize] += 1;
        }
    }
    let coast = coastline(&cells, w);
    let roads = distance(&cells, w, |k| k == ROAD || k == DIRT || k == PAVEMENT);
    let natural = distance(&cells, w, |k| k == PRESERVE);
    let mut data = Vec::with_capacity(w * h * 4 * layers(style) as usize);
    data.resize(w * h * 12, 0);
    let (surface, other) = data.split_at_mut(w * h * 4);
    let (margins, shape) = other.split_at_mut(w * h * 4);
    for (i, c) in cells.iter().enumerate() {
        let mut slope = c.slope;
        for j in [i.wrapping_sub(w), i + w, i.wrapping_sub(1), i + 1] {
            if j >= cells.len() || (i % w).abs_diff(j % w) > 1 || cells[j].kind == PRESERVE {
                continue;
            }
            slope = slope.max((c.height.abs_diff(cells[j].height) * 64).min(255) as u8);
        }
        let level = (128 + c.height).clamp(0, 255) as u8;
        shape[i * 4..i * 4 + 4].copy_from_slice(&shape_at(&cells, &coast, w, i));
        surface[i * 4..i * 4 + 4].copy_from_slice(&[level, slope, c.rough, c.kind]);
        margins[i * 4..i * 4 + 4].copy_from_slice(&[coast[i], roads[i], c.vegetation, natural[i]]);
    }
    if geology {
        relief::append_relief(&mut data, &cells, w);
        watershed::append(&mut data, &cells, w);
    }
    project(&mut data, &cells, w);
    if geology {
        // Vertical profiles already live in the projected plane.
        relief::append_faces(&mut data, &cells, w);
    }
    if style.vent_strength() > 0 {
        vents::append(&mut data, &cells, w, style.seed);
    }
    debug_assert_eq!(data.len(), w * h * 4 * layers(style) as usize);
    log::info!(
        "Landscape map {w}x{h} [protected,ground,rock,road,shore,water,paved,dirt] {counts:?}"
    );
    data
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
