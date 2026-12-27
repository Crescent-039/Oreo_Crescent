use super::*;

fn fixture() -> (tempfile::TempDir, Service, PathBuf, Goal) {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("Mods").join("Director");
    create_project(&root).unwrap();
    let ws = Workspace::open(&root, None, false).unwrap();
    let dir = storage::directory(&ws).unwrap();
    let base = Image::read(&ws).unwrap().revision();
    let mut s = Service::new(ws, None);
    for name in ["lead", "critic", "editor", "helper"] {
        storage::register(
            &dir,
            &json!({"agent":name,"secret":sha256_hex(name.as_bytes())[..32].to_owned()}),
        )
        .unwrap();
    }
    let value = run(
        &mut s,
        "create",
        &json!({"agent":"lead","secret":&sha256_hex(b"lead")[..32],
        "reviewer":"critic","goal":"Adjust panel","criteria":["The panel is wider."],"base":base,
        "requirements":[{"title":"Width","target":"user.main/@layout/deck",
            "field":{"path":"/w","expected":245,"value":246}}]}),
    )
    .unwrap();
    let g = storage::read(&dir, &s.ws.name, field(&value, "id").unwrap()).unwrap();
    (temp, s, dir, g)
}

#[test]
fn scope_and_gate_input_boundaries() {
    assert!(storage::agent("../owner").is_err());
    assert!(storage::agent("Owner").is_err());
    assert!(storage::agent("owner-1").is_ok());
    assert!(text(&json!("invalid\u{0}text"), 128).is_err());
    assert!(text(&json!("    "), 128).is_err());
    assert!(verify::steps(&Image::default(), true).is_err());
    let (_temp, s, _, _) = fixture();
    let mut img = Image::default();
    let spec = json!({"version":1,"plugin":"user.main","map":"sample/breakwater.map",
        "actors":{"pilot":{"owner":"human","type":"APOC"}},"frames":2,
        "assertions":[{"frame":2,"actor":"pilot","metric":"health","op":"gt","value":0}]});
    let raw = serde_json::to_vec(&spec).unwrap();
    let trial = scenario::Trial::parse(&raw).unwrap();
    let (actions, assertions, passed) = trial.verdict(&json!({"frame":2,"q1":100,"t1":2}));
    assert!(passed);
    img.put("Scenarios/first.json".into(), raw.into()).unwrap();
    let mut result = json!({"ok":true,"revision":img.revision(),"acceptance":img.acceptance(),
        "draft":false,"passed":1,"total":1,"scenarios":{"first.json":{"ok":true,
            "frames":2,"seed":trial.seed,"actions":actions,"assertions":assertions,
            "mapDigest":sha256_hex(&s.ws.map_bytes(&trial.map).unwrap()),"hash":"a".repeat(16),"traceHash":"b".repeat(64)}}});
    verify::validate_suite(&s.ws, &img, "test.suite", &result).unwrap();
    let mut forged = result.clone();
    forged["scenarios"]["first.json"]["assertions"][0]["actual"] = json!(0);
    assert!(verify::validate_suite(&s.ws, &img, "test.suite", &forged).is_err());
    forged = result.clone();
    forged["scenarios"]["first.json"]["mapDigest"] = json!("c".repeat(64));
    assert!(verify::validate_suite(&s.ws, &img, "test.suite", &forged).is_err());
    for (key, value) in [
        ("draft", json!(true)),
        ("revision", json!("other")),
        ("acceptance", json!("other")),
        ("total", json!(0)),
        ("passed", json!(0)),
    ] {
        let mut bad = result.clone();
        bad[key] = value;
        assert!(verify::validate_suite(&s.ws, &img, "test.suite", &bad).is_err());
    }
    result["scenarios"] = json!({"another.json":{"ok":true,"hash":"abc","traceHash":"xyz"}});
    assert!(verify::validate_suite(&s.ws, &img, "test.suite", &result).is_err());
    img.put("Acceptance/input.json".into(), b"{}".to_vec().into())
        .unwrap();
    assert_eq!(
        verify::steps(&img, true).unwrap(),
        [
            "test.suite",
            "acceptance.suite",
            "pack.build",
            "quality.run"
        ]
    );
}

#[test]
fn expand_groups_fields_by_target_and_orders_referenced_providers_first() {
    let mut graph = index::Graph::default();
    graph.link("p/effects/Hit".into(), "p/abilities/Fire", "/effects");
    graph.link("p/abilities/Fire".into(), "p/@layout/fire", "/command");
    let spec = json!({"title":"Rebalance","changes":[
        {"op":"set","target":"p/@layout/fire","path":"/w","value":24},
        {"op":"set","target":"p/abilities/Fire","path":"/cooldown","value":30},
        {"op":"set","target":"p/@layout/fire","path":"/text","value":"Fire"},
        {"op":"set","target":"p/effects/Hit","path":"/value","value":20}
    ]});
    let grouped = planning::expand(&graph, &[spec]).unwrap();
    assert_eq!(grouped.len(), 3);
    assert_eq!(grouped[0]["edits"][0]["target"], "p/effects/Hit");
    assert_eq!(grouped[1]["edits"][0]["target"], "p/abilities/Fire");
    assert_eq!(grouped[2]["edits"].as_array().unwrap().len(), 2);
    for bad in [
        json!({"title":"x","changes":[]}),
        json!({"title":"x","changes":[{"op":"shell"}]}),
        json!({"title":"x","changes":(0..7).map(|i|json!({"op":"map","name":i.to_string()})).collect::<Vec<_>>()}),
    ] {
        assert!(planning::expand(&graph, &[bad]).is_err());
    }
}

#[test]
fn competing_services_claim_once_and_expired_lease_cannot_be_replayed() {
    let (_temp, mut owner, dir, g) = fixture();
    let barrier = std::sync::Barrier::new(2);
    let try_claim = |name: &str| {
        let ws = Workspace::open(&owner.ws.root, None, false).unwrap();
        let mut client = Service::new(ws, None);
        barrier.wait();
        run(
            &mut client,
            "claim",
            &json!({"id":g.id,"task":"t1","serial":1,
            "agent":name,"secret":&sha256_hex(name.as_bytes())[..32]}),
        )
    };
    let (left, right) = std::thread::scope(|scope| {
        let first = scope.spawn(|| try_claim("editor"));
        let second = try_claim("helper");
        (first.join().unwrap(), second)
    });
    assert_ne!(left.is_ok(), right.is_ok());
    let winner = left.or(right).unwrap();
    let lease = field(&winner, "lease").unwrap();
    let context = run(&mut owner, "context", &json!({"id":g.id})).unwrap();
    let handoff = field(&context, "brief").unwrap();
    assert!(
        handoff.chars().count() <= 2400
            && handoff.contains(&g.id)
            && handoff.contains(&g.base)
            && handoff.contains("lead")
            && handoff.contains("critic")
            && handoff.contains("director.submit")
    );
    let public = context.to_string();
    assert!(
        !public.contains(lease) && !public.contains("queue_nonce") && !public.contains("secret")
    );
    let (mut record, mut current) = Record::open(&dir, &owner.ws.name, &g.id).unwrap();
    current.tasks[0].expires = 1;
    record
        .save(&mut current, "expire_fixture", json!({}))
        .unwrap();
    drop(record);
    let former = field(&winner["tasks"][0], "owner").unwrap();
    let secret = sha256_hex(former.as_bytes());
    let params = json!({"id":g.id,"task":"t1","serial":2,"agent":former,"secret":&secret[..32],"lease":lease});
    assert!(run(&mut owner, "renew", &params).is_err());
    let other = if former == "editor" {
        "helper"
    } else {
        "editor"
    };
    let next = run(
        &mut owner,
        "claim",
        &json!({"id":g.id,"task":"t1","serial":2,"agent":other,
        "secret":&sha256_hex(other.as_bytes())[..32]}),
    )
    .unwrap();
    assert_ne!(next["lease"], winner["lease"]);
    assert_eq!(next["tasks"][0]["serial"], 3);
}

#[test]
fn corrupted_or_externally_replaced_board_is_never_overwritten() {
    let (_temp, mut s, dir, g) = fixture();
    let (mut record, mut open) = Record::open(&dir, &s.ws.name, &g.id).unwrap();
    let path = dir.join(format!("{}.json", g.id));
    let mut bytes: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    bytes["data"]["goal"] = json!("external edit");
    let changed = serde_json::to_vec(&bytes).unwrap();
    fs::write(&path, &changed).unwrap();
    assert!(record.save(&mut open, "note", json!({})).is_err());
    drop(record);
    assert!(storage::read(&dir, &s.ws.name, &g.id).is_err());
    let result = run(&mut s, "list", &json!({})).unwrap();
    assert_eq!(result["goals"][0]["state"], "corrupt");
    assert_eq!(fs::read(&path).unwrap(), changed);
}

#[test]
fn interrupted_publication_recovers_only_exact_sides_of_the_own_journal() {
    let (_temp, s, dir, mut g) = fixture();
    let plan = g.plan(&dir, &json!({"task":"t1"})).unwrap();
    let (before, after, _) = transaction::proposal(&s.ws, None, &plan).unwrap();
    g.candidate = Some(after.revision());
    let failed = transaction::commit_with_journal(&s.ws, &before, &after, |key| {
        g.phase = Phase::Applying;
        g.undo = Some(key.to_owned());
        bail!("test interruption before publication")
    });
    assert!(failed.is_err());
    assert_eq!(Image::read(&s.ws).unwrap().files, before.files);
    write::recover(&s.ws, &mut g).unwrap();
    assert_eq!(g.phase, Phase::Approved);
    assert!(g.undo.is_none());

    transaction::commit_with_journal(&s.ws, &before, &after, |key| {
        g.phase = Phase::Applying;
        g.undo = Some(key.to_owned());
        Ok(())
    })
    .unwrap();
    // Simulate the other side of the gap: bytes are durable, the coordinator
    // did not yet observe the return value. Preserve a later unrelated writer.
    let file = s.ws.root.join("Plugins/Main/ui.lua");
    let original = fs::read(&file).unwrap();
    fs::write(&file, b"-- independent edit\n").unwrap();
    assert!(write::recover(&s.ws, &mut g).is_err());
    assert_eq!(fs::read(&file).unwrap(), b"-- independent edit\n");
    fs::write(&file, original).unwrap();
    write::recover(&s.ws, &mut g).unwrap();
    assert_eq!(g.phase, Phase::Applied);
    g.phase = Phase::Reverting;
    transaction::undo(&s.ws, &json!({"base":after.revision(),"undo":g.undo})).unwrap();
    write::recover(&s.ws, &mut g).unwrap();
    assert_eq!(g.phase, Phase::RolledBack);
    assert_eq!(Image::read(&s.ws).unwrap().files, before.files);
}
