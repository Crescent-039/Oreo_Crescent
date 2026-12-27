//! Evidence is derived solely from a coordinator-generated recipe. A caller
//! cannot attach a passing job, submit a partial suite, or change the test set
//! between review and publication. Full step data stays in the job archive.
use super::*;

pub(super) fn steps(img: &Image, quality: bool) -> Result<Vec<String>> {
    ensure!(
        quality || !img.files.contains_key(quality::POLICY),
        "project policy requires pack.build and quality.run"
    );
    let mut methods = vec![];
    if img.files.keys().any(|k| k.starts_with("Scenarios/")) {
        methods.push("test.suite".to_owned());
    }
    if acceptance::has_cases(img) {
        methods.push("acceptance.suite".to_owned());
    }
    ensure!(
        !methods.is_empty(),
        "no acceptance coverage: add a scenario or a player acceptance case"
    );
    if quality {
        methods.extend(["pack.build".to_owned(), "quality.run".to_owned()]);
    }
    Ok(methods)
}

// Rebuild the ordinary trial samples from each step's observed values. Use
// the engine's verdict rules so an edited pass flag, missing rejection reason
// or unobserved assertion cannot turn into a successful review.
fn replay_observations(trial: &scenario::Trial, entry: &Value, reasons: &[Value]) -> Result<()> {
    ensure!(
        entry["ok"] == true
            && hex(field(entry, "hash")?, 16)
            && hex(field(entry, "traceHash")?, 64)
            && entry["seed"] == trial.seed
            && entry["frames"] == trial.frames,
        "invalid scenario state, frame count or seed"
    );
    let actions = entry["actions"]
        .as_array()
        .context("missing action samples")?;
    let checks = entry["assertions"]
        .as_array()
        .context("missing assertion samples")?;
    ensure!(
        actions.len() <= 256 && (1..=256).contains(&checks.len()),
        "invalid sample count"
    );
    let mut samples = json!({"frame":entry["frames"]});
    for (i, a) in actions.iter().enumerate() {
        let n = i + 1;
        samples[format!("a{n}")] = json!(u8::from(
            a["actual"]
                .as_bool()
                .context("missing action observation")?
        ));
        if !a["reason"].is_null() {
            let code = reasons
                .iter()
                .position(|v| v == &a["reason"])
                .context("unknown rejection reason")?;
            samples[format!("r{n}")] = json!(code + 1);
        }
    }
    for (i, check) in checks.iter().enumerate() {
        let n = i + 1;
        ensure!(
            check["observed"] == true && check["actual"].is_i64(),
            "missing assertion observation"
        );
        samples[format!("q{n}")] = check["actual"].clone();
        samples[format!("t{n}")] = check["assertion"]["frame"].clone();
    }
    let (expected_actions, expected_checks, pass) = trial.verdict(&samples);
    ensure!(
        pass && expected_actions == entry["actions"] && expected_checks == entry["assertions"],
        "observations do not satisfy the candidate scenario"
    );
    Ok(())
}

pub(super) fn validate_suite(
    ws: &Workspace,
    img: &Image,
    method: &str,
    result: &Value,
) -> Result<()> {
    ensure!(
        result["revision"] == img.revision()
            && result["acceptance"] == img.acceptance()
            && result["ok"] == true
            && result["passed"] == result["total"]
            && result.get("draft").is_none_or(|d| d == false),
        "incomplete or unrelated test suite"
    );
    let logic = method == "test.suite";
    let prefix = if logic { "Scenarios/" } else { "Acceptance/" };
    let expected = img
        .files
        .keys()
        .filter(|k| k.starts_with(prefix))
        .cloned()
        .collect::<BTreeSet<_>>();
    ensure!(
        !expected.is_empty() && result["total"].as_u64() == Some(expected.len() as u64),
        "wrong suite size"
    );
    let mut seen = BTreeSet::new();
    let mut maps = BTreeMap::new();
    if logic {
        let format = Workspace::trial_format();
        let reasons = format["castRejections"]
            .as_array()
            .context("missing rejection codes")?;
        ensure!(result["draft"] == false, "draft simulation result");
        for (name, entry) in result["scenarios"]
            .as_object()
            .context("missing scenario results")?
        {
            let file = format!("Scenarios/{name}");
            ensure!(
                expected.contains(&file),
                "scenario belongs to another test set"
            );
            let trial = scenario::Trial::parse(img.files.get(&file).context("missing scenario")?)?;
            replay_observations(&trial, entry, reasons)
                .with_context(|| format!("scenario {name}"))?;
            img.verify_map_digest(ws, &mut maps, &trial.map, field(entry, "mapDigest")?)?;
            seen.insert(file);
        }
    } else {
        ensure!(result["status"] == "passed", "missing graphical acceptance");
        let cases = result["cases"]
            .as_array()
            .context("missing player results")?;
        let authored = acceptance::list(img)?;
        let specs = authored["cases"]
            .as_array()
            .context("missing player goals")?;
        for entry in cases {
            ensure!(
                entry["ok"] == true
                    && entry["status"] == "passed"
                    && seen.insert(field(entry, "file")?.to_owned()),
                "invalid or duplicate player case"
            );
            let expected = specs
                .iter()
                .find(|item| item["file"] == entry["file"])
                .context("unexpected player case")?;
            let spec: Value = serde_json::from_str(&img.text(field(entry, "file")?)?)?;
            let runs = entry["runs"].as_array().context("missing player runs")?;
            let resolutions = expected["resolutions"]
                .as_array()
                .context("missing player resolutions")?;
            ensure!(
                entry["specDigest"] == sha256_hex(&serde_json::to_vec(&spec)?)
                    && entry["map"] == expected["map"]
                    && !runs.is_empty()
                    && runs.len() == resolutions.len(),
                "incomplete or unrelated player case"
            );
            img.verify_map_digest(
                ws,
                &mut maps,
                field(expected, "map")?,
                field(entry, "mapDigest")?,
            )?;
            for (run, size) in runs.iter().zip(resolutions) {
                ensure!(
                    run["ok"] == true
                        && run["status"] == "passed"
                        && run["size"] == *size
                        && run["steps"] == expected["inputs"]
                        && run["firstFailure"].is_null(),
                    "missing resolution or player input steps"
                );
            }
        }
    }
    ensure!(
        seen == expected,
        "suite does not cover this exact acceptance set"
    );
    Ok(())
}

pub(super) fn baseline(ws: &Workspace, key: &str, img: &Image) -> Result<()> {
    ensure!(hex(key, 64), "invalid baseline ID");
    let dir = transaction::folder(&transaction::home(ws)?, "baselines")?;
    let raw = read_bounded(&dir.join(format!("{key}.json")), 16 << 20)?;
    ensure!(sha256_hex(&raw) == key, "baseline changed");
    let value: Value = serde_json::from_slice(&raw)?;
    validate_suite(ws, img, "test.suite", &value)
        .context("baseline must be sealed on this base")?;
    ensure!(
        value["scenarios"]
            .as_object()
            .is_some_and(|a| a.values().all(|r| r["traceComplete"] == true)),
        "baseline trace is incomplete"
    );
    Ok(())
}

fn executable(path: &Path) -> Result<String> {
    ensure!(plain(path)?.is_file(), "runtime binary unavailable");
    let mut file = File::open(path)?;
    let mut hash = Sha256::new();
    let mut buf = vec![0u8; 128 << 10];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hash.update(&buf[..n]);
    }
    Ok(digest_hex(hash.finalize()))
}

// Bind the selected installation path without copying it into the context.
// Retail data itself is not hashed; the game's observed map and trace hashes
// are present in the individual reports.
fn runtime(s: &Service, g: &Goal) -> Result<String> {
    runtime_for(s, &g.steps)
}

pub(super) fn runtime_for(s: &Service, methods: &[String]) -> Result<String> {
    let data = simulation::data_dir(&s.ws, s.data.as_deref())?;
    let game = if methods
        .iter()
        .any(|m| matches!(m.as_str(), "acceptance.suite" | "quality.run" | "pack.play"))
    {
        let path =
            s.ws.game
                .as_deref()
                .context("graphical acceptance requires --game")?;
        ensure!(
            simulation::data_dir(&s.ws, None)? == data,
            "graphics and simulation must use the same data directory"
        );
        executable(path)?
    } else {
        String::new()
    };
    let studio = executable(&std::env::current_exe()?)?;
    Ok(content::digest([
        studio.as_bytes(),
        game.as_bytes(),
        data.as_os_str().as_encoded_bytes(),
    ]))
}

fn request(dir: &Path, g: &Goal, key: &str) -> Result<Value> {
    let edits = storage::edits(dir, g.combined.as_deref().context("missing edits")?)?;
    let methods = g
        .steps
        .iter()
        .map(|m| {
            if m == "quality.run" {
                let mut params = json!({"id":"$build"});
                if let Some(reference) = &g.quality_baseline {
                    params["baseline"] = json!(reference);
                }
                json!({"method":m,"params":params})
            } else {
                json!({"method":m})
            }
        })
        .collect::<Vec<_>>();
    let mut payload = json!({"key":key,"label":format!("director {}",g.id),
        "base":g.base,"candidate":g.candidate()?,"edits":edits,"steps":methods,"keepGoing":true});
    if g.autonomous {
        payload["continuation"] = json!({"kind":"director","id":g.id});
    }
    Ok(payload)
}

fn queue(s: &Service, dir: &Path, g: &mut Goal, attempt: u64) -> Result<()> {
    let base = transaction::snapshot(&s.ws, &g.base)?;
    if let Some(id) = &g.baseline {
        baseline(&s.ws, id, &base)?;
    }
    let runtime = runtime(s, g)?;
    if let Some(prior) = &g.run {
        ensure!(prior.runtime == runtime, "conflict: retry runtime changed");
    }
    // Derive a private, restart-stable idempotency key. An unrelated job
    // submitted before the coordinator started cannot supply its evidence.
    let key = content::digest([
        g.queue_nonce.as_bytes(),
        g.id.as_bytes(),
        runtime.as_bytes(),
        &g.version.to_le_bytes(),
        &attempt.to_le_bytes(),
    ]);
    let recipe = request(dir, g, &key)?;
    let img = sessions::snapshot(&s.ws, s.data.as_deref(), &recipe)?;
    assets::recheck(&s.ws, &img, &recipe["edits"])?;
    ensure!(
        steps(&img, g.quality)? == g.steps,
        "required acceptance steps changed"
    );
    if g.quality {
        ensure!(
            quality::goal_baseline(&s.ws, &img, None, g.quality_baseline.as_deref())?
                == g.quality_baseline,
            "conflict: quality baseline changed before testing"
        );
    }
    let digest = sha256_hex(&serde_json::to_vec(&recipe)?);
    let status = jobs::run(s, "submit", &recipe)?;
    let id = field(&status, "id")?;
    ensure!(
        hex(id, 32)
            && status["digest"] == digest
            && status["base"] == g.base
            && status["revision"] == g.candidate()?,
        "unexpected job receipt for director candidate"
    );
    g.run = Some(Run {
        id: id.to_owned(),
        digest,
        key,
        attempt,
        runtime,
    });
    g.phase = Phase::Testing;
    Ok(())
}

pub(super) fn start(s: &Service, dir: &Path, g: &mut Goal, p: &Value) -> Result<()> {
    ensure!(
        g.phase == Phase::Combined,
        "conflict: combine all tasks before submitting a run"
    );
    g.match_candidate(p)?;
    queue(s, dir, g, 0)
}

pub(super) fn status(s: &Service, g: &Goal) -> Result<Value> {
    let run = g.run.as_ref().context("no coordinator job")?;
    let v = jobs::run(s, "status", &json!({"id":run.id}))?;
    ensure!(
        v["id"] == run.id
            && v["base"] == g.base
            && v["revision"] == g.candidate()?
            && v["digest"] == run.digest
            && v["total"].as_u64() == Some(g.steps.len() as u64),
        "missing or inconsistent job status"
    );
    Ok(v)
}

// An upgraded coordinator can discard an uncollected terminal result
// without running an older binary. Never detach an active worker.
pub(super) fn finished(s: &Service, g: &Goal) -> Result<bool> {
    Ok(matches!(
        status(s, g)?["state"].as_str(),
        Some("passed" | "failed" | "cancelled" | "interrupted")
    ))
}

pub(super) fn verify_recipe(s: &Service, dir: &Path, g: &Goal, run: &Run) -> Result<Value> {
    let recipe = request(dir, g, &run.key)?;
    let root = transaction::home(&s.ws)?;
    let path = Path::new("jobs").join(&run.id).join("request.json");
    check_path(&root, &path, false)?;
    let raw = read_bounded(&root.join(path), 16 << 20)?;
    ensure!(
        sha256_hex(&raw) == run.digest
            && raw == serde_json::to_vec(&recipe)?
            && sha256_hex(run.key.as_bytes())[..32] == run.id,
        "conflict: the isolated job recipe changed"
    );
    Ok(recipe)
}

// A read-only client might lack --game or use a different Studio build.
// It must not consume another client's successful run as a failed result.
#[derive(Debug)]
struct RuntimeConflict;
impl std::fmt::Display for RuntimeConflict {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("conflict: verification runtime changed or unavailable. Use the original service or reopen the finished task")
    }
}
impl std::error::Error for RuntimeConflict {}

pub(super) fn candidate(s: &Service, dir: &Path, g: &Goal) -> Result<(Image, Image)> {
    let run = g.run.as_ref().context("missing job record")?;
    if runtime(s, g).context(RuntimeConflict)? != run.runtime {
        return Err(RuntimeConflict.into());
    }
    let recipe = verify_recipe(s, dir, g, run)?;
    let (base, img, _) = transaction::proposal(&s.ws, s.data.as_deref(), &recipe)?;
    assets::recheck(&s.ws, &img, &recipe["edits"])?;
    ensure!(
        img.revision() == g.candidate()? && steps(&img, g.quality)? == g.steps,
        "conflict: verification inputs changed"
    );
    if let Some(key) = &g.baseline {
        baseline(&s.ws, key, &base)?;
    }
    Ok((base, img))
}

pub(super) fn fingerprint(g: &Goal) -> Result<String> {
    let authors = g
        .tasks
        .iter()
        .map(|t| {
            json!({"task":t.id,"title":t.title,"author":t.owner,
        "candidate":t.candidate,"draft":t.draft,"after":t.after})
        })
        .collect::<Vec<_>>();
    let contract = json!({"id":g.id,"project":g.project,"goal":g.goal,"criteria":g.criteria,
        "decisions":g.decisions,"reviewer":g.reviewer,"coordinator":g.coordinator,"tasks":authors,
        "base":g.base,"baseline":g.baseline,"candidate":g.candidate,"combined":g.combined,
        "steps":g.steps,"quality":g.quality,"qualityBaseline":g.quality_baseline,"run":g.run});
    Ok(sha256_hex(&serde_json::to_vec(&contract)?))
}

pub(super) fn checked_step(
    s: &Service,
    run: &Run,
    stat: &Value,
    i: usize,
    method: &str,
) -> Result<Value> {
    let summary = &stat["results"][i];
    ensure!(
        summary["index"].as_u64() == Some(i as u64)
            && summary["method"] == method
            && summary["ok"] == true,
        "wrong or incomplete step {i}"
    );
    if matches!(method, "test.suite" | "acceptance.suite") {
        ensure!(summary["full"] == true, "step {i} is not a full suite");
    }
    let value = jobs::run(s, "result", &json!({"id":run.id,"step":i}))?;
    ensure!(
        value["ok"] == true
            && value["method"] == method
            && sha256_hex(&serde_json::to_vec(&value)?) == summary["sha256"],
        "step {i} was altered"
    );
    Ok(value)
}

pub(super) fn seal(s: &Service, g: &Goal, img: &Image) -> Result<(String, Value)> {
    let run = g.run.as_ref().context("missing run")?;
    let stat = status(s, g)?;
    ensure!(
        stat["ok"] == true
            && stat["state"] == "passed"
            && stat["current"] == true
            && stat["finished"] == stat["total"]
            && stat["results"]
                .as_array()
                .is_some_and(|v| v.len() == g.steps.len()),
        "job is not a complete pass on this project"
    );
    let mut proofs = vec![];
    let mut package = None;
    for (i, method) in g.steps.iter().enumerate() {
        let data = checked_step(s, run, &stat, i, method)?;
        let result = &data["result"];
        let mut proof = json!({"step":i,"method":method,"sha256":stat["results"][i]["sha256"]});
        ensure!(
            result["revision"] == g.candidate()?,
            "wrong revision in step {i}"
        );
        match method.as_str() {
            "test.suite" | "acceptance.suite" => {
                validate_suite(&s.ws, img, method, result)?;
                proof["passed"] = result["passed"].clone();
                proof["total"] = result["total"].clone();
                if method == "test.suite"
                    && let Some(id) = &g.baseline
                {
                    let cmp = regression::compare(&s.ws, id, img, result)?;
                    if cmp["ok"] != true || cmp["from"] != g.base || cmp["to"] != g.candidate()? {
                        let first = cmp["details"]
                            .as_array()
                            .and_then(|items| items.iter().find(|d| d["equal"] != true));
                        let detail = json!({"kind":"baseline","job":run.id,"step":i,"method":method,
                            "baseline":id,"first":compact(&cmp["firstObservedDifference"]),
                            "difference":first.map(compact)});
                        return Err(anyhow::Error::new(BaselineDifference(detail)));
                    }
                    proof["baseline"] = json!(id);
                    proof["sameSimulation"] = json!(true);
                }
            }
            "pack.build" => {
                let id = field(result, "id")?;
                ensure!(hex(id, 64), "invalid package identity");
                proof["package"] = json!(id);
                package = Some(id.to_owned());
            }
            "quality.run" => {
                let checks = result["checks"]
                    .as_array()
                    .context("missing quality checks")?;
                ensure!(
                    result["ok"] == true
                        && result["passed"] == true
                        && field(result, "id")? == package.as_deref().context("missing build")?
                        && result["baseline"] == json!(g.quality_baseline)
                        && hex(field(result, "receipt")?, 64)
                        && checks.iter().any(|c| c["state"] == "passed")
                        && checks
                            .iter()
                            .all(|c| matches!(c["state"].as_str(), Some("passed" | "skipped"))),
                    "quality report does not pass on this package"
                );
                proof["package"] = json!(package);
                proof["receipt"] = result["receipt"].clone();
                proof["grade"] = result["grade"].clone();
                proof["qualityBaseline"] = result["baseline"].clone();
                proof["complete"] = result["complete"].clone();
                proof["skipped"] = json!(checks.iter().filter(|c| c["state"] == "skipped").count());
                proof["passed"] = json!(checks.iter().filter(|c| c["state"] == "passed").count());
                proof["total"] = json!(checks.len());
            }
            _ => bail!("unexpected verification method"),
        }
        proofs.push(proof);
    }
    // An applied roadmap batch must still match the published candidate.
    // All pre-publication verification stays pinned to the original base.
    let expected = if g.phase == Phase::Applied {
        ensure!(g.candidate()? == img.revision(), "wrong applied image");
        g.candidate()?
    } else {
        &g.base
    };
    transaction::snapshot(&s.ws, expected)?;
    let receipt = json!({"contract":fingerprint(g)?,"job":run.id,"digest":run.digest,
        "runtime":run.runtime,"base":g.base,"candidate":g.candidate,"acceptance":img.acceptance(),
        "steps":proofs});
    Ok((sha256_hex(&serde_json::to_vec(&receipt)?), receipt))
}

#[derive(Debug)]
struct BaselineDifference(Value);
impl std::fmt::Display for BaselineDifference {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "verification differs from the sealed baseline")
    }
}
impl std::error::Error for BaselineDifference {}

fn compact(v: &Value) -> Value {
    if v.to_string().len() <= 2048 {
        v.clone()
    } else {
        json!(short(&v.to_string()))
    }
}

// Retain an addressable step even if a renderer failed before it captured a
// frame. The full report can always be fetched through job.result.
fn failure(s: &Service, stat: &Value) -> Result<Value> {
    let mut out = json!({"job":stat["id"],"kind":stat["state"],"error":compact(&stat["error"])});
    for (i, row) in stat["results"]
        .as_array()
        .context("missing step results")?
        .iter()
        .enumerate()
    {
        if row["ok"] == true {
            continue;
        }
        let v = jobs::run(s, "result", &json!({"id":stat["id"],"step":i}))?;
        let report = &v["result"];
        out["method"] = row["method"].clone();
        out["step"] = json!(i);
        out["error"] = compact(&v["error"]);
        if let Some((name, case)) = report["scenarios"]
            .as_object()
            .and_then(|cases| cases.iter().find(|(_, r)| r["ok"] != true))
        {
            out["scenario"] = json!(name);
            out["error"] = compact(&case["error"]);
            if let Some(first) = regression::first_failure(case) {
                out["frame"] = first["condition"]["frame"].clone();
                out["first"] = compact(&first);
            }
        } else if let Some(case) = report["cases"]
            .as_array()
            .and_then(|cases| cases.iter().find(|c| c["ok"] != true))
        {
            out["case"] = case["file"].clone();
            out["error"] = compact(&case["error"]);
            if let Some(run) = case["runs"]
                .as_array()
                .and_then(|runs| runs.iter().find(|v| v["ok"] != true))
            {
                out["size"] = run["size"].clone();
                out["first"] = compact(&run["firstFailure"]);
                out["trial"] = run["trial"].clone();
                if !run["error"].is_null() {
                    out["error"] = compact(&run["error"]);
                }
            }
        } else if let Some(check) = report["checks"]
            .as_array()
            .and_then(|checks| checks.iter().find(|c| c["state"] == "failed"))
        {
            out["first"] = compact(check);
            if row["method"] == "quality.run" {
                out["receipt"] = report["receipt"].clone();
                out["case"] = check["case"].clone();
                out["check"] = check["kind"].clone();
                out["failure"] = check["failure"].clone();
            }
        }
        break;
    }
    Ok(out)
}

fn collect(s: &Service, dir: &Path, g: &mut Goal) -> Result<bool> {
    let stat = status(s, g)?;
    match stat["state"].as_str() {
        Some("queued" | "waiting" | "working" | "cancelling") => return Ok(false),
        Some("passed") => {
            let (_, img) = candidate(s, dir, g)?;
            let (evidence, receipt) = seal(s, g, &img)?;
            g.evidence = Some(evidence);
            g.receipt = receipt;
            g.diagnostic = Value::Null;
            g.phase = Phase::Review;
        }
        Some("failed" | "cancelled" | "interrupted") => {
            g.diagnostic = failure(s, &stat)?;
            let run = g.run.as_ref().context("missing job")?;
            let retryable = if !g.autonomous {
                stat["state"] != "cancelled"
            } else {
                let kind = repair::classify(
                    field(&stat, "state")?,
                    g.diagnostic["error"]
                        .as_str()
                        .or_else(|| stat["error"].as_str())
                        .unwrap_or_default(),
                );
                let observed = !g.diagnostic["first"].is_null();
                g.diagnostic["category"] = json!(if observed { "content" } else { kind });
                !observed && kind == "transient"
            };
            if retryable && run.attempt < g.retries {
                let next = run.attempt + 1;
                // Validate the old recipe before starting another worker. A
                // queue-full response is retryable on the next poll. The key
                // deduplicates a lost response before the board was saved.
                candidate(s, dir, g)?;
                if let Err(e) = queue(s, dir, g, next) {
                    if e.to_string().starts_with("queue full") {
                        return Err(e);
                    }
                    g.phase = Phase::Failed;
                    g.diagnostic["retryError"] = json!(short(&format!("{e:#}")));
                }
            } else {
                g.phase = Phase::Failed;
            }
        }
        _ => bail!("unreadable job state"),
    }
    Ok(true)
}

pub(super) fn poll(s: &Service, dir: &Path, g: &mut Goal, p: &Value) -> Result<bool> {
    let run = g.run.as_ref().context("no job to collect")?;
    ensure!(
        p["job"] == run.id,
        "conflict: wrong job, refresh director.context"
    );
    if g.phase != Phase::Testing {
        return Ok(false);
    }
    match collect(s, dir, g) {
        Err(e) if e.to_string().starts_with("queue full") || e.is::<RuntimeConflict>() => Err(e),
        Err(e) => {
            g.phase = Phase::Failed;
            g.diagnostic = match e.downcast_ref::<BaselineDifference>() {
                Some(difference) => difference.0.clone(),
                None => {
                    json!({"kind":"verification","job":p["job"],"error":short(&format!("{e:#}"))})
                }
            };
            Ok(true)
        }
        result => result,
    }
}

pub(super) fn diagnose(s: &mut Service, g: &Goal, dir: &Path, p: &Value) -> Result<Value> {
    ensure!(g.phase == Phase::Failed, "diagnosis requires a failed run");
    g.match_candidate(p)?;
    let scenario = field(&g.diagnostic, "scenario")
        .context("no reproducible simulation failure, inspect job.result")?;
    let (_, img) = candidate(s, dir, g)?;
    ensure!(
        img.files.contains_key(&format!("Scenarios/{scenario}")),
        "case is absent from the current candidate"
    );
    let plan = g.plan(dir, &json!({}))?;
    pipeline::probe(
        s,
        &json!({"base":g.base,"candidate":g.candidate,"edits":plan["edits"],
        "method":"test.minimize","params":{"scenario":scenario,"attempts":number(p,"attempts",1,64,12)?}}),
    )
}

pub(super) fn recheck(s: &Service, dir: &Path, g: &Goal, p: &Value) -> Result<(Image, Image)> {
    g.match_candidate(p)?;
    let expected = g.evidence.as_deref().context("missing verification")?;
    ensure!(
        field(p, "evidence")? == expected,
        "conflict: wrong evidence"
    );
    ensure!(
        g.tasks.iter().all(|t| t.owner.is_some()
            && t.owner.as_ref() != Some(&g.reviewer)
            && t.candidate.is_some()
            && g.ready(t)),
        "independent authors required for all tasks"
    );
    let (base, img) = candidate(s, dir, g)?;
    let (id, receipt) = seal(s, g, &img)?;
    ensure!(
        id == expected && receipt == g.receipt,
        "conflict: tests, plan or criteria changed"
    );
    if g.quality {
        let quality_step = receipt["steps"]
            .as_array()
            .and_then(|rows| rows.iter().find(|row| row["method"] == "quality.run"))
            .context("missing quality proof")?;
        let report = quality::current(s, field(quality_step, "receipt")?, &img)?;
        ensure!(
            report["id"] == quality_step["package"]
                && report["baseline"] == json!(g.quality_baseline)
                && report["revision"] == g.candidate()?
                && report["grade"] == quality_step["grade"]
                && report["complete"] == quality_step["complete"],
            "conflict: quality report belongs to another package or project"
        );
    }
    Ok((base, img))
}

fn checks(g: &Goal, p: &Value) -> Result<bool> {
    let list = p["checks"]
        .as_array()
        .context("supply a boolean for every criterion")?;
    ensure!(
        list.len() == g.criteria.len() && list.iter().all(Value::is_boolean),
        "review must address every criterion, in order"
    );
    Ok(list.iter().all(|v| v == true))
}

pub(super) fn review(s: &Service, dir: &Path, g: &mut Goal, p: &Value) -> Result<()> {
    ensure!(
        g.phase == Phase::Review,
        "conflict: required verification is missing or stale"
    );
    let reason = text(&p["reason"], 512)?;
    let approved = checks(g, p)?;
    ensure!(
        g.run.as_ref().is_some_and(|r| p["job"] == r.id),
        "conflict: different verification job"
    );
    recheck(s, dir, g, p)?;
    g.review = json!({"approved":approved,"agent":g.reviewer,"job":p["job"],"checks":p["checks"],
        "reason":reason,"at":now(),"version":g.version,"candidate":g.candidate,"evidence":g.evidence});
    g.phase = if approved {
        Phase::Approved
    } else {
        Phase::Rejected
    };
    if !approved {
        g.diagnostic = json!({"kind":"review","reason":reason,"checks":p["checks"]});
    }
    Ok(())
}

pub(super) fn approved(g: &Goal) -> Result<()> {
    let r = &g.review;
    ensure!(
        g.phase == Phase::Approved
            && r["approved"] == true
            && r["agent"] == g.reviewer
            && r["candidate"] == g.candidate()?
            && r["evidence"] == g.evidence.as_deref().context("no evidence")?
            && g.run.as_ref().is_some_and(|run| r["job"] == run.id)
            && checks(g, r)?,
        "conflict: missing independent review on this candidate and evidence"
    );
    Ok(())
}
