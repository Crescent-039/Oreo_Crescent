//! Authoring uses bounded, typed inputs. No free-form INI sections, tags,
//! commands, asset paths or executable scripts are accepted here.
use super::*;
use std::fmt::Write as _;
pub(super) mod districts;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Deposit {
    at: Point,
    radius: u16,
    density: u8,
    #[serde(default)]
    gems: bool,
}
#[derive(Deserialize, Clone, Copy, PartialEq)]
#[serde(rename_all = "camelCase")]
enum Kind {
    Building,
    Unit,
    Infantry,
    Aircraft,
    Tree,
    Ship,
    Shipyard,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Object {
    at: Point,
    kind: Kind,
    #[serde(rename = "type")]
    name: String,
    owner: Option<Value>,
    facing: Option<u8>,
    health: Option<u16>,
    footprint: Option<Point>,
    #[serde(rename = "transferToSlot")]
    transfer_to_slot: Option<u8>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Lighting {
    ambient: f64,
    red: f64,
    green: f64,
    blue: f64,
    #[serde(default)]
    ground: f64,
    #[serde(default)]
    level: f64,
    fade: Option<AmbientFade>,
    #[serde(default)]
    emitters: Vec<Emitter>,
}

/// These are match-wide type overrides, not per-instance paint. Authoring
/// a random section is forbidden, as it could also be a gameplay INI key.
#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Emitter {
    #[serde(rename = "type")]
    name: String,
    radius_cells: f64,
    intensity: f64,
    tint: [f64; 3],
}

impl Lighting {
    fn write_emitters(
        &self,
        sections: &mut String,
        objects: &[Object],
        data: Option<&Catalog>,
    ) -> Result<()> {
        ensure!(self.emitters.len() <= 32, "too many lighting.emitters");
        let mut seen = std::collections::BTreeSet::new();
        for e in &self.emitters {
            let name = &e.name;
            ensure!(
                identifier(name)
                    && data.is_some_and(|d| d.registered("BuildingTypes", name))
                    && objects
                        .iter()
                        .any(|o| o.name == *name
                            && matches!(o.kind, Kind::Building | Kind::Shipyard)),
                "lighting.emitters requires --data and a placed, registered building ({name})"
            );
            ensure!(
                seen.insert(name.to_ascii_uppercase()),
                "duplicate emitter type {name}"
            );
            ensure!(
                (0.25..=32.0).contains(&e.radius_cells)
                    && (0.0..=2.0).contains(&e.intensity)
                    && e.tint.iter().all(|n| (-2.0..=2.0).contains(n)),
                "invalid radius, intensity or tint for emitter {name}"
            );
            writeln!(sections, "[{name}]")?;
            writeln!(
                sections,
                "LightVisibility={}",
                (e.radius_cells * 256.0).round() as i32
            )?;
            writeln!(sections, "LightIntensity={:.4}", e.intensity)?;
            for (channel, tint) in ["Red", "Green", "Blue"].iter().zip(e.tint) {
                writeln!(sections, "Light{channel}Tint={tint:.4}")?;
            }
        }
        Ok(())
    }
}

/// The map's own rules control both directions of ambient changes. Keep the
/// project interface in ticks and whole percentage points, not raw MINUTES.
#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct AmbientFade {
    every_frames: u16,
    step_percent: u8,
}

impl AmbientFade {
    fn write(&self, sections: &mut String) -> Result<()> {
        ensure!(
            (1..=3600).contains(&self.every_frames) && (1..=200).contains(&self.step_percent),
            "lighting.fade requires everyFrames in 1..3600 and stepPercent in 1..200"
        );
        // The game truncates rate * 900 and step * 100. Aim for the middle
        // of the bin to survive decimal storage and the rules' float parser.
        let rate = (f64::from(self.every_frames) + 0.5) / 900.0;
        let step = (f64::from(self.step_percent) + 0.5) / 100.0;
        writeln!(sections, "[AudioVisual]")?;
        writeln!(sections, "AmbientChangeRate={rate:.8}")?;
        writeln!(sections, "AmbientChangeStep={step:.8}")?;
        Ok(())
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", tag = "action", deny_unknown_fields)]
pub(super) enum Trigger {
    RevealAll { after: u16 },
    SetAmbient { after: u16, percent: u8 },
}

pub(super) fn place_starts(map: &mut MapFile, s: &Recipe) -> Result<()> {
    let h = &map.header;
    let area = PlayfieldBounds::from_map_header(h);
    let mut chosen = Vec::new();
    let n = i32::from(s.players);
    for slot in 0..s.players {
        let [x, y] = if let Some(points) = &s.starts {
            points[slot as usize]
        } else if s.landform.as_ref().is_some_and(|f| f.river.is_some()) {
            // Alternate banks. A slot always has a flat square behind the approaches.
            let cx = (h.width + h.height) as i32 / 2;
            let m = h.local_width.min(h.local_height) as i32;
            let bank = i32::from(slot) % 2;
            let count = (n + 1 - bank) / 2;
            let row = i32::from(slot) / 2;
            let dy = (2 * row + 1 - count) * (m / 4) / (count - 1).max(1);
            [
                (cx + (2 * bank - 1) * (m * 9 / 20)) as u16,
                (cx - 1 + dy) as u16,
            ]
        } else {
            // Diamond ring in world axes. Integer interpolation avoids
            // cross-platform rounding of trigonometric functions.
            let cx = (h.width + h.height) as i32 / 2;
            let cy = cx - 1;
            let radius = (h.local_width.min(h.local_height) as i32 * 2 / 3).min(cx - 6);
            let total = i32::from(slot) * 4;
            let a = total % n * radius / n;
            let b = radius - a;
            let (dx, dy) = match total / n {
                0 => (-b, -a),
                1 => (a, -b),
                2 => (b, a),
                _ => (-a, b),
            };
            [(cx + dx) as u16, (cy + dy) as u16]
        };
        ensure!(
            x < 1000 && area.contains_geometry_packed(x.into(), y.into()),
            "start {slot} is outside the playfield or cannot be encoded as a waypoint"
        );
        ensure!(
            chosen
                .iter()
                .all(|&[a, b]: &Point| x.abs_diff(a).max(y.abs_diff(b)) >= 6),
            "start {slot} is too close to another start"
        );
        chosen.push([x, y]);
        let index = slot.into();
        map.waypoints.insert(
            index,
            Waypoint {
                index,
                rx: x,
                ry: y,
            },
        );
    }
    Ok(())
}

// Map object constructors resolve exact House names. Player-at selectors
// belong to triggers and do not resolve as object owners. Skirmish also
// skips structures assigned directly to the local human.
fn owner(obj: &Object) -> Result<String> {
    let Some(v) = obj.owner.as_ref() else {
        return Ok("Neutral".into());
    };
    Ok(match v.as_str() {
        Some("Neutral") => "Neutral",
        Some("human") => {
            ensure!(
                !matches!(obj.kind, Kind::Building | Kind::Shipyard),
                "skirmish skips human structures. Use a neutral structure with transferToSlot"
            );
            "<human player>"
        }
        Some("computer") => "Computer",
        _ => bail!(
            "owner must be Neutral, human or computer. Slot selectors are invalid object owners"
        ),
    }
    .into())
}

pub(super) fn transfer_slots(s: &Recipe) -> BTreeSet<u8> {
    s.objects
        .iter()
        .filter_map(|o| o.transfer_to_slot)
        .collect()
}

fn transfer_tag(slot: u8) -> String {
    format!("BD{slot:06X}")
}

// The shared map exporter writes a fixed None tag. Replace only that
// field of explicitly opted-in structures, preserving every other column.
// A format change fails closed before the new map can be committed.
pub(super) fn link_transfers(map: &MapFile, text: String) -> Result<Vec<u8>> {
    if map.entities.iter().all(|e| e.trigger_tag.is_none()) {
        return Ok(text.into_bytes());
    }
    let entities = map
        .entities
        .iter()
        .filter(|e| e.category == EntityCategory::Structure)
        .collect::<Vec<_>>();
    let (prefix, body) = text
        .split_once("[Structures]\n")
        .context("missing Structures")?;
    let (lines, suffix) = body.split_once("\n\n").context("unterminated Structures")?;
    ensure!(
        lines.lines().count() == entities.len(),
        "unexpected structure count"
    );
    let mut output = String::with_capacity(text.len() + entities.len() * 4);
    output.push_str(prefix);
    output.push_str("[Structures]\n");
    for (i, (line, entity)) in lines.lines().zip(entities).enumerate() {
        if let Some(tag) = entity.trigger_tag.as_deref() {
            let (index, payload) = line.split_once('=').context("invalid structure line")?;
            let mut fields = payload.split(',').collect::<Vec<_>>();
            ensure!(
                index.parse::<usize>()? == i
                    && fields.get(6) == Some(&"None")
                    && fields[0] == "Neutral"
                    && fields[1] == entity.type_id
                    && fields[3].parse::<u16>()? == entity.cell_x
                    && fields[4].parse::<u16>()? == entity.cell_y,
                "unexpected structure identity while assigning tag"
            );
            fields[6] = tag;
            writeln!(output, "{index}={}", fields.join(","))?;
        } else {
            writeln!(output, "{line}")?;
        }
    }
    output.push('\n');
    output.push_str(suffix);
    Ok(output.into_bytes())
}

pub(super) fn check_placements(map: &MapFile, decoded: &MapFile) -> Result<()> {
    // Export groups rows by category. Sort by map facts so testing an
    // interleaved recipe checks every entity, not just the total.
    fn rows(map: &MapFile) -> Vec<(Point, u8, &str, &str, i32, u8, Option<&str>)> {
        let mut out = map
            .entities
            .iter()
            .map(|e| {
                (
                    [e.cell_x, e.cell_y],
                    e.category as u8,
                    e.type_id.as_str(),
                    e.owner.as_str(),
                    e.health,
                    e.facing,
                    e.trigger_tag.as_deref().filter(|v| *v != "None"),
                )
            })
            .collect::<Vec<_>>();
        out.sort_unstable();
        out
    }
    fn trees(map: &MapFile) -> Vec<(Point, &str)> {
        let mut out = map
            .terrain_objects
            .iter()
            .map(|t| ([t.rx, t.ry], t.name.as_str()))
            .collect::<Vec<_>>();
        out.sort_unstable();
        out
    }
    ensure!(
        rows(map) == rows(decoded),
        "map round trip changed object locations, owners, tags or attributes"
    );
    ensure!(
        trees(map) == trees(decoded),
        "map round trip changed terrain objects"
    );
    Ok(())
}

fn identifier(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 32
        && s.bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-')
}

pub(super) fn foundation(ini: &IniFile, data: Option<&Catalog>, name: &str) -> Option<Point> {
    if let Some(size) = data.and_then(|d| d.foundation(name)) {
        return Some(size);
    }
    let text = catalog::entry(ini, "ForgeFootprints", name)?;
    let (x, y) = text.split_once('x')?;
    let pair = [x.parse().ok()?, y.parse().ok()?];
    pair.iter().all(|n| (1..=32).contains(n)).then_some(pair)
}

pub(super) fn entity_rect(e: &MapEntity, ini: &IniFile, data: Option<&Catalog>) -> Point {
    if e.category == EntityCategory::Structure {
        foundation(ini, data, &e.type_id).unwrap_or([1, 1])
    } else {
        [1, 1]
    }
}

pub(super) fn rect([x, y]: Point, [w, h]: Point) -> impl Iterator<Item = Point> {
    (0..w).flat_map(move |dx| (0..h).map(move |dy| [x.saturating_add(dx), y.saturating_add(dy)]))
}

fn metadata(map: &mut MapFile, s: &Recipe, data: Option<&Catalog>) -> Result<()> {
    let mut sections = String::new();
    if let Some(l) = &s.lighting {
        let items = [
            ("Ambient", l.ambient),
            ("Red", l.red),
            ("Green", l.green),
            ("Blue", l.blue),
            ("Ground", l.ground),
            ("Level", l.level),
        ];
        sections.push_str("[Lighting]\n");
        for (name, value) in items {
            ensure!((0.0..=2.0).contains(&value), "lighting {name} must be 0..2");
            writeln!(sections, "{name}={value:.3}")?;
        }
        if let Some(fade) = &l.fade {
            fade.write(&mut sections)?;
        }
        l.write_emitters(&mut sections, &s.objects, data)?;
    }
    let slots = transfer_slots(s);
    if !s.triggers.is_empty() || !slots.is_empty() {
        let mut tags = String::from("[Tags]\n");
        let mut events = String::from("[Events]\n");
        let mut actions = String::from("[Actions]\n");
        sections.push_str("[Triggers]\n");
        for (i, t) in s.triggers.iter().enumerate() {
            let (after, action, value) = match *t {
                Trigger::RevealAll { after } => (after, 16, 0),
                Trigger::SetAmbient { after, percent } => {
                    ensure!(percent <= 200, "ambient percent must be <=200");
                    (after, 73, percent)
                }
            };
            let id = format!("AF{i:06X}");
            writeln!(sections, "{id}=Neutral,<none>,Forge{i},0,1,1,1,0")?;
            writeln!(tags, "BF{i:06X}=0,Forge{i},{id}")?;
            writeln!(events, "{id}=1,13,0,{after}")?;
            writeln!(actions, "{id}=1,{action},0,{value},0,0,0,0,A")?;
        }
        // One native one-shot transfer per occupied destination slot,
        // independent of authored AF/BF timer IDs and other neutral objects.
        for slot in slots {
            ensure!(
                slot < s.players,
                "transferToSlot {slot} is outside this map's starts"
            );
            let id = format!("AD{slot:06X}");
            let tag = transfer_tag(slot);
            let player = 0x117B + i32::from(slot);
            writeln!(sections, "{id}=Neutral,<none>,Transfer{slot},0,1,1,1,0")?;
            writeln!(tags, "{tag}=0,Transfer{slot},{id}")?;
            writeln!(events, "{id}=1,13,0,0")?;
            writeln!(actions, "{id}=1,14,0,{player},0,0,0,0,A")?;
        }
        sections.push_str(&tags);
        sections.push_str(&events);
        sections.push_str(&actions);
    }
    let mut sizes = BTreeMap::new();
    for obj in &s.objects {
        ensure!(identifier(&obj.name), "invalid type ID");
        if obj.transfer_to_slot.is_some() {
            ensure!(
                matches!(obj.kind, Kind::Building | Kind::Shipyard) && owner(obj)? == "Neutral",
                "transferToSlot requires a neutral building or shipyard"
            );
        }
        if !matches!(obj.kind, Kind::Building | Kind::Shipyard) {
            ensure!(obj.footprint.is_none(), "only structures have foundations");
            continue;
        }
        let stock = data.and_then(|c| c.foundation(&obj.name));
        let size = obj
            .footprint
            .or(stock)
            .with_context(|| format!("{} needs footprint [width,height]", obj.name))?;
        ensure!(
            size.iter().all(|n| (1..=32).contains(n)) && stock.is_none_or(|p| p == size),
            "invalid or inconsistent foundation for {} (stock {stock:?})",
            obj.name
        );
        let key = obj.name.to_ascii_uppercase();
        if let Some(previous) = sizes.insert(key, size) {
            ensure!(previous == size, "inconsistent foundation for {}", obj.name);
        }
    }
    if !sizes.is_empty() {
        sections.push_str("[ForgeFootprints]\n");
        for (name, [w, h]) in sizes {
            writeln!(sections, "{name}={w}x{h}")?;
        }
    }
    map.ini.merge(&IniFile::from_str(&sections));
    Ok(())
}

#[derive(Default)]
struct Occupancy {
    land: BTreeSet<Point>,
    sea: BTreeSet<Point>,
    taken: BTreeSet<Point>,
    clear: BTreeSet<Point>,
    levels: BTreeMap<Point, u8>,
}

impl Occupancy {
    fn read(map: &MapFile, stock: Option<&Catalog>) -> Result<Self> {
        let mut result = Self::default();
        let field = PlayfieldBounds::from_map_header(&map.header);
        for c in &map.cells {
            let (land, slope) = catalog::material(c, stock)?;
            let p = [c.rx, c.ry];
            if !field.contains_height_aware_packed(c.rx.into(), c.ry.into(), c.z as i8, slope) {
                continue;
            }
            result.levels.insert(p, c.z);
            if land == LandType::Water {
                result.sea.insert(p);
            } else if slope == 0
                && !matches!(land, LandType::Beach | LandType::Rock | LandType::Wall)
                && stock.is_none_or(|d| d.ground(land).0)
            {
                result.land.insert(p);
                if land == LandType::Clear {
                    result.clear.insert(p);
                }
            }
        }
        result
            .taken
            .extend(map.overlays.iter().map(|o| [o.rx, o.ry]));
        result
            .taken
            .extend(map.terrain_objects.iter().map(|o| [o.rx, o.ry]));
        for e in &map.entities {
            result
                .taken
                .extend(rect([e.cell_x, e.cell_y], entity_rect(e, &map.ini, stock)));
        }
        Ok(result)
    }

    fn reserve(
        &mut self,
        map: &MapFile,
        stock: Option<&Catalog>,
        name: &str,
        kind: Kind,
        at: Point,
    ) -> Result<()> {
        let water = matches!(kind, Kind::Ship | Kind::Shipyard);
        let domain = if water { &self.sea } else { &self.land };
        let size = if matches!(kind, Kind::Building | Kind::Shipyard) {
            foundation(&map.ini, stock, name).context("missing structure dimensions")?
        } else {
            [1, 1]
        };
        for p in rect(at, size) {
            ensure!(
                domain.contains(&p)
                    && self.levels.get(&p) == self.levels.get(&at)
                    && self.taken.insert(p),
                "{name} overlaps or has invalid terrain at {p:?}"
            );
        }
        Ok(())
    }

    fn place(&mut self, map: &mut MapFile, stock: Option<&Catalog>, obj: &Object) -> Result<()> {
        let [x, y] = obj.at;
        self.reserve(map, stock, &obj.name, obj.kind, obj.at)?;
        if obj.kind == Kind::Tree {
            ensure!(x < 1000, "tree x={x} cannot be encoded in [Terrain]");
            ensure!(
                obj.owner.is_none() && obj.facing.is_none() && obj.health.is_none(),
                "trees have no owner, facing or health"
            );
            map.terrain_objects.push(TerrainObject {
                name: obj.name.clone(),
                rx: x,
                ry: y,
            });
            return Ok(());
        }
        let category = match obj.kind {
            Kind::Unit | Kind::Ship => EntityCategory::Unit,
            Kind::Building | Kind::Shipyard => EntityCategory::Structure,
            Kind::Infantry => EntityCategory::Infantry,
            Kind::Aircraft => EntityCategory::Aircraft,
            Kind::Tree => bail!("invalid object category"),
        };
        let health = obj.health.unwrap_or(256);
        ensure!((1..=256).contains(&health), "health must be 1..256");
        map.entities.push(MapEntity {
            owner: owner(obj)?,
            type_id: obj.name.clone(),
            health: i32::from(health),
            cell_x: x,
            cell_y: y,
            facing: obj.facing.unwrap_or(0),
            category,
            sub_cell: 0,
            veterancy: None,
            high: false,
            mission: None,
            recruitable_a: true,
            recruitable_b: true,
            group: -1,
            follows: None,
            structure_columns: Default::default(),
            structure_ai_sellable: false,
            structure_ai_repairable: false,
            structure_online: true,
            trigger_tag: obj.transfer_to_slot.map(transfer_tag),
        });
        Ok(())
    }

    fn ore(&mut self, map: &mut MapFile, d: &Deposit, seed: u16) -> Result<bool> {
        ensure!(
            (1..=12).contains(&d.radius) && (1..=12).contains(&d.density),
            "ore radius and density must be 1..12"
        );
        let mut points = Vec::new();
        let [rx, ry] = d.at.map(i32::from);
        let r = i32::from(d.radius);
        for dy in -r..=r {
            for dx in -r..=r {
                if dx * dx + dy * dy > r * r {
                    continue;
                }
                let (Ok(x), Ok(y)) = (u16::try_from(rx + dx), u16::try_from(ry + dy)) else {
                    return Ok(false);
                };
                if !self.clear.contains(&[x, y]) || self.taken.contains(&[x, y]) {
                    return Ok(false);
                }
                points.push([x, y]);
            }
        }
        for [rx, ry] in points {
            self.taken.insert([rx, ry]);
            let variant = ((u32::from(rx) * 47 + u32::from(ry) * 37 + u32::from(seed)) % 12) as u8;
            map.overlays.push(OverlayEntry {
                rx,
                ry,
                overlay_id: (if d.gems { 27 } else { 102 }) + variant,
                frame: d.density - 1,
            });
        }
        Ok(true)
    }

    fn home(&mut self, map: &mut MapFile, point: Point, seed: u16) -> Result<()> {
        let [x, y] = point.map(i32::from);
        let c = ((map.header.width + map.header.height) / 2) as i32;
        let mut spots = Vec::new();
        for dx in -13i32..=13 {
            for dy in -13i32..=13 {
                let dist = dx.abs() + dy.abs();
                if (10..=13).contains(&dist) && x + dx > 0 && y + dy > 0 {
                    let p = [(x + dx) as u16, (y + dy) as u16];
                    let inside = (x + dx - c).pow(2) + (y + dy - c).pow(2);
                    spots.push((dist, inside, p));
                }
            }
        }
        spots.sort_unstable();
        for (_, _, at) in spots {
            if self.ore(
                map,
                &Deposit {
                    at,
                    radius: 3,
                    density: 10,
                    gems: false,
                },
                seed,
            )? {
                return Ok(());
            }
        }
        bail!(
            "no clear ore site near start {point:?}. Free space or supply deposits and homeOre=false"
        )
    }
}

pub(super) fn populate(map: &mut MapFile, s: &Recipe, data: Option<&Catalog>) -> Result<()> {
    metadata(map, s, data)?;
    let mut occ = Occupancy::read(map, data)?;
    let starts = start_list(map, s.players)?;
    for p in &starts {
        ensure!(occ.land.contains(p), "start {p:?} is not on flat ground");
        if s.random.is_none() {
            let [x, y] = *p;
            ensure!(x >= 2 && y >= 2, "start too close to edge");
            for cell in rect([x - 2, y - 2], [5, 5]) {
                ensure!(
                    occ.land.contains(&cell)
                        && occ.levels.get(p) == occ.levels.get(&cell)
                        && occ.taken.insert(cell),
                    "start {p:?} needs a flat 5x5 area"
                );
            }
        }
    }
    for item in &s.objects {
        occ.place(map, data, item)?;
    }
    for d in &s.deposits {
        ensure!(
            occ.ore(map, d, s.seed)?,
            "invalid or occupied ore site at {:?}",
            d.at
        );
    }
    if s.home_ore.unwrap_or(s.random.is_none()) {
        for start in starts {
            occ.home(map, start, s.seed)?;
        }
    }
    Ok(())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Relocation {
    kind: Kind,
    #[serde(rename = "type")]
    name: String,
    from: Point,
    to: Point,
}

impl Kind {
    fn validate_edit(self, name: &str, stock: Option<&Catalog>) -> Result<EntityCategory> {
        ensure!(identifier(name), "invalid object ID");
        let data = stock.context("adding or relocating objects requires --data")?;
        let (section, category) = match self {
            Kind::Unit | Kind::Ship => ("VehicleTypes", EntityCategory::Unit),
            Kind::Building | Kind::Shipyard => ("BuildingTypes", EntityCategory::Structure),
            Kind::Infantry => ("InfantryTypes", EntityCategory::Infantry),
            Kind::Aircraft => ("AircraftTypes", EntityCategory::Aircraft),
            Kind::Tree => bail!("relocate a tree with removeTrees and a new tree object"),
        };
        ensure!(
            data.registered(section, name),
            "unknown stock type {name} in {section}"
        );
        if matches!(
            self,
            Self::Building | Self::Shipyard | Self::Unit | Self::Ship
        ) {
            ensure!(
                data.naval(name) == matches!(self, Self::Shipyard | Self::Ship),
                "land/sea kind does not match stock type {name}"
            );
        }
        Ok(category)
    }
}

pub(super) fn standard_tree(name: &str) -> bool {
    name.len() == 6
        && name.strip_prefix("TREE").is_some_and(|v| {
            v.bytes().all(|b| b.is_ascii_digit())
                && v.parse::<u8>().is_ok_and(|index| (1..=25).contains(&index))
        })
}

// The physical writer replaces only X and Y on an existing row. Keep its
// owner, health, active tag, facing, group, follows index and optional
// extension columns. Never remove/reorder indexed rows.
pub(super) fn edit_layout(
    map: &mut MapFile,
    edits: &revision::Changes,
    stock: Option<&Catalog>,
    reserved: &BTreeSet<Point>,
    region: revision::Region,
    seed: u16,
) -> Result<()> {
    let mut occ = Occupancy::read(map, stock)?;
    occ.taken.extend(reserved.iter().copied());
    let mut moved = BTreeSet::new();
    for (i, m) in edits.relocate.iter().enumerate() {
        let category = m.kind.validate_edit(&m.name, stock)?;
        let mut found = map.entities.iter().enumerate().filter(|(_, e)| {
            e.category == category && e.type_id == m.name && [e.cell_x, e.cell_y] == m.from
        });
        let (index, e) = found
            .next()
            .with_context(|| format!("relocate[{i}] source not found"))?;
        ensure!(
            found.next().is_none() && moved.insert(index),
            "relocate[{i}] source is ambiguous or already moved"
        );
        let size = entity_rect(e, &map.ini, stock);
        ensure!(
            rect(m.from, size)
                .chain(rect(m.to, size))
                .all(|p| region.contains(p) && !reserved.contains(&p)),
            "relocate[{i}] touches a protected or out-of-region cell"
        );
        // Keep both the old and new reservation until the whole plan has
        // validated. This deliberately rejects swaps and intersecting moves.
        occ.reserve(map, stock, &m.name, m.kind, m.to)
            .with_context(|| format!("relocate[{i}]"))?;
        map.entities[index].cell_x = m.to[0];
        map.entities[index].cell_y = m.to[1];
    }
    for (i, o) in edits.objects.iter().enumerate() {
        ensure!(
            o.transfer_to_slot.is_none() && o.footprint.is_none(),
            "objects[{i}] cannot add triggers or override footprints in a region edit"
        );
        if o.kind == Kind::Tree {
            ensure!(
                standard_tree(&o.name)
                    && stock.is_none_or(|d| d.registered("TerrainTypes", &o.name)),
                "objects[{i}] needs a stock TREE01..TREE25"
            );
        } else {
            o.kind.validate_edit(&o.name, stock)?;
        }
        let dims = if matches!(o.kind, Kind::Building | Kind::Shipyard) {
            let size = stock
                .and_then(|s| s.foundation(&o.name))
                .context("unresolved building footprint")?;
            ensure!(
                foundation(&map.ini, None, &o.name).is_none_or(|p| p == size),
                "inconsistent building footprint for {}",
                o.name
            );
            size
        } else {
            [1, 1]
        };
        ensure!(
            rect(o.at, dims).all(|p| region.contains(p)),
            "objects[{i}] crosses the region"
        );
        occ.place(map, stock, o)
            .with_context(|| format!("objects[{i}]"))?;
    }
    for (i, d) in edits.deposits.iter().enumerate() {
        ensure!(
            occ.ore(map, d, seed)?,
            "deposits[{i}] invalid or occupied ore site at {:?}",
            d.at
        );
    }
    Ok(())
}

/// Keep erosion and automatic cliffs away from authored object foundations.
pub(super) fn reservations(s: &Recipe, stock: &Catalog) -> Result<Vec<[i32; 4]>> {
    let mut out = Vec::new();
    for d in &s.deposits {
        ensure!((1..=12).contains(&d.radius), "ore radius must be 1..12");
        let [x, y] = d.at.map(i32::from);
        let r = i32::from(d.radius) + 1;
        out.push([x - r, y - r, x + r, y + r]);
    }
    for o in &s.objects {
        let [x, y] = o.at.map(i32::from);
        let [w, h] = o
            .footprint
            .or_else(|| stock.foundation(&o.name))
            .unwrap_or([1, 1]);
        ensure!(w <= 32 && h <= 32, "oversized footprint");
        out.push([x - 1, y - 1, x + i32::from(w), y + i32::from(h)]);
    }
    Ok(out)
}
