//! Compile a bounded map recipe into an actual multiplayer map. All paths
//! belong to the host: a recipe can name a theater, never a file or directory.
//! Validation reads the *emitted* packs back through the game parser.
use super::*;
use serde::Deserialize;
use vera20k_core::{
    map::{
        entities::{EntityCategory, MapEntity},
        landscape::Surface,
        map_export::{ExportPreview, PreviewEncoding, multiplayer_map_text_with_preview},
        map_file::{MapCell, MapFile},
        overlay::{OverlayEntry, TerrainObject},
        playfield::{PlayfieldBounds, size_diamond_contains},
        preview::{PreviewSourceBounds, PreviewStartPoint},
        rmg::{self, RmgOptions},
        scenario_menu::preview_source_bounds_from_verified_source,
        waypoints::{Waypoint, multiplayer_start_waypoints_for_capacity, skirmish_player_capacity},
    },
    rules::{ini_parser::IniFile, terrain_rules::LandType},
};

mod briefing;
pub(super) use briefing::briefing;
mod catalog;
mod layout;
mod revision;
pub(super) use revision::{generate_edit, restyle, revise};
mod search;
pub(super) use search::search;
mod survey;
mod terrain;
#[cfg(test)]
mod tests;

use catalog::Catalog;
use layout::{Deposit, Lighting, Object, Trigger};
use terrain::{Patch, Road};

type Point = [u16; 2];
const MAX_BYTES: usize = 8 << 20;
const MISTWATER: &str = include_str!("../../../../examples/forge/maps/mistwater.json");
const DUSK: &str = include_str!("../../../../examples/forge/maps/dusk.json");
const EMERALD: &str = include_str!("../../../../examples/forge/maps/emerald.json");
const WATERSHED: &str = include_str!("../../../../examples/forge/maps/watershed.json");
const SURFACE_PRESETS: &str = include_str!("../../../../examples/forge/surface-details.json");
const RANGE: &str = include_str!("../../../../examples/forge/maps/range.json");
const RANDOM: &str = include_str!("../../../../examples/forge/maps/random.json");
const STRAITS: &str = include_str!("../../../../examples/forge/maps/straits.json");
const HARBOR: &str = include_str!("../../../../examples/forge/maps/harbor.json");

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Recipe {
    version: u8,
    name: String,
    #[serde(default)]
    theater: Theater,
    #[serde(default)]
    seed: u16,
    players: u8,
    size: Option<Point>,
    random: Option<Random>,
    landform: Option<terrain::Landform>,
    surface: Option<Surface>,
    starts: Option<Vec<Point>>,
    home_ore: Option<bool>,
    #[serde(default)]
    terrain: Vec<Patch>,
    #[serde(default)]
    roads: Vec<Road>,
    #[serde(default)]
    deposits: Vec<Deposit>,
    #[serde(default)]
    objects: Vec<Object>,
    #[serde(default)]
    districts: Vec<layout::districts::District>,
    lighting: Option<Lighting>,
    #[serde(default)]
    triggers: Vec<Trigger>,
    #[serde(default)]
    constraints: Limits,
}

#[derive(Deserialize, Default, Clone, Copy)]
#[serde(rename_all = "UPPERCASE")]
enum Theater {
    #[default]
    Temperate,
    Snow,
    Urban,
    Desert,
    NewUrban,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Random {
    map_type: u8,
    size: u8,
    hills: u8,
    water: u8,
    vegetation: u8,
    resources: u8,
    #[serde(default)]
    fair: bool,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Limits {
    min_base_cells: Option<u16>,
    min_ore: Option<u32>,
    max_ore_spread: Option<u32>,
    min_routes: Option<u8>,
    #[serde(default)]
    shared_sea: bool,
    #[serde(default)]
    paths: Vec<PathCheck>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PathCheck {
    from: Point,
    to: Point,
    #[serde(default)]
    sea: bool,
    max_steps: Option<u32>,
}

fn check_limits(limits: &Limits) -> Result<()> {
    ensure!(
        limits.min_routes.unwrap_or(1) <= 4,
        "minRoutes must be 0..4"
    );
    ensure!(
        limits.min_base_cells.unwrap_or(0) <= 361,
        "minBaseCells must be 0..361"
    );
    ensure!(
        limits.paths.len() <= 32
            && limits
                .paths
                .iter()
                .all(|p| p.from != p.to && p.max_steps != Some(0)),
        "provide at most 32 paths with distinct endpoints and positive maxSteps"
    );
    Ok(())
}

fn recipe(v: &Value) -> Result<Recipe> {
    let mut s: Recipe = serde_json::from_value(v.clone()).context("map recipe")?;
    ensure!(s.version == 1, "map version must be 1");
    layout::districts::expand(&mut s)?;
    ensure!((2..=30).contains(&s.players), "players must be 2..30");
    ensure!(
        !s.name.trim().is_empty()
            && s.name.len() <= 96
            && !s.name.chars().any(|c| c.is_control() || ";[]=".contains(c)),
        "invalid map title"
    );
    ensure!(
        s.terrain.len() <= 128
            && s.roads.len() <= 128
            && s.deposits.len() <= 128
            && s.objects.len() <= 2048
            && s.triggers.len() <= 64,
        "too many map operations"
    );
    check_limits(&s.constraints)?;
    if let Some(surface) = &mut s.surface {
        if v["surface"].get("seed").is_none() {
            surface.seed = s.seed;
        }
        surface.validate().map_err(|e| anyhow!("surface: {e}"))?;
    }
    if let Some(form) = &s.landform {
        form.validate(&s)?;
    }
    if let Some(r) = &s.random {
        ensure!(
            s.starts.is_none()
                && s.size.is_none()
                && s.terrain.is_empty()
                && s.roads.is_empty()
                && s.home_ore.is_none(),
            "random owns terrain, roads, starts, size and home ore"
        );
        ensure!(
            s.players <= 8
                && r.map_type <= 4
                && r.size <= 3
                && r.hills <= 100
                && r.water <= 100
                && r.vegetation <= 100
                && r.resources <= 3,
            "invalid RMG options"
        );
    } else {
        ensure!(
            s.size.and_then(rmg::MapGeometry::for_interior).is_some(),
            "size must be two interior dimensions, 32..{}",
            rmg::MapGeometry::MAX_INTERIOR
        );
        ensure!(
            s.starts
                .as_ref()
                .is_none_or(|v| v.len() == usize::from(s.players)),
            "one start per player required"
        );
    }
    Ok(s)
}

fn initial(s: &Recipe, data: Option<&Catalog>) -> Result<(MapFile, BTreeSet<Point>)> {
    let opts = RmgOptions {
        theater: s.theater as i32,
        seed: s.seed.into(),
        num_players: s.players.into(),
        ..Default::default()
    };
    if let Some(random) = &s.random {
        return data
            .context("random terrain requires --data")?
            .random_map(opts, random)
            .map(|map| (map, BTreeSet::new()));
    }
    let [width, height] = s.size.context("size required")?;
    let mut map = rmg::emit::empty_map_file(&opts, width.into(), height.into());
    let [w, h] = [map.header.width as i32, map.header.height as i32];
    // Same diagonal order as the RMG emitter. The exterior border is real
    // terrain, never missing or replaced by a rectangular W x H array.
    for sum in w + 1..=w + 2 * h {
        for x in 1..w + h {
            let y = sum - x;
            if size_diamond_contains(w, h, (x as i16, y as i16)) {
                map.cells.push(MapCell {
                    rx: x as u16,
                    ry: y as u16,
                    tile_index: 0,
                    sub_tile: 0,
                    z: 0,
                    legacy_ice_byte: 0,
                });
            }
        }
    }
    layout::place_starts(&mut map, s)?;
    let lanes = terrain::paint(&mut map, s, data)?;
    Ok((map, lanes))
}

pub(super) fn generate(spec: &Value) -> Result<(Vec<u8>, Value)> {
    compile(spec, None)
}

pub(super) fn generate_with_data(spec: &Value, data: Option<&Path>) -> Result<(Vec<u8>, Value)> {
    if data.is_none() {
        return generate(spec);
    }
    compile(spec, data)
}

fn compile(spec: &Value, data: Option<&Path>) -> Result<(Vec<u8>, Value)> {
    let s = recipe(spec)?;
    let theater = rmg::emit::theater_name(s.theater as i32);
    let stock = data.map(|path| Catalog::open(path, theater)).transpose()?;
    compile_with_stock(s, stock.as_ref())
}

fn compile_with_stock(s: Recipe, stock: Option<&Catalog>) -> Result<(Vec<u8>, Value)> {
    let (bytes, report) = measure_with_stock(s, stock)?;
    require_playable(&report)?;
    Ok((bytes, report))
}

fn require_playable(report: &Value) -> Result<()> {
    ensure!(
        report["ok"] == true,
        "map constraints failed: {}",
        report["issues"]
    );
    Ok(())
}

// Keep the invalid survey private. A bounded search may use it to propose
// new starts, but export and transactions must pass the original constraints.
fn measure_with_stock(s: Recipe, stock: Option<&Catalog>) -> Result<(Vec<u8>, Value)> {
    let (mut map, lanes) = initial(&s, stock)?;
    layout::populate(&mut map, &s, stock)?;
    let scenery = if let Some(form) = &s.landform {
        Some(revision::populate_scenery(
            &mut map,
            stock.context("landform requires --data")?,
            &s,
            form,
            lanes,
        )?)
    } else {
        None
    };

    let base = survey::Grid::from_map(&map, stock)?;
    let starts = start_list(&map, s.players)?;
    // Legacy recipes retain their exact exported bytes. New profiles
    // also carry a climate-aware lobby preview inside the standalone map.
    let shaped = s.landform.as_ref().is_some_and(terrain::Landform::shaped);
    let style = s.surface.as_ref().filter(|v| v.geology.is_some() || shaped);
    let (preview, header) = base.preview(&starts, false, style)?;
    let encoding = if style.is_some() || shaped {
        PreviewEncoding::Lobby
    } else {
        PreviewEncoding::Original
    };
    let text = multiplayer_map_text_with_preview(
        &map,
        &s.name,
        2,
        s.players.into(),
        Some((
            ExportPreview {
                width: preview.width,
                height: preview.height,
                rgba: &preview.rgba,
            },
            encoding,
        )),
        Some(&header),
    );
    let mut bytes = layout::link_transfers(&map, text)?;
    if let Some(surface) = &s.surface {
        bytes.extend_from_slice(b"\r\n");
        let section = surface.section().map_err(|e| anyhow!("surface: {e}"))?;
        bytes.extend_from_slice(section.replace('\n', "\r\n").as_bytes());
    }
    ensure!(
        bytes.len() <= MAX_BYTES,
        "map exceeds the lobby limit of 8 MiB"
    );
    let decoded = MapFile::from_bytes(&bytes).map_err(|e| anyhow!("reloading map: {e}"))?;
    ensure!(
        decoded.preview.decoded.is_some()
            && preview_source_bounds_from_verified_source(&decoded.ini).as_ref() == Some(&header),
        "map preview round trip failed"
    );
    ensure!(
        decoded.cells.len() == map.cells.len()
            && decoded.entities.len() == map.entities.len()
            && decoded.overlays.len() == map.overlays.len()
            && decoded.terrain_objects.len() == map.terrain_objects.len()
            && start_list(&decoded, s.players)? == starts,
        "map round trip lost positions"
    );
    let transfers = layout::transfer_slots(&s);
    let trigger_count = s.triggers.len() + transfers.len();
    ensure!(
        decoded.triggers.len() == trigger_count
            && decoded.actions.len() == trigger_count
            && decoded.events.len() == trigger_count
            && decoded.tags.len() == trigger_count,
        "map round trip lost trigger data"
    );
    ensure!(
        Surface::parse(&decoded.ini).map_err(|e| anyhow!("surface: {e}"))? == s.surface,
        "map round trip lost surface settings"
    );
    layout::check_placements(&map, &decoded)?;
    base.check_tiles(&decoded)?;
    let mut report = inspect(&decoded, stock, &s.constraints, &bytes)?;
    report["seed"] = json!(s.seed);
    report["transfers"] = json!(transfers);
    report["generator"] = json!(if s.random.is_some() {
        "rmg"
    } else if s.landform.is_some() {
        "landform"
    } else {
        "plan"
    });
    if let Some(scenery) = scenery {
        report["scenery"] = scenery;
    }
    Ok((bytes, report))
}

fn start_list(map: &MapFile, n: u8) -> Result<Vec<Point>> {
    (0..u32::from(n))
        .map(|i| {
            let wp = map
                .waypoints
                .get(&i)
                .with_context(|| format!("missing start {i}"))?;
            Ok([wp.rx, wp.ry])
        })
        .collect()
}

pub(super) fn is_multiplayer_map(map: &MapFile) -> bool {
    map.ini
        .section_or_empty("Basic")
        .read_bool("MultiplayerOnly", false)
}

fn inspect(map: &MapFile, stock: Option<&Catalog>, limits: &Limits, bytes: &[u8]) -> Result<Value> {
    let multiplayer = is_multiplayer_map(map);
    let starts = if multiplayer {
        let cap = skirmish_player_capacity(&map.ini);
        // The lobby ignores -1 but counts zero. The waypoint decoder
        // drops zero and wraps -1 to a coordinate. Validate the actual
        // slots promised by the lobby before reading their positions.
        let slots = map.ini.section_or_empty("Waypoints");
        ensure!(
            (2..=30).contains(&cap)
                && (0..cap).all(|i| slots.read_int(&i.to_string(), 0) > 0),
            "expected 2..30 consecutive start waypoints matching lobby capacity {cap}"
        );
        start_list(map, cap as u8)?
    } else {
        Vec::new()
    };
    let grid = survey::Grid::from_map(map, stock)?;
    let style = Surface::parse(&map.ini).map_err(|e| anyhow!("surface: {e}"))?;
    let mut report = grid.report(&starts, limits, style.as_ref())?;
    if !multiplayer
        && !map.ini.section_or_empty("Basic").is_present("MultiplayerOnly")
        && multiplayer_start_waypoints_for_capacity(&map.waypoints, skirmish_player_capacity(&map.ini))
            .len()
            >= 2
        && let Some(warnings) = report["warnings"].as_array_mut()
    {
        warnings.push(json!(
            "MultiplayerOnly is absent; treating map as single-player and skipping start-waypoint checks."
        ));
        report["assumedCampaign"] = json!(true);
    }
    if map.entities.iter().any(|entity| {
        entity.category == EntityCategory::Structure
            && map.ini.section(&entity.type_id).is_some_and(|section| {
                section.is_present("Image") || section.is_present("Foundation")
            })
    }) && let Some(warnings) = report["warnings"].as_array_mut()
    {
        warnings.push(json!(
            "Map overrides building art or foundations. Static routes use catalog footprints. Check clearance in play."
        ));
        report["approximateFootprints"] = json!(true);
    }
    report["theater"] = json!(map.header.theater);
    if let Some(style) = style {
        report["surface"] = json!(style);
    } else if let Ok(Some(paused)) = Surface::configured(&map.ini) {
        report["pausedSurface"] = json!(paused);
    }
    report["size"] = json!([map.header.local_width, map.header.local_height]);
    report["players"] = json!(starts.len());
    report["items"] = json!({"cells":map.cells.len(),"overlays":map.overlays.len(),"objects":map.entities.len(),
      "terrainObjects":map.terrain_objects.len(),"triggers":map.triggers.len(),"embeddedPreview":map.preview.decoded.is_some()});
    report["validation"] = json!(if stock.is_some() {
        "stock-theater"
    } else {
        "flat-only"
    });
    report["sha256"] = json!(sha256_hex(bytes));
    report["bytes"] = json!(bytes.len());
    Ok(report)
}

pub(super) fn analyze(bytes: &[u8]) -> Result<Value> {
    analyze_source(bytes, None)
}

pub(super) fn analyze_with_data(bytes: &[u8], data: Option<&Path>) -> Result<Value> {
    if data.is_none() {
        return analyze(bytes);
    }
    analyze_source(bytes, data)
}

/// Independent of the playtester. Check the exact packaged map, never a
/// mutable copy of the author's project or a guest-provided override.
pub(super) fn blind_routes(bytes: &[u8], data: &Path, source: &Value) -> Result<Value> {
    ensure!(bytes.len() <= MAX_BYTES, "oversized map");
    let map = MapFile::from_bytes(bytes).map_err(|e| anyhow!("map: {e}"))?;
    let stock = Catalog::open(data, &map.header.theater.to_ascii_uppercase())?;
    let grid = survey::Grid::from_map(&map, Some(&stock))?;
    object(source, "from to destination?")?;
    let from: Point = serde_json::from_value(source["from"].clone())?;
    let to: Point = serde_json::from_value(source["to"].clone())?;
    let dest: Option<[u16; 4]> = source
        .get("destination")
        .cloned()
        .map(serde_json::from_value)
        .transpose()?;
    grid.connectivity(from, to, dest, &map, &stock)
}

fn analyze_source(bytes: &[u8], data: Option<&Path>) -> Result<Value> {
    ensure!(bytes.len() <= MAX_BYTES, "map exceeds 8 MiB");
    let map = MapFile::from_bytes(bytes).map_err(|e| anyhow!("loading map: {e}"))?;
    let theater = map.header.theater.to_ascii_uppercase();
    ensure!(
        matches!(
            theater.as_str(),
            "TEMPERATE" | "SNOW" | "URBAN" | "DESERT" | "NEWURBAN" | "LUNAR"
        ),
        "unsupported theater"
    );
    let stock = data.map(|path| Catalog::open(path, &theater)).transpose()?;
    inspect(&map, stock.as_ref(), &Limits::default(), bytes)
}

// Keep the extensible surface schema out of the map descriptor's macro
// expansion. The public object stays flat for Studio and SDK clients.
fn describe_surface() -> Value {
    let mut surface = json!({
        "biome":["meadow","tundra","badlands","volcanic","coast"],"weather":["clear","rain","snow","storm","blizzard","seasons","sandstorm"],
        "dayCycle":"0 or 240..216000 frames","current":"-100..100","seasonOffset":"0 summer, 1 autumn, 2 winter, 3 spring",
        "percent":["strength","variation","gravel","snow","moisture","forest","understory","wind","gusts","clouds","reflections","life","wear","precipitation",
            "relief","ecology","erosion","craters","weathering","shoreDetail","slopeContrast","sunShadows",
            "airDepth","waterMotion","contactFx","detailBudget","dayOffset","cropRows","geology"],"seed":"u16, inherits map seed","scale":"20..400 percent",
        "scenery":{"kinds":["rail","drain","hedge","quay","falls"],"shape":"up to 32 {kind,from:[rx,ry],to:[rx,ry]} lines. One cell axis, 1..256 steps, falls up to 14. No collisions."},
        "keepGround":"Set true for procedural planting over the original terrain and water art. The map retains its base textures, roads, shores and ground decals.",
        "trees":"Up to 4096 {id,at:[rx,ry],scale?} roots on distinct flat, unobstructed land cells. ID GWT01A..GWT16D (16 families x A..D), scale 50..150%, default 100. Visual only, even with forest=0.",
        "slopeContrast":"0..100 signed grade, crest, toe and paired ramp shoulders",
        "sunShadows":"0..100 projected sunlight on buildings and models. An enabled external sun filter takes priority.",
        "airDepth":"0..100 aerial perspective, valley fog and weather scattering",
        "waterMotion":"0..100 secondary flow around supports, silt, caustics and broken shore ice",
        "contactFx":"0..100 local wheel, track, downwash and pressure responses. No gameplay state.",
        "detailBudget":"0..100 fine samples and transient particles. Below 43 uses quarter-size reflections.",
        "cropRows":"0..100 cultivation on flat green LAT only. 0 for uncultivated ground.",
        "dayOffset":"0..100 starting solar phase. Noon 0, sunset 25, midnight 50, sunrise 75. Fixed time if dayCycle is zero.",
        "relief":"0..100 material relief and lighting","ecology":"0..100 understory, banks and ground cover",
        "erosion":"0..100 visual slope weathering, independent of landform.erosion passes",
        "craters":"0..100 impact depth","retention":"-1 whole match, 0 per mark, 1..216000 simulation frames",
        "weathering":"0..100 weather-driven puddles and wear","shoreDetail":"0..100 shallows and underwater refraction"
    });
    surface["rockStyle"] = json!(["granite", "sandstone", "glacier", "basalt"]);
    surface["snowLine"] = "optional altitude 0..14".into();
    surface["lavaFlow"] = "volcanic cliff intensity 0..100".into();
    surface["period"] = "240..216000 frames".into();
    surface["tracks"] = "bool".into();
    surface["scars"] = "bool".into();
    surface["layers"] = "base, soil, rock, snow. Each is a mod-local DDS name.".into();
    surface
}

pub(super) fn describe() -> Value {
    json!({
        "version":1,
        "coordinates":"[rx,ry] in game cells. Rectangles [x,y,width,height] follow the two cell axes. Interior W,H has Size W+4,H+12 and LocalSize 2,5,W,H.",
        "required":["version","name","players","size OR random"],
        "theater":["TEMPERATE","SNOW","URBAN","DESERT","NEWURBAN"],
        "seed":"u16, default 0",
        "players":"2..30. Omit starts to generate slots clockwise, or supply exactly this many points.",
        "size":"[32..504,32..504] interior dimensions",
        "random":{"mapType":"0..4","size":"0..3","hills":"0..100","water":"0..100","vegetation":"0..100","resources":"0..3","fair":"bool, optional","limits":"2..8 players. Requires --data. Excludes size, terrain, roads, starts and homeOre."},
        "landform":{"requires":"--data, 2..8 players, size 64..504, excludes random",
            "shape":["rolling","ridges","mesas","dunes","caldera","fjord","lagoon"],
            "height":"0..8","erosion":"0..24 passes","wavelength":"12..80 cells","baseRadius":"8..16",
            "river":{"size":"96..504 on both axes","width":"5..16","bend":"0..36","bridges":"1..3","approach":"6..96"},
            "links":{"surface":["dirt","stone"],"through":"2..16 [rx,ry] along a dry route, may use existing bridges","width":"1, 3 (default), 5. Shoulders taper near slopes and reservations","budget":"32 links, 128 waypoints total"},
            "features":{"kind":["tributary","lake","island","ridge","ravine","trail"],"path":"1..64 [rx,ry] control points. Up to 64 features","radius":"tributary 3..24, lake/island 5..64, ridge/ravine 4..72, trail 1..5"},
            "cliffs":"0..8 plateaus with opposite ramps","cuts":"0 straight or 1..8 terrain cells of contour erosion","trees":"0..512","rocks":"0..256 TEMPERATE","spacing":"1..8"},
        "surface":describe_surface(),
        "surfacePresets":serde_json::from_str::<Value>(SURFACE_PRESETS).unwrap_or(Value::Null),
        "surfaceEditing":"Merge one surfacePresets entry into spec.surface or the full map.analyze surface/pausedSurface before map.surface. balanced contains the defaults. Set surface to null to pause.",
        "terrain":{"limit":128,"requires":"--data","rect":["water","pave","green","sand","rough","hill","plateau","crag","massif"],
            "hill":"levels 1..4","plateau":"ramps: one or more of N,E,S,W",
            "crag":"Four-level rock ridge without ramps. Short side exactly 2. Reserve one extra cell on the +x and +y sides for the foot.",
            "massif":{"tiers":"1..3, each four levels high","cuts":"1..8 (4 by default)","passes":"1..4 {side:N/E/S/W,lanes:1..6,shift:signed cells}","bounds":"each bench 16..192 cells, inset by cuts + 8 per tier. Leave three cells outside for approaches."},
            "stamp":"kind template, at [rx,ry], tile integer and level 0..12"},
        "roads":"up to 128. from/to on one axis, 3 cells wide. bridge:true requires exactly one water crossing. Requires --data.",
        "homeOre":"default true. Each start receives one nearby field in plan mode.",
        "deposits":"up to 128. at, radius 1..12, density 1..12, gems (optional bool)",
        "districts":{"kind":["village","farm","freight"],"at":"origin [rx,ry] of a 32x24 dry site, transpose:true for 24x32","limit":"6 sites, TEMPERATE. Stock civilian buildings and flat lots. Enable surface for scenery lines."},
        "objects":{"limit":2048,"kind":["unit","building","infantry","aircraft","tree","ship","shipyard"],"fields":["type","at","owner?","facing?","health?","footprint?","transferToSlot?"],"owner":"Neutral, computer or human (units only). transferToSlot grants a neutral building or shipyard to a zero-based start slot via a time-zero trigger. Multiple triggers can resolve on different simulation frames."},
        "lighting":"ambient, red, green, blue in 0..2, optional ground, level and fade {everyFrames:1..3600, stepPercent:1..200} for ambient triggers",
        "lighting.emitters":"Up to 32 overrides {type,radiusCells:0.25..32,intensity:0..2,tint:[red,green,blue] in -2..2}. Requires --data and a placed stock building. Applies to ALL buildings of each given type in this map.",
        "triggers":"up to 64. elapsed time (after in simulation seconds) with revealAll or setAmbient. Values use the engine's integer units.",
        "constraints":{"minBaseCells":"0..361 flat cells within 9","minOre":"units within 24 movement steps, gems count double","maxOreSpread":"max minus min","minRoutes":"0..4 conservative disjoint routes per pair. 0 allows islands.","sharedSea":"require a shared water component with 3x3 space near each start",
            "paths":"up to 32. from and to game cells. Optional sea:true for ships, maxSteps for a route budget"},
        "diagnostic":"Static planning only. Verify the actual map in simulations with the target mod and players.",
        "cartography":revision::describe(),
        "search":{"adjustStarts":"0 (fixed) or 1..12 cells. For explicit starts short of minBaseCells, try one local adjustment and rerun the original checks. Inspect attempts[].adjustments before applying."},
        "examples":{"mistwater":serde_json::from_str::<Value>(MISTWATER).unwrap_or(Value::Null),
            "dusk":serde_json::from_str::<Value>(DUSK).unwrap_or(Value::Null),
            "emerald":serde_json::from_str::<Value>(EMERALD).unwrap_or(Value::Null),
            "watershed":serde_json::from_str::<Value>(WATERSHED).unwrap_or(Value::Null),
                    "range":serde_json::from_str::<Value>(RANGE).unwrap_or(Value::Null),
                    "harbor":serde_json::from_str::<Value>(HARBOR).unwrap_or(Value::Null),
                    "random":serde_json::from_str::<Value>(RANDOM).unwrap_or(Value::Null),
                    "straits":serde_json::from_str::<Value>(STRAITS).unwrap_or(Value::Null)}
    })
}
