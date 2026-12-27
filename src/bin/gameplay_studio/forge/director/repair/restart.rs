//! Real journal and repair board with a stopped writer at a file boundary.
use super::*;

#[test]
fn only_owner_can_reopen_and_finish_partial_writes_in_either_direction() -> Result<()> {
    for applying in [true, false] {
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
        let mut task = Repair {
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
        let committed = transaction::commit_with_journal(&ws, &original, &edited, |key| {
            task.undo = Some(key.to_owned());
            board::save(&log, &mut task)?;
            if applying {
                fs::write(root.join(&paths[0]), &edited.files[&paths[0]])?;
                bail!("stopped between replacements");
            }
            Ok(())
        });
        if applying {
            assert!(
                committed
                    .unwrap_err()
                    .to_string()
                    .contains("between replacements")
            );
        } else {
            committed?;
            task.phase = Phase::Reverting;
            board::save(&log, &mut task)?;
            fs::write(root.join(&paths[0]), &original.files[&paths[0]])?;
        }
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
