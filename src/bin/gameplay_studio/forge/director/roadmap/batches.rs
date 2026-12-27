//! A work group is a scheduler for the existing director. Stable requirement
//! IDs map to short t1..t6 IDs only inside a particular director goal.
use super::*;

fn template(plan: &Plan, group: &str, ids: &[String], p: &Value) -> Result<Value> {
    let mut tasks = vec![];
    let mut criteria = vec![];
    let mut decisions = vec![evidence::marker(plan, group)];
    let mut assigned = Stamps::new();
    if let Some(entries) = p.get("templates") {
        for (id, t) in entries
            .as_object()
            .context("templates must be keyed by requirement ID")?
        {
            ensure!(
                ids.contains(id),
                "template {id} not in the current work set"
            );
            object(t, "field? edits?")?;
            ensure!(
                t.get("field").is_some() != t.get("edits").is_some(),
                "choose field or edits for {id}"
            );
        }
    }
    for (i, id) in ids.iter().enumerate() {
        let r = plan.get(id)?;
        let after = r
            .after
            .iter()
            .filter_map(|dep| assigned.get(dep))
            .collect::<Vec<_>>();
        let mut req = json!({"title":r.title,"target":r.target,"after":after});
        if let Some(t) = p["templates"].get(id) {
            for key in ["field", "edits"] {
                if let Some(value) = t.get(key) {
                    req[key] = value.clone();
                }
            }
        }
        criteria.push(r.criterion());
        decisions.push(evidence::tag(r)?);
        tasks.push(req);
        assigned.insert(id.clone(), format!("t{}", i + 1));
    }
    let name = &plan
        .groups
        .iter()
        .find(|g| g.id == group)
        .context("unknown group")?
        .title;
    let mut args = json!({"goal":format!("{} · {name}",plan.title),"agent":p["agent"],
        "secret":p["secret"],"reviewer":plan.reviewer,"base":p["base"],"decisions":decisions,
        "criteria":criteria,"requirements":tasks});
    if plan.requirements.iter().any(|r| r.quality) {
        args["quality"] = json!(true);
    }
    for key in ["baseline", "qualityBaseline", "retries"] {
        if let Some(value) = p.get(key) {
            args[key] = value.clone();
        }
    }
    Ok(args)
}

pub(super) fn start(
    s: &Service,
    dir: &Path,
    plan: &mut Plan,
    img: &Image,
    index: &contracts::Inputs,
    p: &Value,
) -> Result<Value> {
    plan.idle()?;
    let group = field(p, "group")?;
    let audit = evidence::audit(s, plan, img, index)?;
    let checklist = view::checklist(plan, index, &audit)?;
    let row = checklist
        .iter()
        .find(|r| r.id == group)
        .context("unknown group")?;
    ensure!(
        row.can_start,
        "conflict: work group not ready · {}",
        row.reason
    );
    let deferred: Vec<String> = p
        .get("defer")
        .map(|v| serde_json::from_value(v.clone()))
        .transpose()?
        .unwrap_or_default();
    let ids = row
        .ids
        .iter()
        .filter(|id| !deferred.contains(*id))
        .cloned()
        .collect::<Vec<_>>();
    ensure!(
        !ids.is_empty()
            && ids.len() + deferred.len() == row.ids.len()
            && deferred.iter().all(|id| audit.equivalent.contains(id)),
        "only a subset of unchanged, previously verified implementations can be deferred"
    );
    for id in &ids {
        let r = plan.get(id)?;
        ensure!(
            !r.after.iter().any(|dep| deferred.contains(dep)),
            "cannot defer a prerequisite of {id}"
        );
    }
    let generated = template(plan, group, &ids, p)?;
    let goal = planning::create(s, dir, &generated)?;
    let id = field(&goal, "id")?;
    plan.active = Some(Batch {
        group: group.into(),
        goal: id.to_owned(),
        ids: ids.clone(),
    });
    // Preserve semantic invalidation even when repairing the provider makes
    // its own fingerprint look current again on the next read.
    plan.invalid.extend(audit.dirty);
    Ok(json!({"group":group,"goal":id,"requirements":ids,"deferred":deferred,"base":p["base"]}))
}

pub(super) fn record(
    s: &Service,
    dir: &Path,
    plan: &mut Plan,
    img: &Image,
    index: &contracts::Inputs,
    p: &Value,
) -> Result<Value> {
    let batch = plan.active.take().context("no active work group")?;
    ensure!(
        field(p, "goal")? == batch.goal,
        "conflict: wrong active director goal"
    );
    let g = storage::read(dir, &s.ws.name, &batch.goal)?;
    ensure!(
        g.tasks.len() == batch.ids.len()
            && g.evidence.as_deref() == Some(field(p, "evidence")?)
            && g.candidate()? == img.revision(),
        "conflict: wrong applied revision or evidence"
    );
    let coverage = evidence::applied(s, dir, plan, &g)?;
    evidence::current(s, dir, &g, img)?;
    let audit = evidence::audit(s, plan, img, index)?;
    plan.invalid.extend(audit.dirty);
    for (id, t) in batch.ids.iter().zip(&g.tasks) {
        let r = plan.get(id)?;
        evidence::contract(plan, &g, r, &t.id)?;
        let proof = Proof {
            goal: g.id.clone(),
            task: t.id.clone(),
            job: coverage.job.clone(),
            evidence: coverage.evidence.clone(),
            revision: coverage.revision.clone(),
            contract: r.digest()?,
            inputs: index.stamps(r),
            implementation: index.implementation(r),
            renewed: None,
        };
        plan.proofs.insert(id.clone(), proof);
        plan.invalid.remove(id);
    }
    plan.verified = None;
    plan.failed_retest = None;
    Ok(
        json!({"group":batch.group,"requirements":batch.ids,"goal":batch.goal,
        "from":g.base,"revision":g.candidate,"job":coverage.job,"quality":coverage.quality,
        "evidence":coverage.evidence,"undo":g.undo}),
    )
}

pub(super) fn abandon(
    s: &Service,
    plan: &mut Plan,
    p: &Value,
    linked: &mut (Record, Goal),
) -> Result<Value> {
    let requested = p
        .get("withdraw")
        .map(|v| v.as_bool().context("withdraw must be boolean"))
        .transpose()?
        .unwrap_or(false);
    let reason = text(&p["reason"], 512)?;
    let batch = plan.active.take().context("no active work group")?;
    let (record, g) = linked;
    ensure!(
        field(p, "goal")? == batch.goal
            && g.id == batch.goal
            && g.coordinator == plan.coordinator
            && g.coordinator_hash == plan.coordinator_hash
            && g.decisions.first() == Some(&evidence::marker(plan, &batch.group)),
        "conflict: wrong active director goal"
    );
    let base = field(p, "base")?;
    let expected = if g.phase == Phase::Applied {
        g.candidate()?.to_owned()
    } else {
        g.base.clone()
    };
    if g.withdrawn() {
        // The goal was closed durably before the active link was removed.
        // Recover after a crash, even when the client retries the original
        // pre-withdrawal goal version. Never re-open it or append twice.
        let event = g.history.last().context("missing withdrawal record")?;
        ensure!(
            event["plan"] == plan.id && event["group"] == batch.group,
            "conflict: withdrawal belongs to another plan"
        );
        return Ok(
            json!({"group":batch.group,"goal":g.id,"requirements":batch.ids,
            "reason":event["reason"],"withdrawn":true,"recovered":true,"base":base,"goalVersion":g.version}),
        );
    }
    ensure!(
        !matches!(g.phase, Phase::Applying | Phase::Reverting)
            && (g.phase != Phase::Testing || verify::finished(s, g)?),
        "conflict: recover the transaction or finish the worker first"
    );
    if requested {
        ensure!(
            p["goalVersion"].as_u64() == Some(g.version),
            "conflict: withdrawal requires the active goalVersion from roadmap.next"
        );
        ensure!(
            !matches!(g.phase, Phase::Applied | Phase::RolledBack),
            "published or rolled back work cannot be withdrawn"
        );
        let at = now();
        ensure!(
            g.tasks
                .iter()
                .all(|t| t.expires <= at || (t.lease_hash.is_none() && t.reserved.is_none())),
            "conflict: release outstanding task leases and reservations before withdrawal"
        );
        let event = json!({"plan":plan.id,"group":batch.group,"reason":reason,
            "agent":plan.coordinator,"previous":g.phase,"previousVersion":g.version,"job":g.run.as_ref().map(|r|&r.id)});
        record.save(g, "withdraw", event)?;
    } else {
        ensure!(
            g.phase == Phase::RolledBack || expected != base,
            "conflict: only a stale or rolled back goal may be detached without withdrawal"
        );
    }
    Ok(
        json!({"group":batch.group,"goal":g.id,"requirements":batch.ids,"reason":reason,
        "base":base,"previous":expected,"state":g.phase,"undo":g.undo,
        "withdrawn":requested,"goalVersion":g.version}),
    )
}
