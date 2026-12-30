use super::*;
use profile::{Outcome, Profile, ResultData};

fn spec() -> Value {
    json!({"schema":1,"id":"campaign","title":"Campaign","plugin":"user.main",
        "difficulties":[{"id":"normal","title":"Training"},{"id":"hard","title":"Hard","stats":{"force":-1}}],
        "stages":[
         {"id":"intro","title":"First","map":"sample/breakwater.map","objective":"A","tutorial":true,"reward":5},
         {"id":"end","title":"Next","map":"sample/breakwater.map","objective":"B","reward":7,"stats":{"force":2}}],
        "items":[
         {"kind":"upgrade","id":"aim","title":"Aim","cost":2,"requires":["intro"],"stats":{"force":2}},
         {"kind":"gear","id":"a","title":"A","cost":1,"needs":["aim"],"stats":{"force":3}},
         {"kind":"gear","id":"b","title":"B","cost":2,"stats":{"force":4}}]})
}
fn setup() -> (tempfile::TempDir, Workspace) {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join("Mods").join("Campaign");
    create_project(&root).unwrap();
    fs::write(root.join("flow.json"), serde_json::to_vec(&spec()).unwrap()).unwrap();
    let ws = Workspace::open(&root, None, false).unwrap();
    (d, ws)
}
fn receipt(outcome: Outcome) -> ResultData {
    ResultData {
        outcome,
        story: vec![],
        frames: 30,
        reason: String::new(),
    }
}
fn campaign() -> Campaign {
    Campaign::read(&serde_json::to_vec(&spec()).unwrap()).unwrap()
}

#[test]
fn gameplay_studio_resolution_crosses_only_the_desktop_worker_boundary() -> Result<()> {
    let (_d, ws) = setup();
    let original = run(&ws, "status", &json!({}))?;
    let mut input = json!({"version":original["version"],"slot":"default"});
    let fallback: WorkerInput = serde_json::from_value(input.clone())?;
    assert_eq!(fallback.size.pixels(), [1920, 1080]);
    for size in LaunchSize::CHOICES {
        input["size"] = json!(size.pixels());
        let request: WorkerInput = serde_json::from_value(input.clone())?;
        assert_eq!(serde_json::to_value(&request)?, input);
        assert!(
            run(&ws, "play", &input)
                .unwrap_err()
                .to_string()
                .contains("unknown argument size")
        );
    }
    input["mode"] = json!("exclusive");
    let request: WorkerInput = serde_json::from_value(input.clone())?;
    assert_eq!(request.mode, LaunchMode::Exclusive);
    assert_eq!(serde_json::to_value(&request)?, input);
    input["mode"] = json!("arbitrary");
    assert!(serde_json::from_value::<WorkerInput>(input.clone()).is_err());
    input.as_object_mut().unwrap().remove("mode");
    for bad in [
        json!([0, 0]),
        json!([8000, 9000]),
        json!("1920x1080"),
        Value::Null,
    ] {
        input["size"] = bad;
        assert!(serde_json::from_value::<WorkerInput>(input.clone()).is_err());
    }
    assert_eq!(run(&ws, "status", &json!({}))?, original);
    Ok(())
}

#[test]
fn gameplay_studio_flow_rejects_invalid_dependencies_paths_and_sources() {
    let (_d, ws) = setup();
    let mut image = content::Image::read(&ws).unwrap();
    validate(&image).unwrap();
    for (pointer, v) in [
        ("/plugin", json!("missing")),
        ("/stages/0/requires", json!(["end"])),
        ("/items/1/needs", json!(["a"])),
        ("/items/2/id", json!("a")),
        ("/stages/1/id", json!("intro")),
        ("/difficulties/1/stats", json!({"overflow":2_000_000})),
        ("/stages/0/map", json!("project/missing.map")),
        ("/stages/0/map", json!("project/../test.map")),
        ("/stages/0/map", json!("game/data.map")),
        ("/id", json!("../../attack")),
        ("/won", json!(true)),
    ] {
        let mut value = spec();
        let (path, key) = pointer.rsplit_once('/').unwrap();
        value.pointer_mut(path).unwrap()[key] = v;
        image.write_json("flow.json".into(), &value).unwrap();
        assert!(validate(&image).is_err(), "{pointer}");
    }
    image.write_json("flow.json".into(), &spec()).unwrap();
    image
        .write_json(
            "Plugins/Main/game.json".into(),
            &json!({"flow":{"won":true}}),
        )
        .unwrap();
    assert!(validate(&image).is_err());
    for bad in ["", "../x", "\\\\bad", "a:b", "UPPER"] {
        assert!(run(&ws, "status", &json!({"slot":bad})).is_err());
    }
    assert!(
        run(
            &ws,
            "change",
            &json!({"action":"settle","version":"0","reward":500})
        )
        .is_err()
    );
    assert!(run(&ws, "play", &json!({"version":"0","map":"project/map.map"})).is_err());
}

#[test]
fn gameplay_studio_flow_uses_ticket_and_exactly_one_ledger_entry_per_stage() {
    let c = campaign();
    let mut a = Profile::new(&c, "test");
    assert!(c.story.variables.is_empty());
    assert_eq!(a.context(&c).unwrap()["replay"], false);
    assert!(
        a.change(&c, &json!({"action":"select","id":"end"}))
            .is_err()
    );
    assert!(a.change(&c, &json!({"action":"buy","id":"b"})).is_err());
    let first = a.begin("snapshot").unwrap();
    assert!(a.begin("again").is_err());
    assert!(
        a.change(&c, &json!({"action":"difficulty","id":"hard"}))
            .is_err()
    );
    assert!(a.finish(&c, "wrong", receipt(Outcome::Won)).is_err());
    a.finish(&c, &first, receipt(Outcome::Lost)).unwrap();
    let lost = a.response(&c, "snapshot", true).unwrap();
    assert_eq!(lost["canRetry"], true);
    assert_eq!(lost["credits"], 0);
    assert!(a.finish(&c, &first, receipt(Outcome::Won)).is_err());
    a.change(&c, &json!({"action":"retry"})).unwrap();
    for first_clear in [true, false] {
        let ticket = a.begin("snapshot").unwrap();
        // Retrying a loss is a first attempt at clearing the stage. Only
        // selecting an already completed stage counts as replaying it.
        let context = a.context(&c).unwrap();
        assert_eq!(context["replay"], !first_clear);
        assert!(context.get("story").is_none());
        a.finish(&c, &ticket, receipt(Outcome::Won)).unwrap();
        let view = a.response(&c, "snapshot", true).unwrap();
        assert_eq!(view["credits"], 5);
        assert_eq!(view["last"]["firstClear"], first_clear);
        assert_eq!(view["last"]["reward"], if first_clear { 5 } else { 0 });
        assert_eq!(view["next"], "end");
    }
    assert!(a.change(&c, &json!({"action":"buy","id":"a"})).is_err());
    for id in ["aim", "a", "b"] {
        a.change(&c, &json!({"action":"buy","id":id})).unwrap();
        assert!(a.change(&c, &json!({"action":"buy","id":id})).is_err());
    }
    assert!(a.change(&c, &json!({"action":"equip","id":"aim"})).is_err());
    a.change(&c, &json!({"action":"next"})).unwrap();
    assert_eq!(a.context(&c).unwrap()["replay"], false);
    a.change(&c, &json!({"action":"difficulty","id":"hard"}))
        .unwrap();
    for (gear, force) in [("a", 6), ("b", 7)] {
        a.change(&c, &json!({"action":"equip","id":gear})).unwrap();
        let data = a.context(&c).unwrap();
        assert_eq!(data["equipped"], gear);
        assert_eq!(data["stats"]["force"], force);
        assert_eq!(data["credits"], 0);
    }
    a.change(&c, &json!({"action":"unequip"})).unwrap();
    assert!(a.context(&c).unwrap().get("equipped").is_none());
    let last = a.begin("snapshot").unwrap();
    a.finish(&c, &last, receipt(Outcome::Won)).unwrap();
    let view = a.response(&c, "snapshot", true).unwrap();
    assert_eq!(view["screen"], "complete");
    assert_eq!(view["credits"], 7);
    assert_eq!(view["canAdvance"], false);
}

#[test]
fn gameplay_studio_flow_locks_restarts_and_prevents_stale_decisions() {
    let (_d, ws) = setup();
    let initial = content::Image::read(&ws).unwrap().revision();
    let menu = run(&ws, "status", &json!({})).unwrap();
    assert_eq!(menu["screen"], "menu");
    assert!(!transaction::home(&ws).unwrap().join("Flows").exists());
    let advance = json!({"version":menu["version"],"action":"continue"});
    let brief = run(&ws, "change", &advance).unwrap();
    assert_eq!(brief["screen"], "tutorial");
    assert_eq!(
        run(&ws, "status", &json!({"slot":"demo2"})).unwrap()["slot"],
        "demo2"
    );
    assert!(
        !transaction::home(&ws)
            .unwrap()
            .join("Flows/flow-campaign-v1/slot-demo2")
            .exists()
    );
    assert!(run(&ws, "change", &advance).is_err());
    let other = Workspace::open(&ws.root, None, false).unwrap();
    assert_eq!(run(&other, "status", &json!({})).unwrap(), brief);
    assert_eq!(
        run(&other, "status", &json!({"slot":"other"})).unwrap()["screen"],
        "menu"
    );
    {
        let mut session = Session::open(&ws, &brief).unwrap();
        session.slot.profile.begin(&initial).unwrap();
        session
            .slot
            .persist(&session.campaign, &session.name)
            .unwrap();
        assert!(Session::open(&other, &brief).is_err());
        assert_eq!(run(&other, "status", &json!({})).unwrap()["running"], true);
    }
    let recovered = run(&other, "status", &json!({})).unwrap();
    assert_eq!(recovered["running"], false);
    assert_eq!(recovered["last"]["outcome"], "interrupted");
    assert_eq!(recovered["credits"], 0);
    assert_eq!(run(&other, "status", &json!({})).unwrap(), recovered);
    assert_eq!(content::Image::read(&other).unwrap().revision(), initial);
    fs::write(other.root.join("mod.ini"), "[Mod]\nName=Changed\n").unwrap();
    assert!(
        run(
            &other,
            "change",
            &json!({"version":recovered["version"],"action":"retry"})
        )
        .is_err()
    );
}

#[test]
fn gameplay_studio_flow_interrupted_slot_can_be_archived_and_restored() -> Result<()> {
    let (_d, ws) = setup();
    let initial = content::Image::read(&ws)?.revision();
    let menu = run(&ws, "status", &json!({}))?;
    let brief = run(
        &ws,
        "change",
        &json!({"version":menu["version"],"action":"continue"}),
    )?;
    {
        let mut session = Session::open(&ws, &brief)?;
        session.slot.profile.begin(&initial)?;
        session.slot.persist(&session.campaign, &session.name)?;
        // Release the lease without settling the mission.
    }
    let dir = transaction::home(&ws)?.join("Flows/flow-campaign-v1/slot-default");
    let original = fs::read(dir.join("progress.json"))?;
    let interrupted = run(&ws, "status", &json!({}))?;
    assert_eq!(interrupted["last"]["outcome"], "interrupted");
    {
        let mut session = Session::open(&ws, &interrupted)?;
        session.slot.archive(&session.campaign, &session.name, false)?;
    }
    let reset = run(&ws, "status", &json!({}))?;
    assert_eq!(reset["screen"], "menu");
    assert!(Slot::has_archive(&ws, &campaign(), "default")?);
    let historical = dir.join(format!("History/{}.json", sha256_hex(&original)));
    assert_eq!(fs::read(historical)?, original);
    {
        let mut session = Session::open(&ws, &reset)?;
        session.slot.archive(&session.campaign, &session.name, true)?;
    }
    let restored = run(&ws, "status", &json!({}))?;
    assert_eq!(restored["last"]["outcome"], "interrupted");
    assert_eq!(restored["running"], false);
    assert_eq!(restored["credits"], 0);
    Ok(())
}

#[test]
fn gameplay_studio_flow_default_projects_have_no_campaign() {
    let (_d, ws) = setup();
    fs::remove_file(ws.root.join("flow.json")).unwrap();
    assert_eq!(run(&ws, "status", &json!({})).unwrap()["available"], false);
    validate(&content::Image::read(&ws).unwrap()).unwrap();
}

#[test]
fn gameplay_studio_flow_branches_menu_and_stable_purchase_history() {
    let mut spec = spec();
    spec["menu"] = json!({"start":"前往","tutorial":"教学","replay":"重温","retry":"再来"});
    spec["stages"][1]["requires"] = json!([]);
    spec["stages"].as_array_mut().unwrap().push(json!({
        "id":"final3", "title":"Final", "map":"sample/breakwater.map",
        "objective":"C", "requires":["intro","end"]
    }));
    let parse = |v: &Value| Campaign::read(&serde_json::to_vec(v).unwrap()).unwrap();
    let c = parse(&spec);
    let mut p = Profile::new(&c, "test2");
    let labels = |p: &Profile| p.response(&c, "rev", true).unwrap()["playLabel"].clone();
    assert_eq!(labels(&p), "教学");
    p.change(&c, &json!({"action":"select","id":"end"}))
        .unwrap();
    assert_eq!(labels(&p), "前往");
    let ticket = p.begin("rev").unwrap();
    p.finish(&c, &ticket, receipt(Outcome::Lost)).unwrap();
    assert_eq!(labels(&p), "再来");
    let ticket = p.begin("rev").unwrap();
    p.finish(&c, &ticket, receipt(Outcome::Won)).unwrap();
    assert_eq!(labels(&p), "重温");
    assert!(
        p.change(&c, &json!({"action":"select","id":"final3"}))
            .is_err()
    );
    p.change(&c, &json!({"action":"next"})).unwrap();
    assert_eq!(p.stage, "intro");
    let ticket = p.begin("rev").unwrap();
    p.finish(&c, &ticket, receipt(Outcome::Won)).unwrap();
    p.change(&c, &json!({"action":"buy","id":"aim"})).unwrap();
    p.change(&c, &json!({"action":"next"})).unwrap();
    assert_eq!(p.stage, "final3");
    spec["stages"][0]["reward"] = json!(99);
    spec["items"][0]["cost"] = json!(50);
    let tweaked = parse(&spec);
    p.validate(&tweaked, "test2").unwrap();
    assert_eq!(p.response(&tweaked, "rev2", true).unwrap()["credits"], 10);
    spec["season"] = json!(2);
    assert!(p.validate(&parse(&spec), "test2").is_err());
}

#[test]
fn gameplay_studio_flow_no_commands_or_direct_results_in_player_input() {
    let (_d, mut ws) = setup();
    // A malformed script must be rejected before resolving the game path.
    ws.game = Some(ws.root.join("unavailable.exe"));
    let before = run(&ws, "status", &json!({})).unwrap();
    for inputs in [
        json!([{"frame":5,"op":"eval","script":"Mode.finish(1)"}]),
        json!([{"frame":5,"op":"click","widget":"a","result":"won"}]),
        Value::Null,
    ] {
        let result = run(
            &ws,
            "play",
            &json!({"version":before["version"],"frames":60,"inputs":inputs}),
        );
        assert!(result.is_err());
        assert_eq!(run(&ws, "status", &json!({})).unwrap(), before);
    }
}

#[test]
fn gameplay_studio_menu_lists_slot_outcomes_without_adopting_the_ui_preference() {
    let (_dir, ws) = setup();
    let fresh = run(&ws, "slots", &json!({})).unwrap();
    assert_eq!(fresh["slots"].as_array().unwrap().len(), 3);
    assert!(
        fresh["slots"]
            .as_array()
            .unwrap()
            .iter()
            .all(|v| v["empty"] == true)
    );
    let campaign = campaign();
    let mut other = Slot::open(&ws, &campaign, "second").unwrap();
    let ticket = other.profile.begin(&"5".repeat(64)).unwrap();
    other
        .profile
        .finish(&campaign, &ticket, receipt(Outcome::Won))
        .unwrap();
    other.persist(&campaign, "second").unwrap();
    drop(other);
    remember_slot(&ws, "second").unwrap();
    assert_eq!(saved_slot(&ws).as_deref(), Some("second"));
    assert!(remember_slot(&ws, "../other").is_err());
    assert_eq!(run(&ws, "status", &json!({})).unwrap()["slot"], "default");
    let mut third = Slot::open(&ws, &campaign, "third").unwrap();
    third.persist(&campaign, "third").unwrap();
    drop(third);
    let file = transaction::home(&ws)
        .unwrap()
        .join("Flows/flow-campaign-v1/slot-third/progress.json");
    fs::write(&file, b"unfinished").unwrap();
    let rows = run(&ws, "slots", &json!({})).unwrap();
    assert_eq!(rows["slots"][0]["empty"], true);
    assert_eq!(rows["slots"][1]["credits"], 5);
    assert_eq!(rows["slots"][1]["cleared"], 1);
    assert!(rows["slots"][2]["error"].is_string());
    assert_eq!(fs::read(&file).unwrap(), b"unfinished");
}

fn branching() -> Value {
    let mut s = spec();
    s["story"] = json!({"variables":{
        "doctorSaved":{"title":"林医生获救","default":false},
        "trucks":{"title":"抵达车队","default":0,"min":0,"max":3}},
        "endings":[{"id":"safe","title":"归航","when":[{"key":"doctorSaved","value":true}]},
                   {"id":"lost","title":"长夜"}]});
    s["stages"][1]["when"] = json!([{"key":"trucks","op":"ge","value":2}]);
    s["stages"][1]["finale"] = json!(true);
    s["stages"][1]["hidden"] = json!(true);
    let mut branch = s["stages"][1].clone();
    branch["id"] = json!("secret");
    branch["requires"] = json!(["intro"]);
    branch["when"][0]["op"] = json!("lt");
    s["stages"].as_array_mut().unwrap().push(branch);
    s
}

#[test]
fn gameplay_studio_flow_story_is_typed_scoped_and_fail_closed() -> Result<()> {
    let c = Campaign::read(&serde_json::to_vec(&branching())?)?;
    let read = |v: &Value| c.story.reported("user.main", v);
    let valid =
        json!({"user.main:story.doctorSaved":1,"user.main:story.trucks":3,"other:story.trucks":9});
    assert_eq!(read(&valid)?, vec![1, 3]);
    for (key, v) in [
        ("trucks", json!(4)),
        ("trucks", json!(true)),
        ("trucks", json!(-1)),
        ("doctorSaved", json!(2)),
        ("unknown", json!(0)),
        ("trucks", Value::Null),
    ] {
        let mut bad = valid.clone();
        bad[format!("user.main:story.{key}")] = v;
        assert!(read(&bad).is_err());
    }
    assert!(read(&json!({"other:story.doctorSaved":1,"user.main:story.trucks":3})).is_err());
    for (key, v) in [
        ("key", json!("missing")),
        ("value", json!(true)),
        ("op", json!("run")),
    ] {
        let mut bad = branching();
        bad["stages"][1]["when"][0][key] = v;
        assert!(Campaign::read(&serde_json::to_vec(&bad)?).is_err());
    }
    Ok(())
}

#[test]
fn gameplay_studio_flow_story_survives_retry_reopen_and_alternate_replay() -> Result<()> {
    let c = Campaign::read(&serde_json::to_vec(&branching())?)?;
    for (count, doctor, selected, ending) in [(3, 1, "end", "safe"), (1, 0, "secret", "lost")] {
        let mut a = Profile::new(&c, "story");
        assert_eq!(
            a.response(&c, "r", true)?["stages"]
                .as_array()
                .unwrap()
                .len(),
            1
        );
        for outcome in [
            Outcome::Lost,
            Outcome::Draw,
            Outcome::Quit,
            Outcome::Failed,
            Outcome::Interrupted,
        ] {
            let t = a.begin("r")?;
            a.finish(
                &c,
                &t,
                ResultData {
                    story: vec![1, 3],
                    ..receipt(outcome)
                },
            )?;
            assert_eq!(
                a.context(&c)?["story"],
                json!({"doctorSaved":false,"trucks":0})
            );
        }
        let settle = |a: &mut Profile, row: Vec<i32>| -> Result<()> {
            let ticket = a.begin("r")?;
            a.finish(
                &c,
                &ticket,
                ResultData {
                    story: row,
                    ..receipt(Outcome::Won)
                },
            )?;
            a.validate(&c, "story")
        };
        settle(&mut a, vec![doctor, count])?;
        let mut a: Profile = serde_json::from_slice(&serde_json::to_vec(&a)?)?;
        a.validate(&c, "story")?;
        assert_eq!(a.context(&c)?["story"]["trucks"], 0);
        assert_eq!(a.context(&c)?["replay"], true);
        settle(&mut a, vec![1 - doctor, 0])?;
        let v = a.response(&c, "r", true)?;
        assert_eq!(v["credits"], 5);
        assert_eq!(v["next"], selected);
        assert_eq!(v["story"]["trucks"], count);
        assert_eq!(v["stages"].as_array().unwrap().len(), 2);
        a.change(&c, &json!({"action":"next"}))?;
        assert_eq!(a.context(&c)?["story"]["trucks"], count);
        settle(&mut a, vec![doctor, 0])?;
        assert_eq!(a.response(&c, "r", true)?["ending"]["id"], ending);
        assert_eq!(a.response(&c, "r", true)?["canAdvance"], false);
        a.change(&c, &json!({"action":"select","id":"intro"}))?;
        settle(&mut a, vec![1 - doctor, 3])?;
        assert_eq!(a.response(&c, "r", true)?["ending"]["id"], ending);
        assert_eq!(a.response(&c, "r", true)?["cleared"], 2);
    }
    Ok(())
}
