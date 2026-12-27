//! Interrupted coordinator transactions. A mixed tree can be put back only
//! when every destination is still an exact before/after image, all backups
//! are intact and their combination reproduces the original whole project.
//! Never roll an unverified candidate forward.
use super::*;

pub(super) fn journal(ws: &Workspace, key: &str) -> Result<(PathBuf, Value)> {
    ensure!(
        key.len() == 64 && key.bytes().all(|c| c.is_ascii_hexdigit()),
        "invalid undo ID"
    );
    let root = home(ws)?;
    let path = Path::new("history").join(key);
    check_path(&root, &path, false)?;
    let dir = root.join(path);
    let raw = read_bounded(&dir.join("journal.json"), 1 << 20)?;
    ensure!(sha256_hex(&raw) == key, "journal mismatch");
    let j: Value = serde_json::from_slice(&raw)?;
    ensure!(
        j["project"] == ws.name
            && j["entries"]
                .as_object()
                .is_some_and(|files| (1..=512).contains(&files.len())),
        "invalid transaction journal"
    );
    Ok((dir, j))
}

pub(in super::super) fn checked_journal(
    ws: &Workspace,
    key: &str,
    base: &str,
    candidate: &str,
) -> Result<()> {
    let (_, j) = journal(ws, key)?;
    ensure!(
        j["base"] == base && j["next"] == candidate,
        "conflict: unrelated transaction journal"
    );
    Ok(())
}

pub(super) fn previous(dir: &Path, name: &str, entry: &Value) -> Result<Option<Vec<u8>>> {
    if entry["before"].is_null() {
        return Ok(None);
    }
    let prior = Path::new("before").join(name);
    check_path(dir, &prior, false)?;
    let data = read_bounded(&dir.join(prior), SINGLE)?;
    ensure!(
        entry["before"] == sha256_hex(&data),
        "backup mismatch: {name}"
    );
    Ok(Some(data))
}

/// Call only from an authenticated coordinator with its record locked.
/// The workspace writer lock serializes enumeration, validation and rollback.
pub(in super::super) fn reconcile(
    ws: &Workspace,
    key: &str,
    base: &str,
    candidate: &str,
    scoped: Option<&[String]>,
) -> Result<String> {
    let _guard = lock(ws)?;
    let (dir, j) = journal(ws, key)?;
    ensure!(
        j["base"] == base && j["next"] == candidate,
        "conflict: unrelated transaction journal"
    );
    let entries = j["entries"]
        .as_object()
        .context("missing transaction entries")?;
    if let Some(paths) = scoped {
        ensure!(
            paths.len() == entries.len() && entries.keys().all(|k| paths.contains(k)),
            "conflict: different authorized paths"
        );
    }
    let live = Image::read(ws)?;
    let rev = live.revision();
    let mut original = live.clone();
    let mut changes = Vec::new();
    for (name, entry) in entries {
        safe(name)?;
        let data = current(ws, name)?;
        ensure!(
            data.as_deref() == live.files.get(name).map(AsRef::as_ref),
            "conflict: destination outside the current inventory: {name}"
        );
        let hash = data.as_deref().map(sha256_hex);
        let before = entry["before"].as_str();
        if hash.as_deref() == before {
            continue;
        }
        ensure!(
            hash.is_some() && hash.as_deref() == entry["after"].as_str(),
            "conflict: unexpected edit in {name}"
        );
        changes.push(name.clone());
    }
    if rev == candidate {
        ensure!(
            changes.len() == entries.len(),
            "conflict: inconsistent candidate"
        );
        return Ok(rev);
    }
    if rev == base {
        ensure!(changes.is_empty(), "conflict: inconsistent original");
        return Ok(rev);
    }
    ensure!(
        !changes.is_empty() && changes.len() < entries.len(),
        "conflict: unrelated project changes"
    );
    for (name, entry) in entries {
        // Coordinator repairs can only replace existing files. Do not infer
        // ownership of creations that might not yet appear in a manifest.
        let bytes = previous(&dir, name, entry)?
            .context("conflict: inspect interrupted file creation manually")?;
        original.files.insert(name.clone(), bytes.into());
    }
    ensure!(
        original.revision() == base,
        "conflict: outside edits prevent recovery"
    );
    snapshot(ws, &rev)?;
    // Do not undo a successful restore if interrupted again. Each remaining
    // file is still classified by the same journal at the next attempt.
    rollback(ws, &live, &original, &changes)?;
    snapshot(ws, base)?;
    Ok(base.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn partial_rollback_refuses_foreign_changes_and_preserves_the_first_journal() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path().join("Mods/Test");
        create_project(&root)?;
        let ws = Workspace::open(&root, None, false)?;
        let original = Image::read(&ws)?;
        let paths = original
            .files
            .keys()
            .filter(|k| !k.ends_with(".toml"))
            .take(3)
            .cloned()
            .collect::<Vec<_>>();
        ensure!(paths.len() >= 2, "fixture needs two files");
        let mut changed = original.clone();
        for name in &paths[..2] {
            let mut bytes = original.files[name].to_vec();
            bytes.extend_from_slice(b"\n\n");
            changed.files.insert(name.clone(), bytes.into());
        }
        let applied = commit_with_journal(&ws, &original, &changed, |_| Ok(()))?;
        let base = original.revision();
        let next = changed.revision();
        let key = field(&applied, "undo")?;
        let retry = || reconcile(&ws, key, &base, &next, Some(&paths[..2]));
        assert_eq!(retry()?, next);
        fs::write(root.join(&paths[1]), &original.files[&paths[1]])?;
        let mix = Image::read(&ws)?.revision();
        assert!(mix != base && mix != next);
        assert!(reconcile(&ws, key, &base, &next, Some(&paths[1..2])).is_err());
        let backup = home(&ws)?
            .join("history")
            .join(key)
            .join("before")
            .join(&paths[1]);
        fs::write(&backup, b"broken")?;
        assert!(retry().is_err());
        assert_eq!(Image::read(&ws)?.revision(), mix);
        fs::write(&backup, &original.files[&paths[1]])?;
        let foreign = root.join(&paths[1]);
        let mut bytes = original.files[&paths[1]].to_vec();
        bytes.extend_from_slice(b"  \n");
        fs::write(&foreign, &bytes)?;
        assert!(retry().is_err());
        assert_eq!(fs::read(&foreign)?, bytes);
        assert_eq!(
            fs::read(root.join(&paths[0]))?,
            changed.files[&paths[0]].as_ref()
        );
        fs::write(&foreign, &original.files[&paths[1]])?;
        let extra = root.join("Scenarios");
        fs::create_dir_all(&extra)?;
        fs::write(extra.join("external.json"), b"{}")?;
        assert!(retry().is_err());
        assert_eq!(
            fs::read(root.join(&paths[0]))?,
            changed.files[&paths[0]].as_ref()
        );
        fs::remove_file(extra.join("external.json"))?;
        assert_eq!(retry()?, base);
        assert_eq!(retry()?, base);
        assert_eq!(Image::read(&ws)?.files, original.files);
        Ok(())
    }
}
