//! Project-wide work contracts. A roadmap owns ordering and evidence pointers.
//! Only the existing director can author, combine, approve or apply a change.
//! Opening a handoff never runs a job, writes project files or advances play.
use super::*;
use std::collections::{BTreeMap, BTreeSet};

mod batches;
mod contracts;
mod evidence;
mod launch;
mod reaffirm;
mod repository;
mod retest;
mod view;
pub(super) use view::desktop;

#[cfg(test)]
mod tests;

const MAX_GROUPS: usize = 48;
const MAX_REQUIREMENTS: usize = MAX_GROUPS * MAX_TASKS;
const MAX_EVENTS: usize = 128;
const MAX_PLAN: usize = 4 << 20;

type Ids = BTreeSet<String>;
type Stamps = BTreeMap<String, String>;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Milestone {
    id: String,
    title: String,
    #[serde(default)]
    after: Vec<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Group {
    id: String,
    title: String,
    milestone: String,
    #[serde(default)]
    after: Vec<String>,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Requirement {
    id: String,
    group: String,
    title: String,
    target: String,
    success: String,
    failure: String,
    boundary: String,
    #[serde(default)]
    after: Vec<String>,
    #[serde(default)]
    watch: Vec<String>,
    scenario: Option<String>,
    acceptance: Option<String>,
    #[serde(default)]
    quality: bool,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Batch {
    group: String,
    goal: String,
    ids: Vec<String>,
    // Absent on plans created before staged publication.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    launch: Option<launch::Intent>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Proof {
    goal: String,
    task: String,
    job: String,
    evidence: String,
    revision: String,
    contract: String,
    inputs: Stamps,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    implementation: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    renewed: Option<reaffirm::Approval>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Retest {
    base: String,
    methods: Vec<String>,
    baseline: Option<String>,
    run: Run,
    seal: Option<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Plan {
    #[serde(skip)]
    original: Option<String>,
    schema: u8,
    project: String,
    id: String,
    version: u64,
    updated: u64,
    initial: String,
    title: String,
    goal: String,
    coordinator: String,
    reviewer: String,
    coordinator_hash: String,
    reviewer_hash: String,
    milestones: Vec<Milestone>,
    groups: Vec<Group>,
    requirements: Vec<Requirement>,
    active: Option<Batch>,
    proofs: BTreeMap<String, Proof>,
    invalid: Stamps,
    pending: Option<Retest>,
    verified: Option<Retest>,
    failed_retest: Option<String>,
    events: Vec<Value>,
}

impl Plan {
    fn get(&self, id: &str) -> Result<&Requirement> {
        self.requirements
            .iter()
            .find(|r| r.id == id)
            .with_context(|| format!("unknown requirement {id}"))
    }

    fn idle(&self) -> Result<()> {
        ensure!(
            self.active.is_none() && self.pending.is_none(),
            "conflict: finish or recover the active batch or retest first"
        );
        Ok(())
    }
}

fn describe() -> Value {
    json!({
        "version":1,
        "scope":"Project-local work across director goals. Separate editor and reviewer identities; no remote dispatch, arbitrary commands or free-text execution.",
        "milestone":{"id":"rules","title":"Rules and outcomes","after":[]},
        "group":{"id":"victory","milestone":"rules","title":"Win and loss","after":[]},
        "requirement":{"id":"R01","group":"victory","title":"Convoy threshold","target":"pass.convoy/mission",
            "success":"Two trucks reach the exit","failure":"One truck is not enough",
            "boundary":"Destroyed trucks never count twice","after":[],"watch":["pass.convoy/@simulation"],
            "scenario":"bridge.json","acceptance":"dispatch.json","quality":false},
        "ids":"Stable case-sensitive ASCII identifiers. Reference milestones, groups or requirements by their own IDs, independent of array order.",
        "dependencies":"Milestone/group after gates scheduling. Requirement after also invalidates dependent proofs. Target + watch + indexed inputs pin content. Dynamic Lua references must be declared in watch.",
        "coverage":"Specify scenario and/or acceptance file names including .json. Every named case must pass. quality=true additionally requires a complete playthrough receipt. Missing coverage never passes.",
        "start":{"group":"victory","templates":{"R01":{"field":{"path":"/required","expected":1,"value":2}}}},
        "template":"Optional ID -> {field} or {edits} map, scoped to each selected target. The director runs the actual tests, review and commit.",
        "changes":[{"id":"R01","success":"All three trucks reach the exit"}],
        "revision":"Preview changes or edits with roadmap.impact. Revise has no write access to project content. Existing IDs stay in their group; new contracts may join a group with room.",
        "withdraw":"A coordinator can explicitly withdraw unpublished work using roadmap.abandon with withdraw=true and goalVersion. No active leases, live jobs or publication intents. The original director goal becomes permanently read-only.",
        "reaffirm":"After a dependency change, defer unchanged tasks with existing proofs. The original reviewer may reaffirm one only after its providers and a different, fresh, full-suite job pass. New targets, criteria or test definitions need a new director task.",
        "handoff":"Read status/next. In phase starting the coordinator may repeat the same roadmap.start or abandon with withdraw=true and goalVersion=0. Resume published goals by ID. After director.apply call roadmap.record. Re-test retained work with retest/collect, never by replaying edits.",
        "states":["ready","blocked","active","passed","retained","stale","uncovered"],
        "limits":{"milestones":MAX_GROUPS,"groups":MAX_GROUPS,"tasksPerGroup":MAX_TASKS,
            "requirements":MAX_REQUIREMENTS,"watch":16,"events":MAX_EVENTS}
    })
}

fn new_plan(s: &Service, dir: &Path, p: &Value) -> Result<Plan> {
    let coordinator_hash = storage::authenticate(dir, p)?;
    let reviewer = field(p, "reviewer")?;
    let reviewer_hash = storage::identity(dir, reviewer)?;
    let plan = Plan {
        original: None,
        schema: 1,
        id: sessions::id()?,
        project: s.ws.name.clone(),
        version: 0,
        updated: 0,
        initial: field(p, "base")?.into(),
        title: text(&p["title"], 120)?,
        goal: text(&p["goal"], 512)?,
        coordinator: field(p, "agent")?.into(),
        reviewer: reviewer.into(),
        coordinator_hash,
        reviewer_hash,
        milestones: serde_json::from_value(p["milestones"].clone())?,
        groups: serde_json::from_value(p["groups"].clone())?,
        requirements: serde_json::from_value(p["requirements"].clone())?,
        active: None,
        proofs: BTreeMap::new(),
        invalid: BTreeMap::new(),
        pending: None,
        verified: None,
        failed_retest: None,
        events: vec![],
    };
    plan.validate()?;
    Ok(plan)
}

// Match director.apply/rollback's lock order. In particular, rollback can
// save its intent before it takes the project lock. Pin the applied goal
// throughout record's evidence checks and the final plan replacement.
fn lock_active(s: &Service, dir: &Path, p: &Value) -> Result<Option<(Record, Goal)>> {
    let observed = repository::load(&s.ws, field(p, "id")?)?;
    let id = field(p, "goal")?;
    ensure!(
        observed.active.as_ref().is_some_and(|b| b.goal == id)
            && field(p, "agent")? == observed.coordinator
            && storage::authenticate(dir, p)? == observed.coordinator_hash,
        "unknown active batch or unauthorized coordinator"
    );
    if launch::pending(dir, &observed)? {
        return Ok(None);
    }
    Ok(Some(Record::open(dir, &s.ws.name, id)?))
}

fn mutate(s: &Service, op: &str, p: &Value) -> Result<Value> {
    let dir = storage::directory(&s.ws)?;
    let mut linked = if matches!(op, "abandon" | "record") {
        lock_active(s, &dir, p)?
    } else {
        None
    };
    let _lock = transaction::lock(&s.ws)?;
    let mut resume = false;
    let mut plan = if op == "create" {
        new_plan(s, &dir, p)?
    } else {
        let plan = repository::load(&s.ws, field(p, "id")?)?;
        let (name, hash) = if op == "reaffirm" {
            (&plan.reviewer, &plan.reviewer_hash)
        } else {
            (&plan.coordinator, &plan.coordinator_hash)
        };
        ensure!(
            storage::authenticate(&dir, p)? == *hash
                && field(p, "agent")? == name
                && storage::identity(&dir, &plan.coordinator)? == plan.coordinator_hash
                && storage::identity(&dir, &plan.reviewer)? == plan.reviewer_hash,
            "wrong roadmap role or registration"
        );
        resume = op == "start" && launch::pending(&dir, &plan)?;
        ensure!(
            p["version"].as_u64() == Some(plan.version)
                || (resume && p["version"].as_u64() == plan.version.checked_sub(1)),
            "conflict: plan version changed, refresh roadmap.status"
        );
        plan
    };
    let base = field(p, "base")?;
    let img = transaction::snapshot(&s.ws, base)?;
    let index = contracts::Inputs::new(&img)?;
    if resume {
        launch::resume(&dir, &plan, p)?;
        return view::status(s, &plan, &img, &index);
    }
    let mut staged = None;
    let event = match op {
        "create" => json!({"base":base}),
        "revise" => contracts::revise(&mut plan, &index, p)?,
        "start" => {
            let (event, file) = batches::start(s, &dir, &mut plan, &img, &index, p)?;
            staged = Some(file);
            event
        }
        "record" => batches::record(
            s,
            &dir,
            &mut plan,
            &img,
            &index,
            p,
            linked.as_ref().context("goal publication pending")?,
        )?,
        "reaffirm" => reaffirm::accept(s, &mut plan, &img, &index, p)?,
        "abandon" if linked.is_none() => launch::cancel(&dir, &mut plan, p)?,
        "abandon" => batches::abandon(
            s,
            &mut plan,
            p,
            linked.as_mut().context("missing goal lock")?,
        )?,
        "retest" => retest::start(s, &mut plan, &img, p)?,
        "collect" => retest::collect(s, &mut plan, &img, p)?,
        _ => bail!("unknown roadmap operation"),
    };
    transaction::snapshot(&s.ws, base)?;
    repository::save(&s.ws, &mut plan, op, event)?;
    if let Some(file) = staged {
        launch::publish(&dir, &plan, file)?;
    } else if op == "abandon" && linked.is_none() {
        launch::discard(&dir, &plan);
    }
    view::status(s, &plan, &img, &index)
}

pub(in super::super) fn run(s: &Service, op: &str, p: &Value) -> Result<Value> {
    match op {
        "describe" => Ok(describe()),
        "list" => view::list(s, p),
        "status" | "next" | "impact" => {
            let plan = repository::load(&s.ws, field(p, "id")?)?;
            let inspected = Image::read(&s.ws).and_then(|img| {
                let index = contracts::Inputs::new(&img)?;
                Ok((img, index))
            });
            let (img, index) = match inspected {
                Err(problem) if op == "next" => return view::interrupted(s, &plan, problem),
                other => other?,
            };
            if op == "impact" {
                return contracts::impact(s, &plan, &img, &index, p);
            }
            let status = view::status(s, &plan, &img, &index)?;
            if op == "next" {
                Ok(
                    json!({"id":plan.id,"version":plan.version,"title":plan.title,
                    "revision":status["revision"],"summary":status["summary"],
                    "next":status["next"],"brief":status["brief"]}),
                )
            } else {
                Ok(status)
            }
        }
        _ => mutate(s, op, p),
    }
}
