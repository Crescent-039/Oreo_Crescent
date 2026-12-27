use super::*;
fn sample() -> Image {
    let mut image = Image::default();
    image.roles.insert(
        "lab".to_owned(),
        BTreeMap::from([
            ("layout".into(), "Plugins/Arc/ui.json".into()),
            ("data".into(), "Plugins/Arc/game.json".into()),
        ]),
    );
    image
        .write_json(
            "Plugins/Arc/ui.json".into(),
            &json!([
                {"id":"panel","kind":"panel","w":200,"h":32},
                {"id":"zap","kind":"button","w":90,"h":22,"command":"arc","hotkey":"z"}
            ]),
        )
        .unwrap();
    image.write_json("Plugins/Arc/game.json".into(),&json!({
        "abilities":{"Arc":{"command":"arc","effects":["Spark"]}},
        "effects":{"Spark":{"warhead":"Blast","kind":"damage","value":56}},
        "archetypes":{"Runner":{"type":"Tank"}},
        "behaviors":{"Tree":{"root":"cast","nodes":[{"id":"cast","kind":"cast","name":"Arc"}]}},
        "tags":["Jam"]
    })).unwrap();
    image
}
fn ini(text: &[u8]) -> Image {
    let mut image = Image::default();
    image
        .put("rulesmd.ini".into(), text.to_vec().into())
        .unwrap();
    image
}

#[test]
fn named_edits_follow_identity_after_insertions() {
    let mut image = sample();
    image.edit(&json!({"op":"create","target":"lab/@layout/new","before":"zap","value":{"id":"new","w":12,"h":12}})).unwrap();
    image
        .edit(&json!({"op":"set","target":"lab/@layout/zap","path":"/w","expected":90,"value":91}))
        .unwrap();
    image.edit(&json!({"op":"create","target":"lab/behaviors/Tree/nodes/ready","before":"cast","value":{"id":"ready","kind":"canCast","name":"Arc"}})).unwrap();
    image.edit(&json!({"op":"set","target":"lab/behaviors/Tree/nodes/cast","path":"/name","value":"Bolt","expected":"Arc"})).unwrap();
    let widgets = image.json("lab", "layout").unwrap();
    assert_eq!(widgets[2]["id"], "zap");
    assert_eq!(widgets[2]["w"], 91);
    assert_eq!(widgets[1]["w"], 12);
    let data = image.json("lab", "data").unwrap();
    assert_eq!(data["behaviors"]["Tree"]["nodes"][0]["name"], "Arc");
    assert_eq!(data["behaviors"]["Tree"]["nodes"][1]["name"], "Bolt");
    let revision = image.revision();
    for edit in [
        json!({"op":"create","target":"lab/@layout/zap","value":{"id":"zap"}}),
        json!({"op":"set","target":"lab/@layout/zap","path":"/id","value":"impostor"}),
        json!({"op":"set","target":"lab/@layout/zap","path":"/w","value":55,"expected":90}),
        json!({"op":"create","target":"lab/@layout/nope","after":"unknown","value":{"id":"nope"}}),
        json!({"op":"remove","target":"lab/@layout/zap","expected":42}),
    ] {
        assert!(image.edit(&edit).is_err(), "{edit}");
        assert_eq!(image.revision(), revision);
    }
    image
        .edit(&json!({"op":"remove","target":"lab/@layout/new","expected":widgets[1]}))
        .unwrap();
    image
        .edit(&json!({"op":"create","target":"lab/tags/Hot","before":"Jam","value":true}))
        .unwrap();
    image
        .edit(&json!({"op":"remove","target":"lab/tags/Jam","expected":true}))
        .unwrap();
    assert_eq!(image.json("lab", "data").unwrap()["tags"], json!(["Hot"]));
    assert_eq!(image.json("lab", "layout").unwrap()[1]["id"], "zap");
}

#[test]
fn physical_ini_patch_changes_only_targeted_bytes() {
    let original =
        b";\xff\r\n[Tank]\r\n   Strength \t=  120 \t;hp\r\nTurret=no\n[Gun]\r\nDamage=56\r\n";
    let mut image = ini(original);
    image.edit(&json!({"op":"set","target":"rulesmd.ini/Tank","path":"/Strength","expected":120,"value":900})).unwrap();
    image
        .edit(&json!({"op":"create","target":"rulesmd.ini/Tank","path":"/Primary","value":"Gun"}))
        .unwrap();
    image.edit(&json!({"op":"set","target":"rulesmd.ini/Tank","path":"/Turret","expected":false,"value":true})).unwrap();
    let bytes=b";\xff\r\n[Tank]\r\n   Strength \t=  900 \t;hp\r\nTurret=yes\nPrimary=Gun\r\n[Gun]\r\nDamage=56\r\n";
    assert_eq!(&*image.files["rulesmd.ini"], bytes);
    let section = json!({"Damage":-12,"Range":5.5,"Warhead":"Blast"});
    image
        .edit(&json!({"op":"create","target":"rulesmd.ini/Rail","value":section}))
        .unwrap();
    let graph = Graph::new(&image).unwrap();
    assert_eq!(graph.definitions["rulesmd.ini/Rail"], section);
    image
        .edit(&json!({"op":"remove","target":"rulesmd.ini/Rail","expected":section}))
        .unwrap();
    assert_eq!(&*image.files["rulesmd.ini"], bytes);
    image
        .edit(&json!({"op":"remove","target":"rulesmd.ini/Gun","path":"/Damage","expected":56}))
        .unwrap();
    assert!(!image.text("rulesmd.ini").is_ok()); // Original ANSI bytes survive.
    assert!((*image.files["rulesmd.ini"]).ends_with(b"[Gun]\r\n"));
}

#[test]
fn ambiguous_ini_edits_fail_without_side_effects() {
    for raw in [
        "[Tank]\nStrength=1\nStrength=2\n",
        "[Tank]\nStrength=1\nsTrEnGth=2\n",
        "[Tank]\nStrength=1\n[Tank]\nStrength=2\n",
        "[Tank]\nStrength=1\n[tAnk]\nStrength=2\n",
        "[Tank]\nStrength=1",
        "[Tank]\nStrength=1\r0\n",
        "[Tank]\nStrength=1\0\n",
    ] {
        let mut image = ini(raw.as_bytes());
        let rev = image.revision();
        assert!(
            image
                .edit(&json!({"op":"set","target":"rulesmd.ini/Tank","path":"/Strength","value":5}))
                .is_err()
        );
        assert_eq!(image.revision(), rev);
        assert!(!Graph::new(&image).unwrap().ini.warnings.is_empty());
    }
    let mut image = ini(b"[Tank]\nStrength=1\n");
    let rev = image.revision();
    for edit in [
        json!({"op":"create","target":"rulesmd.ini/Tank","path":"/strength","value":"12"}),
        json!({"op":"set","target":"rulesmd.ini/Tank","path":"/Strength","value":1.2}),
        json!({"op":"set","target":"rulesmd.ini/Tank","path":"/Strength","value":"2"}),
        json!({"op":"set","target":"rulesmd.ini/Tank","path":"/Strength","expected":2,"value":3}),
        json!({"op":"create","target":"rulesmd.ini/Tank","path":"/Primary","value":"x\n[New]"}),
        json!({"op":"create","target":"rulesmd.ini/Tank","path":"/Primary","value":"x;y"}),
        json!({"op":"create","target":"rulesmd.ini/Tank","path":"/Primary","value":"x".repeat(560)}),
        json!({"op":"remove","target":"rulesmd.ini/Tank"}),
        json!({"op":"create","target":"rulesmd.ini/../bad","value":{"X":"x"}}),
    ] {
        assert!(image.edit(&edit).is_err(), "{edit}");
        assert_eq!(image.revision(), rev);
    }
}

#[test]
fn dependency_changes_reach_hud_hotkeys_maps_and_immutable_cases() {
    let mut image = sample();
    let original = image.acceptance();
    image.edit(&json!({"op":"ini","name":"rulesmd.ini","text":"[Tank]\nPrimary=Gun\nImage=Hull\n[Gun]\nWarhead=Blast\n[Blast]\nCellSpread=2\n"})).unwrap();
    image
        .edit(&json!({"op":"ini","name":"artmd.ini","text":"[Hull]\nVoxel=yes\n"}))
        .unwrap();
    image.import("lab", "hull.vxl", vec![7, 8], None).unwrap();
    image
        .write_json(
            "Scenarios/probe.json".into(),
            &json!({"plugin":"lab","actions":[{"op":"cast","name":"Arc"}]}),
        )
        .unwrap();
    image.write_json("Acceptance/arc.json".into(),&json!({"plugin":"lab","targets":["lab/@layout/zap","lab/abilities/Arc"],"map":"project/a.map"})).unwrap();
    image.edit(&json!({"op":"flow","spec":{"plugin":"lab","stages":[{"id":"begin","map":"project/a.map"}]}})).unwrap();
    assert!(image.edit(&json!({"op":"flow","spec":{}})).is_err());
    assert_ne!(image.acceptance(), original);
    assert!(!content::published("Acceptance/arc.json"));
    assert!(content::published("flow.json"));
    let graph = Graph::new(&image).unwrap();
    let mut next = image.clone();
    next.edit(&json!({"op":"set","target":"rulesmd.ini/Blast","path":"/CellSpread","value":3}))
        .unwrap();
    let diff = graph.changes(&Graph::new(&next).unwrap());
    for target in [
        "rulesmd.ini/Tank",
        "rulesmd.ini/Gun",
        "lab/abilities/Arc",
        "lab/behaviors/Tree/nodes/cast",
        "lab/commands/arc",
        "@hotkey/Z",
        "lab/@layout/zap",
        "Scenarios/probe.json",
        "Acceptance/arc.json",
    ] {
        assert!(
            diff["affected"]
                .as_array()
                .unwrap()
                .contains(&json!(target)),
            "missing {target}: {diff}"
        );
    }
    assert_eq!(diff["acceptance"], json!(["Acceptance/arc.json"]));
    let map = graph.inspect(&json!({"target":"Maps/a.map"})).unwrap();
    assert_eq!(map["impact"]["stages"], json!(["flow.json/begin"]));
    let asset = graph.inspect(&json!({"target":"hull.vxl"})).unwrap();
    assert!(
        asset["impact"]["affected"]
            .as_array()
            .unwrap()
            .contains(&json!("rulesmd.ini/Tank"))
    );
    assert_eq!(
        graph.inspect(&json!({"target":"lab/$layout/zap"})).unwrap()["value"]["command"],
        "arc"
    );
}

#[test]
fn ini_removal_requires_lossless_values_and_counts_spaces_in_lines() {
    let mut image = ini(b"[Tank]\nDisplay=\xfe\nStrength=5\n");
    let old = image.revision();
    assert!(image.edit(&json!({"op":"remove","target":"rulesmd.ini/Tank","expected":{"Display":"\u{fffd}","Strength":5}})).is_err());
    assert_eq!(old, image.revision());
    image
        .edit(&json!({"op":"set","target":"rulesmd.ini/Tank","path":"/Strength","value":6}))
        .unwrap();
    assert_eq!(
        image.files["rulesmd.ini"].as_ref(),
        b"[Tank]\nDisplay=\xfe\nStrength=6\n"
    );
    let long = format!("[Tank]\r\nStrength=1{}\r\n", " ".repeat(501));
    let mut image = ini(long.as_bytes());
    let old = image.revision();
    assert!(
        image
            .edit(&json!({"op":"set","target":"rulesmd.ini/Tank","path":"/Strength","value":15}))
            .is_err()
    );
    assert_eq!(old, image.revision());
}

#[test]
fn per_stage_impact_follows_implicit_edges_and_explicit_branch_points() {
    let mut image = sample();
    image.edit(&json!({"op":"flow","spec":{
        "plugin":"lab",
        "stages":[{"id":"intro"},{"id":"lane"},{"id":"beach","requires":[]},{"id":"end","requires":["lane"]}],
        "items":[{"id":"shield","requires":["lane"]},{"id":"coil","needs":["shield"]}],
        "difficulties":[{"id":"hard","stats":{"wave":7}}]
    }})).unwrap();
    let graph = Graph::new(&image).unwrap();
    let intro = graph.inspect(&json!({"target":"flow.json/intro"})).unwrap();
    assert_eq!(
        intro["impact"]["stages"],
        json!(["flow.json/end", "flow.json/intro", "flow.json/lane"])
    );
    assert_eq!(
        intro["impact"]["items"],
        json!(["flow.json/items/coil", "flow.json/items/shield"])
    );
    image.edit(&json!({"op":"create","target":"flow.json/extra","before":"lane","value":{"id":"extra"}})).unwrap();
    image
        .edit(&json!({"op":"create","target":"flow.json/items/shield","path":"/cost","value":22}))
        .unwrap();
    image.edit(&json!({"op":"set","target":"flow.json/difficulties/hard","path":"/stats/wave","expected":7,"value":8})).unwrap();
    let next = Graph::new(&image).unwrap();
    // 'lane' itself was byte-identical but now requires a different level.
    let diff = graph.changes(&next);
    assert!(
        diff["changed"]
            .as_array()
            .unwrap()
            .contains(&json!("flow.json/lane"))
    );
    assert_eq!(diff["difficulties"], json!(["flow.json/difficulties/hard"]));
    assert_eq!(next.definitions["flow.json/items/shield"]["cost"], 22);
    assert_eq!(
        next.definitions["flow.json/difficulties/hard"]["stats"]["wave"],
        8
    );
}

#[test]
fn acceptance_inputs_observe_widgets_even_without_a_matching_explicit_target() {
    let mut image = sample();
    image
        .write_json(
            "Acceptance/arc.json".into(),
            &json!({
                "plugin":"lab","targets":["lab/abilities/Arc"],
                "inputs":[{"widget":"zap","key":"z","command":"missing"}]
            }),
        )
        .unwrap();
    let graph = Graph::new(&image).unwrap();
    let report = graph
        .inspect(&json!({"target":"Acceptance/arc.json"}))
        .unwrap();
    let uses = report["uses"].as_array().unwrap();
    assert!(
        uses.iter()
            .any(|u| u["object"] == "lab/@layout/zap" && u["paths"] == json!(["/inputs/0/widget"]))
    );
    assert!(uses.iter().any(|u| u["object"] == "@hotkey/Z"));
    assert!(
        uses.iter()
            .any(|u| u["object"] == "lab/commands/missing" && u["indexed"] == false)
    );
}

#[test]
fn errors_retain_field_and_conflict_code() {
    let mut image = sample();
    let bad = json!({"op":"set","target":"lab/@layout/zap","path":"/w","value":200,"expected":1});
    let e = image
        .edit(&bad)
        .with_context(|| site(Some(4), &bad))
        .unwrap_err();
    let issue = failure(&e).unwrap();
    assert_eq!(issue["index"], 4);
    assert_eq!(issue["path"], "/w");
    assert!(e.chain().any(|c| c.to_string().starts_with("conflict:")));
    assert!(failure(&anyhow!("ordinary error")).is_none());
}
