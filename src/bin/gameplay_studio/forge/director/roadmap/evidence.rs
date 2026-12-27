//! There is no API to mark a requirement done. Follow the actual director
//! transaction and job references. Old approvals prove implementation, while
//! only a full-suite result on the current revision can report a fresh pass.
use super::*;

#[derive(Clone, Default)]
pub(super) struct Coverage {
    pub revision: String,
    pub created: u64,
    pub job: String,
    pub evidence: String,
    pub cases: Ids,
    pub quality: Option<String>,
    pub complete: bool,
}

impl Coverage {
    pub(super) fn observe(&mut self, method: &str, result: &Value) -> Result<()> {
        ensure!(
            result["revision"] == self.revision,
            "job result for another revision"
        );
        match method {
            "test.suite" => {
                for (name, row) in result["scenarios"]
                    .as_object()
                    .context("missing scenarios")?
                {
                    ensure!(row["ok"] == true, "failed scenario {name}");
                    self.cases.insert(format!("Scenarios/{name}"));
                }
            }
            "acceptance.suite" => {
                for row in result["cases"]
                    .as_array()
                    .context("missing player results")?
                {
                    ensure!(
                        row["ok"] == true && row["status"] == "passed",
                        "failed player case"
                    );
                    self.cases.insert(field(row, "file")?.into());
                }
            }
            "quality.run" => {
                ensure!(
                    result["ok"] == true && result["passed"] == true,
                    "failed quality check"
                );
                self.quality = Some(field(result, "receipt")?.into());
                self.complete = result["complete"] == true;
            }
            "pack.build" => {}
            _ => bail!("unexpected verification step"),
        }
        Ok(())
    }

    pub(super) fn missing(&self, r: &Requirement) -> Option<String> {
        if r.quality && (!self.complete || self.quality.is_none()) {
            return Some("缺少完整通关质量回执".into());
        }
        if r.scenario.is_none() && r.acceptance.is_none() {
            return Some("尚未指定验收文件".into());
        }
        r.files()
            .into_iter()
            .find(|f| f != quality::POLICY && !self.cases.contains(f))
            .map(|f| format!("验证任务未覆盖 {f}"))
    }
}

pub(super) fn marker(plan: &Plan, group: &str) -> String {
    format!("roadmap {} / {group}", plan.id)
}

pub(super) fn tag(req: &Requirement) -> Result<String> {
    Ok(format!("{} / {}", req.id, req.digest()?))
}

pub(super) fn contract(plan: &Plan, g: &Goal, req: &Requirement, task: &str) -> Result<()> {
    let i = g
        .tasks
        .iter()
        .position(|t| t.id == task)
        .context("missing director task")?;
    let t = &g.tasks[i];
    ensure!(
        g.decisions.first() == Some(&marker(plan, &req.group))
            && g.decisions.get(i + 1) == Some(&tag(req)?)
            && g.criteria.get(i) == Some(&req.criterion())
            && t.target.as_deref() == Some(req.target.as_str())
            && t.title == req.title
            && t.owner.is_some()
            && t.owner.as_ref() != Some(&g.reviewer)
            && t.candidate.is_some()
            && g.ready(t),
        "requirement {} and approved director task no longer agree",
        req.id
    );
    Ok(())
}

// A quality step contains a summary and points to a separate full report.
// A valid step digest alone cannot prove the report is still available.
pub(super) fn archived_quality(s: &Service, summary: &Value) -> Result<()> {
    let full = quality::archived(&s.ws, field(summary, "receipt")?)?;
    ensure!(
        full["ok"] == true
            && full["passed"] == true
            && ["id", "revision", "grade", "complete", "baseline"]
                .into_iter()
                .all(|key| full[key] == summary[key]),
        "missing or inconsistent archived quality evidence"
    );
    Ok(())
}

pub(super) fn applied(s: &Service, dir: &Path, plan: &Plan, g: &Goal) -> Result<Coverage> {
    ensure!(
        g.phase == Phase::Applied
            && g.coordinator == plan.coordinator
            && g.coordinator_hash == plan.coordinator_hash
            && g.reviewer == plan.reviewer
            && g.reviewer_hash == plan.reviewer_hash,
        "the linked director goal is not applied by this team"
    );
    write::journal(&s.ws, g)?;
    let run = g.run.as_ref().context("missing job")?;
    let proof = g.evidence.as_deref().context("missing director evidence")?;
    let review = &g.review;
    ensure!(
        review["approved"] == true
            && review["agent"] == g.reviewer
            && review["candidate"] == g.candidate()?
            && review["evidence"] == proof
            && review["job"] == run.id
            && review["checks"]
                .as_array()
                .is_some_and(|xs| xs.len() == g.criteria.len() && xs.iter().all(|v| v == true))
            && g.criteria.len() == g.tasks.len(),
        "missing independent approval"
    );
    let receipt = &g.receipt;
    let steps = receipt["steps"]
        .as_array()
        .context("missing verification steps")?;
    ensure!(
        sha256_hex(&serde_json::to_vec(receipt)?) == proof
            && receipt["contract"] == verify::fingerprint(g)?
            && receipt["job"] == run.id
            && receipt["digest"] == run.digest
            && receipt["runtime"] == run.runtime
            && receipt["base"] == g.base
            && receipt["candidate"] == g.candidate()?
            && steps.len() == g.steps.len(),
        "director evidence no longer agrees with its contract"
    );
    verify::verify_recipe(s, dir, g, run)?;
    let status = verify::status(s, g)?;
    ensure!(
        status["ok"] == true
            && status["state"] == "passed"
            && status["current"] == true
            && status["finished"] == status["total"]
            && status["results"]
                .as_array()
                .is_some_and(|rows| rows.len() == steps.len()),
        "missing or incomplete verification job"
    );
    let mut out = Coverage {
        revision: g.candidate()?.into(),
        created: status["created"].as_u64().context("missing job date")?,
        job: run.id.clone(),
        evidence: proof.into(),
        ..Default::default()
    };
    for (i, method) in g.steps.iter().enumerate() {
        let step = &steps[i];
        let data = verify::checked_step(s, run, &status, i, method)?;
        ensure!(
            step["step"] == i
                && step["method"] == *method
                && step["sha256"] == status["results"][i]["sha256"],
            "verification step {i} changed after approval"
        );
        let result = &data["result"];
        if matches!(method.as_str(), "test.suite" | "acceptance.suite") {
            ensure!(
                result["acceptance"] == receipt["acceptance"]
                    && result["ok"] == true
                    && result["passed"] == result["total"]
                    && result["total"] == step["total"],
                "suite evidence was replaced"
            );
        }
        if method == "quality.run" {
            archived_quality(s, result)?;
        }
        out.observe(method, result)?;
    }
    Ok(out)
}

// For a historical group the original base no longer exists. For the current
// group replay exactly the same checks as the director, against the applied
// candidate (including map digests, observed assertions and all resolutions).
pub(super) fn current(s: &Service, dir: &Path, g: &Goal, img: &Image) -> Result<()> {
    let run = g.run.as_ref().context("missing run")?;
    ensure!(
        g.phase == Phase::Applied
            && g.candidate()? == img.revision()
            && verify::runtime_for(s, &g.steps)? == run.runtime
            && verify::steps(img, g.quality)? == g.steps,
        "applied revision, verification steps or test runtime changed"
    );
    let edits = storage::edits(dir, g.combined.as_deref().context("missing edits")?)?;
    assets::recheck(&s.ws, img, &edits)?;
    let (id, receipt) = verify::seal(s, g, img)?;
    ensure!(
        g.evidence.as_ref() == Some(&id) && receipt == g.receipt,
        "applied verification no longer matches the receipt"
    );
    if g.quality {
        let step = receipt["steps"]
            .as_array()
            .and_then(|rows| rows.iter().find(|r| r["method"] == "quality.run"))
            .context("missing quality evidence")?;
        let checked = quality::current(s, field(step, "receipt")?, img)?;
        ensure!(
            checked["id"] == step["package"]
                && checked["baseline"] == json!(g.quality_baseline)
                && checked["grade"] == step["grade"]
                && checked["complete"] == step["complete"],
            "quality receipt no longer matches the applied batch"
        );
    }
    Ok(())
}

#[derive(Default)]
pub(super) struct Audit {
    pub archives: BTreeMap<String, Coverage>,
    pub dirty: Stamps,
    pub current: Option<Coverage>,
    pub issue: Option<String>,
    pub equivalent: Ids,
}

pub(super) fn audit(
    s: &Service,
    plan: &Plan,
    img: &Image,
    index: &contracts::Inputs,
) -> Result<Audit> {
    let dir = storage::directory(&s.ws)?;
    let mut audit = Audit {
        dirty: plan.invalid.clone(),
        ..Default::default()
    };
    let revision = img.revision();
    if let Some(report) = &plan.verified
        && report.base == revision
    {
        match retest::verified(s, plan, img, report) {
            Ok(coverage) => audit.current = Some(coverage),
            Err(e) => audit.issue = Some(short(&format!("{e:#}"))),
        }
    }
    let mut by_goal: BTreeMap<&str, Vec<(&Requirement, &Proof)>> = BTreeMap::new();
    for (id, proof) in &plan.proofs {
        let r = plan.get(id)?;
        by_goal.entry(&proof.goal).or_default().push((r, proof));
    }
    let mut renewals = Stamps::new();
    for (goal, items) in by_goal {
        let result = storage::read(&dir, &s.ws.name, goal).and_then(|g| {
            let cover = applied(s, &dir, plan, &g)?;
            Ok((g, cover))
        });
        let (g, archive) = match result {
            Ok(value) => value,
            Err(e) => {
                for (r, _) in items {
                    audit
                        .dirty
                        .entry(r.id.clone())
                        .or_insert_with(|| short(&format!("实施证据不可用 · {e:#}")));
                }
                continue;
            }
        };
        if audit.current.is_none() && audit.issue.is_none() && archive.revision == revision {
            match current(s, &dir, &g, img) {
                Ok(()) => audit.current = Some(archive.clone()),
                Err(e) => audit.issue = Some(short(&format!("{e:#}"))),
            }
        }
        for (r, old) in items {
            let problem = if archive.evidence != old.evidence
                || archive.job != old.job
                || archive.revision != old.revision
                || old.contract != r.digest()?
                || contract(plan, &g, r, &old.task).is_err()
            {
                Some("批准的任务和当前要求不一致".to_owned())
            } else if let Some(renewed) = &old.renewed
                && !reaffirm::intact(s, plan, renewed, &mut renewals)
            {
                Some("上次独立复核的原始证据不可用".to_owned())
            } else {
                if old.implementation.is_some()
                    && old.implementation == index.implementation(r)
                    && archive.missing(r).is_none()
                    && index.missing(r).is_none()
                {
                    audit.equivalent.insert(r.id.clone());
                }
                index
                    .stamps(r)
                    .into_iter()
                    .find(|(name, key)| old.inputs.get(name) != Some(key))
                    .map(|(name, _)| format!("对象或依赖已变化 · {name}"))
            };
            if let Some(reason) = problem {
                audit.dirty.entry(r.id.clone()).or_insert(reason);
            }
        }
        audit.archives.insert(goal.into(), archive);
    }
    contracts::propagate(&plan.requirements, &mut audit.dirty);
    if plan.pending.as_ref().is_some_and(|t| t.base == revision) {
        audit.current = None;
        audit.issue = Some("正在重新验证当前工程".into());
    } else if plan.failed_retest.as_ref() == Some(&revision) {
        audit.current = None;
        audit.issue = Some("当前工程最近一次复测未通过，请核对任务结果".into());
    } else if audit.current.is_some() {
        audit.issue = None;
    }
    Ok(audit)
}
