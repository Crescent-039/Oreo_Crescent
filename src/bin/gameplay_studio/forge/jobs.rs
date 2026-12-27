//! Durable local jobs. Submitting only writes a bounded recipe and starts
//! this same executable. Workers own their isolated worlds, so closing the
//! GUI, a socket or a --rpc parent cannot discard an in-flight result.
use super::*;
use std::{
    fs::OpenOptions,
    time::{Duration, Instant},
};
mod records;
mod worker;
pub(crate) use worker::{Task, work};

const MAX_STEPS: usize = 64;
const MAX_ACTIVE: usize = 12;
const MAX_RESULT: usize = 16 << 20;
const JOB_ARGS: &str = "base steps label? key? edits? candidate? keepGoing? continuation?";
const HEADLESS: &[&str] = &[
    "project.index",
    "project.check",
    "project.plan",
    "catalog.query",
    "catalog.describe",
    "quality.plan",
    "map.patch",
    "map.decorate",
    "map.playability",
    "map.analyze",
    "map.list",
    "asset.list",
    "asset.plan",
    "asset.inspect",
    "asset.diagnose",
    "asset.audit",
    "visual.asset",
    "test.suite",
    "test.generate",
    "test.minimize",
    "test.sweep",
    "test.compare",
    "pack.build",
    "pack.verify",
    "pack.diff",
    "acceptance.list",
];
const GRAPHICS: &[&str] = &[
    "repair.check",
    "provenance.capture",
    "blind.run",
    "blind.control",
    "blind.replay",
    "acceptance.suite",
    "acceptance.run",
    "test.parity",
    "trial.run",
    "trial.suite",
    "trial.play",
    "project.verify",
    "quality.run",
    "pack.play",
    "pack.inputs",
];

fn now() -> u64 {
    time_id().saturating_div(1_000_000) as u64
}
fn active(status: &Value) -> bool {
    matches!(
        status["state"].as_str(),
        Some("queued" | "working" | "waiting" | "cancelling")
    )
}
fn job_id(id: &str) -> bool {
    id.len() == 32
        && id
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}
fn digest(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}
fn directory(ws: &Workspace) -> Result<PathBuf> {
    transaction::folder(&transaction::home(ws)?, "jobs")
}
fn location(ws: &Workspace, id: &str) -> Result<PathBuf> {
    ensure!(job_id(id), "invalid job ID");
    let dir = directory(ws)?.join(id);
    ensure!(plain(&dir)?.is_dir(), "unknown job");
    Ok(dir)
}
fn read_json(path: &Path, limit: usize) -> Result<Value> {
    ensure!(plain(path)?.is_file(), "expected a regular receipt");
    Ok(serde_json::from_slice(&read_bounded(path, limit)?)?)
}
fn atomic(dir: &Path, leaf: &str, v: &Value) -> Result<()> {
    let path = dir.join(leaf);
    if fs::symlink_metadata(&path).is_ok() {
        ensure!(plain(&path)?.is_file(), "expected only regular receipts")
    }
    let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
    let data = serde_json::to_vec(v)?;
    ensure!(data.len() <= MAX_RESULT, "job receipt exceeds 16 MiB");
    tmp.write_all(&data)?;
    tmp.as_file().sync_data()?;
    tmp.persist(path)?;
    Ok(())
}
fn acquire(dir: &Path, leaf: &str) -> Result<Option<File>> {
    let lock = dir.join(leaf);
    if fs::symlink_metadata(&lock).is_ok() {
        ensure!(plain(&lock)?.is_file(), "invalid job lock")
    }
    let f = OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .truncate(false)
        .open(lock)?;
    match f.try_lock() {
        Ok(()) => Ok(Some(f)),
        Err(std::fs::TryLockError::WouldBlock) => Ok(None),
        Err(e) => Err(anyhow!("cannot inspect task owner: {e}")),
    }
}
fn guard(dir: &Path) -> Result<File> {
    let start = Instant::now();
    loop {
        if let Some(lock) = acquire(dir, "submit.lock")? {
            return Ok(lock);
        }
        ensure!(
            start.elapsed() < Duration::from_secs(5),
            "conflict: busy job queue"
        );
        std::thread::sleep(Duration::from_millis(10))
    }
}

fn validate(p: &Value) -> Result<bool> {
    object(p, JOB_ARGS)?;
    sessions::label(p)?;
    ensure!(
        digest(field(p, "base")?),
        "job requires the full project revision"
    );
    ensure!(
        p.get("edits").is_some() == p.get("candidate").is_some(),
        "submit both edits and candidate"
    );
    if let Some(v) = p.get("edits") {
        ensure!(
            v.as_array().is_some_and(|e| (1..=160).contains(&e.len()))
                && digest(field(p, "candidate")?),
            "invalid candidate"
        );
    }
    if let Some(k) = p.get("key") {
        let key = k.as_str().context("key must be a string")?;
        ensure!(
            (1..=128).contains(&key.len()) && !key.chars().any(char::is_control),
            "invalid idempotency key"
        );
    }
    ensure!(
        p.get("keepGoing").is_none_or(Value::is_boolean),
        "keepGoing must be boolean"
    );
    if let Some(next) = p.get("continuation") {
        // Only trusted coordinators add this field; job.submit does not
        // expose it. No callback URL, code, credential or arbitrary method.
        object(next, "kind id deadline?")?;
        ensure!(
            job_id(field(next, "id")?) && matches!(field(next, "kind")?, "repair" | "director"),
            "invalid continuation"
        );
        if next["kind"] == "repair" {
            ensure!(next["deadline"].is_u64(), "missing repair deadline");
        }
    }
    let steps = p["steps"].as_array().context("steps must be an array")?;
    ensure!(
        (1..=MAX_STEPS).contains(&steps.len()),
        "expected 1..{MAX_STEPS} job steps"
    );
    let mut rendered = false;
    let methods = interface();
    for step in steps {
        object(step, "method params?")?;
        let method = field(step, "method")?;
        rendered |= GRAPHICS.contains(&method);
        ensure!(
            HEADLESS.contains(&method)
                || GRAPHICS.contains(&method)
                || method.starts_with("player.")
                || method.starts_with("sim."),
            "method cannot be used in an isolated job: {method}"
        );
        let info = &methods["methods"][method];
        ensure!(info.is_object(), "unknown job method {method}");
        let params = step.get("params").cloned().unwrap_or_else(|| json!({}));
        let obj = params
            .as_object()
            .context("step params must be an object")?;
        let required = info["required"]
            .as_array()
            .context("missing method signature")?;
        let optional = info["optional"]
            .as_array()
            .context("missing method signature")?;
        sessions::check_isolated(&params)?;
        for name in obj.keys() {
            ensure!(
                required.iter().chain(optional).any(|field| field == name),
                "unexpected {method} argument {name}"
            );
        }
        for name in required {
            let name = name.as_str().unwrap_or_default();
            ensure!(
                obj.contains_key(name) || method == "pack.build" && name == "base",
                "missing {method} argument {name}"
            );
        }
    }
    Ok(rendered)
}

fn read_status(dir: &Path) -> Result<Value> {
    let status = read_json(&dir.join("status.json"), 1 << 20)?;
    let id = dir
        .file_name()
        .and_then(|s| s.to_str())
        .context("job path")?;
    ensure!(
        status["id"] == id
            && status["created"].is_u64()
            && status["results"]
                .as_array()
                .is_some_and(|r| r.len() <= MAX_STEPS)
            && (active(&status)
                || matches!(
                    status["state"].as_str(),
                    Some("passed" | "failed" | "cancelled" | "interrupted")
                )),
        "inconsistent job receipt"
    );
    Ok(status)
}

fn public(dir: &Path) -> Result<Value> {
    let mut status = read_status(dir)?;
    if active(&status) {
        // During initial handoff the parent has not necessarily spawned yet.
        // A running owner always holds this file until the terminal receipt.
        let stamp = status["created"].as_u64().unwrap_or(0);
        if (status["worker"].is_number() || now().saturating_sub(stamp) > 30_000)
            && let Some(_lock) = acquire(dir, "owner.lock")?
        {
            status = read_status(dir)?;
            if active(&status) {
                status["state"] = json!("interrupted");
                status["error"] = json!("worker stopped before publishing the terminal receipt");
                status["ok"] = json!(false);
                status["ended"] = json!(now());
                // The owner lock is held until this is durable. A severely
                // delayed worker can no longer start a job we offered to retry.
                atomic(dir, "status.json", &status)?;
            }
        }
        if active(&status) && dir.join("cancel").try_exists()? {
            status["state"] = json!("cancelling")
        }
    }
    Ok(status)
}

fn inspect(dir: &Path) -> Value {
    public(dir).unwrap_or_else(|e| {
        // Keep an unreadable entry inspectable without rewriting the original
        // evidence or taking the rest of the queue down with it.
        let owner = dir.join("owner.lock").exists()
            && acquire(dir, "owner.lock").is_ok_and(|l| l.is_none());
        json!({"id":dir.file_name().and_then(|n|n.to_str()),"state":"corrupt",
            "label":"任务记录受损","ownerActive":owner,"results":[],"ok":false,"saved":false,
            "error":format!("{e:#}").chars().take(450).collect::<String>()})
    })
}

fn occupied(status: &Value) -> bool {
    active(status) || (status["state"] == "corrupt" && status["ownerActive"] == true)
}

fn list(ws: &Workspace) -> Result<Vec<Value>> {
    list_from(&directory(ws)?)
}

fn list_from(dir: &Path) -> Result<Vec<Value>> {
    let mut jobs = Vec::new();
    for entry in fs::read_dir(&dir)? {
        let entry = entry?;
        if !job_id(&entry.file_name().to_string_lossy()) {
            continue;
        }
        let path = entry.path();
        if !plain(&path).is_ok_and(|m| m.is_dir()) {
            continue;
        }
        let mut row = inspect(&path);
        let mut grades = serde_json::Map::new();
        for receipt in row["results"].as_array().into_iter().flatten() {
            let Some(method) = receipt["method"].as_str() else {
                continue;
            };
            let grade = grades
                .entry(method.to_owned())
                .or_insert_with(|| json!({"ok":true,"count":0}));
            if method == "provenance.capture" && receipt["ok"] == true {
                grade["latestCapture"] = receipt["index"].clone();
            }
            if receipt["ok"] != true {
                grade["ok"] = json!(false);
            }
            // Do not promote older unscoped receipts, partial cases or a
            // test of an arbitrary package to a full saved-project grade.
            grade["full"] = json!(grade["full"] != false && receipt["full"] == true);
            if grade["package"].is_string() && grade["package"] != receipt["package"] {
                grade["full"] = json!(false);
            }
            grade["count"] = json!(grade["count"].as_u64().unwrap_or_default() + 1);
            if receipt["total"].is_number() {
                grade["passed"] = receipt["passed"].clone();
                grade["total"] = receipt["total"].clone();
            }
            if receipt["package"].is_string() {
                grade["package"] = receipt["package"].clone();
            }
        }
        row.as_object_mut()
            .context("invalid receipt")?
            .remove("results");
        row["grades"] = Value::Object(grades);
        jobs.push(row);
    }
    jobs.sort_by_key(|r| std::cmp::Reverse(r["created"].as_u64().unwrap_or_default()));
    Ok(jobs)
}

fn spawn(s: &Service, id: &str, hash: &str) -> Result<()> {
    let mut cmd = Command::new(std::env::current_exe()?);
    cmd.arg("--mod")
        .arg(&s.ws.root)
        .args(["--json", "--job-worker"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    if let Some(game) = &s.ws.game {
        cmd.arg("--game").arg(game);
    }
    if let Some(data) = &s.data {
        cmd.arg("--data").arg(data);
    }
    let mut child = cmd.spawn()?;
    let result = child
        .stdin
        .take()
        .context("no worker input")?
        .write_all(&serde_json::to_vec(&json!({"id":id,"digest":hash}))?);
    std::thread::Builder::new()
        .name("forge-reap".into())
        .spawn(move || {
            let _ = child.wait();
        })?;
    result?;
    Ok(())
}

fn submit(s: &Service, request: &Value, parent: Option<&str>) -> Result<Value> {
    let rendered = validate(request)?;
    let root = directory(&s.ws)?;
    let _guard = guard(&root)?;
    let id = if let Some(key) = request["key"].as_str() {
        sha256_hex(key.as_bytes())[..32].to_owned()
    } else {
        sessions::id()?
    };
    let path = root.join(&id);
    let bytes = serde_json::to_vec(request)?;
    ensure!(bytes.len() <= MAX_RESULT, "recipe too large");
    let hash = sha256_hex(&bytes);
    if fs::symlink_metadata(&path).is_ok() {
        let dir = location(&s.ws, &id)?;
        ensure!(
            read_bounded(&dir.join("request.json"), MAX_RESULT)? == bytes,
            "conflict: idempotency key already has a different recipe"
        );
        let mut out = public(&dir)?;
        out["reused"] = json!(true);
        return Ok(out);
    }
    ensure!(
        list(&s.ws)?.iter().filter(|v| occupied(v)).count() < MAX_ACTIVE,
        "queue full, inspect job.list"
    );
    let rev = field(request, "base")?;
    let revision = request["candidate"].as_str().unwrap_or(rev);
    let mut state = json!({"id":id,"label":sessions::label(request)?,"state":"queued","base":rev,"revision":revision,
        "digest":hash,"created":now(),"attemptOf":parent,"rendered":rendered,"finished":0,
        "total":request["steps"].as_array().unwrap().len(),"results":[],"saved":false});
    let tmp = tempfile::tempdir_in(&root)?;
    put_file(tmp.path(), Path::new("request.json"), &bytes)?;
    atomic(tmp.path(), "status.json", &state)?;
    fs::rename(tmp.path(), &path)?;
    if let Err(e) = spawn(s, &id, &hash) {
        state["state"] = json!("failed");
        state["error"] = json!(format!("start worker: {e:#}"));
        atomic(&path, "status.json", &state)?;
    }
    Ok(state)
}

pub(super) fn run(s: &Service, op: &str, p: &Value) -> Result<Value> {
    match op {
        "describe" => Ok(
            json!({"steps":MAX_STEPS,"active":MAX_ACTIVE,"headless":HEADLESS,"graphics":GRAPHICS,
            "other":["sim.*","player.*"],"lanes":{"simulation":2,"graphics":1},
            "states":["queued","waiting","working","cancelling","cancelled","failed","passed","interrupted","corrupt"],
            "usage":"Use base and optional edits+candidate. key deduplicates identical submissions. Poll job.status. Each step is {method,params?}. pack.build defaults to the pinned revision; use id=$build for a following pack.verify/play. job.retry replays the original input in a fresh worker. Local recipes and results may contain private draft source."}),
        ),
        "submit" => submit(s, p, None),
        "note" | "notes" => records::note(&s.ws, p, op == "note"),
        "list" => {
            let limit = number(p, "limit", 1, 256, 36)? as usize;
            let mut jobs = list(&s.ws)?;
            let total = jobs.len();
            let running = jobs.iter().filter(|v| occupied(v)).count();
            jobs.truncate(limit);
            Ok(json!({"jobs":jobs,"total":total,"active":running}))
        }
        _ => {
            let id = field(p, "id")?;
            let dir = location(&s.ws, id)?;
            if op == "status" {
                return Ok(inspect(&dir));
            }
            let status = public(&dir)?;
            match op {
                "result" => {
                    let index = number(p, "step", 0, (MAX_STEPS - 1) as u64, 0)? as usize;
                    let summary = &status["results"][index];
                    let hash =
                        field(summary, "sha256").context("step has no persisted result yet")?;
                    let bytes = read_bounded(&dir.join(format!("step-{index}.json")), MAX_RESULT)?;
                    ensure!(sha256_hex(&bytes) == hash, "step receipt changed");
                    Ok(serde_json::from_slice(&bytes)?)
                }
                "cancel" => {
                    if active(&status) {
                        match File::create_new(dir.join("cancel")) {
                            Ok(_) => {}
                            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                            Err(e) => return Err(e.into()),
                        }
                    }
                    public(&dir)
                }
                "retry" => {
                    ensure!(!active(&status), "conflict: original job is still active");
                    let bytes = read_bounded(&dir.join("request.json"), MAX_RESULT)?;
                    ensure!(sha256_hex(&bytes) == status["digest"], "recipe changed");
                    let mut next: Value = serde_json::from_slice(&bytes)?;
                    ensure!(
                        next.get("continuation").is_none(),
                        "use the owning coordinator to resume this job"
                    );
                    next.as_object_mut()
                        .context("invalid recipe")?
                        .remove("key");
                    if let Some(key) = p.get("key") {
                        next["key"] = key.clone()
                    }
                    submit(s, &next, Some(id))
                }
                _ => bail!("unknown job operation"),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn isolates_corrupt_workers_and_persists_abandoned_jobs() {
        let queue = tempfile::tempdir().unwrap();
        let path = queue.path().join("a".repeat(32));
        let broken = queue.path().join("b".repeat(32));
        fs::create_dir(&path).unwrap();
        fs::create_dir(&broken).unwrap();
        atomic(
            &path,
            "status.json",
            &json!({"id":"a".repeat(32),"state":"queued",
            "created":0,"results":[]}),
        )
        .unwrap();
        fs::write(broken.join("status.json"), b"{").unwrap();
        let lock = acquire(&path, "owner.lock").unwrap().unwrap();
        assert_eq!(public(&path).unwrap()["state"], "queued");
        drop(lock);
        let rows = list_from(queue.path()).unwrap();
        assert_eq!(rows.len(), 2);
        assert!(rows.iter().any(|r| r["state"] == "corrupt"));
        assert!(rows.iter().any(|r| r["state"] == "interrupted"));
        assert_eq!(read_status(&path).unwrap()["state"], "interrupted");
        assert_eq!(fs::read(broken.join("status.json")).unwrap(), b"{");
        assert!(!rows.iter().any(occupied));
    }
}
