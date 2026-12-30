use super::*;

fn example() -> Value {
    json!({"version":1,"name":"Cartography","players":2,"seed":33,"size":[48,48],
        "starts":[[36,49],[74,49]],"homeOre":false,
        "objects":[{"kind":"unit","type":"MTNK","at":[50,50],"owner":"human"},
          {"kind":"building","type":"GAPOWR","footprint":[2,2],"at":[65,47],"transferToSlot":0}],
        "triggers":[{"action":"setAmbient","percent":90,"after":15}]})
}

fn image_with(bytes: Vec<u8>) -> Result<content::Image> {
    let mut image = content::Image::default();
    image.put("Maps/Chart.map".into(), bytes.into())?;
    Ok(image)
}

fn existing(image: &content::Image, choices: Value, mode: &str) -> Result<Product> {
    produce(
        image,
        None,
        &json!({"map":"project/Chart.map"}),
        None,
        mode,
        &choices,
    )
}

#[test]
fn edits_in_the_extended_grid_are_bounded_by_the_individual_layer() -> Result<()> {
    let s = json!({"version":1,"name":"Large","players":2,"size":[504,504],
        "starts":[[491,513],[533,513]],"homeOre":false});
    let (bytes, _) = generate(&s)?;
    let image = image_with(bytes)?;
    let mut q = json!({"region":[975,508,36,14],"changes":{
        "objects":[{"kind":"tree","type":"TREE03","at":[986,514]}]}});
    let patch = existing(&image, q.clone(), "patch")?;
    let decoded = MapFile::from_bytes(&patch.bytes)?;
    assert!(
        decoded
            .terrain_objects
            .iter()
            .any(|p| (p.rx, p.ry) == (986, 514))
    );
    q["changes"]["objects"][0]["at"] = json!([1002, 514]);
    let err = existing(&image, q, "patch")
        .err()
        .context("accepted a tree that aliases another row")?;
    assert!(format!("{err:#}").contains("cannot be encoded"), "{err:#}");
    Region([990, 509, 34, 30]).validate()?;
    assert!(Region([990, 509, 35, 30]).validate().is_err());
    assert!(Region([16, 16, 300, 300]).validate().is_err());
    Ok(())
}

#[test]
fn regional_writer_keeps_raw_extensions_cross_links_and_crlf() -> Result<()> {
    let (bytes, _) = generate(&example())?;
    let mut bytes = String::from_utf8(bytes)?.replace("\n", "\r\n").into_bytes();
    let suffix = b"; document note\r\n[CustomMod]\r\nName=\x81\x83\r\nData=2; keep me\r\n\r\n";
    bytes.extend_from_slice(suffix);
    let image = image_with(bytes.clone())?;
    let out = existing(
        &image,
        json!({"region":[48,53,13,13],"changes":{
        "objects":[{"kind":"tree","type":"TREE03","at":[50,54]}],
        "deposits":[{"at":[55,60],"radius":2,"density":7,"gems":true}]}}),
        "patch",
    )?;
    assert_eq!(out.report["ok"], true);
    assert_eq!(out.report["changes"]["cells"], 14);
    assert_eq!(out.report["preservation"]["preview"], "updated");
    assert!(out.bytes.ends_with(suffix));
    assert!(
        !out.bytes
            .windows(2)
            .any(|pair| pair[1] == b'\n' && pair[0] != b'\r')
    );
    let old = physical::Source::parse(&bytes)?;
    let new = physical::Source::parse(&out.bytes)?;
    for section in [
        "Basic",
        "Map",
        "Units",
        "Structures",
        "Waypoints",
        "IsoMapPack5",
    ] {
        assert_eq!(old.body(section), new.body(section), "{section}");
    }
    let map = MapFile::from_bytes(&out.bytes)?;
    assert!(
        map.entities
            .iter()
            .any(|e| e.trigger_tag.as_deref() == Some("BD000000"))
    );
    assert_eq!(map.triggers.len(), 2);
    assert_eq!(map.overlays.len(), 13);
    let saved = image_with(out.bytes)?;
    let removed = existing(
        &saved,
        json!({"region":[48,53,13,13],"changes":{
        "removeTrees":[[50,54,1,1]],"removeOre":[[53,58,5,5]]}}),
        "patch",
    )?;
    let decoded = MapFile::from_bytes(&removed.bytes)?;
    assert!(decoded.overlays.is_empty() && decoded.terrain_objects.is_empty());
    assert!(removed.bytes.ends_with(suffix));
    Ok(())
}

#[test]
fn random_decoration_respects_named_roots_even_while_the_layer_is_paused() -> Result<()> {
    let (mut raw, _) = generate(&example())?;
    let options = json!({"region":[45,42,20,21],"count":1,"seed":486});
    let baseline = existing(&image_with(raw.clone())?, options.clone(), "decorate")?;
    let map = MapFile::from_bytes(&baseline.bytes)?;
    let tree = map
        .terrain_objects
        .first()
        .context("expected a seed site")?;
    let (x, y) = (tree.rx, tree.ry);
    for enabled in ["yes", "no"] {
        let prefix = raw.len();
        raw.extend_from_slice(
            format!("[OreoTerrain]\nEnabled={enabled}\nTree.0=GWT08B,{x},{y}\n").as_bytes(),
        );
        let styled = existing(&image_with(raw.clone())?, options.clone(), "decorate")?;
        let next = MapFile::from_bytes(&styled.bytes)?;
        assert_eq!(next.terrain_objects.len(), 1);
        assert!(next.terrain_objects.iter().all(|t| (t.rx, t.ry) != (x, y)));
        raw.truncate(prefix);
    }
    Ok(())
}

#[test]
fn generator_protects_starts_paths_and_full_footprints() -> Result<()> {
    let image = image_with(generate(&example())?.0)?;
    let region = [45, 42, 20, 21];
    let options = json!({"region":region,"count":19,"spacing":2,"seed":486,
        "constraints":{"paths":[{"from":[46,52],"to":[64,52],"maxSteps":18}]}});
    let a = existing(&image, options.clone(), "decorate")?;
    let b = existing(&image, options.clone(), "decorate")?;
    assert_eq!(a.bytes, b.bytes);
    assert_eq!(a.report, b.report);
    assert_eq!(a.report["ok"], true);
    let edited = MapFile::from_bytes(&a.bytes)?;
    assert_eq!(edited.terrain_objects.len(), 19);
    for (i, t) in edited.terrain_objects.iter().enumerate() {
        assert!(Region(region).contains([t.rx, t.ry]));
        assert!(t.ry.abs_diff(52) > 1);
        assert!(
            edited.terrain_objects[..i].iter().all(|o| o
                .rx
                .abs_diff(t.rx)
                .max(o.ry.abs_diff(t.ry))
                >= 2)
        );
    }
    let mut other = options;
    other["seed"] = json!(487);
    assert_ne!(existing(&image, other, "decorate")?.bytes, a.bytes);
    let too_small = existing(&image, json!({"region":[35,48,3,3],"count":1}), "decorate")?;
    assert_eq!(too_small.report["ok"], false);
    let no_road = existing(
        &image,
        json!({"region":region,"style":"verge","count":2}),
        "decorate",
    )?;
    assert_eq!(no_road.report["ok"], false);
    for bad in [
        json!({"region":[52,53,3,3],"changes":{"deposits":[{"at":[53,54],"radius":2,"density":10}]}}),
        json!({"region":[34,47,5,5],"changes":{"objects":[{"kind":"tree","type":"TREE01","at":[35,48]}]}}),
        json!({"region":[64,44,8,8],"changes":{"objects":[{"kind":"tree","type":"TREE01","at":[66,48]}]}}),
        json!({"region":[50,48,8,8],"changes":{"objects":[{"kind":"tree","type":"TIBTRE01","at":[52,48]}]}}),
        json!({"region":[50,48,8,8],"changes":{"ini":"[General]"}}),
    ] {
        assert!(existing(&image, bad, "patch").is_err());
    }
    Ok(())
}

#[test]
fn map_edit_matches_a_pinned_recipe_and_rejects_either_digest_drifting() -> Result<()> {
    let image = content::Image::default();
    let source = json!({"spec":example()});
    let opts = json!({"region":[49,54,12,12],"changes":{"objects":[{"kind":"tree","type":"TREE06","at":[51,55]}]}});
    let out = produce(&image, None, &source, None, "patch", &opts)?;
    let spec = json!({"version":2,"source":source,"sourceSha256":out.source_sha,
        "operation":"patch","options":opts,"resultSha256":sha256_hex(&out.bytes)});
    assert_eq!(generate_edit(&image, &spec, None)?.0, out.bytes);
    for key in ["sourceSha256", "resultSha256"] {
        let mut changed = spec.clone();
        changed[key] = json!("0".repeat(64));
        assert!(generate_edit(&image, &changed, None).is_err());
    }
    let mut nested = spec.clone();
    nested["source"]["spec"] = spec;
    assert!(generate_edit(&image, &nested, None).is_err());
    Ok(())
}

#[test]
fn unsupported_sources_are_refused_without_regenerating_the_map() -> Result<()> {
    let original = generate(&example())?.0;
    for fragment in [
        b"[Digest]\n1=anything\n".as_slice(),
        b"[Units]\n0=Neutral,FV,256,61,45,0\n",
        b"\0\0",
        b"[Unknown]\nname=unterminated",
        b"[Terrain]:[Another]\n1=TREE07\n",
    ] {
        let mut bytes = original.clone();
        bytes.extend_from_slice(fragment);
        let image = image_with(bytes)?;
        assert!(existing(&image, json!({"region":[50,50,9,9],"count":2}), "decorate").is_err());
    }
    Ok(())
}

#[test]
fn changing_surface_preserves_gameplay_packs_and_mod_extensions() -> Result<()> {
    let (mut bytes, _) = generate(&example())?;
    let suffix = b";note\n[ModExtension]\nName=\x81\x89\nNumber=7\n";
    bytes.extend_from_slice(suffix);
    let image = image_with(bytes.clone())?;
    let opts = json!({"surface":{"biome":"tundra","seed":123,"snow":39}});
    let a = existing(&image, opts.clone(), "surface")?;
    assert!(a.bytes.starts_with(&bytes));
    assert_eq!(a.report["surface"]["seed"], 123);
    let image = image_with(a.bytes.clone())?;
    let b = existing(&image, opts, "surface")?;
    assert_eq!(b.bytes, a.bytes);
    let off = existing(&image, json!({"surface":null}), "surface")?;
    assert!(off.bytes.starts_with(&bytes));
    assert!(off.report.get("surface").is_none());
    assert_eq!(off.report["terrain"], b.report["terrain"]);
    assert_eq!(off.report["routes"], b.report["routes"]);
    assert_eq!(off.report["items"], b.report["items"]);
    assert!(
        existing(
            &image,
            json!({"surface":{"layers":{"base":"../oops.dds"}}}),
            "surface"
        )
        .is_err()
    );
    let mut unknown = b.bytes;
    unknown.extend_from_slice(b"ModKey=opaque\n");
    assert!(existing(&image_with(unknown)?, json!({"surface":null}), "surface").is_err());
    Ok(())
}

#[test]
fn paused_layers_are_retained_and_can_be_applied_again() -> Result<()> {
    let (mut raw, _) = generate(&example())?;
    let section = b"[OreoTerrain]\r\n Enabled = yes  ; manual\r\nBiome=Tundra\r\nSeed=792\r\nBaseDDS=MyGrass.dds\r\nWeather=Rain\r\nGeology=88\r\nRockStyle=Glacier\r\nSnowLine=4\r\nLavaFlow=37\r\n";
    raw.extend_from_slice(section);
    raw.extend_from_slice(b"Relief=0\r\nEcology=91\r\nErosion=83\r\nCraters=52\r\nRetention=-1\r\nWeathering=60\r\nShoreDetail=33\r\nTracks=no\r\nScars=no\r\n");
    let old = image_with(raw.clone())?;
    let off = existing(&old, json!({"surface":null}), "surface")?;
    let expected = String::from_utf8(raw.clone())?.replace("= yes  ; manual", "= no  ; manual");
    assert_eq!(off.bytes, expected.as_bytes());
    let style = &off.report["pausedSurface"];
    assert_eq!(style["seed"], 792);
    assert_eq!(style["layers"]["base"], "MyGrass.dds");
    assert_eq!(style["geology"], 88);
    assert_eq!(style["rockStyle"], "glacier");
    assert_eq!(style["snowLine"], 4);
    assert_eq!(style["lavaFlow"], 37);
    assert_eq!(style["weather"], "rain");
    assert_eq!(style["relief"], 0);
    assert_eq!(style["ecology"], 91);
    assert_eq!(style["erosion"], 83);
    assert_eq!(style["craters"], 52);
    assert_eq!(style["retention"], -1);
    assert_eq!(style["weathering"], 60);
    assert_eq!(style["shoreDetail"], 33);
    assert_eq!(style["tracks"], false);
    assert_eq!(style["scars"], false);
    let paused = image_with(off.bytes.clone())?;
    assert_eq!(
        existing(&paused, json!({"surface":null}), "surface")?.bytes,
        off.bytes
    );
    assert_eq!(
        existing(&old, json!({"surface":style}), "surface")?.bytes,
        raw
    );
    let resumed = existing(&paused, json!({"surface":style}), "surface")?;
    assert_eq!(resumed.report["surface"], *style);
    for invalid in [json!({"retention":-5}), json!({"erosion":101})] {
        assert!(existing(&paused, json!({"surface":invalid}), "surface").is_err());
    }
    assert_eq!(resumed.bytes, raw);
    let no_toggle = String::from_utf8(raw.clone())?.replace(" Enabled = yes  ; manual\r\n", "");
    let without_key = image_with(no_toggle.into_bytes())?;
    let activated = existing(&without_key, json!({"surface":style}), "surface")?;
    assert_eq!(activated.report["surface"], *style);
    assert!(String::from_utf8(activated.bytes)?.contains("\nEnabled=yes"));
    raw.extend_from_slice(b"enABLED=no\n");
    assert!(existing(&image_with(raw)?, json!({"surface":null}), "surface").is_err());
    Ok(())
}

#[test]
fn every_emitted_setting_is_safe_to_resurface_pause_and_restore() -> Result<()> {
    // Exercise keys that section() would omit at their default values.
    // A newly added numeric control must survive both sides of Studio's
    // byte-preserving editor, even if none of the presets uses it yet.
    let mut style = serde_json::to_value(Surface::default())?;
    for (name, value) in style.as_object_mut().unwrap() {
        if !value.is_number() {
            continue;
        }
        *value = match name.as_str() {
            "dayCycle" | "period" => json!(1836),
            "scale" => json!(105),
            "seed" => json!(792),
            _ if *value == 1 => json!(2),
            _ => json!(1),
        };
    }
    style["keepGround"] = json!(true);
    style["trees"] = json!([
        {"id":"GWT01A","at":[36,34],"scale":100},
        {"id":"GWT16D","at":[37,34],"scale":150}
    ]);
    style["weather"] = json!("sandstorm");
    style["snow"] = json!(6);
    style["layers"] = json!({"base":"Base.dds", "rock":"Rock.dds",
                             "soil":"Soil.dds", "snow":"Snow.dds"});
    let mut raw = generate(&example())?.0;
    let prefix = raw.len();
    let surface: Surface = serde_json::from_value(style.clone())?;
    raw.extend_from_slice(surface.section().map_err(|e| anyhow!(e))?.as_bytes());
    let source = image_with(raw.clone())?;
    let off = existing(&source, json!({"surface":null}), "surface")?;
    assert_eq!(off.report["pausedSurface"], style);
    let restored = existing(&image_with(off.bytes)?, json!({"surface":style}), "surface")?;
    assert_eq!(restored.report["surface"], style);
    assert!(restored.bytes[..prefix] == raw[..prefix]);
    style["slopeContrast"] = json!(0);
    style["cropRows"] = json!(85);
    style["dayOffset"] = json!(75);
    let edited = existing(&source, json!({"surface":style}), "surface")?;
    assert_eq!(edited.report["surface"], style);
    assert!(edited.bytes[..prefix] == raw[..prefix]);
    let mut unknown = edited.bytes;
    unknown.extend_from_slice(b"SunShadowsExtra=39\n");
    assert!(existing(&image_with(unknown)?, json!({"surface":null}), "surface").is_err());
    Ok(())
}

#[test]
fn surface_grid_limit_uses_resolved_coordinates() -> Result<()> {
    let (bytes, _) = generate(&example())?;
    let mut map = MapFile::from_bytes(&bytes)?;
    map.cells[0].rx = 1023;
    map.cells[0].ry = 1023;
    assert!(surface_fits(&map));
    map.cells[0].ry = 1024;
    assert!(!surface_fits(&map));
    Ok(())
}

#[test]
fn single_player_campaign_maps_analyze_and_reskin_without_multiplayer_starts() -> Result<()> {
    let base = String::from_utf8(generate(&example())?.0)?;
    let mut campaign = base
        .replace("MultiplayerOnly=1\n", "MultiplayerOnly=0\n")
        .replace("0=49036\n1=49074\n", "98=49036\n99=49074\n");
    campaign.push_str("\n[GAPOWR]\nImage=CUSTOMPWR\n");
    let raw = campaign.into_bytes();

    // Standalone analysis succeeds with zero multiplayer starts and safe economy defaults.
    let report = analyze(&raw)?;
    assert_eq!(report["ok"], true);
    assert_eq!(report["players"], 0);
    assert_eq!(report["starts"], json!([]));
    assert_eq!(report["routes"], json!([]));
    assert_eq!(report["routesCheckedTo"], 0);
    assert_eq!(
        report["economy"],
        json!({"oreMin":0,"oreMax":0,"oreSpread":0,"buildableMin":0,"buildableMax":0})
    );
    assert!(report["preview"]["pngBase64"].as_str().is_some_and(|s| !s.is_empty()));

    // Surface edits apply, pause and resume while preserving the original map bytes.
    let image = image_with(raw.clone())?;
    let opts = json!({"surface":{"biome":"coast","seed":77,"weather":"rain"}});
    let styled = existing(&image, opts.clone(), "surface")?;
    assert_eq!(styled.report["ok"], true);
    assert_eq!(styled.report["players"], 0);
    assert_eq!(styled.report["routesCheckedTo"], 0);
    assert_eq!(styled.report["surface"]["biome"], "coast");
    assert!(styled.bytes.starts_with(&raw));
    let v2 = json!({"version":2,"source":{"map":"project/Chart.map"},"sourceSha256":styled.source_sha,
        "operation":"surface","options":opts,"resultSha256":sha256_hex(&styled.bytes)});
    assert_eq!(generate_edit(&image, &v2, None)?.0, styled.bytes);
    let paused = existing(&image_with(styled.bytes)?, json!({"surface":null}), "surface")?;
    assert_eq!(paused.report["ok"], true);
    assert_eq!(paused.report["pausedSurface"]["seed"], 77);

    // Explicit path checks still run, and start-dependent constraints are not silently ignored.
    let ok_path = existing(
        &image,
        json!({"surface":{"biome":"meadow"},"constraints":{"paths":[{"from":[46,52],"to":[52,52],"maxSteps":12}]}}),
        "surface",
    )?;
    assert_eq!(ok_path.report["ok"], true);
    let bad_path = existing(
        &image,
        json!({"surface":{"biome":"meadow"},"constraints":{"paths":[{"from":[46,52],"to":[52,52],"maxSteps":2}]}}),
        "surface",
    )?;
    assert_eq!(bad_path.report["ok"], false);
    for constraint in [
        json!({"minOre":10}),
        json!({"minRoutes":2}),
        json!({"minBaseCells":10}),
        json!({"maxOreSpread":5}),
        json!({"sharedSea":true}),
    ] {
        let start_limit = existing(
            &image,
            json!({"surface":{"biome":"meadow"},"constraints":constraint}),
            "surface",
        )?;
        assert_eq!(start_limit.report["ok"], false, "{constraint}");
    }

    // MultiplayerOnly=no, empty, and absent all analyze as single-player; absent with 2+ starts warns.
    for replacement in ["MultiplayerOnly=no\n", "MultiplayerOnly=\n"] {
        let variant = base
            .replace("MultiplayerOnly=1\n", replacement)
            .replace("0=49036\n1=49074\n", "98=49036\n99=49074\n");
        let rep = analyze(variant.as_bytes())?;
        assert_eq!(rep["ok"], true);
        assert_eq!(rep["players"], 0);
    }
    let absent_mp = base.replace("MultiplayerOnly=1\n", "");
    let absent_rep = analyze(absent_mp.as_bytes())?;
    assert_eq!(absent_rep["ok"], true);
    assert_eq!(absent_rep["players"], 0);
    assert!(
        absent_rep["assumedCampaign"] == true
            && absent_rep["warnings"]
                .as_array()
                .is_some_and(|w| w.iter().any(|v| v
                    .as_str()
                    .is_some_and(|s| s.contains("MultiplayerOnly is absent"))))
    );

    // Structure footprint overrides are allowed for surface-only edits on multiplayer maps,
    // while regional edits still refuse them.
    let mut mp_override = base.clone();
    mp_override.push_str("\n[GAPOWR]\nImage=CUSTOMPWR\n");
    assert_eq!(
        analyze(mp_override.as_bytes())?["approximateFootprints"],
        true
    );
    let mp_override_img = image_with(mp_override.into_bytes())?;
    assert_eq!(
        existing(&mp_override_img, json!({"surface":{"biome":"meadow"}}), "surface")?.report["ok"],
        true
    );
    assert!(
        existing(
            &mp_override_img,
            json!({"region":[48,53,9,9],"changes":{"objects":[{"kind":"tree","type":"TREE03","at":[50,54]}]}}),
            "patch",
        )
        .is_err()
    );

    // Campaign maps with script waypoints 0/1 on occupied cells are not checked as skirmish spawns.
    let occupied_wp = base
        .replace("MultiplayerOnly=1\n", "MultiplayerOnly=0\n")
        .replace("0=49036\n1=49074\n", "0=47065\n1=48065\n");
    let wp_styled = existing(&image_with(occupied_wp.into_bytes())?, opts, "surface")?;
    assert_eq!(wp_styled.report["ok"], true);
    assert_eq!(wp_styled.report["players"], 0);

    // Regional edits still require multiplayer maps.
    assert!(
        existing(
            &image,
            json!({"region":[48,53,9,9],"changes":{"objects":[{"kind":"tree","type":"TREE03","at":[50,54]}]}}),
            "patch",
        )
        .is_err()
    );
    assert!(existing(&image, json!({"region":[48,53,9,9],"count":2}), "decorate").is_err());

    // A broken multiplayer map with fewer than 2 start waypoints is still rejected.
    let broken_mp = base.replace("0=49036\n1=49074\n", "0=49036\n").into_bytes();
    assert!(analyze(&broken_mp).is_err());
    assert!(existing(&image_with(broken_mp)?, json!({"surface":{"biome":"meadow"}}), "surface").is_err());
    Ok(())
}

#[test]
fn empty_basic_metadata_entries_survive_surface_and_regional_edits() -> Result<()> {
    let base = String::from_utf8(generate(&example())?.0)?;
    let with_empty = base.replace(
        "MultiplayerOnly=1\n",
        "MultiplayerOnly=1\nNextScenario=\nAltNextScenario=\nBrief= ; editor default\n",
    );
    let crlf = with_empty.replace('\n', "\r\n").into_bytes();
    let image = image_with(crlf.clone())?;

    let styled = existing(&image, json!({"surface":{"biome":"badlands","seed":9}}), "surface")?;
    assert_eq!(styled.report["ok"], true);
    assert!(styled.bytes.starts_with(&crlf));
    let old = physical::Source::parse(&crlf)?;
    let new = physical::Source::parse(&styled.bytes)?;
    assert_eq!(old.body("Basic"), new.body("Basic"));

    let patched = existing(
        &image,
        json!({"region":[48,53,13,13],"changes":{"objects":[{"kind":"tree","type":"TREE03","at":[50,54]}]}}),
        "patch",
    )?;
    assert_eq!(patched.report["ok"], true);
    assert_eq!(old.body("Basic"), physical::Source::parse(&patched.bytes)?.body("Basic"));

    // Empty values in non-[Basic] controlled sections, duplicate empty [Basic] keys,
    // and bare lines in [Basic] stay rejected.
    for bad in [
        base.replace("MultiplayerOnly=1\n", "MultiplayerOnly=1\nBareToken\n"),
        base.replace(
            "MultiplayerOnly=1\n",
            "MultiplayerOnly=1\nNextScenario=\nNextScenario=ALL02.MAP\n",
        ),
        base.replace(
            "MultiplayerOnly=1\n",
            "MultiplayerOnly=1\nNextScenario=\nNextScenario=\n",
        ),
        base.replace("Theater=TEMPERATE\n", "Theater=\n"),
        base.replace("0=49036\n", "0=\n"),
        format!("{base}[OreoTerrain]\nEnabled=yes\nBiome=\n"),
    ] {
        assert!(physical::Source::parse(bad.as_bytes()).is_err(), "{bad}");
    }
    Ok(())
}

#[test]
fn surface_respects_full_skirmish_lobby_capacity() -> Result<()> {
    let base = String::from_utf8(generate(&example())?.0)?;
    let options = json!({"surface":{"biome":"meadow"}});
    // A zero waypoint occupies a lobby slot but does not decode to a playable start.
    for slot in ["2=0", "3=49050"] {
        let map = base.replace("1=49074\n", &format!("1=49074\n{slot}\n"));
        assert_ne!(map, base);
        assert!(analyze(map.as_bytes()).is_err());
        assert!(existing(&image_with(map.into_bytes())?, options.clone(), "surface").is_err());
    }
    let unused = base.replace("1=49074\n", "1=49074\n2=-1\n");
    assert_eq!(analyze(unused.as_bytes())?["players"], 2);
    assert_eq!(
        existing(&image_with(unused.into_bytes())?, options, "surface")?.report["players"],
        2
    );
    Ok(())
}
