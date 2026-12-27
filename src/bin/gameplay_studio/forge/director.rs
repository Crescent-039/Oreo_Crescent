//! Durable project-local coordination. The board never executes a caller-supplied
//! program or arbitrary RPC. Work is a Forge proposal, evidence comes from the
//! isolated job queue, and only the final reviewed transaction touches the mod.
use super::*;
use content::Image;
use serde::Serialize;
use storage::Record;

mod board;
mod planning;
pub(super) mod repair;
pub(super) mod roadmap;
mod storage;
#[cfg(test)]
mod tests;
mod verify;
mod write;

pub(super) fn roadmap_desktop(s: &Service, selected: Option<&str>) -> Result<Value> {
    roadmap::desktop(s, selected)
}

const MAX_TASKS: usize = 6; // project.combine checks both orders of each pair.
const MAX_EDITS_BYTES: usize = 14 << 20;
const MAX_GOAL_BYTES: usize = 2 << 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Phase {
    Work,
    Conflict,
    Combined,
    Testing,
    Failed,
    Review,
    Rejected,
    Approved,
    Applying,
    Applied,
    Reverting,
    RolledBack,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Task {
    id: String,
    title: String,
    target: Option<String>,
    after: Vec<String>,
    inferred: Vec<String>,
    scope: Vec<String>,
    impact: Value,
    serial: u64,
    draft: Option<String>,
    draft_candidate: Option<String>,
    checkpoint: Option<String>,
    candidate: Option<String>,
    owner: Option<String>,
    lease_hash: Option<String>,
    reserved: Option<String>,
    expires: u64,
    next: Option<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Run {
    id: String,
    digest: String,
    key: String,
    attempt: u64,
    runtime: String,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Goal {
    schema: u32,
    id: String,
    project: String,
    version: u64,
    updated: u64,
    phase: Phase,
    coordinator: String,
    reviewer: String,
    coordinator_hash: String,
    reviewer_hash: String,
    queue_nonce: String,
    goal: String,
    criteria: Vec<String>,
    decisions: Vec<String>,
    base: String,
    baseline: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    quality_baseline: Option<String>,
    retries: u64,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    autonomous: bool,
    quality: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    test_plan: Vec<Value>,
    tasks: Vec<Task>,
    combined: Option<String>,
    candidate: Option<String>,
    impact: Value,
    steps: Vec<String>,
    run: Option<Run>,
    evidence: Option<String>,
    receipt: Value,
    review: Value,
    diagnostic: Value,
    undo: Option<String>,
    history: Vec<Value>,
}

fn now() -> u64 {
    (time_id() / 1_000_000) as u64
}

fn hex(s: &str, n: usize) -> bool {
    s.len() == n
        && s.bytes()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
}

fn text(v: &Value, max: usize) -> Result<String> {
    let t = v.as_str().context("expected text")?;
    ensure!(
        !t.trim().is_empty() && t.chars().count() <= max && !t.chars().any(char::is_control),
        "expected 1..{max} printable characters"
    );
    Ok(t.trim().into())
}

fn short(v: &str) -> String {
    v.chars().take(640).collect()
}

fn describe() -> Value {
    json!({
        "version":1,
        "scope":"Local trusted collaborators on a single project. No model, shell, remote dispatch or arbitrary worker recipes.",
        "identity":"Register each name once. Store its secret privately. Reviewer must differ from the coordinator and all authors.",
        "template":"Use target, field or edits for an atomic task. Use changes for automatic grouping by content target. Up to six independently valid tasks t1..t6. Optional after names earlier tasks. References may infer more dependencies.",
        "requirements":[
            {"title":"Edit one known content object","target":"lab.arc/abilities/Arc"},
            {"title":"Set a field","target":"lab.arc/@layout/arc","field":{"path":"/w","expected":120,"value":124}},
            {"title":"Update hints after the button changes","after":["t2"],"edits":[{"op":"set","target":"lab.arc/@layout/step1","path":"/text","value":"Select a tank, then choose a target."}]}
        ],
        "workflow":["register","create","context","claim","plan","project.plan","submit","combine","session","test","poll","review","apply","rollback"],
        "concurrency":"Each task has a serial. Other edits to the goal use its version. Refresh director.context after a conflict. Lease and secret are separate private credentials.",
        "handoff":"Use release with next and optional to. To transfer a draft also include base, edits and candidate from project.plan. An optional session.save checkpoint must match that draft.",
        "acceptance":"Every available full suite is mandatory, at least one suite must exist. Optional baseline uses test.accept on this base. qualityBaseline pins an independent passing quality.run receipt for relative gates and must agree with Quality.json.baseline if set. Quality.json or a quality edit mandates pack.build and quality.run. Otherwise use quality=true to request them. See testPlan for triggers. Reviewer checks is one boolean per criterion. Any false rejects.",
        "pinned":"Use edits or changes for assetBuild from asset.build. The fingerprint and the complete quality, scenario and acceptance specifications are immutable within this goal.",
        "recovery":"Resume jobs with poll and interrupted writes with recover. Reopen a task for repairs. Stale bases require a new goal and a fresh review.",
        "limits":{"seconds":[1,3600],"defaultSeconds":900,"tasks":MAX_TASKS,"edits":160,"criteria":16,"decisions":64,"retries":[0,2],"defaultRetries":0,"editBytes":MAX_EDITS_BYTES}
    })
}

impl Goal {
    fn withdrawn(&self) -> bool {
        self.history.last().is_some_and(|e| e["op"] == "withdraw")
    }

    fn task_index(&self, p: &Value) -> Result<usize> {
        let id = field(p, "task")?;
        self.tasks
            .iter()
            .position(|t| t.id == id)
            .context("unknown task")
    }

    fn candidate(&self) -> Result<&str> {
        self.candidate.as_deref().context("no combined candidate")
    }

    fn match_candidate(&self, p: &Value) -> Result<()> {
        ensure!(
            self.candidate()? == field(p, "candidate")?,
            "conflict: wrong combined candidate"
        );
        Ok(())
    }

    fn check_version(&self, p: &Value) -> Result<()> {
        ensure!(
            p["version"].as_u64() == Some(self.version),
            "conflict: stale goal version, refresh director.context"
        );
        Ok(())
    }

    fn ready(&self, t: &Task) -> bool {
        t.after.iter().all(|id| {
            self.tasks
                .iter()
                .any(|a| &a.id == id && a.candidate.is_some())
        })
    }

    fn authorize(&self, dir: &Path, p: &Value, review: bool) -> Result<()> {
        self.check_version(p)?;
        let (name, hash) = if review {
            (&self.reviewer, &self.reviewer_hash)
        } else {
            (&self.coordinator, &self.coordinator_hash)
        };
        ensure!(
            field(p, "agent")? == name && &storage::authenticate(dir, p)? == hash,
            "wrong collaborator for this operation"
        );
        Ok(())
    }

    fn plan(&self, dir: &Path, p: &Value) -> Result<Value> {
        let (draft, candidate, draft_candidate) = if p.get("task").is_some() {
            let task = &self.tasks[self.task_index(p)?];
            (
                task.draft.as_deref(),
                task.candidate.as_deref(),
                task.draft_candidate.as_deref(),
            )
        } else {
            (self.combined.as_deref(), self.candidate.as_deref(), None)
        };
        let edits = draft.map(|key| storage::edits(dir, key)).transpose()?;
        Ok(
            json!({"id":self.id,"version":self.version,"base":self.base,"task":p["task"],
            "edits":edits,"candidate":candidate,"draftCandidate":draft_candidate,"saved":false}),
        )
    }
}

fn session(s: &mut Service, dir: &Path, goal: &Goal, p: &Value) -> Result<Value> {
    let plan = goal.plan(dir, p)?;
    ensure!(
        p["candidate"].is_string()
            && (plan["candidate"] == p["candidate"] || plan["draftCandidate"] == p["candidate"]),
        "conflict: select a transferred, submitted or combined candidate"
    );
    let args = json!({"base":plan["base"],"candidate":p["candidate"],"edits":plan["edits"],
        "label":goal.id,"playerOnly":p.get("playerOnly").cloned().unwrap_or(json!(false))});
    sessions::dispatch(s, "open", &args)
}

pub(super) fn run(s: &mut Service, op: &str, p: &Value) -> Result<Value> {
    if op == "describe" {
        return Ok(describe());
    }
    let dir = storage::directory(&s.ws)?;
    match op {
        "register" => return storage::register(&dir, p),
        "create" => return planning::create(s, &dir, p),
        "list" => return board::list(&s.ws, &dir, p),
        _ => {}
    }
    let id = field(p, "id")?;
    if matches!(op, "context" | "plan") {
        let goal = storage::read(&dir, &s.ws.name, id)?;
        return if op == "context" {
            board::context(&s.ws, &goal)
        } else {
            goal.plan(&dir, p)
        };
    }
    // Serialize mutations for this goal across services. Independent working
    // copies can plan and run tests in parallel. The project writer lock is
    // acquired by transaction::commit_with_journal / transaction::undo alone.
    let (mut record, mut goal) = Record::open(&dir, &s.ws.name, id)?;
    // A withdrawal and a queued test/claim share this goal lock. Re-read
    // the terminal state after acquiring it, even for a previously valid RPC.
    ensure!(
        !goal.withdrawn(),
        "conflict: withdrawn director goals are read-only"
    );
    let mut reply = Value::Null;
    let event = match op {
        "session" => return session(s, &dir, &goal, p),
        "diagnose" => return verify::diagnose(s, &goal, &dir, p),
        "claim" | "renew" | "release" | "submit" => {
            let key = planning::edit_task(s, &dir, &mut goal, op, p)?;
            if let Some(lease) = key {
                reply = json!(lease);
            }
            json!({"task":p["task"],"agent":p["agent"],"to":p["to"],"candidate":p["candidate"],
                "next":p["next"],"checkpoint":p["checkpoint"]})
        }
        "poll" => {
            if !verify::poll(s, &dir, &mut goal, p)? {
                return board::context(&s.ws, &goal);
            }
            json!({"job":p["job"],"state":goal.phase,"evidence":goal.evidence,
                "diagnostic":goal.diagnostic})
        }
        _ => {
            goal.authorize(&dir, p, op == "review")?;
            match op {
                "note" => {
                    ensure!(
                        goal.phase == Phase::Work && goal.decisions.len() < 64,
                        "add decisions before combination, up to 64"
                    );
                    transaction::snapshot(&s.ws, &goal.base)?;
                    goal.decisions.push(text(&p["decision"], 512)?);
                }
                "reopen" => planning::reopen(s, &mut goal, p)?,
                "combine" => planning::combine(s, &dir, &mut goal)?,
                "test" => verify::start(s, &dir, &mut goal, p)?,
                "review" => verify::review(s, &dir, &mut goal, p)?,
                "apply" | "rollback" | "recover" => {
                    write::execute(s, &dir, &mut record, &mut goal, op, p)?;
                    return board::context(&s.ws, &goal);
                }
                _ => bail!("unknown director operation"),
            }
            let job = if op == "reopen" {
                goal.diagnostic["previousJob"].as_str()
            } else {
                goal.run.as_ref().map(|r| r.id.as_str())
            };
            json!({"agent":p["agent"],"task":p["task"],"reason":p["reason"],
                "state":goal.phase,"job":job,"candidate":goal.candidate,
                "diagnostic":if matches!(goal.phase,Phase::Conflict|Phase::Rejected){Some(&goal.diagnostic)}else{None}})
        }
    };
    record.save(&mut goal, op, event)?;
    let mut out = board::context(&s.ws, &goal)?;
    if reply.is_string() {
        out["lease"] = reply;
    }
    Ok(out)
}
