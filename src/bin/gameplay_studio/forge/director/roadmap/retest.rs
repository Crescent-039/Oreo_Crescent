//! Revalidate a revision without a no-op write. A fresh run can only renew
//! unchanged, previously approved work. It cannot approve a new contract.
use super::*;

fn request(plan: &Plan, report: &Retest) -> Value {
    let steps = report
        .methods
        .iter()
        .map(|method| {
            if method == "quality.run" {
                let mut params = json!({"id":"$build"});
                if let Some(baseline) = &report.baseline {
                    params["baseline"] = json!(baseline);
                }
                json!({"method":method,"params":params})
            } else {
                json!({"method":method})
            }
        })
        .collect::<Vec<_>>();
    json!({"label":format!("roadmap {}",plan.id),"key":report.run.key,
        "base":report.base,"steps":steps,"keepGoing":true})
}

pub(super) fn start(s: &Service, plan: &mut Plan, img: &Image, p: &Value) -> Result<Value> {
    plan.idle()?;
    ensure!(!plan.proofs.is_empty(), "no recorded work to recheck");
    let base = img.revision();
    let policy = img.files.contains_key(quality::POLICY)
        || p.get("qualityBaseline").is_some()
        || plan.requirements.iter().any(|r| r.quality);
    let methods = verify::steps(img, policy)?;
    let baseline = if policy {
        let requested = p
            .get("qualityBaseline")
            .map(|_| field(p, "qualityBaseline"))
            .transpose()?;
        quality::goal_baseline(&s.ws, img, None, requested)?
    } else {
        None
    };
    let runtime = verify::runtime_for(s, &methods)?;
    // A process killed after job submission but before publication can
    // resubmit the same version; the queue finds the exact same job.
    let key = content::digest([
        plan.coordinator_hash.as_bytes(),
        plan.id.as_bytes(),
        &plan.version.to_le_bytes(),
        base.as_bytes(),
        runtime.as_bytes(),
        baseline.as_deref().unwrap_or("").as_bytes(),
    ]);
    let id = sha256_hex(key.as_bytes())[..32].to_owned();
    let mut report = Retest {
        base,
        methods,
        baseline,
        seal: None,
        run: Run {
            id: id.clone(),
            runtime,
            digest: String::new(),
            key,
            attempt: 0,
        },
    };
    let recipe = request(plan, &report);
    report.run.digest = sha256_hex(&serde_json::to_vec(&recipe)?);
    let stat = jobs::run(s, "submit", &recipe)?;
    ensure!(
        stat["id"] == id
            && stat["digest"] == report.run.digest
            && stat["base"] == report.base
            && stat["revision"] == report.base,
        "unexpected retest job"
    );
    plan.pending = Some(report);
    Ok(json!({"job":id,"base":p["base"]}))
}

pub(super) fn verified(
    s: &Service,
    plan: &Plan,
    img: &Image,
    report: &Retest,
) -> Result<evidence::Coverage> {
    let run = &report.run;
    let recipe = request(plan, report);
    let policy = report.methods.iter().any(|m| m == "quality.run");
    ensure!(
        img.revision() == report.base
            && verify::steps(img, policy)? == report.methods
            && verify::runtime_for(s, &report.methods)? == run.runtime
            && hex(&run.id, 32)
            && sha256_hex(run.key.as_bytes())[..32] == run.id
            && sha256_hex(&serde_json::to_vec(&recipe)?) == run.digest,
        "retest definition, project or runtime changed"
    );
    let path = Path::new("jobs").join(&run.id).join("request.json");
    let root = transaction::home(&s.ws)?;
    check_path(&root, &path, false)?;
    ensure!(
        read_bounded(&root.join(path), 16 << 20)? == serde_json::to_vec(&recipe)?,
        "retest recipe was replaced"
    );
    let stat = jobs::run(s, "status", &json!({"id":run.id}))?;
    ensure!(
        stat["id"] == run.id
            && stat["ok"] == true
            && stat["state"] == "passed"
            && stat["current"] == true
            && stat["base"] == report.base
            && stat["revision"] == report.base
            && stat["digest"] == run.digest
            && stat["total"] == report.methods.len()
            && stat["finished"] == stat["total"]
            && stat["results"]
                .as_array()
                .is_some_and(|rows| rows.len() == report.methods.len()),
        "incomplete retest on this revision"
    );
    let mut out = evidence::Coverage {
        job: run.id.clone(),
        revision: report.base.clone(),
        created: stat["created"].as_u64().context("missing retest date")?,
        ..Default::default()
    };
    let mut package = None;
    for (i, method) in report.methods.iter().enumerate() {
        let data = verify::checked_step(s, run, &stat, i, method)?;
        let result = &data["result"];
        match method.as_str() {
            "test.suite" | "acceptance.suite" => {
                verify::validate_suite(&s.ws, img, method, result)?
            }
            "pack.build" => package = Some(field(result, "id")?.to_owned()),
            "quality.run" => {
                let receipt = field(result, "receipt")?;
                let checked = quality::current(s, receipt, img)?;
                ensure!(
                    result["id"] == package.as_deref().context("missing retest package")?
                        && result["baseline"] == json!(report.baseline)
                        && checked["id"] == result["id"]
                        && checked["baseline"] == result["baseline"]
                        && checked["grade"] == result["grade"]
                        && checked["complete"] == result["complete"],
                    "invalid retest quality receipt"
                );
            }
            _ => bail!("unexpected retest step"),
        }
        out.observe(method, result)?;
    }
    out.evidence = sha256_hex(&serde_json::to_vec(&json!({
        "id":plan.id,"job":run.id,"digest":run.digest,"runtime":run.runtime,"results":stat["results"]}))?);
    ensure!(
        report.seal.as_ref().is_none_or(|v| *v == out.evidence),
        "retest evidence was altered"
    );
    Ok(out)
}

pub(super) fn collect(s: &Service, plan: &mut Plan, img: &Image, p: &Value) -> Result<Value> {
    let mut report = plan.pending.take().context("no active retest")?;
    let id = field(p, "job")?;
    ensure!(id == report.run.id, "conflict: unexpected retest job");
    let stat = jobs::run(s, "status", &json!({"id":id}))?;
    ensure!(
        matches!(
            stat["state"].as_str(),
            Some("passed" | "failed" | "cancelled" | "interrupted" | "corrupt")
        ),
        "conflict: retest is still running, poll job.status"
    );
    match verified(s, plan, img, &report) {
        Ok(coverage) => {
            let event =
                json!({"job":id,"passed":true,"base":report.base,"evidence":coverage.evidence});
            report.seal = Some(coverage.evidence);
            plan.verified = Some(report);
            plan.failed_retest = None;
            Ok(event)
        }
        Err(e) => {
            plan.failed_retest = Some(report.base.clone());
            Ok(
                json!({"job":id,"passed":false,"base":report.base,"reason":short(&format!("{e:#}"))}),
            )
        }
    }
}
