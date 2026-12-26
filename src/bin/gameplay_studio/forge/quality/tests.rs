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
