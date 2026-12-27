//! Integer, seed-addressed scenery. Never consume simulation or RMG draws.
//! Generate potential sites first, then reserve a deterministic subset.
use super::*;

const ROAD: u8 = 1;
const EXISTING: u8 = 2;
const OBJECT: u8 = 4;
const OVERLAY: u8 = 8;
const PATH: u8 = 16;
const EDGE: u8 = 32;
const PLANTED: u8 = 64;
const SIDE: usize = vera20k_core::map::landscape::MAX_GRID_SIDE as usize;

fn index([x, y]: Point) -> usize {
    usize::from(x) + usize::from(y) * SIDE
}
fn mark(mask: &mut [u8], p: Point, flag: u8) {
    if p.iter().all(|&v| usize::from(v) < SIDE) {
        mask[index(p)] |= flag;
    }
}

fn rank([x, y]: Point, seed: u16) -> u64 {
    let mut q = (u64::from(seed) << 32) | (u64::from(x) << 16) | u64::from(y);
    q = q.wrapping_add(0x9e3779b97f4a7c15);
    q = (q ^ (q >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    q = (q ^ (q >> 27)).wrapping_mul(0x94d049bb133111eb);
    q ^ (q >> 31)
}

fn score(style: &str, p: Point, seed: u16, road: u16) -> (u16, u64, Point) {
    let roll = rank(p, seed);
    let value = match style {
        "grove" => {
            // One jittered centre per 12x12 parcel. A smaller centre weight
            // makes some parcels rich groves and others open ground.
            let parcel = p.map(|v| v / 12);
            let h = rank(parcel, seed ^ 0x35bc);
            let dx = (p[0] % 12).abs_diff(3 + (h % 6) as u16);
            let dy = (p[1] % 12).abs_diff(3 + ((h >> 8) % 6) as u16);
            dx * dx + dy * dy + ((h >> 16) % 19) as u16 + (roll % 7) as u16
        }
        "verge" => road,
        _ => 0,
    };
    (value, roll, p)
}

fn neighborhood([x, y]: Point, radius: u16) -> impl Iterator<Item = (Point, u16)> {
    let left = x.saturating_sub(radius);
    let top = y.saturating_sub(radius);
    let last = (SIDE - 1) as u16;
    (left..=(x + radius).min(last)).flat_map(move |a| {
        (top..=(y + radius).min(last)).map(move |b| ([a, b], x.abs_diff(a).max(y.abs_diff(b))))
    })
}

#[derive(Clone, Copy)]
pub(super) struct Protection<'a> {
    pub starts: &'a [Point],
    pub paths: &'a BTreeSet<Point>,
    pub fixed: &'a BTreeSet<Point>,
    pub occupied: &'a BTreeSet<Point>,
}

pub(super) fn plant(
    map: &mut MapFile,
    stock: Option<&Catalog>,
    region: Region,
    seed: u16,
    opts: &Value,
    p: Protection<'_>,
) -> Result<Value> {
    place(map, stock, region, seed, opts, p, false)
}

pub(super) fn place(
    map: &mut MapFile,
    stock: Option<&Catalog>,
    region: Region,
    seed: u16,
    opts: &Value,
    p: Protection<'_>,
    rocks: bool,
) -> Result<Value> {
    let style = match opts.get("style") {
        Some(_) => field(opts, "style")?,
        None => "grove",
    };
    ensure!(
        matches!(style, "grove" | "verge" | "scatter"),
        "style must be grove, verge or scatter"
    );
    let count = number(opts, "count", 1, 512, 16)? as usize;
    let spacing = number(opts, "spacing", 1, 8, 2)? as u16;
    let species = (1..=25)
        .map(|i| format!("TREE{i:02}"))
        .filter(|name| stock.is_none_or(|d| d.registered("TerrainTypes", name)))
        .filter(|name| map.ini.section(name).is_none())
        .collect::<Vec<_>>();
    ensure!(
        rocks || !species.is_empty(),
        "no supported stock tree types in this theater"
    );
    let mut mask = vec![0u8; SIDE * SIDE];
    for &v in p.occupied.iter().chain(p.fixed.iter()) {
        mark(&mut mask, v, OBJECT);
    }
    for &v in p.paths {
        mark(&mut mask, v, PATH);
    }
    for t in &map.terrain_objects {
        mark(&mut mask, [t.rx, t.ry], EXISTING);
    }
    for t in &map.overlays {
        mark(&mut mask, [t.rx, t.ry], OVERLAY);
    }
    let field = PlayfieldBounds::from_map_header(&map.header);
    let mut sites = Vec::new();
    let mut sand = BTreeSet::new();
    let mut examined = 0usize;
    for c in &map.cells {
        let pos = [c.rx, c.ry];
        let (land, slope) = catalog::material(c, stock)?;
        let inside = field.contains_height_aware_packed(c.rx.into(), c.ry.into(), c.z as i8, slope);
        if land == LandType::Road {
            mark(&mut mask, pos, ROAD);
        }
        if !inside
            || slope != 0
            || matches!(
                land,
                LandType::Water | LandType::Beach | LandType::Rock | LandType::Wall
            )
        {
            mark(&mut mask, pos, EDGE);
        }
        // Trees use decimal y * 1000 + x. Rock overlays use a full plane.
        if !region.contains(pos) || (!rocks && c.rx >= 1000) {
            continue;
        }
        examined += 1;
        if !inside
            || slope != 0
            || c.legacy_ice_byte != 0
            || !matches!(land, LandType::Clear | LandType::Rough)
            || stock.is_some_and(|d| !d.input.ids.is_open_ground(c.tile_index))
            || p.starts
                .iter()
                .any(|&[x, y]| x.abs_diff(c.rx).max(y.abs_diff(c.ry)) <= 10)
        {
            continue;
        }
        if rocks
            && stock.is_some_and(|d| {
                d.input.ids.is_sand_lat(c.tile_index) || c.tile_index == d.input.ids.sand
            })
        {
            sand.insert(pos);
        }
        sites.push(pos);
    }
    let mut candidates = vec![];
    'site: for pos in sites {
        let mut road = u16::MAX;
        for (q, d) in neighborhood(pos, 4.max(spacing - 1)) {
            let flag = mask[index(q)];
            if flag & ROAD != 0 {
                road = road.min(d);
            }
            if d <= 1 && flag & (ROAD | PATH | EDGE) != 0
                || d <= 2 && flag & OBJECT != 0
                || d <= 3 && flag & OVERLAY != 0
                || d < spacing && flag & EXISTING != 0
            {
                continue 'site;
            }
        }
        if style == "verge" && road > 4 {
            continue;
        }
        candidates.push(score(style, pos, seed, road));
    }
    candidates.sort_unstable();
    let available = candidates.len();
    let mut placed = Vec::new();
    for (_, _, pos) in candidates {
        if neighborhood(pos, spacing - 1).any(|(q, _)| mask[index(q)] & PLANTED != 0) {
            continue;
        }
        let draw = rank(pos, seed ^ 0x4aa7);
        if rocks {
            let id = rmg::phases::rocks::rock_overlay(sand.contains(&pos), draw);
            map.overlays.push(OverlayEntry {
                rx: pos[0],
                ry: pos[1],
                overlay_id: id,
                frame: 0,
            });
            placed.push(json!({"at":pos,"overlay":id}));
        } else {
            let name = &species[(draw % species.len() as u64) as usize];
            map.terrain_objects.push(TerrainObject {
                rx: pos[0],
                ry: pos[1],
                name: name.clone(),
            });
            placed.push(json!({"at":pos,"type":name}));
        }
        mark(&mut mask, pos, PLANTED);
        if placed.len() >= count {
            break;
        }
    }
    Ok(
        json!({"style":style,"requested":count,"placed":placed.len(),"spacing":spacing,"examined":examined,
        "eligibleBeforeSpacing":available,"protectedPathCells":p.paths.len(),(if rocks {"rocks"} else {"trees"}):placed}),
    )
}
