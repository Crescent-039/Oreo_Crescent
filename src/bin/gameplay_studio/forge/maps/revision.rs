//! Local map transforms. Keep the exact source and result digests in the
//! proposal. project.plan/apply repeat the same transform against the
//! transaction's input image, never an arbitrary path or submitted map blob.
use super::*;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use layout::Relocation;

mod decorate;
mod delta;
mod physical;
#[cfg(test)]
mod tests;

#[derive(Clone, Copy, Deserialize)]
#[serde(transparent)]
pub(super) struct Region([u16; 4]);

impl Region {
    fn validate(self) -> Result<()> {
        let [x, y, w, h] = self.0;
        ensure!(
            x > 0
                && y > 0
                && w > 0
                && h > 0
                && u32::from(x) + u32::from(w) <= 1024
                && u32::from(y) + u32::from(h) <= 1024
                && u32::from(w) * u32::from(h) <= 65_536,
            "invalid region {:?}, use a non-empty [x,y,width,height] of at most 65536 cells",
            self.0
        );
        Ok(())
    }

    pub(super) fn contains(self, [a, b]: Point) -> bool {
        let [x, y, w, h] = self.0;
        a >= x && b >= y && a - x < w && b - y < h
    }

    fn removals(self, regions: &[Self]) -> Result<BTreeSet<Point>> {
        ensure!(
            regions.len() <= 64,
            "at most 64 clearing rectangles per layer"
        );
        let mut cells = BTreeSet::new();
        let mut area = 0u32;
        for &rect in regions {
            rect.validate()?;
            let [x, y, w, h] = rect.0;
            area += u32::from(w) * u32::from(h);
            ensure!(
                area <= 131_072 && self.contains([x, y]) && self.contains([x + w - 1, y + h - 1]),
                "clearing rectangles exceed the operation budget or escape the region"
            );
            cells.extend(layout::rect([x, y], [w, h]));
        }
        Ok(cells)
    }
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub(super) struct Changes {
    remove_trees: Vec<Region>,
    remove_ore: Vec<Region>,
    terrain: Vec<Patch>,
    roads: Vec<Road>,
    pub(super) deposits: Vec<Deposit>,
    pub(super) objects: Vec<Object>,
    pub(super) relocate: Vec<Relocation>,
}

struct Product {
    bytes: Vec<u8>,
    report: Value,
    source_sha: String,
}

fn source_bytes(image: &content::Image, source: &Value, data: Option<&Path>) -> Result<Vec<u8>> {
    if source.get("map").is_some() {
        object(source, "map")?;
        let id = field(source, "map")?;
        let rel = id
            .strip_prefix("project/")
            .context("choose a project/ map ID or a version 1 spec")?;
        content::safe(rel)?;
        let ext = rel
            .rsplit_once('.')
            .context("missing map extension")?
            .1
            .to_ascii_lowercase();
        ensure!(
            matches!(ext.as_str(), "map" | "mpr" | "yrm"),
            "unsupported map extension"
        );
        let raw = image
            .files
            .get(&format!("Maps/{rel}"))
            .context("map absent from project image")?;
        ensure!(raw.len() <= MAX_BYTES, "map exceeds 8 MiB");
        Ok(raw.to_vec())
    } else {
        object(source, "spec")?;
        // Deliberately no recursive v2 transformation chains.
        generate_with_data(&source["spec"], data).map(|v| v.0)
    }
}

pub(in super::super) fn generate_edit(
    image: &content::Image,
    spec: &Value,
    data: Option<&Path>,
) -> Result<(Vec<u8>, Value)> {
    if spec["version"] != 2 {
        return generate_with_data(spec, data);
    }
    object(
        spec,
        "version source sourceSha256 operation options resultSha256",
    )?;
    let out = produce(
        image,
        data,
        &spec["source"],
        Some(field(spec, "sourceSha256")?),
        field(spec, "operation")?,
        &spec["options"],
    )?;
    ensure!(
        field(spec, "resultSha256")? == sha256_hex(&out.bytes),
        "conflict: map preview changed. Preview the operation again"
    );
    ensure!(
        out.report["ok"] == true,
        "map constraints failed: {}",
        out.report["issues"]
    );
    Ok((out.bytes, out.report))
}

pub(in super::super) fn revise(
    ws: &Workspace,
    data: Option<&Path>,
    p: &Value,
    automatic: bool,
) -> Result<Value> {
    preview(ws, data, p, if automatic { "decorate" } else { "patch" })
}

pub(in super::super) fn restyle(ws: &Workspace, data: Option<&Path>, p: &Value) -> Result<Value> {
    preview(ws, data, p, "surface")
}

fn preview(ws: &Workspace, data: Option<&Path>, p: &Value, operation: &str) -> Result<Value> {
    let image = content::Image::read(ws)?;
    let base = image.revision();
    if p.get("base").is_some() {
        ensure!(field(p, "base")? == base, "conflict: changed project");
    }
    ensure!(
        p.get("map").is_some() != p.get("spec").is_some(),
        "choose a project map ID or a v1 recipe"
    );
    let id = p.get("map").map(|_| field(p, "map")).transpose()?;
    let source = if let Some(id) = id {
        json!({"map":id})
    } else {
        json!({"spec":p["spec"]})
    };
    let name = if p.get("name").is_some() {
        field(p, "name")?
    } else {
        id.and_then(|x| x.strip_prefix("project/"))
            .and_then(|x| x.strip_suffix(".map"))
            .context("supply a destination name for recipes, subfolders and non-.map sources")?
    };
    content::name(name)?;
    let key = format!("Maps/{name}.map");
    let output = format!("project/{name}.map");
    let replace = image.files.contains_key(&key);
    ensure!(
        !replace || id == Some(output.as_str()),
        "conflict: choose a new name. Overwriting another map is forbidden"
    );
    let include = match p.get("includeBase64") {
        Some(v) => v.as_bool().context("includeBase64 must be boolean")?,
        None => false,
    };
    let mut options = p.clone();
    let fields = options.as_object_mut().context("missing options")?;
    for key in ["map", "spec", "name", "expected", "base", "includeBase64"] {
        fields.remove(key);
    }
    let expected = p
        .get("expected")
        .map(|_| field(p, "expected"))
        .transpose()?;
    let dir = resolve_terrain(ws, data)?;
    let mut generated = produce(
        &image,
        dir.as_deref(),
        &source,
        expected,
        operation,
        &options,
    )?;
    transaction::snapshot(ws, &base)?;
    let result_sha = sha256_hex(&generated.bytes);
    let mut edit = json!({"op":"map","name":name,"spec":{"version":2,"source":source,
        "sourceSha256":generated.source_sha,"operation":operation,"options":options,"resultSha256":result_sha}});
    if replace {
        edit["expected"] = json!(generated.source_sha);
    }
    // An unchanged source can still be copied to a new destination. Only
    // an in-place update would be rejected as an empty transaction.
    if replace && operation == "surface" && generated.source_sha == result_sha {
        generated.report["ok"] = json!(false);
        generated.report["unchanged"] = json!(true);
        generated.report["issues"]
            .as_array_mut()
            .context("map report")?
            .push(json!("Surface settings are already applied."));
    }
    let ok = generated.report["ok"] == true;
    let mut reply = json!({"ok":ok,"saved":false,"base":base,"map":output,"replace":replace,
        "bytes":generated.bytes.len(),"sha256":result_sha,"sourceSha256":generated.source_sha,
        "edit":ok.then_some(edit),"report":generated.report});
    if include {
        reply["base64"] = json!(STANDARD.encode(&generated.bytes));
    }
    ensure!(
        serde_json::to_vec(&reply)?.len() + 4096 < transport::LIMIT_BYTES as usize,
        "map response too large. Omit includeBase64 or reduce the source recipe"
    );
    Ok(reply)
}

fn reserved(map: &MapFile, starts: &[Point]) -> Result<BTreeSet<Point>> {
    let mut cells = BTreeSet::new();
    for &[x, y] in starts {
        cells.extend(layout::rect(
            [x.saturating_sub(2), y.saturating_sub(2)],
            [5, 5],
        ));
    }
    cells.extend(map.waypoints.values().map(|p| [p.rx, p.ry]));
    cells.extend(map.smudges.iter().map(|s| [s.rx, s.ry]));
    if let Some(tags) = map.ini.section("CellTags") {
        for key in tags.keys() {
            let n = key
                .parse::<u32>()
                .context("ambiguous CellTags coordinate")?;
            ensure!(n < 1_024_000, "unsupported CellTags coordinate");
            cells.insert([(n % 1000) as u16, (n / 1000) as u16]);
        }
    }
    Ok(cells)
}

fn objects(map: &MapFile, stock: Option<&Catalog>) -> Result<BTreeSet<Point>> {
    let mut blocked = BTreeSet::new();
    for e in &map.entities {
        let size = if e.category == EntityCategory::Structure {
            layout::foundation(&map.ini, stock, &e.type_id).with_context(|| {
                format!(
                    "unknown building footprint {}, cannot safely reserve occupied cells",
                    e.type_id
                )
            })?
        } else {
            [1, 1]
        };
        blocked.extend(layout::rect([e.cell_x, e.cell_y], size));
    }
    Ok(blocked)
}

// Only seed-driven decoration avoids these visual roots. They do not
// reserve simulation cells or block direct edits to terrain and objects.
fn reserve_plantings(fixed: &mut BTreeSet<Point>, style: Option<&Surface>) {
    if let Some(style) = style {
        fixed.extend(style.trees.iter().map(|tree| tree.at));
    }
}

/// Place scenery against the passability of the finished layout. Keep
/// authored units, routes and actual ore deposits clear of obstructions.
pub(super) fn populate_scenery(
    map: &mut MapFile,
    stock: &Catalog,
    s: &Recipe,
    form: &terrain::Landform,
    mut lanes: BTreeSet<Point>,
) -> Result<Value> {
    let starts = start_list(map, s.players)?;
    let mut paths =
        survey::Grid::from_map(map, Some(stock))?.preserve_paths(&starts, &s.constraints)?;
    paths.append(&mut lanes);
    let mut fixed = reserved(map, &starts)?;
    reserve_plantings(&mut fixed, s.surface.as_ref());
    form.protect_gates(&mut fixed, map, stock);
    let r = u16::from(form.base_radius);
    for &[x, y] in &starts {
        fixed.extend(layout::rect(
            [x.saturating_sub(r), y.saturating_sub(r)],
            [2 * r + 1, 2 * r + 1],
        ));
    }
    let occupied = objects(map, Some(stock))?;
    let protection = decorate::Protection {
        starts: &starts,
        paths: &paths,
        fixed: &fixed,
        occupied: &occupied,
    };
    let mut result = json!({"protectedPathCells":paths.len()});
    for (name, count, style, seed) in [
        ("trees", form.trees, "grove", s.seed),
        ("rocks", form.rocks, "scatter", s.seed ^ 0x73bc),
    ] {
        let placed = if count == 0 {
            0
        } else {
            let opts = json!({"count":count, "spacing":form.spacing, "style":style});
            let report = decorate::place(
                map,
                Some(stock),
                Region([
                    0,
                    0,
                    vera20k_core::map::landscape::MAX_GRID_SIDE,
                    vera20k_core::map::landscape::MAX_GRID_SIDE,
                ]),
                seed,
                &opts,
                protection,
                name == "rocks",
            )?;
            report["placed"]
                .as_u64()
                .context("missing placement count")?
        };
        result[name] = json!({"requested":count, "placed":placed});
    }
    Ok(result)
}

fn surface_fits(map: &MapFile) -> bool {
    use vera20k_core::map::landscape::MAX_GRID_SIDE;
    map.cells
        .iter()
        .all(|c| c.rx < MAX_GRID_SIDE && c.ry < MAX_GRID_SIDE)
}

fn produce(
    image: &content::Image,
    data: Option<&Path>,
    source: &Value,
    expected: Option<&str>,
    mode: &str,
    opts: &Value,
) -> Result<Product> {
    match mode {
        "surface" => object(opts, "surface constraints?")?,
        "patch" => object(opts, "region changes seed? constraints?")?,
        "decorate" => object(opts, "region seed? style? count? spacing? constraints?")?,
        _ => bail!("unrecognized map operation"),
    }
    let region = if mode == "surface" {
        None
    } else {
        let area: Region = serde_json::from_value(opts["region"].clone()).context("region")?;
        area.validate()?;
        Some(area)
    };
    let seed = number(
        opts,
        "seed",
        0,
        65535,
        source["spec"]["seed"].as_u64().unwrap_or(0),
    )? as u16;
    let limits: Limits = opts
        .get("constraints")
        .or_else(|| source["spec"].get("constraints"))
        .map(|v| serde_json::from_value(v.clone()))
        .transpose()?
        .unwrap_or_default();
    check_limits(&limits)?;
    let bytes = source_bytes(image, source, data)?;
    let source_sha = sha256_hex(&bytes);
    ensure!(
        expected.is_none_or(|v| v == source_sha),
        "conflict: source map changed"
    );
    let original = MapFile::from_bytes(&bytes).context("read map")?;
    physical::admit(&bytes, &original, mode == "surface")?;
    let theater = original.header.theater.to_ascii_uppercase();
    ensure!(
        matches!(
            theater.as_str(),
            "TEMPERATE" | "SNOW" | "URBAN" | "DESERT" | "NEWURBAN"
        ),
        "unsupported theater"
    );
    let stock = data.map(|d| Catalog::open(d, &theater)).transpose()?;
    let stock = stock.as_ref();
    let Some(region) = region else {
        let surface: Option<Surface> =
            serde_json::from_value(opts["surface"].clone()).context("surface")?;
        // Waking a paused style should keep authored formatting and comments
        // exactly like pausing it. A different style still rewrites settings.
        let resume = surface.is_some() && Surface::configured(&original.ini).as_ref() == Ok(&surface);
        let proposed = physical::Source::parse(&bytes)?.surface(surface.as_ref(), resume)?;
        if surface.as_ref().is_some_and(|s| s.strength != 0) {
            use vera20k_core::map::landscape::MAX_GRID_SIDE;
            ensure!(
                surface_fits(&original),
                "terrain grid exceeds {MAX_GRID_SIDE} cells per side"
            );
        }
        // Even a non-canonical input with an identical style is a no-op.
        // Always run strict physical validation before choosing its bytes.
        let output = if Surface::parse(&original.ini).as_ref() == Ok(&surface) {
            bytes
        } else {
            proposed
        };
        let decoded = MapFile::from_bytes(&output).context("read resurfaced map")?;
        ensure!(
            Surface::parse(&decoded.ini).map_err(|e| anyhow!("surface: {e}"))? == surface,
            "surface readback mismatch"
        );
        let mut report = inspect(&decoded, stock, &limits, &output)?;
        report["operation"] = json!("surface");
        report["changes"] = json!({"cells":0,"layers":["OreoTerrain"]});
        return Ok(Product {
            bytes: output,
            report,
            source_sha,
        });
    };
    let cap = skirmish_player_capacity(&original.ini);
    ensure!((2..=30).contains(&cap), "expected 2..30 starts");
    let starts = start_list(&original, cap as u8)?;
    let grid = survey::Grid::from_map(&original, stock)?;
    let mut protected = reserved(&original, &starts)?;
    let occupied = objects(&original, stock)?;
    let mut next = MapFile::from_bytes(&bytes)?;
    let mut decoration = Value::Null;
    if mode == "decorate" {
        // Keep paused styles viable when the author enables them again.
        let style = Surface::configured(&original.ini).map_err(|e| anyhow!("surface: {e}"))?;
        reserve_plantings(&mut protected, style.as_ref());
        let paths = grid.preserve_paths(&starts, &limits)?;
        decoration = decorate::plant(
            &mut next,
            stock,
            region,
            seed,
            opts,
            decorate::Protection {
                starts: &starts,
                paths: &paths,
                fixed: &protected,
                occupied: &occupied,
            },
        )?;
    } else {
        let edits: Changes = serde_json::from_value(opts["changes"].clone()).context("changes")?;
        ensure!(
            edits.terrain.len() <= 128
                && edits.roads.len() <= 128
                && edits.deposits.len() <= 128
                && edits.objects.len() <= 512
                && edits.relocate.len() <= 256,
            "too many regional map operations"
        );
        let trees = region.removals(&edits.remove_trees)?;
        let ore = region.removals(&edits.remove_ore)?;
        next.terrain_objects
            .retain(|o| !(layout::standard_tree(&o.name) && trees.contains(&[o.rx, o.ry])));
        next.overlays
            .retain(|o| !(matches!(o.overlay_id,27..=38|102..=113) && ore.contains(&[o.rx, o.ry])));
        let mut blocked = occupied;
        blocked.extend(next.terrain_objects.iter().map(|o| [o.rx, o.ry]));
        blocked.extend(next.overlays.iter().map(|o| [o.rx, o.ry]));
        if !edits.terrain.is_empty() || !edits.roads.is_empty() {
            ensure!(
                original.ini.section("Tubes").is_none(),
                "terrain painting is not supported on a map with tunnel routes"
            );
            let previous = next.overlays.len();
            terrain::paint_parts(&mut next, &edits.terrain, &edits.roads, seed, stock)?;
            // A low bridge changes the deck overlay, not the water tile.
            // Check that layer too so a ship cannot be buried under a deck.
            for deck in &next.overlays[previous..] {
                let p = [deck.rx, deck.ry];
                ensure!(
                    blocked.insert(p),
                    "new bridge overlaps an occupant at {p:?}"
                );
            }
            for (a, b) in original.cells.iter().zip(&next.cells) {
                if delta::tile(a) != delta::tile(b) {
                    let p = [a.rx, a.ry];
                    ensure!(
                        !blocked.contains(&p) && stock.is_some_and(|s| s.editable_ground(a)),
                        "cannot paint over an occupant, slope, road or protected template at {p:?}"
                    );
                }
            }
        }
        layout::edit_layout(&mut next, &edits, stock, &protected, region, seed)?;
    }
    let revised = survey::Grid::from_map(&next, stock)?;
    let changes = delta::compare(&original, &next, region, &protected, stock)?;
    let (output, decoded, physical) = physical::write(
        &bytes,
        &original,
        &next,
        (&grid, &revised),
        &starts,
        &changes,
        stock,
    )?;
    physical::admit(&output, &decoded, false)?;
    revised.check_tiles(&decoded)?;
    layout::check_placements(&next, &decoded)?;
    ensure!(
        next.cells.len() == decoded.cells.len()
            && next.overlays.len() == decoded.overlays.len()
            && next
                .cells
                .iter()
                .zip(&decoded.cells)
                .all(|(a, b)| (a.rx, a.ry, delta::tile(a)) == (b.rx, b.ry, delta::tile(b)))
            && next.waypoints == decoded.waypoints,
        "reloading revised map changed cells or starts"
    );
    let mut report = inspect(&decoded, stock, &limits, &output)?;
    report["seed"] = json!(seed);
    report["operation"] = json!(mode);
    report["region"] = json!(region.0);
    report["changes"] = changes.report();
    report["preservation"] = physical;
    if !decoration.is_null() {
        if decoration["placed"] != decoration["requested"] {
            report["ok"] = json!(false);
            report["issues"]
                .as_array_mut()
                .context("map report")?
                .push(json!(
                    "Not enough safe sites. Expand the region, reduce count or adjust spacing."
                ));
        }
        report["decoration"] = decoration;
    }
    if output == bytes || changes.empty() {
        report["ok"] = json!(false);
        report["issues"]
            .as_array_mut()
            .context("map report")?
            .push(json!("No map cell changed."));
    }
    Ok(Product {
        bytes: output,
        report,
        source_sha,
    })
}

pub(super) fn describe() -> Value {
    json!({
        "source":"Supply exactly one of map (project/...map, .mpr, .yrm) or spec (v1). Name is a new .map stem or defaults to the original top-level .map. No overwrite of another map.",
        "preview":"Read only. Check ok and report. Send {base,edits:[edit]} to project.plan. Source and result SHA256 are rechecked. includeBase64 is optional.",
        "region":"[x,y,width,height], at most 65536 cells. Include whole footprints, coast, ramp and LAT margins.",
        "map.patch":{"changes":{"terrain":"v1 terrain stamps on unoccupied flat ground","roads":"v1 including new low bridges",
            "removeTrees":"array of rectangles, TREE01..TREE25 only","removeOre":"array of rectangles, ore and gems only",
            "objects":"v1 stock additions without transferToSlot or footprint","deposits":"v1 deposits",
            "relocate":"kind, type, from, to. One matching unit per source. Cannot swap or overlap."}},
        "map.decorate":{"style":["grove","scatter","verge"],"count":"1..512","spacing":"1..8 minimum Chebyshev distance","seed":"0..65535"},
        "map.playability":{"required":"map,checks[]","options":["base","expected","seed","verifyReplay","includeReplay"],
            "limits":"1..16 trials, 1..15000 frames each (default 6000), total 96000",
            "common":"kind,country? America/Russia/Yuri,start? 0..29,frames?",
            "move":"to,unit? (default current MCV),from?","mine":"near? refinery, ore? requested cell. America/Russia.",
            "shipyard":"near? coastal construction target, to, ship? Float naval type, scout? {unit,from?,to} pre-deployment, survey? {facility,unit,to} train infantry and walk to shore",
            "bridge":"unit?,from?,to,at (center lane),gun,gunAt? low bridges only. mobilize? [1..6 building types] builds prerequisites after power and refinery, trains gun and unit then stages them at gunAt and from"},
        "examples":{
            "patch":{"map":"project/Harbor.map","region":[50,76,17,17],"changes":{"deposits":[{"at":[59,84],"radius":2,"density":6}]}},
            "decorate":{"map":"project/Harbor.map","region":[50,76,17,17],"style":"grove","count":14,"seed":321},
            "playability":{"map":"project/Harbor.map","verifyReplay":true,"checks":[
                {"kind":"move","unit":"MTNK","to":[109,78]},
                {"kind":"mine","near":[78,95]},
                {"kind":"shipyard","country":"Russia","scout":{"unit":"MTNK","to":[82,89]},"near":[84,89],"to":[94,99]},
                {"kind":"bridge","unit":"MTNK","to":[109,78],"at":[84,78],"gun":"APOC","frames":14000}
            ]}
        }
    })
}
