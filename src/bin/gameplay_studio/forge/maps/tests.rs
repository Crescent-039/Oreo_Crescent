use super::*;

fn flat() -> Value {
    json!({"version":1,"players":2,"size":[48,48],"name":"Forge test","seed":500})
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
    let mut map = initial(&r, None)?;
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
    let mut map = initial(&r, None)?;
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
