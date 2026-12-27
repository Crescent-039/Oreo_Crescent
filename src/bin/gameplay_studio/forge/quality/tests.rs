use super::*;

#[test]
fn validation_is_bounded_and_fails_closed() {
    let sample =
        serde_json::to_value(Profile::parse(profile::example("sample/breakwater.map")).unwrap())
            .unwrap();
    for ptr in [
        "/benchmarks/0/repeats",
        "/shots/0/frame",
        "/benchmarks/0/seed",
    ] {
        let mut bad = sample.clone();
        *bad.pointer_mut(ptr).unwrap() = json!(0);
        assert!(Profile::parse(bad).is_err());
    }
    let mut p = sample.clone();
    p["network"] = json!({"frames":30,"map":"project/a.map"});
    assert!(Profile::parse(p.clone()).is_err());
    p["requireNetwork"] = json!(true);
    Profile::parse(p.clone()).unwrap();
    p["network"]["host"] = json!("127.0.0.1");
    assert!(Profile::parse(p).is_err());
    for name in [
        "../escape.map",
        "project/../zz.map",
        "game/a.map",
        "project/thing.exe",
    ] {
        assert!(Profile::parse(profile::example(name)).is_err());
    }
    let mut p = sample.clone();
    p["benchmarks"][0]["budgets"]["maxGouMB"] = json!(1700);
    assert!(Profile::parse(p).is_err());
    let mut p = sample.clone();
    p["shots"][0]["regions"][0]["rect"] = json!([4294967295u32, 0, 5, 6]);
    assert!(Profile::parse(p).is_err());
    let mut light = sample.clone();
    light["shots"][0]["regions"][0] =
        json!({"layer":"world","metric":"meanLuma","min":0,"max":255});
    Profile::parse(light.clone()).unwrap();
    light["shots"][0]["regions"][0]["max"] = json!(256);
    assert!(Profile::parse(light).is_err());
    for (low, high) in [(0, 20), (25, 24), (20, 41)] {
        let mut v = sample.clone();
        v["journeys"] = json!([{"id":"launch","map":"project/a.map","frames":40,"outcome":"won",
            "minEndFrame": low,"maxEndFrame":high}]);
        assert!(Profile::parse(v).is_err());
    }
    let mut p = sample;
    p["journeys"] = json!([{"id":"launch","map":"project/a.map","frames":40,"outcome":"left"}]);
    assert!(Profile::parse(p).is_err());
}

#[test]
fn policy_uses_a_separate_editor_identity_and_compare_and_swap() -> Result<()> {
    let mut img = Image::default();
    let policy = profile::example("project/range.map");
    let mut edit = json!({"op":"quality","spec":policy});
    let base = img.revision();
    let runtime = img.capture(content::published);
    img.edit(&edit)?;
    assert_ne!(base, img.revision());
    assert_eq!(runtime, img.capture(content::published));
    assert!(img.edit(&edit).is_err());
    edit["expected"] = json!(sha256_hex(&img.files[POLICY]));
    edit["spec"]["shots"][0]["frame"] = json!(22);
    img.edit(&edit)?;
    assert!(img.edit(&edit).is_err());
    Ok(())
}

#[test]
fn relative_limits_and_navigation_names_are_unambiguous() {
    let mut a = profile::example("project/test.map");
    a["benchmarks"][0]["maxIncreasePercent"] = json!({"maxTickP99Ms":30});
    assert!(Profile::parse(a.clone()).is_err());
    a["benchmarks"][0]["repeats"] = json!(3);
    assert!(Profile::parse(a.clone()).unwrap().needs_baseline());
    a["benchmarks"][0]["maxIncreasePercent"] = json!({"minPictures":30});
    assert!(Profile::parse(a).is_err());
    let mut a = profile::example("project/test.map");
    a["requireSameLogic"] = json!(true);
    assert!(Profile::parse(a.clone()).unwrap().needs_baseline());
    let n = json!({"map":"project/a.map","checks":[{"kind":"move"}]});
    a["navigation"] = json!([n, n]);
    assert!(Profile::parse(a).is_err());
}

#[test]
fn verification_binds_only_the_exercised_external_map() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path().join("Mods/External");
    create_project(&root)?;
    let exe = dir.path().join("Oreo.exe");
    fs::write(&exe, b"offline test stub")?;
    let ws = Workspace::open(&root, Some(&exe), false)?;
    let maps = dir.path().join("Maps");
    fs::create_dir(&maps)?;
    let path = maps.join("route.map");
    let map = ws.map_bytes("sample/breakwater.map")?;
    fs::write(&path, &map)?;
    let mut img = Image::default();
    let spec = json!({"version":1,"plugin":"user.main","map":"game/route.map",
        "actors":{"pilot":{"owner":"human","type":"APOC"}},"frames":2,
        "assertions":[{"frame":2,"actor":"pilot","metric":"health","op":"gt","value":0}]});
    img.put(
        "Scenarios/external.json".into(),
        serde_json::to_vec(&spec)?.into(),
    )?;
    let logic = json!({"kind":"logic","state":"passed","result":{"cases":{"external.json":{"map":sha256_hex(&map)}}}});
    let controls = json!({"kind":"players","state":"passed","result":{"source":{
        "cases":[{"map":"game/route.map","mapDigest":sha256_hex(&map)}]}}});
    fs::write(maps.join("other.map"), b"never used")?;
    for report in [&logic, &controls] {
        records::map_inputs(&ws, &img, std::slice::from_ref(report))?;
    }
    fs::write(&path, [map.as_slice(), b"\n;changed"].concat())?;
    for report in [logic, controls] {
        assert!(records::map_inputs(&ws, &img, &[report]).is_err());
    }
    Ok(())
}

#[test]
fn quality_reference_cannot_be_silently_omitted_or_replaced() -> Result<()> {
    let mut spec = profile::example("project/map.map");
    let key = "a".repeat(64);
    let other = "b".repeat(64);
    assert_eq!(
        select_baseline(&Profile::parse(spec.clone())?, Some(&key))?,
        Some(key.clone())
    );
    spec["baseline"] = json!(key);
    let pinned = Profile::parse(spec)?;
    assert_eq!(select_baseline(&pinned, None)?, Some(key.clone()));
    assert_eq!(select_baseline(&pinned, Some(&key))?, Some(key.clone()));
    assert!(select_baseline(&pinned, Some(&other)).is_err());
    Ok(())
}

#[test]
fn blind_survey_is_observational_and_cannot_choose_the_solution() {
    let map = "project/test.map";
    let mut plan = profile::example(map);
    let original = Profile::parse(plan.clone()).unwrap();
    assert!(
        serde_json::to_value(&original)
            .unwrap()
            .get("blindSurveys")
            .is_none()
    );
    plan["blindSurveys"] = json!({(map):{"frames":1860,"start":12,"interval":50,
        "markers":["送达"],"focus":["CARGO"],"destination":[8,8,9,9]}});
    let survey = Profile::parse(plan.clone()).unwrap();
    assert_eq!(survey.blind_surveys[map]["markers"][0], "送达");
    for (key, v) in [
        ("policy", json!("rush")),
        ("inputs", json!([])),
        ("commands", json!([])),
        ("id", json!("bypass")),
        ("seed", json!(2147483648u32)),
        ("marker", json!("misspelled")),
        ("interval", json!(5)),
        ("destination", json!([10, 11, 0, 0])),
        ("focus", json!(["a/b"])),
        ("markers", json!([" "])),
    ] {
        let mut bad = plan.clone();
        bad["blindSurveys"][map][key] = v;
        assert!(Profile::parse(bad).is_err(), "unexpectedly accepted {key}");
    }
}
