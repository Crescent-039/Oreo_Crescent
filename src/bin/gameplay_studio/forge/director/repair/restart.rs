//! Real journal and repair board with a stopped writer at a file boundary.
use super::*;

struct Fixture {
    _temp: tempfile::TempDir,
    ws: Workspace,
    log: PathBuf,
    task: Repair,
    original: Image,
    edited: Image,
    paths: Vec<String>,
}

impl Fixture {
    fn new() -> Result<Self> {
        let temp = tempfile::tempdir()?;
        let root = temp.path().join("Mods/Recovery");
        create_project(&root)?;
        let ws = Workspace::open(&root, None, false)?;
        let dir = storage::directory(&ws)?;
        let log = board::root(&dir)?;
        for name in ["lead", "critic", "editor"] {
            storage::register(
                &dir,
                &json!({"agent":name,"secret":&sha256_hex(name.as_bytes())[..32]}),
            )?;
        }
        let original = Image::read(&ws)?;
        let paths = original
            .files
            .keys()
            .filter(|k| !k.ends_with(".toml"))
            .take(2)
            .cloned()
            .collect::<Vec<_>>();
        ensure!(paths.len() == 2, "fixture needs two files");
        let mut edited = original.clone();
        for name in &paths {
            let mut bytes = original.files[name].to_vec();
            bytes.push(b'\n');
            edited.files.insert(name.clone(), bytes.into());
        }
        let task = Repair {
            id: "a".repeat(32),
            project: ws.name.clone(),
            request: "fixture".into(),
            version: 0,
            updated: 0,
            phase: Phase::Applying,
            base: original.revision(),
            acceptance: original.acceptance(),
            quality_baseline: None,
            runtime: "fixture".into(),
            title: "Two files".into(),
            owner: "lead".into(),
            reviewer: "critic".into(),
            executor: Some("editor".into()),
            scope: paths.iter().cloned().collect(),
            criteria: vec!["testing".into()],
            primary: Value::Null,
            related: vec![],
            limit: 1,
            deadline: 0,
            minimize: 1,
            index: 1,
            options: vec![Patch {
                hypothesis: "two existing files".into(),
                by: "editor".into(),
                edits: "fixture".into(),
                candidate: edited.revision(),
                paths: paths.clone(),
            }],
            runs: vec![],
            diagnostic: Value::Null,
            reason: String::new(),
            evidence: Some("fixture".into()),
            review: Value::Null,
            undo: None,
        };
        Ok(Self {
            _temp: temp,
            ws,
            log,
            task,
            original,
            edited,
            paths,
        })
    }
}

#[test]
fn rejected_rollback_and_resume_preserve_a_manual_partial_restore() -> Result<()> {
    let Fixture {
        _temp,
        ws,
        log,
        mut task,
        original,
        edited,
        paths,
    } = Fixture::new()?;
    let applied = transaction::commit_with_journal(&ws, &original, &edited, |_| Ok(()))?;
    task.undo = Some(field(&applied, "undo")?.to_owned());
    task.phase = Phase::Applied;
    board::save(&log, &mut task)?;
    let request = json!({"agent":"lead","secret":&sha256_hex(b"lead")[..32],"id":task.id,
        "version":task.version,"candidate":edited.revision(),"undo":task.undo});
    let mut service = Service::new(ws, None);
    let rejected = |s: &mut Service, expected: &str| -> Result<()> {
        let before = Image::read(&s.ws)?;
        let failure = run(s, "rollback", &request).unwrap_err();
        assert!(failure.to_string().contains(expected), "{failure:#}");
        let status = run(s, "status", &json!({"id":task.id}))?;
        // Use the latest version so stale authorization cannot mask a bad intent.
        let resume = json!({"agent":"lead","secret":&sha256_hex(b"lead")[..32],
            "id":task.id,"version":status["version"]});
        let failure = run(s, "resume", &resume).unwrap_err();
        assert!(failure.to_string().contains("no interrupted transaction"));
        assert_eq!(status["phase"], "applied");
        assert_eq!(status["version"], task.version);
        assert_eq!(Image::read(&s.ws)?.files, before.files);
        Ok(())
    };
    let first = service.ws.root.join(&paths[0]);
    fs::write(&first, &original.files[&paths[0]])?;
    rejected(&mut service, "project content changed")?;
    assert_eq!(fs::read(&first)?, original.files[&paths[0]].as_ref());
    assert_eq!(
        fs::read(service.ws.root.join(&paths[1]))?,
        edited.files[&paths[1]].as_ref()
    );
    fs::write(&first, &edited.files[&paths[0]])?;

    {
        let _writer = transaction::lock(&service.ws)?;
        rejected(&mut service, "another Forge write")?;
    }
    let backup = transaction::home(&service.ws)?
        .join("history")
        .join(field(&applied, "undo")?)
        .join("before")
        .join(&paths[1]);
    fs::write(&backup, b"broken")?;
    rejected(&mut service, "backup mismatch")?;
    fs::write(&backup, &original.files[&paths[1]])?;

    let done = run(&mut service, "rollback", &request)?;
    assert_eq!(done["phase"], "rolled_back");
    assert_eq!(Image::read(&service.ws)?.files, original.files);
    Ok(())
}

#[test]
fn only_owner_can_reopen_and_finish_partial_writes_in_either_direction() -> Result<()> {
    for applying in [true, false] {
        let Fixture {
            _temp,
            ws,
            log,
            mut task,
            original,
            edited,
            paths,
        } = Fixture::new()?;
        let root = ws.root.clone();
        let committed = transaction::commit_with_journal(&ws, &original, &edited, |key| {
            task.undo = Some(key.to_owned());
            board::save(&log, &mut task)?;
            if applying {
                fs::write(root.join(&paths[0]), &edited.files[&paths[0]])?;
                bail!("stopped between replacements");
            }
            Ok(())
        });
        let interrupted = if applying {
            committed
        } else {
            let applied = committed?;
            let key = field(&applied, "undo")?;
            transaction::undo_with_prepare(&ws, &edited.revision(), key, || {
                assert!(transaction::lock(&ws).is_err());
                assert_eq!(Image::read(&ws)?.files, edited.files);
                task.phase = Phase::Reverting;
                board::save(&log, &mut task)?;
                fs::write(root.join(&paths[0]), &original.files[&paths[0]])?;
                bail!("stopped between replacements");
            })
        };
        assert!(
            interrupted
                .unwrap_err()
                .to_string()
                .contains("between replacements")
        );
        drop(ws);
        let mut service = Service::new(Workspace::open(&root, None, false)?, None);
        let request = |agent: &str| {
            json!({"agent":agent,"secret":&sha256_hex(agent.as_bytes())[..32],
                         "id":task.id,"version":task.version})
        };
        let interrupted = Image::read(&service.ws)?.revision();
        assert_ne!(interrupted, task.base);
        assert_ne!(interrupted, edited.revision());
        for other in ["editor", "critic"] {
            assert!(run(&mut service, "resume", &request(other)).is_err());
            assert_eq!(Image::read(&service.ws)?.revision(), interrupted);
        }
        let done = run(&mut service, "resume", &request("lead"))?;
        assert_eq!(
            done["phase"],
            if applying { "approved" } else { "rolled_back" }
        );
        assert_eq!(done["undo"].is_null(), applying);
        assert!(run(&mut service, "resume", &request("lead")).is_err());
        assert_eq!(Image::read(&service.ws)?.files, original.files);
        assert_eq!(
            fs::read_dir(transaction::home(&service.ws)?.join("history"))?.count(),
            1
        );
    }
    Ok(())
}

#[test]
fn reconnect_without_the_pinned_game_preserves_each_between_job_boundary() -> Result<()> {
    let Fixture {
        _temp,
        ws,
        log,
        mut task,
        ..
    } = Fixture::new()?;
    let trial = json!({"version":1,"plugin":"user.main","map":"sample/breakwater.map",
        "actors":{"unit":{"owner":"human","type":"APOC"}},"frames":2,
        "assertions":[{"frame":2,"actor":"unit","metric":"health","op":"gt","value":0}]});
    put_file(
        &ws.root,
        Path::new("Scenarios/test.json"),
        &serde_json::to_vec(&trial)?,
    )?;
    let img = Image::read(&ws)?;
    task.base = img.revision();
    task.acceptance = img.acceptance();
    let mut service = Service::new(ws, Some(_temp.path().to_owned()));
    task.deadline = now() + 60_000;
    task.evidence = None;
    for phase in [Phase::Reproducing, Phase::Confirming, Phase::Testing] {
        task.phase = phase;
        task.index = usize::from(phase == Phase::Testing);
        board::save(&log, &mut task)?;
        let before = fingerprint(&task)?;
        let request = json!({"agent":"lead","secret":&sha256_hex(b"lead")[..32],
            "id":task.id,"version":task.version});
        let failure = run(&mut service, "resume", &request).unwrap_err();
        assert_eq!(failure.to_string(), "graphical acceptance requires --game");
        let after = board::read(&log, &task.project, &task.id)?;
        assert_eq!(fingerprint(&after)?, before);
        assert!(after.pending().is_none());
    }
    Ok(())
}
