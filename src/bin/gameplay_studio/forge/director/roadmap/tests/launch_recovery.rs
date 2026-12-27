use super::super::super::run as director;
use super::*;

fn request(s: &Service, args: &Value) -> Value {
    let plan = run(s, "create", args).unwrap();
    let mut p = authorization(args, &plan);
    p["group"] = json!("alpha");
    p["templates"] = json!({"R1":{"field":{"path":"/w","expected":245,"value":246}}});
    p
}

fn reconnect(s: &Service) -> Service {
    Service::new(Workspace::open(&s.ws.root, None, false).unwrap(), None)
}

// Exercise the real encoder, compare-and-replace and on-disk paths. Keep
// exactly the files that a terminated process would have left behind.
fn interrupt(s: &Service, p: &Value, commit: bool) -> (Value, PathBuf) {
    let dir = storage::directory(&s.ws).unwrap();
    let _lock = transaction::lock(&s.ws).unwrap();
    let mut plan = repository::load(&s.ws, field(p, "id").unwrap()).unwrap();
    let img = transaction::snapshot(&s.ws, field(p, "base").unwrap()).unwrap();
    let index = contracts::Inputs::new(&img).unwrap();
    let (event, mut file) = batches::start(s, &dir, &mut plan, &img, &index, p).unwrap();
    file.disable_cleanup(true);
    if commit {
        repository::save(&s.ws, &mut plan, "start", event.clone()).unwrap();
    } else {
        // Simulate an external replacement detected by the final compare.
        plan.original = Some("0".repeat(64));
        assert!(repository::save(&s.ws, &mut plan, "start", event.clone()).is_err());
    }
    (event["goal"].clone(), file.to_path_buf())
}

fn claim(goal: &Value) -> Value {
    json!({"id":goal,"task":"t1","serial":1,
        "agent":"editor","secret":&sha256_hex(b"editor")[..32]})
}

#[test]
fn failed_plan_save_leaves_no_discoverable_or_claimable_goal() {
    let (_temp, s, args) = fixture();
    let p = request(&s, &args);
    let (old, stage) = interrupt(&s, &p, false);
    let mut client = reconnect(&s);
    assert!(stage.is_file());
    assert_eq!(
        director(&mut client, "list", &json!({})).unwrap()["total"],
        0
    );
    assert!(director(&mut client, "claim", &claim(&old)).is_err());
    assert_eq!(run(&client, "status", &p).unwrap()["version"], 1);
    let fresh = run(&client, "start", &p).unwrap();
    assert_eq!(fresh["version"], 2);
    assert!(!stage.exists());
    assert_eq!(
        director(&mut client, "list", &json!({})).unwrap()["total"],
        1
    );
    assert!(director(&mut client, "claim", &claim(&old)).is_err());
    assert!(director(&mut client, "claim", &claim(&fresh["next"]["goal"])).is_ok());
    assert_eq!(Image::read(&s.ws).unwrap().revision(), args["base"]);
}

#[test]
fn published_plan_and_private_goal_resume_once_only_for_the_original_request() {
    let (_temp, s, args) = fixture();
    let p = request(&s, &args);
    let (goal, stage) = interrupt(&s, &p, true);
    let bytes = fs::read(&stage).unwrap();
    let mut client = reconnect(&s);
    let next = run(&client, "next", &p).unwrap();
    assert_eq!(next["version"], 2);
    assert_eq!(next["next"]["method"], "roadmap.start");
    assert_eq!(next["next"]["phase"], "starting");
    assert_eq!(next["next"]["goal"], goal);
    assert_eq!(next["next"]["goalVersion"], 0);
    assert!(!next.to_string().contains("templates"));
    assert!(!next.to_string().contains(field(&args, "secret").unwrap()));
    assert!(!next.to_string().contains("nonce"));
    assert!(!String::from_utf8_lossy(&bytes).contains(field(&args, "secret").unwrap()));
    assert!(director(&mut client, "claim", &claim(&goal)).is_err());
    for (key, value) in [
        ("group", json!("beta")),
        ("version", json!(0)),
        ("version", json!(3)),
        ("secret", json!(&sha256_hex(b"editor")[..32])),
        (
            "templates",
            json!({"R1":{"field":{"path":"/w","expected":245,"value":247}}}),
        ),
        ("defer", json!([])),
        ("baseline", json!("a".repeat(64))),
        ("qualityBaseline", json!("b".repeat(64))),
        ("retries", json!(1)),
        ("retries", Value::Null),
    ] {
        let mut changed = p.clone();
        changed[key] = value;
        assert!(run(&client, "start", &changed).is_err(), "accepted {key}");
    }
    for who in ["reviewer", "editor"] {
        let mut wrong = p.clone();
        wrong["agent"] = json!(who);
        wrong["secret"] = json!(&sha256_hex(who.as_bytes())[..32]);
        let error = run(&client, "start", &wrong).unwrap_err().to_string();
        assert!(error.contains("wrong roadmap role"));
    }
    // A different plan owned by the same team must not consume this slot.
    let other = request(&client, &args);
    let second = run(&client, "start", &other).unwrap();
    assert_ne!(second["next"]["goal"], goal);
    assert_eq!(fs::read(&stage).unwrap(), bytes);
    fs::write(&stage, b"bad copy").unwrap();
    assert!(run(&client, "start", &p).is_err());
    assert_eq!(
        run(&client, "next", &p).unwrap()["next"]["method"],
        "roadmap.abandon"
    );
    assert_eq!(fs::read(&stage).unwrap(), b"bad copy");
    fs::write(&stage, &bytes).unwrap();
    // A destination that appeared after the pending check cannot be overwritten.
    let dir = storage::directory(&client.ws).unwrap();
    let live = dir.join(format!("{}.json", goal.as_str().unwrap()));
    {
        let _lock = transaction::lock(&client.ws).unwrap();
        let plan = repository::load(&client.ws, field(&p, "id").unwrap()).unwrap();
        assert!(launch::pending(&dir, &plan).unwrap());
        fs::write(&live, b"occupied").unwrap();
        assert!(launch::resume(&dir, &plan, &p).is_err());
        assert_eq!(fs::read(&live).unwrap(), b"occupied");
        assert_eq!(fs::read(&stage).unwrap(), bytes);
        fs::remove_file(&live).unwrap();
    }
    let restored = run(&client, "start", &p).unwrap();
    assert_eq!(restored["next"]["method"], "director.claim");
    assert_eq!(restored["next"]["goal"], goal);
    assert_eq!(restored["version"], 2);
    assert_eq!(restored["history"].as_array().unwrap().len(), 2);
    assert!(!stage.exists());
    assert_eq!(fs::read(&live).unwrap(), bytes);
    let task = director(&mut client, "plan", &claim(&goal)).unwrap();
    assert_eq!(task["edits"][0]["value"], 246);
    let taken = director(&mut client, "claim", &claim(&goal)).unwrap();
    assert!(run(&client, "start", &p).is_err());
    let again = run(&reconnect(&client), "next", &p).unwrap();
    assert_eq!(again["next"]["goalVersion"], taken["version"]);
    assert_eq!(again["next"]["tasks"][0]["owner"], "editor");
    assert_eq!(
        director(&mut client, "list", &json!({})).unwrap()["total"],
        2
    );
}

#[test]
fn stale_unpublished_batch_can_only_be_explicitly_cancelled_by_its_coordinator() {
    let (_temp, s, args) = fixture();
    let p = request(&s, &args);
    let (goal, stage) = interrupt(&s, &p, true);
    fs::write(
        s.ws.root.join("Plugins/Main/ui.lua"),
        "-- new presentation\n",
    )
    .unwrap();
    let mut client = reconnect(&s);
    let state = run(&client, "next", &p).unwrap();
    assert_eq!(state["next"]["method"], "roadmap.abandon");
    assert_eq!(state["next"]["withdraw"], true);
    assert!(run(&client, "start", &p).is_err());
    let mut cancel = authorization(&args, &state);
    cancel["goal"] = goal.clone();
    cancel["reason"] = json!("Project changed before publication");
    cancel["goalVersion"] = json!(0);
    assert!(run(&client, "abandon", &cancel).is_err());
    cancel["withdraw"] = json!(true);
    for (key, value) in [
        ("agent", json!("reviewer")),
        ("version", p["version"].clone()),
        ("goal", json!("0".repeat(32))),
        ("goalVersion", json!(1)),
    ] {
        let mut bad = cancel.clone();
        bad[key] = value;
        assert!(run(&client, "abandon", &bad).is_err());
    }
    assert!(stage.is_file());
    let free = run(&client, "abandon", &cancel).unwrap();
    assert_eq!(free["version"], 3);
    assert_eq!(free["next"]["method"], "roadmap.start");
    assert!(!stage.exists());
    assert!(director(&mut client, "claim", &claim(&goal)).is_err());
    assert!(run(&client, "start", &p).is_err());
    assert_eq!(
        director(&mut client, "list", &json!({})).unwrap()["total"],
        0
    );
}

#[test]
fn concurrent_restarts_with_the_refreshed_version_publish_one_unchanged_board() {
    let (_temp, s, args) = fixture();
    let mut p = request(&s, &args);
    let (goal, stage) = interrupt(&s, &p, true);
    p["version"] = run(&s, "next", &p).unwrap()["version"].clone();
    let original = fs::read(&stage).unwrap();
    let barrier = std::sync::Barrier::new(2);
    let root = s.ws.root.clone();
    let retry = || {
        let client = Service::new(Workspace::open(&root, None, false).unwrap(), None);
        barrier.wait();
        run(&client, "start", &p)
    };
    let (a, b) = std::thread::scope(|scope| {
        let a = scope.spawn(retry);
        let b = retry();
        (a.join().unwrap(), b)
    });
    assert_ne!(a.is_ok(), b.is_ok());
    let winning = a.or(b).unwrap();
    assert_eq!(winning["next"]["goal"], goal);
    assert_eq!(winning["version"], 2);
    assert!(!stage.exists());
    let dir = storage::directory(&s.ws).unwrap();
    let live = dir.join(format!("{}.json", goal.as_str().unwrap()));
    assert_eq!(fs::read(&live).unwrap(), original);
    assert_eq!(board::list(&s.ws, &dir, &json!({})).unwrap()["total"], 1);
    // Losing an already published file does not authorize a fresh goal.
    fs::remove_file(live).unwrap();
    assert!(run(&s, "start", &p).is_err());
    assert_eq!(board::list(&s.ws, &dir, &json!({})).unwrap()["total"], 0);
}

#[test]
fn recording_locks_the_linked_goal_first_and_rejects_replaced_identity() {
    let (_temp, s, args) = fixture();
    let p = prepare_withdrawal(&s, &args);
    let dir = storage::directory(&s.ws).unwrap();
    let id = field(&p, "goal").unwrap();
    let path = dir.join(format!("{id}.lock"));
    if path.is_file() {
        fs::remove_file(&path).unwrap();
    }
    // A deterministic lock-order probe: both locks are unavailable. The
    // goal lock must be checked first, before taking the project lock.
    fs::create_dir(&path).unwrap();
    {
        let _project = transaction::lock(&s.ws).unwrap();
        for op in ["record", "abandon"] {
            let problem = run(&s, op, &p).unwrap_err();
            assert!(
                problem.to_string().contains("invalid goal lock"),
                "{problem:#}"
            );
        }
    }
    fs::remove_dir(&path).unwrap();
    let mut update = p.clone();
    {
        // A valid board checksum, matching team, ID and public marker still
        // cannot substitute a different director instance for this batch.
        let (mut record, mut g) = Record::open(&dir, &s.ws.name, id).unwrap();
        g.queue_nonce = sessions::id().unwrap();
        record.save(&mut g, "note", json!({})).unwrap();
        update["goalVersion"] = json!(g.version);
    }
    for op in ["next", "record", "abandon"] {
        let problem = run(&s, op, &update).unwrap_err();
        assert!(
            problem.to_string().contains("wrong active director goal"),
            "{problem:#}"
        );
    }
}

#[test]
fn unreadable_project_still_identifies_only_interrupted_director_writes() {
    let (_temp, s, args) = fixture();
    let p = prepare_withdrawal(&s, &args);
    let dir = storage::directory(&s.ws).unwrap();
    let id = field(&p, "goal").unwrap();
    // Keep the manifest readable so an entirely new service can open the
    // workspace. Its full project inventory cannot parse the interrupted data.
    let data = s.ws.root.join("Plugins/Main/game.json");
    fs::write(&data, b"{broken").unwrap();
    let client = reconnect(&s);
    assert!(Image::read(&client.ws).is_err());
    assert!(run(&client, "next", &p).is_err());
    let (mut record, mut g) = Record::open(&dir, &s.ws.name, id).unwrap();
    let key = "1".repeat(64);
    for task in &mut g.tasks {
        task.owner = Some("editor".into());
        task.draft = Some(key.clone());
        task.candidate = Some(key.clone());
    }
    g.combined = Some(key.clone());
    g.candidate = Some(key.clone());
    g.evidence = Some(key.clone());
    g.undo = Some(key.clone());
    g.run = Some(Run {
        id: sessions::id().unwrap(),
        digest: key.clone(),
        key: key.clone(),
        runtime: key,
        attempt: 0,
    });
    g.receipt = json!({});
    g.review = json!({});
    for phase in [Phase::Applying, Phase::Reverting] {
        g.phase = phase;
        record.save(&mut g, "prepare", json!({})).unwrap();
        let restarted = reconnect(&s);
        let handoff = run(&restarted, "next", &p).unwrap();
        assert_eq!(handoff["next"]["method"], "director.recover");
        assert_eq!(handoff["next"]["goal"], id);
        assert_eq!(handoff["next"]["goalVersion"], g.version);
        assert!(handoff["revision"].is_null() && handoff["summary"].is_null());
        assert_eq!(fs::read(&data).unwrap(), b"{broken");
        assert_eq!(
            storage::read(&dir, &s.ws.name, id).unwrap().version,
            g.version
        );
    }
}
