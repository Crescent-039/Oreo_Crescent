//! Cell-centred terrain data. The shader samples the categorical channel
//! with textureLoad and interpolates the continuous channels independently.
use crate::map::resolved_terrain::{ResolvedTerrainCell, ResolvedTerrainGrid};
use crate::map::rmg::TileIds;
use crate::map::theater::TheaterData;
use crate::rules::terrain_rules::LandType;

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
struct Cell {
    kind: u8,
    height: i16,
    slope: u8,
    rough: u8,
    vegetation: u8,
}

fn classify(c: &ResolvedTerrainCell, ids: &TileIds, name: &str) -> Cell {
    let tile = c.final_tile_index;
    let land = c.land_type;
    let is = |t: LandType| land == t.as_index();
    let named = |key: &str| name.contains(key);
    let kind = if is(LandType::Water) || (ids.water_base >= 0 && ids.is_water(tile)) {
        SEA
    } else if named("water")
        || is(LandType::Beach)
        || (ids.shore >= 0 && ids.is_shore_piece(tile))
        || named("shore")
        || named("beach")
    {
        SHORE
    } else if named("bridge")
        || named("tunnel")
        || named("rail")
        || is(LandType::Railroad)
        || is(LandType::Tunnel)
        || is(LandType::Ice)
    {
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
    Cell {
        kind,
        height: i16::from(c.level as i8),
        slope: if c.slope_type == 0 { 0 } else { 102 },
        rough,
        vegetation,
    }
}

/// Chamfer distances (64 per cell) from a class and its complement. A
/// half-cell zero crossing makes widths independent of the raster scale.
fn distance(cells: &[Cell], w: usize, inside: impl Fn(u8) -> bool) -> Vec<u8> {
    let mut d = vec![255u8; cells.len()];
    for (i, c) in cells.iter().enumerate() {
        let s = inside(c.kind);
        if (i % w > 0 && s != inside(cells[i - 1].kind))
            || (i % w + 1 < w && s != inside(cells[i + 1].kind))
            || (i >= w && s != inside(cells[i - w].kind))
            || (i + w < cells.len() && s != inside(cells[i + w].kind))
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
        *v = if inside(c.kind) { 128 - x } else { 128 + x };
    }
    d
}

pub(super) fn build(terrain: &ResolvedTerrainGrid, theater: &TheaterData) -> Vec<u8> {
    let ids = TileIds::resolve(theater);
    let w = usize::from(terrain.width());
    let h = usize::from(terrain.height());
    let mut cells = vec![Cell::default(); w * h];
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
        let cell = classify(c, &ids, name);
        let i = usize::from(c.ry) * w + usize::from(c.rx);
        if let Some(dest) = cells.get_mut(i) {
            *dest = cell;
            counts[cell.kind as usize] += 1;
        }
    }
    let coast = distance(&cells, w, |k| k == SEA);
    let roads = distance(&cells, w, |k| k == ROAD || k == DIRT || k == PAVEMENT);
    let natural = distance(&cells, w, |k| {
        matches!(k, PRESERVE | SHORE | SEA)
    });
    let mut data = vec![0u8; w * h * 8];
    let (surface, margins) = data.split_at_mut(w * h * 4);
    for (i, c) in cells.iter().enumerate() {
        let mut slope = c.slope;
        for j in [i.wrapping_sub(w), i + w, i.wrapping_sub(1), i + 1] {
            if j >= cells.len() || (i % w).abs_diff(j % w) > 1 || cells[j].kind == PRESERVE {
                continue;
            }
            slope = slope.max((c.height.abs_diff(cells[j].height) * 64).min(255) as u8);
        }
        let level = (128 + c.height).clamp(0, 255) as u8;
        surface[i * 4..i * 4 + 4].copy_from_slice(&[level, slope, c.rough, c.kind]);
        margins[i * 4..i * 4 + 4].copy_from_slice(&[coast[i], roads[i], c.vegetation, natural[i]]);
    }
    log::info!(
        "Landscape map {w}x{h} [protected,ground,rock,road,shore,water,paved,dirt] {counts:?}"
    );
    data
}

#[cfg(all(test, tests_render_a_r))]
mod tests {
    use super::*;
    #[test]
    fn signed_edge_distance_is_continuous_and_does_not_wrap() {
        let mut cells = vec![Cell::default(); 7 * 5];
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
}
