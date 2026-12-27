//! Chain durable jobs by their authenticated terminal receipts. A prepared
//! job id is stable across process restarts, even if the submit reply was lost.
use super::*;

fn recipe(dir: &Path, t: &Repair, n: usize, img: &Image) -> Result<Value> {
    let mut steps = vec![json!({"method":"repair.check","params":{"probe":t.primary}})];
    if t.phase == Phase::Confirming && t.primary["kind"] == "scenario" {
        steps.push(json!({"method":"test.minimize","params":{"scenario":t.primary["case"],"attempts":t.minimize}}));
    }
    if t.phase == Phase::Testing {
        for probe in &t.related {
            steps.push(json!({"method":"repair.check","params":{"probe":probe}}));
        }
        for method in verify::steps(img, img.files.contains_key(quality::POLICY))? {
            if matches!(method.as_str(), "test.suite" | "acceptance.suite") {
                steps.push(json!({"method":method}));
            }
        }
        steps.push(json!({"method":"pack.build"}));
        steps.push(json!({"method":"pack.verify","params":{"id":"$build"}}));
        for check in std::iter::once(&t.primary)
            .chain(&t.related)
            .filter(|v| v["kind"] == "binding")
        {
            steps
                .push(json!({"method":"repair.check","params":{"probe":check,"package":"$build"}}));
        }
        if acceptance::has_cases(img) {
            steps.push(json!({"method":"pack.inputs","params":{"id":"$build"}}));
        } else {
            let name = std::iter::once(&t.primary)
                .chain(&t.related)
                .find(|check| check["kind"] == "scenario")
                .map(|c| c["case"].clone())
                .or_else(|| {
                    img.files
                        .keys()
                        .find_map(|k| k.strip_prefix("Scenarios/").map(|n| json!(n)))
                })
                .context("missing scenario map")?;
            let case = regression::load_case(img, &name)?;
            steps.push(json!({"method":"pack.play","params":{"id":"$build","map":case["map"],"frames":90}}));
        }
        if img.files.contains_key(quality::POLICY) {
            let mut params = json!({"id":"$build"});
            if let Some(baseline) = &t.quality_baseline {
                params["baseline"] = json!(baseline);
            }
            steps.push(json!({"method":"quality.run","params":params}));
        }
    }
    let key = fingerprint(&(
        "repair/job/v1",
        &t.id,
        &t.request,
        &t.runtime,
        n,
        t.phase,
        t.index,
    ))?;
    let mut request = json!({"key":key,"base":t.base,"steps":steps,"keepGoing":t.phase==Phase::Confirming,
        "label":format!("repair {} #{}",t.id,n),"continuation":{"kind":"repair","id":t.id,"deadline":t.deadline}});
    if let Some(option) = t.patch() {
        request["edits"] = storage::edits(dir, &option.edits)?;
        request["candidate"] = json!(option.candidate);
    }
    Ok(request)
}

fn clipped(v: &Value) -> Value {
    if serde_json::to_vec(v).is_ok_and(|b| b.len() <= 4096) {
        v.clone()
    } else {
        json!({"excerpt":short(&v.to_string()),"truncated":true})
    }
}

fn diagnose(s: &Service, stat: &Value) -> Result<(&'static str, Value)> {
    let status = field(stat, "state")?;
    let rows = stat["results"].as_array().context("invalid receipts")?;
    if let Some((i, row)) = rows.iter().enumerate().find(|(_, v)| v["ok"] != true) {
        let answer = jobs::run(s, "result", &json!({"id":stat["id"],"step":i}))?;
        let report = &answer["result"];
        let mut detail = json!({"step":i,"method":row["method"],"observation":row["sha256"]});
        if let Some(error) = answer["error"].as_str() {
            detail["error"] = json!(short(error));
            return Ok((probe::classify(status, error), detail));
        }
        let mut first = report["first"].clone();
        if first.is_null() {
            if let Some((name, scenario)) = report["scenarios"]
                .as_object()
                .and_then(|cases| cases.iter().find(|(_, r)| r["ok"] != true))
            {
                first = json!({"case":name,"observation":regression::first_failure(scenario),"error":scenario["error"]});
            } else if let Some(case) = report["cases"]
                .as_array()
                .and_then(|xs| xs.iter().find(|v| v["ok"] != true))
            {
                first = json!({"case":case["file"],"first":case["runs"].as_array().and_then(|xs|xs.iter().find(|r|r["ok"]!=true)).map(|r|&r["firstFailure"])});
            } else if let Some(check) = report["checks"]
                .as_array()
                .and_then(|xs| xs.iter().find(|v| v["state"] == "failed"))
            {
                first = json!({"kind":check["kind"],"failure":check["failure"]});
            } else {
                return Ok(("inconclusive", detail));
            }
        }
        let signature = fingerprint(&(&row["method"], &report["probe"], &first))?;
        detail["signature"] = json!(signature);
        detail["first"] = clipped(&first);
        detail["probe"] = report["probe"].clone();
        detail["hint"] = json!(match report["probe"]["kind"].as_str() {
            Some("scenario") =>
                "Replay the reduced prefix. Check actor position, passability and target at the failing frame.",
            Some("acceptance") =>
                "Compare the input, topmost widget, command and resulting state in the failing resolution.",
            Some("binding") =>
                "Compare the expected file with the registered consumer. Use provenance.bind to generate a proposal.",
            _ => "Open the failed regression step. The primary issue may already be resolved.",
        });
        return Ok(("content", detail));
    }
    if status == "passed" && stat["ok"] == true {
        return Ok(("passed", Value::Null));
    }
    let error = stat["error"].as_str().unwrap_or("");
    Ok((
        probe::classify(status, error),
        json!({"error":short(error)}),
    ))
}

fn fail_patch(t: &mut Repair, diagnostic: Value) {
    let failed: Vec<_> = t
        .runs
        .iter()
        .filter(|v| v.stage == Phase::Testing && v.outcome == "content")
        .collect();
    let repeated = failed.len() >= 2
        && failed[failed.len() - 2].detail["signature"] == diagnostic["signature"];
    t.diagnostic = diagnostic;
    if repeated {
        t.stop(
            "repeated",
            "two distinct candidate repairs failed on the same observation",
        );
    } else if t.index >= t.limit {
        t.stop("exhausted", "candidate limit reached");
    } else if t.index < t.options.len() {
        t.index += 1;
    } else {
        t.phase = Phase::Waiting;
        t.reason = "A different hypothesis is required".into();
    }
}

fn collect(s: &Service, dir: &Path, t: &mut Repair, stat: &Value, img: &Image) -> Result<()> {
    let (kind, mut detail) = diagnose(s, stat)?;
    let pending = t.runs.last_mut().context("missing active repair job")?;
    pending.outcome = kind.into();
    if let Some(obj) = detail.as_object_mut() {
        obj.insert("job".into(), stat["id"].clone());
    }
    pending.detail = detail.clone();
    ensure!(
        stat["current"] == true
            || matches!(kind, "transient" | "cancelled" | "dependency" | "timeout"),
        "conflict: job observed project drift"
    );
    match kind {
        "content" if t.phase == Phase::Reproducing => {
            t.diagnostic = detail;
            t.phase = Phase::Confirming;
        }
        "content" if t.phase == Phase::Confirming => {
            if detail["signature"] != t.diagnostic["signature"] {
                t.stop("inconclusive", "different failures in two independent runs");
            } else {
                t.diagnostic["confirmation"] = stat["id"].clone();
                if t.primary["kind"] == "scenario" {
                    if stat["results"][1]["ok"] == true {
                        let full = jobs::run(s, "result", &json!({"id":stat["id"],"step":1}))?;
                        let m = &full["result"];
                        ensure!(
                            m["verified"] == true
                                && clipped(&m["failure"]) == t.diagnostic["first"],
                            "conflict: reduction changed failure"
                        );
                        t.diagnostic["minimal"] = json!({"job":stat["id"],"step":1,"before":m["before"],
                            "after":m["after"],"attempts":m["attempts"],"verified":true});
                    } else {
                        t.stop(
                            "inconclusive",
                            "the reduced case could not reproduce this failure",
                        );
                        return Ok(());
                    }
                }
                t.phase = Phase::Waiting;
                t.reason = "Reproduced in separate workers. Waiting for scoped patches.".into();
            }
        }
        "content" => fail_patch(t, detail),
        "passed" if t.phase == Phase::Reproducing => {
            t.stop("clean", "the reported failure did not occur")
        }
        "passed" if t.phase == Phase::Confirming => {
            t.stop("inconclusive", "the repeated observation passed")
        }
        "passed" => {
            let (_, candidate, _) = evidence::candidate(s, dir, t)?;
            ensure!(
                candidate.acceptance() == img.acceptance(),
                "conflict: acceptance changed"
            );
            let (seal, check) = evidence::seal(s, t, &candidate)?;
            t.evidence = Some(seal);
            t.diagnostic = check;
            t.phase = Phase::Review;
            t.reason = "Awaiting independent review".into();
        }
        "transient"
            if t.runs
                .iter()
                .filter(|r| r.stage == t.phase && r.index == t.index)
                .count()
                == 1 => {}
        _ => {
            t.diagnostic = detail;
            t.stop(kind, "inspect the last job before a new repair");
        }
    }
    Ok(())
}

/// Rejections during handoff leave the durable board untouched. The first
/// scheduling step consumes this same validated snapshot under the board lock.
pub(super) fn admit(s: &Service, t: &Repair, phase: Phase) -> Result<Image> {
    let img = transaction::snapshot(&s.ws, &t.base)?;
    ensure!(
        board::runtime(s, &img)? == t.runtime,
        "conflict: repair runtime changed"
    );
    if phase == Phase::Testing && img.files.contains_key(quality::POLICY) {
        ensure!(
            quality::goal_baseline(&s.ws, &img, None, t.quality_baseline.as_deref())?
                == t.quality_baseline,
            "conflict: quality baseline changed"
        );
    }
    Ok(img)
}

fn advance(
    s: &Service,
    dir: &Path,
    root: &Path,
    t: &mut Repair,
    mut first: Option<Image>,
) -> Result<()> {
    while t.active() {
        if now() >= t.deadline {
            if let Some(row) = t.pending() {
                jobs::cancel_repair(s, &t.id, &row.id, &row.digest)?;
                t.runs.last_mut().unwrap().outcome = "timeout".into();
            }
            t.stop("timeout", "repair deadline reached");
            break;
        }
        let img = match first.take() {
            Some(checked) => checked,
            None => admit(s, t, t.phase)?,
        };
        let n = t.runs.len() + usize::from(t.pending().is_none());
        ensure!(n <= 20, "repair attempt limit");
        let payload = recipe(dir, t, n, &img)?;
        let id = sha256_hex(field(&payload, "key")?.as_bytes())[..32].to_string();
        let digest = fingerprint(&payload)?;
        if let Some(row) = t.pending() {
            ensure!(
                row.id == id && row.digest == digest,
                "conflict: interrupted recipe changed"
            );
        } else {
            t.runs.push(Receipt {
                id: id.clone(),
                stage: t.phase,
                index: t.index,
                digest: digest.clone(),
                outcome: "running".into(),
                detail: Value::Null,
            });
            // Store the intent before launching. After a crash, job.submit
            // returns the old job by its exact key or launches this one once.
            board::save(root, t)?;
        }
        let stat = jobs::run(s, "submit", &payload)?;
        ensure!(
            stat["id"] == id
                && stat["digest"] == digest
                && stat["base"] == t.base
                && stat["revision"] == t.patch().map_or(&t.base, |q| &q.candidate).as_str(),
            "conflict: unrelated repair job"
        );
        if matches!(
            field(&stat, "state")?,
            "working" | "waiting" | "queued" | "cancelling"
        ) {
            return Ok(());
        }
        collect(s, dir, t, &stat, &img)?;
        board::save(root, t)?;
    }
    Ok(())
}

pub(super) fn drive(
    s: &Service,
    dir: &Path,
    root: &Path,
    t: &mut Repair,
    first: Option<Image>,
) -> Result<Value> {
    if t.active() {
        let old = t.version;
        if let Err(err) = advance(s, dir, root, t, first) {
            let error = format!("{err:#}");
            let kind = probe::classify("", &error);
            if error.starts_with("queue full") {
                t.reason = "Queue full. Resume this same job when a lane is free.".into();
            } else {
                if let Some(row) = t.pending() {
                    // A local error does not prove a worker has stopped. Keep
                    // the durable intent so the coordinator can still cancel.
                    if jobs::repair_in_flight(s, &row.id)? {
                        return Err(err);
                    }
                    t.runs.last_mut().unwrap().outcome = kind.into();
                }
                t.stop(kind, &error);
            }
            board::save(root, t)?;
        } else if !t.active() && (old == t.version || t.reason.starts_with("timeout:")) {
            board::save(root, t)?;
        }
    }
    Ok(board::view(t, &Image::read(&s.ws)?.revision(), true))
}

pub(in super::super::super) fn finish(s: &Service, next: &Value, job: &str) -> Result<()> {
    let dir = storage::directory(&s.ws)?;
    let root = board::root(&dir)?;
    let id = field(next, "id")?;
    let _guard = board::lock(&root, id)?;
    let mut t = board::read(&root, &s.ws.name, id)?;
    if t.active() && t.pending().is_some_and(|r| r.id == job) {
        drive(s, &dir, &root, &mut t, None)?;
    }
    Ok(())
}
