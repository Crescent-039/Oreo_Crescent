use super::*;

mod launch_recovery;

fn fixture() -> (tempfile::TempDir, Service, Value) {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("Mods/Plan");
    create_project(&root).unwrap();
    let trial = json!({"version":1,"plugin":"user.main","map":"sample/breakwater.map",
        "actors":{"unit":{"owner":"human","type":"APOC"}},"frames":2,
        "assertions":[{"frame":2,"actor":"unit","metric":"health","op":"gt","value":0}]});
    put_file(
        &root,
        Path::new("Scenarios/test.json"),
        &serde_json::to_vec(&trial).unwrap(),
    )
    .unwrap();
    let ws = Workspace::open(&root, None, false).unwrap();
    let dir = storage::directory(&ws).unwrap();
    for agent in ["lead", "reviewer", "editor"] {
        storage::register(
            &dir,
            &json!({"agent":agent,"secret":&sha256_hex(agent.as_bytes())[..32]}),
        )
        .unwrap();
    }
    let req = |id: &str, group: &str, target: &str| {
        json!({"id":id,"group":group,"target":target,
        "title":format!("Improve {id}"),"success":"Case passes","failure":"Bad input fails",
        "boundary":"One action","scenario":"test.json"})
    };
    let mut args = json!({"agent":"lead","secret":&sha256_hex(b"lead")[..32],"reviewer":"reviewer",
        "title":"Rules","goal":"Cross two milestones","base":Image::read(&ws).unwrap().revision(),
        "milestones":[{"id":"later","title":"Later","after":["first"]},{"id":"first","title":"First"}],
        "groups":[{"id":"beta","title":"Beta","milestone":"later"},{"id":"alpha","title":"Alpha","milestone":"first"}],
        "requirements":[req("R2","alpha","user.main/@layout/charge"),req("R1","alpha","user.main/@layout/deck"),
            req("R3","beta","user.main/@layout/pulse"),req("R4","beta","user.main/resources/energy")]});
    args["requirements"][0]["after"] = json!(["R1"]);
    args["requirements"][2]["watch"] = json!(["user.main/@layout/deck"]);
    (temp, Service::new(ws, None), args)
}

fn authorization(args: &Value, plan: &Value) -> Value {
    json!({"agent":args["agent"],"secret":args["secret"],"base":plan["revision"],
        "id":plan["id"],"version":plan["version"]})
}

#[test]
fn generated_contract_describes_the_real_limits() {
    let api = describe();
    assert_eq!(api["limits"]["tasksPerGroup"], MAX_TASKS);
    let sample: Requirement = serde_json::from_value(api["requirement"].clone()).unwrap();
    sample.validate().unwrap();
}

#[test]
fn rejects_cycles_cross_group_cycles_and_unsafe_contracts() {
    let (_temp, s, args) = fixture();
    for (ptr, value) in [
        ("/milestones/0/after", json!(["later"])),
        ("/milestones/1/after", json!(["later"])),
        ("/groups/1/after", json!(["beta"])),
        ("/groups/1/after", json!(["missing"])),
        ("/requirements/1/after", json!(["R2"])),
        // No direct requirement cycle but this points back across milestones.
        ("/requirements/1/after", json!(["R3"])),
        ("/requirements/1/id", json!("R2")),
        ("/requirements/2/scenario", json!("../test.json")),
        ("/requirements/0/title", json!("bad\nname")),
        ("/requirements/1/passed", json!(true)),
        ("/reviewer", json!("lead")),
    ] {
        let mut changed = args.clone();
        if let Some(target) = changed.pointer_mut(ptr) {
            *target = value;
        } else {
            let (path, key) = ptr.rsplit_once('/').unwrap();
            changed.pointer_mut(path).unwrap()[key] = value;
        }
        assert!(run(&s, "create", &changed).is_err(), "accepted {ptr}");
    }
    let mut big = args;
    for i in 0..5 {
        let mut extra = big["requirements"][1].clone();
        extra["id"] = json!(format!("extra{i}"));
        big["requirements"].as_array_mut().unwrap().push(extra);
    }
    assert!(run(&s, "create", &big).is_err());
    assert!(repository::ids(&s.ws).unwrap().is_empty());
}

#[test]
fn no_named_test_never_passes_or_unlocks_dependents() {
    let (_temp, s, mut args) = fixture();
    args["requirements"][0]["scenario"] = Value::Null;
    let board = run(&s, "create", &args).unwrap();
    assert_eq!(board["summary"]["uncovered"], 1);
    assert_eq!(board["summary"]["passed"], 0);
    assert_eq!(board["next"]["method"], "roadmap.revise");
    let mut start = authorization(&args, &board);
    start["group"] = json!("alpha");
    assert!(run(&s, "start", &start).is_err());
    start["group"] = json!("beta");
    assert!(run(&s, "start", &start).is_err());
    assert!(run(&s, "retest", &authorization(&args, &board)).is_err());
}

#[test]
fn restart_resumes_same_director_group_and_never_attaches_unapplied_work() {
    let (_temp, s, args) = fixture();
    let board = run(&s, "create", &args).unwrap();
    assert_eq!(board["next"]["group"], "alpha");
    assert_eq!(board["next"]["requirements"], json!(["R1", "R2"]));
    assert_eq!(board["summary"]["blocked"], 2);
    let mut start = authorization(&args, &board);
    start["group"] = json!("alpha");
    start["templates"] = json!({"R1":{"edits":[{"op":"set","target":"user.main/@layout/charge","path":"/w","value":225}]}});
    assert!(run(&s, "start", &start).is_err());
    start["templates"] = json!({"R1":{"field":{"path":"/w","expected":245,"value":246}}});
    let started = run(&s, "start", &start).unwrap();
    assert_eq!(started["next"]["method"], "director.claim");
    assert_eq!(started["next"]["requirement"], "R1");
    let id = field(&started["next"], "goal").unwrap();
    let dir = storage::directory(&s.ws).unwrap();
    let goal = storage::read(&dir, &s.ws.name, id).unwrap();
    assert_eq!(goal.tasks[1].after, vec!["t1"]);
    assert!(goal.tasks[0].draft.is_some());
    let client = Service::new(Workspace::open(&s.ws.root, None, false).unwrap(), None);
    let query = json!({"id":board["id"]});
    let resumed = run(&client, "next", &query).unwrap();
    assert_eq!(resumed["next"], started["next"]);
    assert!(
        !resumed
            .to_string()
            .contains(args["secret"].as_str().unwrap())
    );
    assert!(!resumed.to_string().contains("lease"));
    assert!(run(&client, "start", &start).is_err());
    let mut wrong = authorization(&args, &started);
    wrong["goal"] = json!(id);
    wrong["evidence"] = json!("1".repeat(64));
    assert!(run(&client, "record", &wrong).is_err());
    wrong["reason"] = json!("cannot abandon a current group");
    assert!(run(&client, "abandon", &wrong).is_err());
    assert_eq!(Image::read(&s.ws).unwrap().revision(), args["base"]);
    fs::write(
        s.ws.root.join("Plugins/Main/ui.lua"),
        "-- new presentation\n",
    )
    .unwrap();
    let stale = run(&client, "status", &query).unwrap();
    assert_eq!(stale["next"]["method"], "roadmap.abandon");
    wrong["base"] = stale["revision"].clone();
    let free = run(&client, "abandon", &wrong).unwrap();
    assert_eq!(free["next"]["method"], "roadmap.start");
    assert_eq!(free["summary"]["passed"], 0);
}

#[test]
fn preview_and_revise_follow_data_and_semantic_edges_but_not_schedule_only_edges() {
    let (_temp, s, args) = fixture();
    let board = run(&s, "create", &args).unwrap();
    let mut q = authorization(&args, &board);
    q["changes"] = json!([{"id":"R1","boundary":"Exactly three"}]);
    q["reason"] = json!("harder objective");
    let impact = run(&s, "impact", &q).unwrap();
    assert_eq!(impact["saved"], false);
    let ids = impact["affected"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["id"].as_str().unwrap())
        .collect::<BTreeSet<_>>();
    assert_eq!(ids, BTreeSet::from(["R1", "R2", "R3"]));
    assert_eq!(impact["tests"], json!(["Scenarios/test.json"]));
    let refreshed = run(&s, "list", &json!({})).unwrap();
    assert_eq!(refreshed["items"][0]["version"], board["version"]);
    let changed = run(&s, "revise", &q).unwrap();
    assert_eq!(changed["version"], 2);
    assert_eq!(changed["revision"], board["revision"]);
    assert_eq!(changed["requirements"][0]["boundary"], "Exactly three");
    assert_eq!(changed["history"][1]["affected"], json!(["R1", "R2", "R3"]));
    assert!(run(&s, "revise", &q).is_err());
    let mut fresh = authorization(&args, &changed);
    fresh["reason"] = q["reason"].clone();
    fresh["changes"] = json!([{"id":"R1","group":"beta"}]);
    assert!(run(&s, "revise", &fresh).is_err());
    fresh["changes"] = json!([{"id":"R1","approved":true}]);
    assert!(run(&s, "revise", &fresh).is_err());
    fresh["changes"] = json!([{"id":"R1","title":"New"}]);
    fresh["secret"] = json!(&sha256_hex(b"reviewer")[..32]);
    fresh["agent"] = json!("reviewer");
    assert!(run(&s, "revise", &fresh).is_err());
}

#[test]
fn concurrent_writers_and_damaged_storage_fail_closed() {
    let (_temp, s, args) = fixture();
    let board = run(&s, "create", &args).unwrap();
    let barrier = std::sync::Barrier::new(2);
    let root = s.ws.root.clone();
    let edit = |title: &str| {
        let client = Service::new(Workspace::open(&root, None, false).unwrap(), None);
        let mut req = authorization(&args, &board);
        req["changes"] = json!([{"id":"R1","title":title}]);
        req["reason"] = json!("test concurrent writers");
        barrier.wait();
        run(&client, "revise", &req)
    };
    let (a, b) = std::thread::scope(|scope| {
        let a = scope.spawn(|| edit("First"));
        let b = edit("Second");
        (a.join().unwrap(), b)
    });
    assert_ne!(a.is_ok(), b.is_ok());
    let current = a.or(b).unwrap();
    assert_eq!(current["version"], 2);
    let id = board["id"].as_str().unwrap();
    let mut plan = repository::load(&s.ws, id).unwrap();
    let file = transaction::home(&s.ws)
        .unwrap()
        .join("roadmaps")
        .join(format!("{id}.json"));
    fs::write(&file, b"corrupt").unwrap();
    assert!(repository::save(&s.ws, &mut plan, "revise", json!({})).is_err());
    assert_eq!(fs::read(&file).unwrap(), b"corrupt");
    assert!(repository::load(&s.ws, id).is_err());
    assert!(repository::load(&s.ws, "../other").is_err());
    let listing = run(&s, "list", &json!({})).unwrap();
    assert_eq!(listing["items"][0]["state"], "error");
}

#[test]
fn stamps_include_upstream_inputs_and_ignore_unrelated_siblings() {
    let api = describe();
    let r: Requirement = serde_json::from_value(api["requirement"].clone()).unwrap();
    let snapshot = |source: u64, unrelated: u64| {
        let mut graph = index::Graph::default();
        graph.definitions.insert("provider".into(), json!(source));
        graph.definitions.insert("sibling".into(), json!(unrelated));
        graph.link("provider".into(), "intermediate", "/field");
        graph.link("intermediate".into(), "provider", "/cycle");
        graph.link("intermediate".into(), &r.target, "/item");
        contracts::Inputs::from_graph(graph).unwrap().stamps(&r)
    };
    assert_eq!(snapshot(1, 1), snapshot(1, 2));
    assert_ne!(snapshot(1, 1), snapshot(2, 1));
}

#[test]
fn coverage_requires_exact_named_files_and_complete_requested_quality() {
    let api = describe();
    let mut r: Requirement = serde_json::from_value(api["requirement"].clone()).unwrap();
    let mut proof = evidence::Coverage::default();
    proof.cases.insert("Scenarios/bridge.json".into());
    proof.cases.insert("Acceptance/other.json".into());
    assert!(proof.missing(&r).is_some());
    proof.cases.insert("Acceptance/dispatch.json".into());
    assert!(proof.missing(&r).is_none());
    r.quality = true;
    proof.quality = Some("d".repeat(64));
    assert!(proof.missing(&r).is_some());
    proof.complete = true;
    assert!(proof.missing(&r).is_none());
}

fn prepare_withdrawal(s: &Service, args: &Value) -> Value {
    let board = run(s, "create", args).unwrap();
    let mut start = authorization(args, &board);
    start["group"] = json!("alpha");
    let started = run(s, "start", &start).unwrap();
    let mut p = authorization(args, &started);
    p["goal"] = started["next"]["goal"].clone();
    p["goalVersion"] = started["next"]["goalVersion"].clone();
    p["withdraw"] = json!(true);
    p["reason"] = json!("Replace the initial scope");
    p
}

#[test]
fn withdrawal_checks_version_leases_and_reserved_handoffs_then_closes_the_original_goal() {
    use super::super::run as director;
    let (_temp, mut s, args) = fixture();
    let mut p = prepare_withdrawal(&s, &args);
    let mut bad = p.clone();
    bad["goalVersion"] = Value::Null;
    assert!(run(&s, "abandon", &bad).is_err());
    bad = p.clone();
    bad["agent"] = json!("reviewer");
    bad["secret"] = json!(&sha256_hex(b"reviewer")[..32]);
    assert!(run(&s, "abandon", &bad).is_err());

    let mut claim = json!({"id":p["goal"], "task":"t1", "serial":1,
        "agent":"editor","secret":&sha256_hex(b"editor")[..32]});
    for transfer in [true, false] {
        let claimed = director(&mut s, "claim", &claim).unwrap();
        p["goalVersion"] = claimed["version"].clone();
        assert!(run(&s, "abandon", &p).is_err());
        let mut release = claim.clone();
        release["lease"] = claimed["lease"].clone();
        release["serial"] = claimed["tasks"][0]["serial"].clone();
        release["next"] = json!("Free this task for revision");
        if transfer {
            release["to"] = args["agent"].clone();
        }
        let free = director(&mut s, "release", &release).unwrap();
        // An earlier goalVersion must fail even when all leases ended.
        assert!(run(&s, "abandon", &p).is_err());
        p["goalVersion"] = free["version"].clone();
        if transfer {
            assert!(run(&s, "abandon", &p).is_err());
        }
        claim["serial"] = free["tasks"][0]["serial"].clone();
        claim["agent"] = args["agent"].clone();
        claim["secret"] = args["secret"].clone();
    }
    let fresh = run(&s, "abandon", &p).unwrap();
    assert_eq!(fresh["next"]["method"], "roadmap.start");
    assert_eq!(fresh["summary"]["passed"], 0);
    assert_eq!(fresh["history"][2]["withdrawn"], true);
    let closed = director(&mut s, "context", &claim).unwrap();
    assert_eq!(closed["state"], "withdrawn");
    assert_eq!(closed["next"], "closed");
    assert_eq!(closed["tasks"][0]["state"], "closed");
    assert!(
        closed["gates"]
            .as_array()
            .unwrap()
            .iter()
            .all(|r| r["ready"] == false)
    );
    assert!(director(&mut s, "plan", &claim).is_ok());
    claim["version"] = closed["version"].clone();
    for op in [
        "claim", "note", "reopen", "test", "apply", "session", "diagnose",
    ] {
        let error = director(&mut s, op, &claim).unwrap_err().to_string();
        assert!(error.contains("withdrawn"), "{op} {error}");
    }
    assert!(run(&s, "abandon", &p).is_err());
    let mut retry = authorization(&args, &fresh);
    retry["group"] = json!("alpha");
    let replacement = run(&s, "start", &retry).unwrap();
    assert_ne!(replacement["next"]["goal"], p["goal"]);
    assert_eq!(Image::read(&s.ws).unwrap().revision(), args["base"]);
}

#[test]
fn crash_between_closing_a_goal_and_detaching_it_recovers_exactly_once() {
    let (_temp, s, args) = fixture();
    let p = prepare_withdrawal(&s, &args);
    let dir = storage::directory(&s.ws).unwrap();
    let id = p["goal"].as_str().unwrap();
    let query = json!({"id":p["id"]});
    {
        let mut linked = Record::open(&dir, &s.ws.name, id).unwrap();
        let _lock = transaction::lock(&s.ws).unwrap();
        let mut plan = repository::load(&s.ws, field(&p, "id").unwrap()).unwrap();
        let event = batches::abandon(&s, &mut plan, &p, &mut linked).unwrap();
        assert_eq!(event["withdrawn"], true);
        // Crash before repository::save. The director event is durable.
    }
    let next = run(&s, "next", &query).unwrap();
    assert_eq!(next["next"]["method"], "roadmap.abandon");
    assert_eq!(next["next"]["withdraw"], true);
    assert_eq!(next["next"]["phase"], "withdrawn");
    let repaired = run(&s, "abandon", &p).unwrap();
    assert_eq!(repaired["version"], 3);
    assert_eq!(repaired["history"][2]["recovered"], true);
    assert_eq!(repaired["history"][2]["reason"], p["reason"]);
    assert!(run(&s, "abandon", &p).is_err());
    let closed = storage::read(&dir, &s.ws.name, id).unwrap();
    assert_eq!(closed.version, 2);
    assert_eq!(
        closed
            .history
            .iter()
            .filter(|e| e["op"] == "withdraw")
            .count(),
        1
    );
    assert_eq!(Image::read(&s.ws).unwrap().revision(), args["base"]);
}

#[test]
fn desktop_lists_metadata_but_only_exposes_audit_results_for_the_selected_plan() {
    use super::super::roadmap_desktop;
    let (_temp, s, mut args) = fixture();
    let empty = roadmap_desktop(&s, None).unwrap();
    assert_eq!(empty["total"], 0);
    assert!(empty.get("plan").is_none());
    let first = run(&s, "create", &args).unwrap();
    args["title"] = json!("Second project plan");
    run(&s, "create", &args).unwrap();
    let view = roadmap_desktop(&s, first["id"].as_str()).unwrap();
    assert_eq!(view["total"], 2);
    assert_eq!(view["plan"]["id"], first["id"]);
    assert_eq!(view["plan"]["summary"], first["summary"]);
    let items = view["items"].as_array().unwrap();
    assert_eq!(items.len(), 2);
    assert!(items[0]["updated"].as_u64() >= items[1]["updated"].as_u64());
    assert!(
        items
            .iter()
            .all(|r| r.get("complete").is_none() && r.get("summary").is_none())
    );
    let fallback = roadmap_desktop(&s, Some("not-a-real-plan")).unwrap();
    assert_eq!(fallback["plan"]["id"], items[0]["id"]);
}
