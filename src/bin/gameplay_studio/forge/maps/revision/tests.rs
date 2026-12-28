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
    let section = b"[OreoTerrain]\r\n Enabled = yes  ; manual\r\nBiome=Tundra\r\nSeed=792\r\nBaseDDS=MyGrass.dds\r\nWeather=Rain\r\n";
    raw.extend_from_slice(section);
    raw.extend_from_slice(b"Relief=0\r\nEcology=91\r\nErosion=83\r\nCraters=52\r\nRetention=-1\r\nWeathering=60\r\nShoreDetail=33\r\nTracks=no\r\nScars=no\r\n");
    let old = image_with(raw.clone())?;
    let off = existing(&old, json!({"surface":null}), "surface")?;
    let expected = String::from_utf8(raw.clone())?.replace("= yes  ; manual", "= no  ; manual");
    assert_eq!(off.bytes, expected.as_bytes());
    let style = &off.report["pausedSurface"];
    assert_eq!(style["seed"], 792);
    assert_eq!(style["layers"]["base"], "MyGrass.dds");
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
