//! A dependency may change while a dynamic widget still needs exactly the
//! same implementation. Require a new full run and a second, independent
//! decision rather than making an author alter an unrelated field.
use super::*;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Approval {
    reviewer: String,
    job: String,
    evidence: String,
    revision: String,
    at: u64,
    reason: String,
    stamp: String,
}

impl Approval {
    pub(super) fn public(&self) -> Value {
        json!({"reviewer":self.reviewer,"at":self.at,"reason":self.reason,
            "job":self.job,"revision":self.revision,"evidence":self.evidence})
    }
}

// Store a pointer, not a second copy of the evidence. At renewal the job
// has passed all normal current-revision checks. On subsequent revisions
// retain that decision only while the underlying job is still intact.
fn stamp(s: &Service, job: &str, revision: &str) -> Result<(String, u64)> {
    ensure!(
        hex(job, 32) && hex(revision, 64),
        "invalid verification identity"
    );
    let stat = jobs::run(s, "status", &json!({"id":job}))?;
    let rows = stat["results"].as_array().context("missing test results")?;
    ensure!(
        stat["id"] == job
            && stat["revision"] == revision
            && stat["ok"] == true
            && stat["current"] == true
            && stat["state"] == "passed"
            && !rows.is_empty()
            && stat["total"] == rows.len()
            && stat["finished"] == stat["total"],
        "incomplete dependency verification"
    );
    let root = transaction::home(&s.ws)?;
    let path = Path::new("jobs").join(job).join("request.json");
    check_path(&root, &path, false)?;
    let digest = sha256_hex(&read_bounded(&root.join(path), 16 << 20)?);
    ensure!(stat["digest"] == digest, "dependency job recipe changed");
    for (i, row) in rows.iter().enumerate() {
        let value = jobs::run(s, "result", &json!({"id":job,"step":i}))?;
        ensure!(
            row["ok"] == true
                && value["ok"] == true
                && value["result"]["revision"] == revision
                && sha256_hex(&serde_json::to_vec(&value)?) == row["sha256"],
            "dependency verification step {i} changed"
        );
        if value["method"] == "quality.run" {
            evidence::archived_quality(s, &value["result"])?;
        }
    }
    let created = stat["created"]
        .as_u64()
        .context("missing job creation time")?;
    let id = sha256_hex(&serde_json::to_vec(&json!({"job":job,"revision":revision,
        "digest":digest,"results":rows,"created":created}))?);
    Ok((id, created))
}

pub(super) fn intact(s: &Service, plan: &Plan, approved: &Approval, cache: &mut Stamps) -> bool {
    let key = format!("{}-{}", approved.job, approved.revision);
    let actual = cache.entry(key).or_insert_with(|| {
        stamp(s, &approved.job, &approved.revision)
            .map(|(id, _)| id)
            .unwrap_or_default()
    });
    approved.reviewer == plan.reviewer && hex(&approved.stamp, 64) && *actual == approved.stamp
}

pub(super) fn eligible(plan: &Plan, audit: &evidence::Audit, r: &Requirement) -> bool {
    audit.dirty.contains_key(&r.id)
        && audit.equivalent.contains(&r.id)
        && plan
            .requirements
            .iter()
            .filter(|other| r.after.contains(&other.id) || r.watch.contains(&other.target))
            .all(|other| {
                audit.equivalent.contains(&other.id)
                    && !audit.dirty.contains_key(&other.id)
                    && audit
                        .current
                        .as_ref()
                        .is_none_or(|current| current.missing(other).is_none())
            })
}

pub(super) fn fresh<'a>(
    plan: &Plan,
    audit: &'a evidence::Audit,
    r: &Requirement,
) -> Option<&'a evidence::Coverage> {
    let old = plan.proofs.get(&r.id)?;
    let current = audit.current.as_ref()?;
    let changed = plan.events.iter().rev().find(|ev| {
        ev["op"] == "revise"
            && ev["affected"]
                .as_array()
                .is_some_and(|xs| xs.iter().any(|v| v.as_str() == Some(r.id.as_str())))
    });
    (current.job != old.job
        && changed
            .and_then(|ev| ev["at"].as_u64())
            .is_none_or(|at| current.created >= at)
        && old
            .renewed
            .as_ref()
            .is_none_or(|v| v.job != current.job && current.created >= v.at)
        && current.missing(r).is_none())
    .then_some(current)
}

pub(super) fn accept(
    s: &Service,
    plan: &mut Plan,
    img: &Image,
    index: &contracts::Inputs,
    p: &Value,
) -> Result<Value> {
    plan.idle()?;
    let req = plan.get(field(p, "requirement")?)?;
    let audit = evidence::audit(s, plan, img, index)?;
    let rows = view::checklist(plan, index, &audit)?;
    ensure!(
        rows.iter()
            .any(|row| row.can_start && row.ids.contains(&req.id))
            && eligible(plan, &audit, req),
        "missing provider, changed implementation, contract or tests"
    );
    let current = fresh(plan, &audit, req).context("run a fresh, full roadmap.retest first")?;
    let old = plan.proofs.get(&req.id).context("missing original work")?;
    ensure!(
        old.goal == field(p, "goal")?
            && current.job == field(p, "job")?
            && current.evidence == field(p, "evidence")?
            && current.revision == field(p, "base")?,
        "conflict: wrong implementation goal or current job evidence"
    );
    let (id, created) = stamp(s, &current.job, &current.revision)?;
    ensure!(
        current.created == created,
        "job changed during independent confirmation"
    );
    let review = Approval {
        reviewer: plan.reviewer.clone(),
        job: current.job.clone(),
        evidence: current.evidence.clone(),
        revision: current.revision.clone(),
        at: now(),
        reason: text(&p["reason"], 512)?,
        stamp: id,
    };
    let mut event = review.public();
    event["requirement"] = json!(req.id);
    event["goal"] = json!(old.goal);
    let inputs = index.stamps(req);
    let key = req.id.clone();
    let proof = plan
        .proofs
        .get_mut(&key)
        .context("missing implementation")?;
    proof.inputs = inputs;
    proof.renewed = Some(review);
    plan.invalid.remove(&key);
    Ok(event)
}
