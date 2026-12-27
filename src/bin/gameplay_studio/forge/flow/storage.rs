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
    for leaf in [
        "Flows".to_owned(),
        format!("flow-{}-v{}", c.id, c.season),
        format!("slot-{name}"),
    ] {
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

    pub fn persist(&mut self, c: &Campaign, name: &str) -> Result<()> {
        self.profile.validate(c, name)?;
        let bytes = serde_json::to_vec_pretty(&self.profile)?;
        ensure!(bytes.len() <= LIMIT, "campaign progress exceeds limit");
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
