use super::*;

fn flat() -> Value {
    json!({"version":1,"players":2,"size":[48,48],"name":"Forge test","seed":500})
}

#[test]
fn map_schema_keeps_terrain_controls_and_rock_options_together() {
    let schema = describe();
    let surface = &schema["surface"];
    assert!(surface["trees"].is_string() && surface["keepGround"].is_string());
    for key in ["geology", "slopeContrast", "precipitation", "sunShadows"] {
        assert!(
            surface["percent"]
                .as_array()
                .unwrap()
                .iter()
                .any(|v| v == key)
        );
    }
    assert_eq!(
        surface["rockStyle"],
        json!(["granite", "sandstone", "glacier", "basalt"])
    );
    for key in [
        "snowLine", "lavaFlow", "period", "tracks", "scars", "layers",
    ] {
        assert!(surface[key].is_string(), "{key}");
    }
    assert!(
        schema["landform"]["shape"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "lagoon")
    );
}

#[test]
fn range_round_trips_through_the_engine_parser() -> Result<()> {
    let s = describe()["examples"]["range"].clone();
    let (bytes, report) = generate(&s)?;
    let (again, second) = generate(&s)?;
    assert_eq!(bytes, again);
    assert_eq!(report, second);
    assert_eq!(report["starts"][0]["at"], json!([36, 49]));
    assert_eq!(
        report["routes"][0]["lengths"].as_array().map(Vec::len),
        Some(2)
    );
    let map = MapFile::from_bytes(&bytes).map_err(|e| anyhow!("{e}"))?;
    assert_eq!(map.cells.len(), (2 * 52 - 1) * 60);
    assert_eq!(
        preview_source_bounds_from_verified_source(&map.ini)
            .context("markers")?
            .start_points
            .len(),
        2
    );
    assert!(map.entities.iter().any(|e| e.type_id == "APOC"
        && e.owner == "<human player>"
        && (e.cell_x, e.cell_y) == (50, 50)));
    assert!(map.entities.iter().any(|e| e.type_id == "NAHAND"
        && e.owner == "Computer"
        && (e.cell_x, e.cell_y) == (65, 43)));
    assert_eq!(layout::foundation(&map.ini, None, "NAPOWR"), Some([3, 2]));
    let inspected = analyze(&bytes)?;
    assert_eq!(inspected["sha256"], report["sha256"]);
    assert_eq!(inspected["items"], report["items"]);
    Ok(())
}

#[test]
fn local_ore_and_limits_are_checked_after_serialization() -> Result<()> {
    let mut s = flat();
    s["constraints"] = json!({"minOre":290,"maxOreSpread":0});
    let (bytes, v) = generate(&s)?;
    assert_eq!(v["economy"]["oreMin"], 290);
    assert_eq!(v["economy"]["oreSpread"], 0);
    assert_eq!(analyze(&bytes)?["items"]["overlays"], 58);
    s["constraints"]["minOre"] = json!(291);
    assert!(generate(&s).is_err());
    Ok(())
}

#[test]
fn unknown_fields_invalid_types_and_section_injection_are_rejected() {
    for (key, value) in [
        ("players", json!(1)),
        ("players", json!(31)),
        ("version", json!(2)),
        ("size", json!([65535, 40])),
        ("name", json!("A\n[Basic]")),
        ("file", json!("outside.map")),
        ("starts", json!([[30, 45], [30, 45]])),
        (
            "objects",
            json!([{"kind":"unit","type":"X,1,2","at":[45,45]}]),
        ),
        (
            "objects",
            json!([{"kind":"unit","type":"APOC","at":[45,45],"owner":2}]),
        ),
        (
            "objects",
            json!([{"kind":"building","type":"X","at":[45,45]}]),
        ),
        (
            "objects",
            json!([{"kind":"building","type":"X","at":[45,45],"footprint":[33,3]}]),
        ),
        ("deposits", json!([{"at":[44,46],"radius":1,"density":13}])),
        ("lighting", json!({"ambient":9,"red":1,"green":1,"blue":1})),
        (
            "triggers",
            json!([{"action":"setAmbient","percent":201,"after":1}]),
        ),
        ("constraints", json!({"minRoutes":5})),
    ] {
        let mut spec = flat();
        spec[key] = value;
        assert!(generate(&spec).is_err(), "unexpected acceptance {spec}");
    }
}

#[test]
fn obstacles_respect_their_complete_foundation_and_reserved_start() {
    let mut spec = flat();
    spec["starts"] = json!([[36, 49], [74, 49]]);
    spec["objects"] = json!([{"kind":"building","type":"A","at":[33,46],"footprint":[2,2]}]);
    assert!(generate(&spec).is_err());
    spec["objects"] = json!([{"kind":"building","type":"A","at":[42,46],"footprint":[3,3]},
        {"kind":"unit","type":"B","at":[44,48]}]);
    assert!(generate(&spec).is_err());
}

#[test]
fn authored_time_actions_and_flat_lighting_survive_export() -> Result<()> {
    let mut s = flat();
    s["triggers"] =
        json!([{"action":"setAmbient","percent":85,"after":12},{"action":"revealAll","after":4}]);
    s["lighting"] = json!({"ambient":0.78,"red":1,"green":0.9,"blue":1.04});
    let (bytes, report) = generate(&s)?;
    assert_eq!(report["items"]["triggers"], 2);
    let map = MapFile::from_bytes(&bytes).map_err(|e| anyhow!("{e}"))?;
    assert_eq!(
        catalog::entry(&map.ini, "Lighting", "Ambient"),
        Some("0.780")
    );
    assert_eq!(
        catalog::entry(&map.ini, "Events", "AF000000"),
        Some("1,13,0,12")
    );
    assert_eq!(
        catalog::entry(&map.ini, "Actions", "AF000000"),
        Some("1,73,0,85,0,0,0,0,A")
    );
    Ok(())
}

#[test]
fn ambient_fade_is_quantized_in_the_map_and_remains_opt_in() -> Result<()> {
    let mut spec = flat();
    spec["lighting"] = json!({"ambient":1,"red":1,"green":1,"blue":1});
    let raw = generate(&spec)?.0;
    let map = MapFile::from_bytes(&raw).map_err(|e| anyhow!("{e}"))?;
    assert_eq!(
        catalog::entry(&map.ini, "AudioVisual", "AmbientChangeRate"),
        None
    );
    for (ticks, step) in [(1, 1), (3, 2), (117, 93), (3600, 200)] {
        spec["lighting"]["fade"] = json!({"everyFrames":ticks,"stepPercent":step});
        let raw = generate(&spec)?.0;
        let m = MapFile::from_bytes(&raw).map_err(|e| anyhow!("{e}"))?;
        let read = |key| {
            catalog::entry(&m.ini, "AudioVisual", key)
                .unwrap()
                .parse::<f64>()
                .unwrap()
        };
        assert_eq!((read("AmbientChangeRate") * 900.0) as i32, ticks);
        assert_eq!((read("AmbientChangeStep") * 100.0) as i32, step);
    }
    for (ticks, step) in [(0, 1), (3, 0), (3601, 2), (1, 201)] {
        spec["lighting"]["fade"] = json!({"everyFrames":ticks,"stepPercent":step});
        assert!(generate(&spec).is_err());
    }
    Ok(())
}

#[test]
fn does_not_invent_theater_assets_or_a_shared_sea() {
    for text in [STRAITS, RANDOM] {
        let s = serde_json::from_str::<Value>(text).expect("checked example");
        assert!(recipe(&s).is_ok());
        assert!(generate(&s).is_err());
    }
    let mut f = flat();
    f["constraints"] = json!({"sharedSea":true});
    assert!(generate(&f).is_err());
}

#[test]
fn wheel_route_and_disjoint_route_require_actual_clearance() -> Result<()> {
    let r = recipe(&flat())?;
    let (mut map, _) = initial(&r, None)?;
    let grid = survey::Grid::from_map(&map, None)?;
    let two = Limits {
        min_routes: Some(2),
        ..Default::default()
    };
    let starts = [[40, 55], [68, 55]];
    assert_eq!(grid.report(&starts, &two, None)?["ok"], true);
    assert_eq!(grid.report(&[starts[0]; 2], &two, None)?["ok"], false);
    for c in map.cells.iter().filter(|c| c.rx == 55) {
        map.terrain_objects.push(TerrainObject {
            name: "TREE01".into(),
            rx: c.rx,
            ry: c.ry,
        });
    }
    let wall = survey::Grid::from_map(&map, None)?;
    assert_eq!(wall.report(&starts, &Limits::default(), None)?["ok"], false);
    map.terrain_objects.retain(|c| c.ry != 55);
    let narrow = survey::Grid::from_map(&map, None)?;
    assert_eq!(
        narrow.report(&starts, &Limits::default(), None)?["ok"],
        true
    );
    assert_eq!(narrow.report(&starts, &two, None)?["ok"], false);
    map.terrain_objects.retain(|c| c.ry != 56);
    let open = survey::Grid::from_map(&map, None)?;
    assert_eq!(open.report(&starts, &two, None)?["ok"], true);
    Ok(())
}

#[test]
fn route_limits_distinguish_the_surface_and_a_detour() -> Result<()> {
    let mut s = flat();
    s["homeOre"] = json!(false);
    s["constraints"] = json!({"paths":[{"from":[42,50],"to":[50,50],"maxSteps":8}]});
    assert_eq!(generate(&s)?.1["paths"][0]["steps"], 8);
    s["objects"] = json!([{"kind":"tree","type":"TREE01","at":[46,50]}]);
    assert!(generate(&s).is_err());
    s["constraints"]["paths"][0]["maxSteps"] = json!(10);
    assert_eq!(generate(&s)?.1["paths"][0]["steps"], 10);
    s["constraints"]["paths"][0]["sea"] = json!(true);
    assert!(generate(&s).is_err());
    Ok(())
}

#[test]
fn sparse_water_and_unknown_clear_subtiles_are_not_assumed_walkable() -> Result<()> {
    let r = recipe(&flat())?;
    let (mut map, _) = initial(&r, None)?;
    map.cells.pop();
    assert!(survey::Grid::from_map(&map, None).is_ok());
    map.header.fill = "Water".into();
    assert!(survey::Grid::from_map(&map, None).is_err());
    map.header.fill = "Clear".into();
    map.cells[0].sub_tile = 17;
    assert!(survey::Grid::from_map(&map, None).is_err());
    let mut s = flat();
    s["roads"] = json!([{"from":[44,50],"to":[55,50]}]);
    assert!(generate(&s).is_err());
    Ok(())
}

#[test]
fn transfer_targets_only_requested_neutral_structures_and_uses_one_tag_per_slot() -> Result<()> {
    let mut s = flat();
    s["homeOre"] = json!(false);
    s["triggers"] = json!([{"action":"revealAll","after":1}]);
    s["objects"] = json!([
        {"kind":"building","type":"GAPOWR","at":[47,45],"footprint":[2,2],"transferToSlot":0},
        {"kind":"building","type":"GAPOWR","at":[51,45],"footprint":[2,2]},
        {"kind":"unit","type":"APOC","at":[55,45],"owner":"human"},
        {"kind":"building","type":"GAPOWR","at":[59,45],"footprint":[2,2],"transferToSlot":1},
        {"kind":"building","type":"GAPOWR","at":[63,45],"footprint":[2,2],"transferToSlot":0}
    ]);
    let (bytes, v) = generate(&s)?;
    assert_eq!(v["items"]["triggers"], 3);
    assert_eq!(v["transfers"], json!([0, 1]));
    let map = MapFile::from_bytes(&bytes).map_err(|e| anyhow!("{e}"))?;
    assert_eq!(
        catalog::entry(&map.ini, "Actions", "AD000000"),
        Some("1,14,0,4475,0,0,0,0,A")
    );
    assert_eq!(
        catalog::entry(&map.ini, "Actions", "AD000001"),
        Some("1,14,0,4476,0,0,0,0,A")
    );
    for e in &map.entities {
        assert_eq!(
            e.trigger_tag.as_deref(),
            Some(match e.cell_x {
                47 | 63 => "BD000000",
                59 => "BD000001",
                _ => "None",
            })
        );
    }
    for (i, k, v) in [
        (0, "owner", json!("computer")),
        (1, "owner", json!("human")),
        (2, "owner", json!(0)),
        (1, "transferToSlot", json!(2)),
        (2, "transferToSlot", json!(0)),
    ] {
        let mut invalid = s.clone();
        invalid["objects"][i][k] = v;
        assert!(generate(&invalid).is_err());
    }
    Ok(())
}

#[test]
fn extended_slots_and_valid_png_round_trip() -> Result<()> {
    use base64::Engine as _;
    let spec = json!({"version":1,"name":"Ring","size":[120,120],"players":30,"homeOre":false});
    let (bytes, report) = generate(&spec)?;
    assert_eq!(report["players"], 30);
    assert_eq!(report["routes"].as_array().map(Vec::len), Some(435));
    assert_eq!(
        report["preview"]["starts"].as_array().map(Vec::len),
        Some(30)
    );
    let png = base64::engine::general_purpose::STANDARD
        .decode(report["preview"]["pngBase64"].as_str().context("PNG")?)?;
    let preview = image::load_from_memory(&png)?;
    assert_eq!((preview.width(), preview.height()), (248, 264));
    assert_eq!(analyze(&bytes)?["starts"], report["starts"]);
    Ok(())
}

#[test]
#[ignore = "needs stock digital game data via OREO_FORGE_TEST_DATA"]
fn light_overrides_require_a_placed_known_type_and_keep_rgb() -> Result<()> {
    let path = PathBuf::from(
        std::env::var_os("OREO_FORGE_TEST_DATA").context("missing OREO_FORGE_TEST_DATA")?,
    );
    let mut spec = describe()["examples"]["range"].clone();
    let glow = json!({"type":"GAPOWR","radiusCells":3.5,"intensity":0.32,"tint":[0.6,0.1,-0.2]});
    spec["lighting"]["emitters"] = json!([glow]);
    assert!(generate(&spec).is_err());
    let (raw, _) = generate_with_data(&spec, Some(&path))?;
    let m = MapFile::from_bytes(&raw).map_err(|e| anyhow!("{e}"))?;
    for (k, value) in [
        ("LightVisibility", "896"),
        ("LightIntensity", "0.3200"),
        ("LightRedTint", "0.6000"),
        ("LightGreenTint", "0.1000"),
        ("LightBlueTint", "-0.2000"),
    ] {
        assert_eq!(catalog::entry(&m.ini, "GAPOWR", k), Some(value));
    }
    spec["lighting"]["emitters"] = json!([glow, glow]);
    assert!(generate_with_data(&spec, Some(&path)).is_err());
    for (key, val) in [
        ("type", json!("Basic")),
        ("type", json!("GAPILL")),
        ("intensity", json!(7)),
        ("radiusCells", json!(40)),
        ("tint", json!([3.0, 0, 0])),
    ] {
        spec["lighting"]["emitters"] = json!([glow]);
        spec["lighting"]["emitters"][0][key] = val;
        assert!(generate_with_data(&spec, Some(&path)).is_err());
    }
    Ok(())
}

#[test]
#[ignore = "needs stock digital game data via OREO_FORGE_TEST_DATA"]
fn examples_against_real_theater() -> Result<()> {
    let path = PathBuf::from(
        std::env::var_os("OREO_FORGE_TEST_DATA").context("missing OREO_FORGE_TEST_DATA")?,
    );
    for text in [RANGE, STRAITS, RANDOM] {
        let s: Value = serde_json::from_str(text)?;
        let (bytes, report) = generate_with_data(&s, Some(&path))?;
        let check = analyze_with_data(&bytes, Some(&path))?;
        assert_eq!(check["starts"], report["starts"]);
        assert_eq!(check["ok"], true);
        if text == STRAITS {
            assert_eq!(report["terrain"]["bridgeCells"], 174);
            assert_eq!(report["paths"][0]["bridgeCells"], 29);
            assert_eq!(report["paths"][1]["bridgeCells"], 29);
            assert_eq!(report["paths"][2]["steps"], 36);
            assert_eq!(report["paths"][3]["slopeCells"], 4);
            assert_eq!(report["paths"][4]["slopeCells"], 4);
            assert!(
                report["terrain"]["slopes"]
                    .as_u64()
                    .is_some_and(|n| n > 100)
            );
            assert_eq!(report["economy"]["oreSpread"], 0);
        }
    }
    Ok(())
}

#[test]
fn surfaces_are_optional_bounded_and_round_trip() -> Result<()> {
    let mut s = flat();
    let (a, _) = generate(&s)?;
    s["surface"] = json!({"biome":"tundra","weather":"snow","layers":{"base":"ice.dds"}});
    let (b, r) = generate(&s)?;
    assert_ne!(a, b);
    assert_eq!(r["surface"]["seed"], 500);
    assert_eq!(analyze(&b)?["surface"], r["surface"]);
    s["surface"]["layers"]["base"] = json!("../ice.dds");
    assert!(generate(&s).is_err());
    s["surface"] = json!({"weather":"wind"});
    assert!(generate(&s).is_err());
    let valid = describe()["examples"]["watershed"].clone();
    for bad in [
        json!({"river":{"width":1}}),
        json!({"shape":"temple"}),
        json!({"height":21}),
        json!({"wavelength":0}),
        json!({"trees":1500}),
        json!({"cliffs":150}),
        json!({"spacing":0}),
    ] {
        let mut s = valid.clone();
        s["landform"] = bad;
        assert!(recipe(&s).is_err());
    }
    assert!(generate(&valid).is_err());
    Ok(())
}

#[test]
fn falls_do_not_imply_a_terrain_stamp() -> Result<()> {
    let mut spec = flat();
    let (_, base) = generate(&spec)?;
    spec["surface"] = json!({"scenery":[{"kind":"falls","from":[56,55],"to":[56,51]}]});
    let (_, marked) = generate(&spec)?;
    for key in ["terrain", "starts", "routes", "economy", "items"] {
        assert_eq!(marked[key], base[key], "{key}");
    }
    spec["terrain"] = json!([{"kind":"crag","rect":[51,50,2,7]}]);
    assert!(recipe(&spec).is_ok());
    spec["terrain"][0]["ramps"] = json!([]);
    assert!(recipe(&spec).is_err());
    Ok(())
}

#[test]
#[ignore = "needs stock digital game data via OREO_FORGE_TEST_DATA"]
fn crags_have_closed_ends_and_cannot_overlap_another_stamp() -> Result<()> {
    let path =
        PathBuf::from(std::env::var_os("OREO_FORGE_TEST_DATA").context("missing stock data")?);
    let stock = Catalog::open(&path, "TEMPERATE")?;
    let mut spec = flat();
    spec["homeOre"] = json!(false);
    spec["starts"] = json!([[36, 49], [74, 49]]);
    let paint = |terrain: Value| -> Result<MapFile> {
        let mut plan = spec.clone();
        plan["terrain"] = terrain;
        initial(&recipe(&plan)?, Some(&stock)).map(|(map, _)| map)
    };
    let vertical = json!({"kind":"crag","rect":[48,47,2,8]});
    let map = paint(json!([vertical, {"kind":"crag","rect":[55,49,7,2]}]))?;
    // Both neighbors are level zero. Only the SE foot should block wheels.
    let grid = survey::Grid::from_map(&map, Some(&stock))?;
    let route = |to| grid.connectivity([51, 55], to, None, &map, &stock);
    assert_eq!(route([52, 55])?["wheelSteps"], 1);
    assert_eq!(route([50, 55])?["wheelSteps"], Value::Null);
    // This is the lower SE foot, one step outside both sides of the top.
    assert!(paint(json!([vertical, {"kind":"green","rect":[50,55,1,1]}])).is_err());
    for patch in [
        json!({"kind":"crag","rect":[48,47,1,8]}),
        json!({"kind":"crag","rect":[48,47,8,3]}),
        json!({"kind":"plateau","rect":[48,47,2,8],"ramps":["W"]}),
        json!({"kind":"plateau","rect":[48,47,12,12],"ramps":[]}),
    ] {
        assert!(paint(json!([patch])).is_err(), "{patch}");
    }
    Ok(())
}

fn check_mistwater_banks_and_summits(map: &MapFile, stock: &Catalog) -> Result<()> {
    use vera20k_core::map::landscape::Feature;
    let cells: BTreeMap<_, _> = map.cells.iter().map(|c| ([c.rx, c.ry], c)).collect();
    let blocked: BTreeSet<_> = map
        .overlays
        .iter()
        .map(|o| [o.rx, o.ry])
        .chain(map.terrain_objects.iter().map(|t| [t.rx, t.ry]))
        .collect();
    let surface = Surface::parse(&map.ini)
        .map_err(|e| anyhow!("surface: {e}"))?
        .context("missing surface")?;
    let mut spans = Vec::new();
    for line in surface.scenery.iter().filter(|m| m.kind == Feature::Falls) {
        let axis = usize::from(line.from[1] == line.to[1]);
        spans.push((axis, line.cells().count()));
        // Check every lane in the saved map, starting one cell downstream.
        // The full receiving pool and both shore rows must remain intact.
        for mut p in line.cells() {
            p[axis] += 1;
            for (land, z) in [
                (LandType::Water, 0),
                (LandType::Water, 0),
                (LandType::Beach, 0),
                (LandType::Rough, 0),
                (LandType::Rock, 0),
                (LandType::Rock, 4),
                (LandType::Rock, 4),
            ] {
                let c = cells[&p];
                assert_eq!((stock.terrain(c)?, c.z), ((land, 0), z), "{p:?}");
                assert!(!blocked.contains(&p), "obstructed waterfall at {p:?}");
                p[axis] -= 1;
            }
        }
    }
    assert_eq!(spans, [(0, 7), (0, 5), (1, 4), (1, 7)]);

    // Test the four ascent orders on the saved cells, without changing
    // which paths the generator reserves when distributing scenery.
    let starts = start_list(map, 6)?;
    let mut limits = Limits::default();
    for (slot, to, height) in [
        (0, [234, 267], 12),
        (2, [236, 262], 12),
        (3, [380, 355], 8),
        (4, [109, 320], 8),
    ] {
        assert_eq!(cells[&to].z, height, "{to:?}");
        limits.paths.push(PathCheck {
            from: starts[slot],
            to,
            sea: false,
            max_steps: None,
        });
    }
    let report = survey::Grid::from_map(map, Some(stock))?.report(&[], &limits, Some(&surface))?;
    assert_eq!(report["ok"], true, "{}", report["issues"]);
    Ok(())
}

#[test]
#[ignore = "needs stock digital game data via OREO_FORGE_TEST_DATA"]
fn mistwater_checks_passes_waterways_and_campaign_terrain() -> Result<()> {
    let path =
        PathBuf::from(std::env::var_os("OREO_FORGE_TEST_DATA").context("missing stock data")?);
    let spec = describe()["examples"]["mistwater"].clone();
    let (raw, report) = generate_with_data(&spec, Some(&path))?;
    assert_eq!(report["ok"], true, "{}", report["issues"]);
    assert_eq!(report["theater"], "TEMPERATE");
    assert_eq!(report["players"], 6);
    assert_eq!(report["economy"]["oreSpread"], 0);
    assert_eq!(report["terrain"]["maxLevel"], 12);
    let routes = report["routes"].as_array().context("routes")?;
    assert_eq!(routes.len(), 15);
    assert!(
        routes
            .iter()
            .all(|r| r["lengths"].as_array().is_some_and(|v| v.len() >= 2))
    );
    let paths = report["paths"].as_array().context("paths")?;
    assert_eq!(paths.iter().filter(|p| p["sea"] == true).count(), 2);
    for row in [247, 307, 367] {
        assert!(
            paths
                .iter()
                .any(|p| p["from"][1] == row && p["bridgeCells"] == 17)
        );
    }
    for (key, min, count) in [("bridgeCells", 1, 3), ("slopeCells", 4, 9)] {
        assert_eq!(
            paths
                .iter()
                .filter(|p| p[key].as_u64().unwrap_or(0) >= min)
                .count(),
            count,
            "{key}"
        );
    }
    let scenery = report["surface"]["scenery"].as_array().context("scenery")?;
    assert_eq!(scenery.iter().filter(|s| s["kind"] == "falls").count(), 4);
    assert!(scenery.iter().any(|s| s["kind"] == "rail"));

    // Neither a road's centre line nor its shoulders can remove crops.
    let stock = Catalog::open(&path, "TEMPERATE")?;
    let map = MapFile::from_bytes(&raw)?;
    check_mistwater_banks_and_summits(&map, &stock)?;
    let fields = map
        .cells
        .iter()
        .filter(|c| stock.input.ids.is_green_lat(c.tile_index))
        .map(|c| [c.rx, c.ry])
        .collect::<std::collections::BTreeSet<_>>();
    for [l, t, w, h] in [
        [0, 0, 12, 10],
        [14, 0, 8, 10],
        [0, 14, 9, 9],
        [11, 14, 11, 9],
    ] {
        for [x, y] in layout::rect([l, t], [w, h]) {
            for cell in [[243 + x, 340 + y], [375 + y, 231 + x]] {
                assert!(fields.contains(&cell), "lost field at {cell:?}");
            }
        }
    }

    let (initial_map, lanes) = initial(&recipe(&spec)?, Some(&stock))?;
    assert!(!lanes.is_empty());
    assert_eq!(map.cells.len(), initial_map.cells.len());
    // Low bridge decks are already overlays before automatic scenery.
    let original: BTreeSet<_> = initial_map.overlays.iter().map(|o| [o.rx, o.ry]).collect();
    let occupied: BTreeSet<_> = map
        .overlays
        .iter()
        .map(|o| [o.rx, o.ry])
        .filter(|p| !original.contains(p))
        .chain(map.terrain_objects.iter().map(|t| [t.rx, t.ry]))
        .collect();
    assert!(occupied.is_disjoint(&lanes));
    for p in [[274, 351], [244, 341], [395, 237], [390, 250]] {
        assert!(lanes.contains(&p) && !occupied.contains(&p));
    }

    // The same packed hills and districts remain valid as a solo mission.
    // Numbered waypoints in that mode are available to mission scripts.
    let solo = std::str::from_utf8(&raw)?.replacen("MultiplayerOnly=1", "MultiplayerOnly=0", 1);
    let campaign = analyze_with_data(solo.as_bytes(), Some(&path))?;
    assert_eq!(campaign["ok"], true, "{}", campaign["issues"]);
    assert_eq!(campaign["players"], 0);
    assert_eq!(campaign["routes"], json!([]));
    assert_eq!(campaign["surface"], report["surface"]);
    assert_eq!(campaign["terrain"]["slopes"], report["terrain"]["slopes"]);
    Ok(())
}

#[test]
#[ignore = "needs stock digital game data via OREO_FORGE_TEST_DATA"]
fn dusk_layout_checks_routes_in_the_real_theater() -> Result<()> {
    let path =
        PathBuf::from(std::env::var_os("OREO_FORGE_TEST_DATA").context("missing stock data")?);
    let spec = describe()["examples"]["dusk"].clone();
    let (raw, report) = generate_with_data(&spec, Some(&path))?;
    assert!(report["ok"] == true, "{}", report["issues"]);
    assert_eq!(report["players"], 4);
    assert_eq!(report["routes"].as_array().unwrap().len(), 6);
    assert_eq!(report["economy"]["oreSpread"], 0);
    assert_eq!(
        report["economy"]["buildableMax"],
        report["economy"]["buildableMin"]
    );
    let paths = report["paths"].as_array().unwrap();
    assert_eq!(
        paths
            .iter()
            .filter(|p| p["bridgeCells"].as_u64().unwrap_or(0) > 0)
            .count(),
        3
    );
    assert_eq!(paths.iter().filter(|p| p["sea"] == true).count(), 2);
    assert_eq!(
        paths
            .iter()
            .filter(|p| p["slopeCells"].as_u64().unwrap_or(0) >= 4 && p["steps"] == 8)
            .count(),
        4
    );
    assert_eq!(report["surface"]["dayOffset"], spec["surface"]["dayOffset"]);
    assert_eq!(report["surface"]["cropRows"], spec["surface"]["cropRows"]);
    assert_eq!(generate_with_data(&spec, Some(&path))?.0, raw);

    // Altering the farm treatment, sun and slope contrast must not
    // redistribute the mines, change the starting cells or close a pass.
    let mut plain = spec;
    plain["surface"]["cropRows"] = json!(0);
    plain["surface"]["slopeContrast"] = json!(0);
    plain["surface"]["dayOffset"] = json!(50);
    let (night, other) = generate_with_data(&plain, Some(&path))?;
    assert_ne!(raw, night);
    for key in ["routes", "paths", "economy", "starts", "items"] {
        assert_eq!(report[key], other[key], "{key}");
    }
    let before = std::str::from_utf8(&raw)?
        .split_once("[OreoTerrain]")
        .context("terrain")?
        .0;
    let after = std::str::from_utf8(&night)?
        .split_once("[OreoTerrain]")
        .context("terrain")?
        .0;
    assert!(
        before == after,
        "Visual controls affected physical map data"
    );
    Ok(())
}

#[test]
fn surface_presets_are_complete_visual_only_and_bounded() -> Result<()> {
    let schema = describe();
    let presets = schema["surfacePresets"]
        .as_object()
        .context("surface presets")?;
    let defaults = json!(Surface::default());
    let fields = [
        "relief",
        "ecology",
        "erosion",
        "craters",
        "retention",
        "weathering",
        "shoreDetail",
        "slopeContrast",
        "sunShadows",
        "airDepth",
        "waterMotion",
        "contactFx",
        "detailBudget",
    ];
    let mut spec = flat();
    let (_, original) = generate(&spec)?;
    assert_eq!(presets.len(), 4);
    for id in ["balanced", "wetlands", "battlefield", "subtle"] {
        let preset = &presets[id];
        assert_eq!(preset.as_object().unwrap().len(), fields.len());
        spec["surface"] = preset.clone();
        let (bytes, report) = generate(&spec)?;
        assert_eq!(analyze(&bytes)?["surface"], report["surface"]);
        for key in fields {
            assert!(preset[key].is_number(), "{id}.{key}");
            assert_eq!(report["surface"][key], preset[key]);
            if id == "balanced" {
                assert_eq!(preset[key], defaults[key]);
            }
        }
        for key in ["terrain", "routes", "economy", "starts", "items"] {
            assert_eq!(report[key], original[key], "{id}.{key}");
        }
    }
    for key in fields {
        for n in if key == "retention" {
            [-2, 216001]
        } else {
            [-1, 101]
        } {
            spec["surface"][key] = json!(n);
            assert!(recipe(&spec).is_err(), "{key}={n}");
            spec["surface"][key] = defaults[key].clone();
        }
    }
    for invalid in [
        json!({"shore_detail": 10}),
        json!({"retention": 0.5}),
        json!({"weathering": "low"}),
        json!({"craters": null}),
        json!({"dayOffset": 101}),
        json!({"cropRows": -1}),
        json!({"airDepth": "67"}),
    ] {
        spec["surface"] = invalid;
        assert!(recipe(&spec).is_err());
    }
    Ok(())
}

#[test]
#[ignore = "needs stock digital game data via OREO_FORGE_TEST_DATA"]
fn physical_landscape_roundtrips_and_connects() -> Result<()> {
    let path = std::path::PathBuf::from(std::env::var("OREO_FORGE_TEST_DATA")?);
    let mut s = describe()["examples"]["watershed"].clone();
    let (bytes, report) = generate_with_data(&s, Some(&path))?;
    let (again, second) = generate_with_data(&s, Some(&path))?;
    assert_eq!(bytes, again);
    assert_eq!(report, second);
    assert_eq!(report["scenery"]["trees"]["placed"], 240);
    assert_eq!(report["scenery"]["rocks"]["placed"], 48);
    let check = analyze_with_data(&bytes, Some(&path))?;
    assert_eq!(check["terrain"], report["terrain"]);
    assert_eq!(check["surface"], report["surface"]);
    assert!(check["terrain"]["slopes"].as_u64().unwrap_or(0) > 100);
    assert!(check["terrain"]["bridgeCells"].as_u64().unwrap_or(0) > 40);
    assert!(check["terrain"]["maxLevel"].as_u64().unwrap_or(0) >= 4);
    for (seed, n, theater, bridges) in [
        (0, 2, "SNOW", 1),
        (33, 4, "TEMPERATE", 2),
        (65535, 8, "TEMPERATE", 3),
    ] {
        s["seed"] = json!(seed);
        s["theater"] = json!(theater);
        s["players"] = json!(n);
        s["size"] = json!([144, 128]);
        s["constraints"] = json!({"minRoutes":1});
        s["landform"]["river"]["bridges"] = json!(bridges);
        s["landform"]["rocks"] = json!(0);
        let (_, next) =
            generate_with_data(&s, Some(&path)).with_context(|| format!("seed {seed}"))?;
        assert_ne!(next["sha256"], report["sha256"]);
    }
    Ok(())
}

#[test]
#[ignore = "needs stock digital game data via OREO_FORGE_TEST_DATA"]
fn emerald_preserves_gameplay_and_positions_across_seasons() -> Result<()> {
    let dir = std::path::PathBuf::from(std::env::var("OREO_FORGE_TEST_DATA")?);
    let mut spec = describe()["examples"]["emerald"].clone();
    let (original, r) = generate_with_data(&spec, Some(&dir))?;
    assert_eq!(r["starts"].as_array().unwrap().len(), 6);
    assert_eq!(r["routes"].as_array().unwrap().len(), 15);
    assert_eq!(r["economy"]["oreSpread"], 0);
    assert!(
        r["paths"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|v| v["bridgeCells"].as_u64().unwrap_or(0) > 0)
            .count()
            == 3
    );
    assert_eq!(r["surface"]["forest"], 30);
    spec["surface"] = json!({"weather":"blizzard","gusts":100,"wind":80,"current":-75,"forest":55});
    let (weather, next) = generate_with_data(&spec, Some(&dir))?;
    for key in ["terrain", "starts", "routes", "paths", "economy", "items"] {
        assert_eq!(r[key], next[key], "{key}");
    }
    assert_ne!(original, weather);
    let prefix = |map: &[u8]| map.windows(13).position(|w| w == b"[OreoTerrain]").unwrap();
    assert_eq!(original[..prefix(&original)], weather[..prefix(&weather)]);
    assert_eq!(
        analyze_with_data(&weather, Some(&dir))?["surface"],
        next["surface"]
    );
    Ok(())
}

#[test]
#[ignore = "needs stock digital game data via OREO_FORGE_TEST_DATA"]
fn shaped_maps_round_trip_and_keep_routes() -> Result<()> {
    let path = std::path::PathBuf::from(std::env::var("OREO_FORGE_TEST_DATA")?);
    let mut s = describe()["examples"]["watershed"].clone();
    let (legacy, _) = generate_with_data(&s, Some(&path))?;
    s["landform"]["shape"] = json!("rolling");
    assert_eq!(legacy, generate_with_data(&s, Some(&path))?.0);
    s["size"] = json!([140, 142]);
    s["landform"]["rocks"] = json!(0);
    for (shape, theater) in [
        ("ridges", "TEMPERATE"),
        ("mesas", "DESERT"),
        ("caldera", "TEMPERATE"),
        ("dunes", "DESERT"),
        ("fjord", "SNOW"),
        ("lagoon", "TEMPERATE"),
    ] {
        s["theater"] = json!(theater);
        s["landform"]["shape"] = json!(shape);
        s["landform"]["height"] = if shape == "fjord" { json!(5) } else { json!(2) };
        s["surface"]["geology"] = json!(88);
        s["surface"]["rockStyle"] = json!("granite");
        let (bytes, report) = generate_with_data(&s, Some(&path)).with_context(|| shape)?;
        assert!(
            report["terrain"]["maxLevel"].as_u64().unwrap()
                <= s["landform"]["height"].as_u64().unwrap().max(4)
        );
        let check = analyze_with_data(&bytes, Some(&path))?;
        assert_eq!(check["terrain"], report["terrain"]);
        assert_eq!(check["surface"], report["surface"]);
        assert_eq!(check["surface"]["geology"], 88);
        assert_eq!(check["preview"], report["preview"]);
        if shape == "lagoon" {
            // A second seed whose island can be cut into thin untileable
            // strips by the river. Repeated exports must produce the
            // same completed banks, including the embedded preview.
            let mut estuary = s.clone();
            estuary["seed"] = json!(14836);
            estuary["size"] = json!([154, 151]);
            estuary["theater"] = json!("DESERT");
            estuary["players"] = json!(4);
            estuary["landform"]["river"]["bend"] = json!(7);
            estuary["landform"]["height"] = json!(1);
            let (a, report) = generate_with_data(&estuary, Some(&path))?;
            assert_eq!(report["ok"], true);
            assert!(report["terrain"]["bridgeCells"].as_u64().unwrap_or(0) > 0);
            assert_eq!(a, generate_with_data(&estuary, Some(&path))?.0);
            let mut island = s.clone();
            island["landform"]["river"] = Value::Null;
            island["surface"]["biome"] = json!("coast");
            let (_, bay) = generate_with_data(&island, Some(&path))?;
            assert_eq!(bay["ok"], true);
            assert_ne!(bay["preview"], check["preview"]);
            island["surface"]["biome"] = json!("volcanic");
            let (_, fire) = generate_with_data(&island, Some(&path))?;
            assert_eq!(bay["terrain"], fire["terrain"]);
            assert_eq!(bay["routes"], fire["routes"]);
            assert_ne!(bay["preview"], fire["preview"]);
        }
        assert!(check["terrain"]["slopes"].as_u64().unwrap_or(0) > 100);
        assert!(check["terrain"]["maxLevel"].as_u64().unwrap_or(0) >= 4);
    }
    Ok(())
}

#[test]
fn studio_accepts_interior_up_to_the_extended_diamond() {
    let mut spec = describe()["examples"]["watershed"].clone();
    for n in [224, 300, 504, 505, 1024] {
        spec["size"] = json!([n, n]);
        assert_eq!(recipe(&spec).is_ok(), n <= 504);
    }
    let (w, h) = rmg::MapGeometry::for_interior([504, 504])
        .unwrap()
        .map_size();
    assert_eq!(w + h, 1024);
}

#[test]
#[ignore = "needs stock digital game data via OREO_FORGE_TEST_DATA"]
fn massif_uses_real_cliff_subtiles_and_graded_openings() -> Result<()> {
    let path =
        PathBuf::from(std::env::var_os("OREO_FORGE_TEST_DATA").context("missing stock data")?);
    let mut spec = json!({"version":1,"name":"Uplands","theater":"TEMPERATE","size":[144,144],"seed":433,
        "players":2,"starts":[[86,152],[215,152]],"homeOre":false,
        "terrain":[{"kind":"massif","rect":[112,112,80,80],"cuts":4,"tiers":3,
        "passes":[{"side":"W","lanes":4},{"side":"S","lanes":1},{"side":"N","lanes":2},{"side":"E","lanes":5}]}]});
    let (raw, report) = generate_with_data(&spec, Some(&path))?;
    assert_eq!(report["ok"], true);
    let map = MapFile::from_bytes(&raw)?;
    let stock = Catalog::open(&path, "TEMPERATE")?;
    let cells = map
        .cells
        .iter()
        .map(|c| ((i32::from(c.rx), i32::from(c.ry)), c))
        .collect::<BTreeMap<_, _>>();
    assert_eq!(cells[&(152, 152)].z, 12);
    for (x, y, dx, dy, n, tilt) in [
        (110, 150, 1, 0, 4, 1),
        (151, 110, 0, 1, 2, 2),
        (193, 149, -1, 0, 5, 3),
        (151, 193, 0, -1, 1, 4),
    ] {
        for lane in 0..n {
            for step in 0..4 {
                let pos = (
                    x + dx * step + i32::from(dy != 0) * lane,
                    y + dy * step + i32::from(dx != 0) * lane,
                );
                let c = cells[&pos];
                assert_eq!(
                    (i32::from(c.z), stock.terrain(c)?.1),
                    (step, tilt),
                    "{pos:?}"
                );
            }
        }
    }
    assert_eq!(generate_with_data(&spec, Some(&path))?.0, raw);
    spec["terrain"][0]["passes"][0]["lanes"] = json!(7);
    assert!(generate_with_data(&spec, Some(&path)).is_err());
    spec["terrain"][0]["passes"][0]["lanes"] = json!(3);
    spec["terrain"][0]["rect"] = json!([112, 112, 38, 38]);
    assert!(generate_with_data(&spec, Some(&path)).is_err());
    Ok(())
}

#[test]
#[ignore = "needs stock digital game data via OREO_FORGE_TEST_DATA"]
fn districts_reserve_real_footprints_and_dry_roads_keep_the_shore() -> Result<()> {
    let path =
        PathBuf::from(std::env::var_os("OREO_FORGE_TEST_DATA").context("missing stock data")?);
    let mut spec = json!({"version":1,"name":"Depot","theater":"TEMPERATE","size":[160,160],"seed":117,
        "players":2,"starts":[[72,168],[262,168]],"homeOre":false,
        "surface":{"cropRows":90},
        "landform":{"height":3,"cliffs":0,"rocks":0,"trees":0,
            "links":[{"surface":"dirt","through":[[110,155],[118,172],[154,182],[204,182]],"width":3}]},
        "terrain":[{"kind":"water","rect":[135,155,13,22]}],
        "districts":[{"kind":"farm","at":[93,118]},{"kind":"village","at":[167,125]},
            {"kind":"freight","at":[190,192],"transpose":true}]});
    let (bytes, report) = generate_with_data(&spec, Some(&path))?;
    assert!(report["items"]["objects"].as_u64().unwrap() >= 40);
    assert_eq!(report["surface"]["scenery"].as_array().unwrap().len(), 13);
    let ini = String::from_utf8_lossy(&bytes);
    assert!(ini.contains(",CAMSC01,") && ini.contains(",CAMISC05,"));
    assert!(!ini.contains(",CALIT") && !ini.contains(",CASIN01W,"));
    assert_eq!(generate_with_data(&spec, Some(&path))?.0, bytes);
    spec["landform"]["links"][0]["through"] = json!([[110, 155], [140, 163]]);
    assert!(generate_with_data(&spec, Some(&path)).is_err());
    spec["landform"]["links"][0]["through"] = json!([[110, 155], [169, 129]]);
    assert!(generate_with_data(&spec, Some(&path)).is_err());
    Ok(())
}
