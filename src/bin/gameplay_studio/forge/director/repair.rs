//! One reviewable repair at a time. A terminal job receipt continues the
//! state machine, including on --rpc after the submitting process has exited.
//! No chat session, model credential or resident poller is required.
use super::*;
mod board;
mod evidence;
mod probe;
#[cfg(test)]
mod restart;
mod runner;

pub(super) use probe::classify;
pub(in super::super) use probe::run as probe;
pub(in super::super) use runner::finish;

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "snake_case")]
enum Phase {
    Reproducing,
    Confirming,
    Waiting,
    Testing,
    Review,
    Approved,
    Rejected,
    Stopped,
    Applying,
    Applied,
    Reverting,
    RolledBack,
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(deny_unknown_fields)]
struct Patch {
    hypothesis: String,
    by: String,
    edits: String,
    candidate: String,
    paths: Vec<String>,
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(deny_unknown_fields)]
struct Receipt {
    id: String,
    stage: Phase,
    index: usize,
    digest: String,
    outcome: String,
    detail: Value,
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(deny_unknown_fields)]
struct Repair {
    id: String,
    project: String,
    request: String,
    version: u64,
    updated: u64,
    phase: Phase,
    base: String,
    acceptance: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    quality_baseline: Option<String>,
    runtime: String,
    title: String,
    owner: String,
    reviewer: String,
    executor: Option<String>,
    scope: BTreeSet<String>,
    criteria: Vec<String>,
    primary: Value,
    related: Vec<Value>,
    limit: usize,
    deadline: u64,
    minimize: u64,
    // One-based patch index; index zero always identifies the unedited base.
    index: usize,
    options: Vec<Patch>,
    runs: Vec<Receipt>,
    diagnostic: Value,
    reason: String,
    evidence: Option<String>,
    review: Value,
    undo: Option<String>,
}

fn fingerprint(v: &impl Serialize) -> Result<String> {
    Ok(sha256_hex(&serde_json::to_vec(v)?))
}

impl Repair {
    fn patch(&self) -> Option<&Patch> {
        self.index.checked_sub(1).and_then(|i| self.options.get(i))
    }
    fn active(&self) -> bool {
        matches!(
            self.phase,
            Phase::Reproducing | Phase::Confirming | Phase::Testing
        )
    }
    fn pending(&self) -> Option<&Receipt> {
        self.runs.last().filter(|v| v.outcome == "running")
    }
    fn stop(&mut self, kind: &str, detail: &str) {
        self.phase = Phase::Stopped;
        self.reason = format!("{kind}: {}", short(detail));
    }
    fn requester(&self, dir: &Path, p: &Value, op: &str) -> Result<()> {
        let actor = field(p, "agent")?;
        let digest = storage::authenticate(dir, p)?;
        let reviewer = storage::identity(dir, &self.reviewer)?;
        ensure!(
            storage::identity(dir, &self.owner)? != reviewer,
            "reviewer not independent"
        );
        let assigned = self.executor.as_deref() == Some(actor);
        let allowed = match op {
            "propose" => assigned && digest != reviewer,
            "review" => {
                actor == self.reviewer
                    && digest == reviewer
                    && self
                        .options
                        .iter()
                        .all(|row| storage::identity(dir, &row.by).is_ok_and(|d| d != digest))
            }
            "resume" => actor == self.owner || assigned && self.active(),
            _ => actor == self.owner,
        };
        ensure!(allowed, "not authorized for this repair action");
        ensure!(
            p["version"] == self.version,
            "conflict: refresh repair.status"
        );
        Ok(())
    }
    fn assign(&mut self, dir: &Path, p: &Value) -> Result<()> {
        let actor = field(p, "executor")?;
        ensure!(
            actor != self.reviewer
                && storage::identity(dir, actor)? != storage::identity(dir, &self.reviewer)?,
            "reviewer cannot implement a patch"
        );
        self.executor = Some(actor.to_owned());
        Ok(())
    }
    fn next(&self) -> &'static str {
        match self.phase {
            Phase::Reproducing | Phase::Confirming | Phase::Testing => "repair.status",
            Phase::Waiting if self.executor.is_none() => "repair.assign",
            Phase::Waiting => "repair.propose",
            Phase::Review => "repair.review",
            Phase::Approved => "repair.apply",
            Phase::Applying | Phase::Reverting => "repair.resume",
            Phase::Applied => "repair.rollback",
            _ => "stopped",
        }
    }
}

fn describe() -> Value {
    json!({"authorization":"Register local actors with director.register. Only the coordinator creates, assigns, cancels, applies and rolls back. Assign an external AI to propose. The distinct reviewer must inspect every criterion.",
    "checks":[{"kind":"scenario","case":"case.json"},{"kind":"acceptance","case":"case.json"},
      {"kind":"binding","file":"badge.dds","target":{"kind":"ui","plugin":"my.hud","widget":"lamp"}}],
    "key":"Unique per coordinator. Re-submit the identical request to recover its id.",
    "allow":"Exact existing project file paths. Scenarios, Acceptance, manifests, Quality.json and editor metadata are always protected.",
    "options":[{"hypothesis":"one testable explanation","edits":"project.plan edits array","candidate":"project.plan candidate revision"}],
    "bounds":{"attempts":[1,8],"seconds":[10,86400],"minimize":[1,32],"related":[1,8],"identicalFailedPatches":2,"transientRetries":1},
    "qualityBaseline":"Optional reviewed baseline for Quality.json. Resolved at creation and fixed throughout every candidate and review.",
    "continuation":"Job completion drives isolated verification. Missing AI pauses without overwriting the source. A dead worker can be resumed. Deadline covers waiting for proposals and test execution, not human review. Review never releases a package.",
    "outcomes":["content","transient","dependency","conflict","inconclusive","timeout","cancelled","clean","repeated","exhausted","passed"]})
}

pub(in super::super) fn run(s: &mut Service, op: &str, p: &Value) -> Result<Value> {
    if op == "describe" {
        return Ok(describe());
    }
    let dir = storage::directory(&s.ws)?;
    let root = board::root(&dir)?;
    if op == "create" {
        return board::create(s, &dir, &root, p);
    }
    if op == "list" {
        return board::list(s, &root, p);
    }
    let id = field(p, "id")?;
    if matches!(op, "status" | "plan") {
        let task = board::read(&root, &s.ws.name, id)?;
        if op == "plan" {
            let patch = task
                .options
                .iter()
                .find(|q| p["candidate"] == q.candidate)
                .context("unknown repair candidate")?;
            return Ok(
                json!({"base":task.base,"candidate":patch.candidate,"hypothesis":patch.hypothesis,
                "files":patch.paths,"edits":storage::edits(&dir,&patch.edits)?}),
            );
        }
        return Ok(board::view(&task, &Image::read(&s.ws)?.revision(), true));
    }
    let _guard = board::lock(&root, id)?;
    let mut t = board::read(&root, &s.ws.name, id)?;
    t.requester(&dir, p, op)?;
    match op {
        "assign" | "propose" => {
            ensure!(t.phase == Phase::Waiting, "not waiting for proposals");
            ensure!(now() < t.deadline, "repair submission deadline passed");
            if op == "assign" {
                transaction::snapshot(&s.ws, &t.base)?;
                t.assign(&dir, p)?;
            } else {
                // The first Testing step needs the frozen QA baseline even
                // though the board still says Waiting at this point.
                let img = runner::admit(s, &t, Phase::Testing)?;
                evidence::propose(s, &dir, &mut t, p)?;
                board::save(&root, &mut t)?;
                return runner::drive(s, &dir, &root, &mut t, Some(img));
            }
        }
        "resume" if t.active() => {
            // A process may have stopped after saving the next phase but
            // before recording a job. Reject a mismatched reconnect at either
            // boundary. An expired ticket can still be stopped without data.
            let first = (now() < t.deadline)
                .then(|| runner::admit(s, &t, t.phase))
                .transpose()?;
            return runner::drive(s, &dir, &root, &mut t, first);
        }
        "resume" => evidence::recover(s, &mut t)?,
        "cancel" => {
            ensure!(
                t.active() || matches!(t.phase, Phase::Waiting | Phase::Review | Phase::Approved),
                "already stopped"
            );
            let reason = text(&p["reason"], 384)?;
            if let Some(row) = t.pending() {
                jobs::cancel_repair(s, &t.id, &row.id, &row.digest)?;
                t.runs.last_mut().unwrap().outcome = "cancelled".into();
            }
            t.stop("cancelled", &reason);
        }
        "review" | "apply" | "rollback" => evidence::decide(s, &dir, &root, &mut t, op, p)?,
        _ => bail!("unknown repair operation"),
    }
    board::save(&root, &mut t)?;
    Ok(board::view(&t, &Image::read(&s.ws)?.revision(), true))
}
