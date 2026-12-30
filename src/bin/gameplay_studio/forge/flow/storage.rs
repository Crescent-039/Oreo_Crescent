//! One writer per profile. No lock on project edits while the game runs.
use super::*;
use profile::Profile;

pub(super) struct Slot {
    pub profile: Profile,
    path: PathBuf,
    directory: PathBuf,
    before: Option<Vec<u8>>,
    _lease: File,
}

fn read(path: &Path) -> Result<Option<Vec<u8>>> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(Some(read_bounded(path, LIMIT)?)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

fn claim(root: &Path) -> Result<Option<File>> {
    let path = root.join("session.lock");
    if check_path(root, Path::new("session.lock"), true)? {
        ensure!(plain(&path)?.is_file(), "invalid campaign lock");
    }
    let lease = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)?;
    match lease.try_lock() {
        Ok(()) => Ok(Some(lease)),
        Err(fs::TryLockError::WouldBlock) => Ok(None),
        Err(fs::TryLockError::Error(e)) => Err(e.into()),
    }
}

fn directory(ws: &Workspace, c: &Campaign, name: &str, create: bool) -> Result<Option<PathBuf>> {
    definition::identifier(name)?;
    let mut base = transaction::home(ws)?;
    let mut parts = Vec::new();
    if !ws.package.as_ref().is_some_and(|p| p.player_home.is_some()) {
        parts.extend(["Flows".to_owned(), format!("flow-{}-v{}", c.id, c.season)]);
    }
    parts.push(format!("slot-{name}"));
    for leaf in parts {
        if create {
            base = transaction::folder(&base, &leaf)?;
        } else if check_path(&base, Path::new(&leaf), true)? {
            base.push(leaf);
            ensure!(plain(&base)?.is_dir(), "invalid campaign directory");
        } else {
            return Ok(None);
        }
    }
    Ok(Some(base))
}

fn decode(c: &Campaign, name: &str, bytes: Option<&[u8]>) -> Result<Profile> {
    let Some(bytes) = bytes else {
        return Ok(Profile::new(c, name));
    };
    let profile: Profile = serde_json::from_slice(bytes).context("invalid campaign progress")?;
    profile
        .validate(c, name)
        .context("incompatible progress, use another slot or increment season")?;
    Ok(profile)
}

impl Slot {
    // Only migrate an exact package from the old authoring location. Never
    // scan unrelated projects for a similarly named story or copy a live lease.
    pub(super) fn import_legacy(
        ws: &Workspace,
        c: &Campaign,
        name: &str,
        revision: &str,
    ) -> Result<()> {
        if let Some(dir) = directory(ws, c, name, false)?
            && check_path(&dir, Path::new("progress.json"), true)?
        {
            return Ok(());
        }
        let mut dir = ws
            .game
            .as_deref()
            .and_then(Path::parent)
            .context("missing game")?
            .to_path_buf();
        for part in [
            "StudioOutput",
            "Players",
            revision,
            "Flows",
            &format!("flow-{}-v{}", c.id, c.season),
            &format!("slot-{name}"),
        ] {
            if !check_path(&dir, Path::new(part), true)? {
                return Ok(());
            }
            dir.push(part);
            ensure!(plain(&dir)?.is_dir(), "invalid legacy slot");
        }
        let path = dir.join("progress.json");
        if !check_path(&dir, Path::new("progress.json"), true)? {
            return Ok(());
        }
        let Some(_lease) = claim(&dir)? else {
            return Ok(());
        };
        let Some(bytes) = read(&path)? else {
            return Ok(());
        };
        let Ok(mut profile) = decode(c, name, Some(&bytes)) else {
            return Ok(());
        };
        profile.interrupted(c)?;
        // The installer may have replaced the package between mounting it
        // and acquiring write.lock. Re-check only on the actual write path.
        if let Some(pkg) = &ws.package {
            pkg.verify_unchanged(&ws.root)?;
        }
        let mut slot = Self::open(ws, c, name)?;
        ensure!(slot.before.is_none(), "slot was already migrated");
        slot.profile = profile;
        slot.persist(c, name)
    }

    pub(super) fn has_archive(ws: &Workspace, c: &Campaign, name: &str) -> Result<bool> {
        let Some(dir) = directory(ws, c, name, false)? else {
            return Ok(false);
        };
        let Some(bytes) = read(&dir.join("archive.json"))? else {
            return Ok(false);
        };
        // During verification, distinguish a missing backup from one that
        // this edition cannot restore. The library must not strand a backup.
        let profile = decode(c, name, Some(&bytes))?;
        ensure!(!profile.running(), "无效的备份");
        Ok(true)
    }

    pub(super) fn archive(&mut self, c: &Campaign, name: &str, restore: bool) -> Result<()> {
        ensure!(!self.profile.running(), "战役进行中");
        let archive = self.directory.join("archive.json");
        let backup = read(&archive)?;
        let target = if restore {
            let saved = backup.context("找不到备份")?;
            let previous = decode(c, name, Some(&saved))?;
            ensure!(!previous.running(), "无效的备份");
            previous
        } else {
            Profile::new(c, name)
        };
        // Keep both versions, including if writing the replacement fails.
        let current = self.before.as_deref().context("空白档位")?;
        let history = transaction::folder(&self.directory, "History")?;
        let stored = history.join(format!("{}.json", sha256_hex(current)));
        if read(&stored)?.is_none() {
            replace_file(&stored, current)?;
        }
        if !restore {
            // History keeps the exact on-disk bytes. On a recovered session
            // those may still have an active ticket. Only publish the checked,
            // interrupted state as the user-visible, restorable backup.
            replace_file(&archive, &self.encoded(c, name)?)?;
        }
        self.profile.replace_with(target)?;
        self.persist(c, name)
    }

    /// Polling a new or inactive campaign neither creates a slot nor competes
    /// with the writer. An active record may outlive a crashed coordinator.
    pub fn query(ws: &Workspace, c: &Campaign, name: &str) -> Result<Profile> {
        let Some(dir) = directory(ws, c, name, false)? else {
            return Ok(Profile::new(c, name));
        };
        let path = dir.join("progress.json");
        let mut profile = decode(c, name, read(&path)?.as_deref())?;
        if profile.running()
            && let Some(_lease) = claim(&dir)?
        {
            // The writer may have settled between our read and try_lock.
            // Only declare an interruption if still active under the lease.
            profile = decode(c, name, read(&path)?.as_deref())?;
            profile.interrupted(c)?;
        }
        Ok(profile)
    }

    pub fn open(ws: &Workspace, c: &Campaign, name: &str) -> Result<Self> {
        let dir = directory(ws, c, name, true)?.context("missing campaign directory")?;
        let lease = claim(&dir)?.context("conflict: another worker owns this campaign slot")?;
        let path = dir.join("progress.json");
        let before = read(&path)?;
        let mut profile = decode(c, name, before.as_deref())?;
        profile.interrupted(c)?;
        Ok(Self {
            profile,
            path,
            directory: dir.canonicalize()?,
            before,
            _lease: lease,
        })
    }

    fn encoded(&self, c: &Campaign, name: &str) -> Result<Vec<u8>> {
        self.profile.validate(c, name)?;
        let bytes = serde_json::to_vec_pretty(&self.profile)?;
        ensure!(bytes.len() <= LIMIT, "campaign progress exceeds limit");
        Ok(bytes)
    }

    pub fn persist(&mut self, c: &Campaign, name: &str) -> Result<()> {
        let bytes = self.encoded(c, name)?;
        let dir = self.path.parent().context("missing campaign directory")?;
        ensure!(
            plain(dir)?.is_dir() && dir.canonicalize()? == self.directory,
            "conflict: campaign directory changed outside Studio"
        );
        ensure!(
            read(&self.path)? == self.before,
            "conflict: campaign progress changed outside Studio"
        );
        replace_file(&self.path, &bytes)?;
        self.before = Some(bytes);
        Ok(())
    }
}
