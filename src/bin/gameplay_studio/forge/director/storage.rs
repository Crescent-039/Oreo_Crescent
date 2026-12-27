//! Scope all metadata to the workshop output, never the source tree. A small,
//! atomically replaced board points to immutable candidate edit payloads.
use super::*;
use std::time::{Duration, Instant};

pub(super) fn directory(ws: &Workspace) -> Result<PathBuf> {
    transaction::folder(&transaction::home(ws)?, "director")
}

pub(super) fn agent(s: &str) -> Result<&str> {
    ensure!(
        (1..=48).contains(&s.len())
            && s.as_bytes()[0].is_ascii_lowercase()
            && s.bytes()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || b"._-".contains(&c)),
        "agent must begin with a-z and contain only a-z, 0-9, dot, dash or underscore"
    );
    Ok(s)
}

fn actor_path(dir: &Path, name: &str) -> Result<PathBuf> {
    let key = sha256_hex(agent(name)?.as_bytes());
    Ok(transaction::folder(dir, "actors")?.join(format!("{key}.json")))
}

pub(super) fn publish(path: &Path, bytes: &[u8]) -> Result<()> {
    let mut temp = tempfile::NamedTempFile::new_in(path.parent().context("missing parent")?)?;
    temp.write_all(bytes)?;
    temp.as_file().sync_all()?;
    if let Err(e) = temp.persist_noclobber(path) {
        ensure!(
            e.error.kind() == std::io::ErrorKind::AlreadyExists
                && read_bounded(path, bytes.len()).is_ok_and(|old| old == bytes),
            "conflict: immutable record already differs or cannot be created"
        );
    }
    Ok(())
}

pub(super) fn register(dir: &Path, p: &Value) -> Result<Value> {
    let name = field(p, "agent")?;
    let path = actor_path(dir, name)?;
    let secret = if p.get("secret").is_some() {
        field(p, "secret")?.to_owned()
    } else {
        sessions::id()?
    };
    ensure!(
        hex(&secret, 32),
        "expected a random 32 digit lowercase hex secret"
    );
    let digest = sha256_hex(secret.as_bytes());
    publish(
        &path,
        &serde_json::to_vec(&json!({"agent":name,"digest":digest}))?,
    )?;
    Ok(json!({"agent":name,"secret":secret}))
}

pub(super) fn identity(dir: &Path, name: &str) -> Result<String> {
    let row: Value = serde_json::from_slice(
        &read_bounded(&actor_path(dir, name)?, 512)
            .context("register the collaborator before use")?,
    )?;
    let digest = field(&row, "digest")?;
    ensure!(
        row["agent"] == name && hex(digest, 64),
        "invalid collaborator record"
    );
    Ok(digest.to_owned())
}

pub(super) fn authenticate(dir: &Path, p: &Value) -> Result<String> {
    let secret = field(p, "secret")?;
    let digest = identity(dir, field(p, "agent")?)?;
    ensure!(
        hex(secret, 32) && digest == sha256_hex(secret.as_bytes()),
        "invalid collaborator secret"
    );
    Ok(digest)
}

fn payload(dir: &Path, key: &str) -> Result<PathBuf> {
    ensure!(hex(key, 64), "invalid edit key");
    Ok(transaction::folder(dir, "edits")?.join(format!("{key}.json")))
}

pub(super) fn put_edits(dir: &Path, edits: &Value) -> Result<String> {
    ensure!(
        edits
            .as_array()
            .is_some_and(|v| (1..=160).contains(&v.len())),
        "expected 1..160 edits"
    );
    let bytes = serde_json::to_vec(edits)?;
    ensure!(
        bytes.len() <= MAX_EDITS_BYTES,
        "director edit limit is 14 MiB"
    );
    let key = sha256_hex(&bytes);
    publish(&payload(dir, &key)?, &bytes)?;
    Ok(key)
}

pub(super) fn edits(dir: &Path, key: &str) -> Result<Value> {
    let bytes = read_bounded(&payload(dir, key)?, MAX_EDITS_BYTES)?;
    ensure!(sha256_hex(&bytes) == key, "stored edits changed");
    Ok(serde_json::from_slice(&bytes)?)
}

fn board_path(dir: &Path, id: &str) -> Result<PathBuf> {
    ensure!(hex(id, 32), "invalid goal ID");
    Ok(dir.join(format!("{id}.json")))
}

pub(super) fn lock(dir: &Path, id: &str) -> Result<File> {
    let leaf = format!("{id}.lock");
    if check_path(dir, Path::new(&leaf), true)? {
        ensure!(plain(&dir.join(&leaf))?.is_file(), "invalid goal lock");
    }
    let file = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(dir.join(&leaf))?;
    let start = Instant::now();
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(file),
            Err(fs::TryLockError::WouldBlock) => {
                ensure!(
                    start.elapsed() < Duration::from_secs(5),
                    "conflict: goal is busy"
                );
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(fs::TryLockError::Error(e)) => return Err(e.into()),
        }
    }
}

// Catch partial copies and accidental edits to an otherwise well-formed
// board. An OS user able to replace all local files is still trusted.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Board<T> {
    sha256: String,
    data: T,
}

fn encode(goal: &Goal) -> Result<Vec<u8>> {
    let sha256 = sha256_hex(&serde_json::to_vec(goal)?);
    Ok(serde_json::to_vec(&Board { sha256, data: goal })?)
}

fn decode(bytes: &[u8], project: &str, id: &str) -> Result<Goal> {
    let saved: Board<Goal> = serde_json::from_slice(bytes).context("invalid director record")?;
    let goal = saved.data;
    ensure!(
        sha256_hex(&serde_json::to_vec(&goal)?) == saved.sha256,
        "director record checksum changed"
    );
    ensure!(
        goal.schema == 1
            && goal.project == project
            && goal.id == id
            && hex(&goal.base, 64)
            && goal.version > 0
            && goal.version < u64::MAX
            && (1..=MAX_TASKS).contains(&goal.tasks.len())
            && (1..=16).contains(&goal.criteria.len())
            && goal.retries <= 2
            && goal.decisions.len() <= 64
            && goal.coordinator != goal.reviewer
            && goal.coordinator_hash != goal.reviewer_hash
            && hex(&goal.coordinator_hash, 64)
            && hex(&goal.reviewer_hash, 64)
            && hex(&goal.queue_nonce, 32)
            && goal.history.len() <= 64,
        "invalid goal identity, version or limits"
    );
    for (i, t) in goal.tasks.iter().enumerate() {
        ensure!(
            t.id == format!("t{}", i + 1)
                && t.serial > 0
                && t.serial < u64::MAX
                && t.after
                    .iter()
                    .all(|id| goal.tasks[..i].iter().any(|a| &a.id == id))
                && t.owner.as_deref() != Some(&goal.reviewer)
                && t.lease_hash
                    .as_ref()
                    .is_none_or(|k| hex(k, 64) && t.owner.is_some() && t.reserved.is_none())
                && t.checkpoint.as_ref().is_none_or(
                    |k| hex(k, 64) && (t.draft_candidate.is_some() || t.candidate.is_some())
                )
                && [&t.draft, &t.draft_candidate, &t.candidate]
                    .into_iter()
                    .flatten()
                    .all(|k| hex(k, 64))
                && (t.candidate.is_none()
                    || (t.owner.is_some()
                        && t.draft.is_some()
                        && t.lease_hash.is_none()
                        && goal.ready(t))),
            "invalid dependency or author for task {}",
            i + 1
        );
    }
    let merged = !matches!(goal.phase, Phase::Work | Phase::Conflict);
    let tested = merged && goal.phase != Phase::Combined;
    let proven = tested && !matches!(goal.phase, Phase::Testing | Phase::Failed);
    let reviewed = proven && goal.phase != Phase::Review;
    let writing = matches!(
        goal.phase,
        Phase::Applying | Phase::Applied | Phase::Reverting | Phase::RolledBack
    );
    ensure!(
        goal.combined.is_some() == merged
            && goal.candidate.is_some() == merged
            && (!merged || goal.tasks.iter().all(|t| t.candidate.is_some()))
            && goal.run.is_some() == tested
            && goal.evidence.is_some() == proven
            && goal.receipt.is_object() == proven
            && goal.review.is_object() == reviewed
            && goal.undo.is_some() == writing
            && [
                &goal.combined,
                &goal.candidate,
                &goal.evidence,
                &goal.undo,
                &goal.baseline,
                &goal.quality_baseline
            ]
            .into_iter()
            .flatten()
            .all(|k| hex(k, 64)),
        "inconsistent director phase or content identity"
    );
    if let Some(r) = &goal.run {
        ensure!(
            r.attempt <= goal.retries
                && hex(&r.id, 32)
                && hex(&r.digest, 64)
                && hex(&r.key, 64)
                && hex(&r.runtime, 64),
            "invalid run identity"
        );
    }
    Ok(goal)
}

pub(super) fn read(dir: &Path, project: &str, id: &str) -> Result<Goal> {
    decode(
        &read_bounded(&board_path(dir, id)?, MAX_GOAL_BYTES)?,
        project,
        id,
    )
}

pub(super) struct Record {
    path: PathBuf,
    parent: PathBuf,
    before: Option<Vec<u8>>,
    _lock: File,
}

impl Record {
    pub(super) fn create(dir: &Path, goal: &mut Goal) -> Result<()> {
        let path = board_path(dir, &goal.id)?;
        let mut record = Self {
            path,
            parent: dir.canonicalize()?,
            before: None,
            _lock: lock(dir, &goal.id)?,
        };
        record.save(goal, "create", json!({}))
    }

    pub(super) fn open(dir: &Path, project: &str, id: &str) -> Result<(Self, Goal)> {
        let path = board_path(dir, id)?;
        ensure!(plain(&path)?.is_file(), "unknown goal");
        let guard = lock(dir, id)?;
        let bytes = read_bounded(&path, MAX_GOAL_BYTES)?;
        let goal = decode(&bytes, project, id)?;
        Ok((
            Self {
                path,
                parent: dir.canonicalize()?,
                before: Some(bytes),
                _lock: guard,
            },
            goal,
        ))
    }

    pub(super) fn save(&mut self, goal: &mut Goal, op: &str, mut event: Value) -> Result<()> {
        goal.updated = now();
        goal.version = goal
            .version
            .checked_add(1)
            .context("goal version exhausted")?;
        event["at"] = json!(goal.updated);
        event["version"] = json!(goal.version);
        event["op"] = json!(op);
        if goal.history.len() >= 64 {
            goal.history.remove(0);
        }
        goal.history.push(event);
        let bytes = encode(goal)?;
        ensure!(bytes.len() <= MAX_GOAL_BYTES, "goal record exceeds 2 MiB");
        decode(&bytes, &goal.project, &goal.id)?;
        let parent = self.path.parent().context("missing director directory")?;
        ensure!(
            plain(parent)?.is_dir() && parent.canonicalize()? == self.parent,
            "conflict: director directory changed"
        );
        if let Some(before) = &self.before {
            journal::replace_checked(&self.path, &bytes, || {
                ensure!(
                    &read_bounded(&self.path, MAX_GOAL_BYTES)? == before,
                    "conflict: goal changed outside the coordinator"
                );
                Ok(())
            })?;
        } else {
            publish(&self.path, &bytes)?;
        }
        self.before = Some(bytes);
        Ok(())
    }
}
