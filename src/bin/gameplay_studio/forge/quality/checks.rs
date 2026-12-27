use super::*;
use profile::{Bench, COST, Journey, Region, Shot};

pub(super) fn failure(err: &anyhow::Error) -> Value {
    json!({"ok":false,"error":format!("{err:#}").chars().take(2048).collect::<String>()})
}

// Stable evidence only: timings and capture paths differ between runs. Even a
// passing assertion (e.g. range) can have a different observed value.
fn logic_case(source: &Value, test: &Value) -> Result<Value> {
    let observations = json!([test["actions"], test["assertions"]]);
    Ok(
        json!({"ok":test["ok"],"map":test["mapDigest"],"seed":test["seed"],
       "hash":test["hash"],"trace":test["traceHash"],"frames":test["frames"],
       "scenarioSha256":sha256_hex(&serde_json::to_vec(source)?),
       "observationsSha256":sha256_hex(&serde_json::to_vec(&observations)?),
       "observed":test["observed"],"eventsDropped":test["eventsDropped"],
       "eventsEvicted":test["eventsEvicted"],
       "traceComplete":test["traceComplete"]==true && test["actions"].is_array()
           && test["assertions"].is_array() && test["traceHash"].is_string(),
       "error":test["error"],"firstFailure":regression::first_failure(test)}),
    )
}

pub(super) fn logic_changes<'a>(
    base: &'a serde_json::Map<String, Value>,
    cases: &'a serde_json::Map<String, Value>,
) -> Vec<&'a String> {
    base.keys()
        .chain(cases.keys())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .filter(|k| {
            let Some((a, b)) = base.get(*k).zip(cases.get(*k)) else {
                return true;
            };
            a != b
                || a["traceComplete"] != true
                || !a["scenarioSha256"].is_string()
                || !a["observationsSha256"].is_string()
        })
        .collect()
}

pub(super) fn logic(
    ws: &Workspace,
    data: Option<&Path>,
    img: &Image,
    baseline: Option<&Value>,
    require_same: bool,
) -> Result<Value> {
    let data = simulation::data_dir(ws, data)?;
    let result = regression::suite(ws, &data, &json!({}), img)?;
    let mut cases = serde_json::Map::new();
    for (name, test) in result["scenarios"]
        .as_object()
        .context("missing logic trials")?
    {
        let path = format!("Scenarios/{name}");
        let source: Value = serde_json::from_str(&img.text(&path)?)?;
        cases.insert(name.clone(), logic_case(&source, test)?);
    }
    let prior = baseline.and_then(|v| v["cases"].as_object());
    let changed = prior.map(|base| logic_changes(base, &cases));
    let matches = changed.as_ref().is_some_and(Vec::is_empty);
    let mut verdict = json!({"ok":result["ok"]==true && (!require_same||matches),"passed":result["passed"],"total":result["total"],
        "cases":cases,"changedSinceBaseline":changed,"requireSameLogic":require_same});
    if require_same && !matches {
        verdict["error"] = json!(if changed.is_none() {
            "no passing baseline logic suite"
        } else {
            "logic changed or observations incomplete, see changedSinceBaseline"
        });
    }
    Ok(verdict)
}

pub(super) fn accepted(
    ws: &mut Workspace,
    source: &Image,
    archive: &Package,
    id: &str,
) -> Result<Value> {
    // Test assertions on the source with its observer. Repeat the HUD
    // inputs on freshly unpacked runtime bytes, with no injected Lua.
    let source_tests = acceptance::suite(ws, source)?;
    let compiled = acceptance::published_inputs(
        ws,
        &archive.image,
        &archive.names,
        &json!({"id":id,"base":source.revision()}),
    )?;
    Ok(
        json!({"ok":source_tests["ok"]==true && compiled["ok"]==true,
        "source":source_tests,"compiled":compiled}),
    )
}

pub(super) fn navigation(
    ws: &Workspace,
    data: Option<&Path>,
    source: &Image,
    request: &Value,
) -> Result<Value> {
    let mut args = request.clone();
    let map = field(&args, "map")?;
    let bytes = pack::map_bytes(source, map)?;
    let digest = sha256_hex(bytes);
    args["base"] = json!(source.revision());
    args["expected"] = json!(digest);
    let result = simulation::playability(ws, data, &args)?;
    ensure!(result["mapDigest"] == digest, "wrong map under test");
    Ok(result)
}

fn region(ws: &Workspace, review: &Value, rule: &Region, base: Option<&Value>) -> Result<Value> {
    let root = ws.output()?;
    let spec = serde_json::to_value(rule)?;
    let mut item = visual::measure(&root, review, &spec)?;
    if let Some(other) = base {
        let delta = visual::delta(&root, other, review, &spec)?;
        if delta["withinBudget"] != true {
            item["ok"] = json!(false);
        }
        item["delta"] = delta;
    } else if rule.max_changed_permille.is_some() {
        item["ok"] = json!(false);
        item["error"] = json!("change budget requires a matching reviewed baseline");
    }
    Ok(item)
}

pub(super) fn shot(
    ws: &mut Workspace,
    archive: &Package,
    case: &Shot,
    base: Option<&Value>,
) -> Result<Value> {
    let frame = case.frame;
    let (result, tmp) = ws.measure_package(
        archive,
        &case.map,
        case.seed,
        frame + 2,
        case.player.as_ref(),
        preview::Measurement::Capture(frame),
    )?;
    if result["ok"] != true {
        let failed = result["probe"]["player"]["steps"]
            .as_array()
            .and_then(|steps| steps.iter().find(|step| step["passed"] != true))
            .map(|v| json!({"frame":v["frame"],"op":v["op"],"widget":v["widget"],
                "error":v["error"],"sent":v["sent"]}));
        bail!(
            "rendered package failed: {} {}, loaded={} HUD={} disabled={} inputs={} firstFailure={}",
            result["report"],
            result["script_errors"],
            result["plugins_loaded"],
            result["hud_loaded"],
            result["probe"]["disabled"],
            result["inputsPassed"],
            json!(failed)
        );
    }
    let hash = field(&result["probe"]["captureHashes"], &frame.to_string())
        .context("no simulation hash for requested frame")?;
    let file = format!("frame-{frame:04}.png");
    let png = read_bounded(&tmp.path().join(&file), 16 << 20)?;
    let mut capture = visual::presented(&png)?;
    let artifacts = tempfile::Builder::new()
        .prefix("Trial-")
        .tempdir_in(ws.output()?)?;
    let dir = artifacts.path();
    let trial = dir
        .file_name()
        .and_then(|v| v.to_str())
        .context("unnamed trial")?;
    put_file(dir, Path::new(&file), &png)?;
    let visual = visual::collect(tmp.path(), dir, frame, &capture)?;
    capture["frame"] = json!(frame);
    capture["captured"] = json!(true);
    capture["visual"] = visual;
    capture["file"] = json!(pretty(&dir.join(&file)));
    let scenario = json!({"map":case.map,"seed":case.seed,"frame":frame,"player":case.player});
    let settings = sha256_hex(&serde_json::to_vec(&scenario)?);
    let map_digest = sha256_hex(pack::map_bytes(&archive.image, &case.map)?);
    let report = json!({"protocol":1,"trial":trial,"settings":scenario,"package":archive.descriptor["id"],
        "map":case.map,"seed":case.seed,"mapDigest":map_digest,
        "compiled":true,"captures":[capture],"stateHash":hash});
    let raw = serde_json::to_vec_pretty(&report)?;
    put_file(dir, Path::new("report.json"), &raw)?;
    let mut review = json!({"trial":trial,"frame":frame,"reportSha256":sha256_hex(&raw),"stateHash":hash,
        "sha256":capture["sha256"],"screenshot":capture["file"],"map":case.map,"seed":case.seed,
        "mapDigest":map_digest,"settings":settings,
        "size":[capture["width"],capture["height"]],"owners":capture["visual"]["owners"],
        "layers":capture["visual"]["layers"],"missing":capture["visual"]["missing"]});
    let _ = artifacts.keep();
    let reference =
        base.filter(|other| other["settings"] == settings && other["size"] == review["size"]);
    let mut regions = vec![];
    for spec in &case.regions {
        ws.task.check_cancel()?;
        let mut item = region(ws, &review, spec, reference).unwrap_or_else(|e| failure(&e));
        item["layer"] = json!(&spec.layer);
        if item["spec"].is_null() {
            item["spec"] = serde_json::to_value(spec)?;
        }
        regions.push(item);
    }
    review["ok"] = json!(regions.iter().all(|r| r["ok"] == true));
    review["stateChanged"] = json!(reference.map(|old| old["stateHash"] != hash));
    review["regions"] = json!(regions);
    Ok(review)
}

fn limits(b: &Bench, cost: &Value) -> Value {
    let mut checks = vec![];
    for (name, path) in COST {
        if let Some(&limit) = b.budgets.get(*name) {
            let actual = cost.pointer(path).and_then(Value::as_f64);
            let ok = actual.is_some_and(|v| {
                if name.starts_with("min") {
                    v >= limit
                } else {
                    v <= limit
                }
            });
            checks.push(json!({"metric":name,"actual":actual,"limit":limit,"ok":ok,"available":actual.is_some()}));
        }
    }
    let valid = cost["ticks"].as_u64().is_some_and(|t| t > 0)
        && cost["pictures"].as_u64().is_some_and(|t| t >= 2)
        && cost["present_p99_ms"].as_f64().is_some_and(|t| t > 0.)
        && cost["first_frame"]
            .as_u64()
            .is_some_and(|t| t >= b.warmup as u64)
        && cost["last_frame"]
            .as_u64()
            .is_some_and(|t| t + 1 >= b.frames as u64);
    json!({"passed":valid&&checks.iter().all(|c| c["ok"]==true),"complete":valid,"limits":checks})
}

pub(super) fn bench(
    ws: &mut Workspace,
    archive: &Package,
    b: &Bench,
    baseline: Option<&Value>,
) -> Result<Value> {
    let mut runs = vec![];
    for n in 0..b.repeats {
        ws.task.progress(&b.id, n as usize, b.repeats as usize)?;
        let (result, _folder) = ws.measure_package(
            archive,
            &b.map,
            b.seed,
            b.frames,
            b.player.as_ref(),
            preview::Measurement::Performance(b.warmup),
        )?;
        let cost = &result["report"]["frame_cost"];
        let check = limits(b, cost);
        let ok = check["passed"] == true && result["ok"] == true && result["framesReached"] == true;
        runs.push(json!({"ok":ok,"check":check,"cost":cost,"frames":result["report"]["frames"],
            "result":result["report"]["result"],"scriptErrors":result["script_errors"],"inputs":result["inputsPassed"]}));
    }
    let mut report = json!({"ok":runs.iter().all(|r| r["ok"]==true),"runs":runs,"map":b.map,"seed":b.seed,
        "mapDigest":sha256_hex(pack::map_bytes(&archive.image,&b.map)?),
        "settings":sha256_hex(&serde_json::to_vec(&json!([b.map,b.seed,b.warmup,b.frames,b.player]))?),
        "warmup":b.warmup,"frames":b.frames,"repeats":b.repeats,"budgets":b.budgets});
    if !b.max_increase_percent.is_empty() {
        relative(&mut report, baseline, &b.max_increase_percent);
    }
    Ok(report)
}

fn relative(report: &mut Value, baseline: Option<&Value>, budgets: &BTreeMap<String, f64>) {
    let prior = baseline.filter(|r| {
        r["settings"] == report["settings"]
            && r["mapDigest"] == report["mapDigest"]
            && r["runs"]
                .as_array()
                .is_some_and(|a| (3..=5).contains(&a.len()) && a.iter().all(|v| v["ok"] == true))
    });
    let mut gates = vec![];
    for (metric, path) in COST {
        if let Some(&percent) = budgets.get(*metric) {
            let old = prior
                .and_then(|r| records::median(r, path))
                .filter(|v| *v > 0.);
            let actual = records::median(report, path);
            let limit = old.map(|v| v * (1. + percent / 100.));
            let passed = actual.zip(limit).is_some_and(|(a, b)| a <= b);
            if !passed {
                report["ok"] = json!(false);
            }
            gates.push(
                json!({"metric":metric,"maxIncreasePercent":percent,"baseline":old,
                "actual":actual,"limit":limit,"ok":passed}),
            );
        }
    }
    report["relative"] = json!(gates);
    if prior.is_none() {
        report["error"] =
            json!("a matching passing baseline with at least three measured runs is required");
    }
}

pub(super) fn journey(ws: &mut Workspace, archive: &Package, r: &Journey) -> Result<Value> {
    let played = ws.play_compiled(
        &r.map,
        r.frames,
        pack::map_bytes(&archive.image, &r.map)?,
        &archive.image,
        Some(r.seed),
        r.player.as_ref(),
        archive.names.clone(),
    )?;
    Ok(journey_result(r, &played))
}

fn journey_result(r: &Journey, played: &Value) -> Value {
    let (lo, hi) = (
        r.min_end_frame.unwrap_or(1),
        r.max_end_frame.unwrap_or(r.frames),
    );
    let frame = played["report"]["frames"].as_u64();
    let timing = frame.is_some_and(|n| (u64::from(lo)..=u64::from(hi)).contains(&n));
    let inputs = r.player.is_none() || played["inputsPassed"] == true;
    let ok = timing
        && inputs
        && played["ok"] == true
        && played["ended"] == true
        && played["report"]["result"] == r.outcome;
    json!({"ok":ok,"map":r.map,"seed":r.seed,"expected":r.outcome,"ended":played["ended"],
        "timing":{"ok":timing,"min":lo,"max":hi,"frame":frame},"inputsPassed":inputs,
        "report":played["report"],"scriptErrors":played["script_errors"],"inputs":played["probe"]["player"]})
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn benchmark_does_not_accept_a_missing_device_counter_or_early_exit() {
        let bench: Bench = serde_json::from_value(json!({"id":"perf","map":"project/a.map",
            "frames":90,"warmup":22,"budgets":{"minPictures":8,"maxGpuLocalMiB":1024.0}}))
        .unwrap();
        let mut cost =
            json!({"ticks":67,"pictures":8,"first_frame":22,"last_frame":89,"present_p99_ms":32.});
        assert_eq!(limits(&bench, &cost)["passed"], false);
        cost["resources"] = json!({"peak_gpu_local_mib":900.});
        assert_eq!(limits(&bench, &cost)["passed"], true);
        cost["last_frame"] = json!(40);
        assert_eq!(limits(&bench, &cost)["passed"], false);
        cost["last_frame"] = json!(90);
        cost["resources"]["peak_gpu_local_mib"] = json!(2048.);
        assert_eq!(limits(&bench, &cost)["passed"], false);
    }
}

#[cfg(test)]
mod relative_tests {
    use super::*;
    #[test]
    fn relative_budget_needs_matching_workloads_and_uses_the_median() {
        let readings = |costs: &[f64]| {
            json!({"ok":true,"mapDigest":"one","settings":"test",
            "runs":costs.iter().map(|x|json!({"ok":true,"cost":{"tick_p99_ms":x}})).collect::<Vec<_>>()})
        };
        let mut old = readings(&[2., 1., 95.]);
        let gates = BTreeMap::from([("maxTickP99Ms".to_string(), 25.)]);
        let measure = |old: Option<&Value>, tick: f64| {
            let mut report = readings(&[1., tick, 45.]);
            relative(&mut report, old, &gates);
            report["ok"] == true
        };
        assert!(measure(Some(&old), 2.5));
        assert!(!measure(Some(&old), 2.51));
        assert!(!measure(None, 1.));
        assert!(!measure(Some(&readings(&[2.])), 1.));
        assert!(!measure(Some(&readings(&[0., 0., 0.])), 1.));
        old["mapDigest"] = json!("two");
        assert!(!measure(Some(&old), 1.));
    }
}

#[test]
fn a_completed_match_must_have_the_expected_duration_and_result() {
    let req: Journey = serde_json::from_value(json!({"id":"dawn","map":"project/watch.map",
        "frames":900,"minEndFrame":750,"maxEndFrame":780,"outcome":"won"}))
    .unwrap();
    for frame in [0, 620, 749, 750, 765, 780, 781, 900] {
        let data = json!({"ok":true,"ended":true,"report":{"result":"won","frames":frame}});
        assert_eq!(
            journey_result(&req, &data)["ok"],
            (750..=780).contains(&frame)
        );
        for key in ["ended", "ok"] {
            let mut wrong = data.clone();
            wrong[key] = json!(false);
            assert_eq!(journey_result(&req, &wrong)["ok"], false);
        }
    }
    let data = json!({"ok":true,"ended":true,"report":{"result":"lost","frames":765}});
    assert_eq!(journey_result(&req, &data)["ok"], false);
}

#[test]
fn logic_baselines_bind_each_observation_and_reject_partial_traces() -> Result<()> {
    let mut source = json!({"frames":10,"actors":{"a":"vehicle"}});
    let trace = json!({"ok":true,"traceComplete":true,"traceHash":"stream",
        "actions":[{"actual":true}],"assertions":[{"ok":true,"actual":31}],"hash":"same"});
    let cases = |source: &Value, trace: &Value| -> Result<_> {
        let mut m = serde_json::Map::new();
        m.insert("orders".to_string(), logic_case(source, trace)?);
        Ok(m)
    };
    let before = cases(&source, &trace)?;
    assert!(logic_changes(&before, &before).is_empty());
    let mut after = trace.clone();
    after["assertions"][0]["actual"] = json!(36);
    assert_eq!(logic_changes(&before, &cases(&source, &after)?).len(), 1);
    after = trace.clone();
    after["actions"][0]["actual"] = json!(false);
    assert_eq!(logic_changes(&before, &cases(&source, &after)?).len(), 1);
    after = trace.clone();
    for marker in [Value::Bool(false), Value::Null] {
        after["traceComplete"] = marker;
        let bad = cases(&source, &after)?;
        assert_eq!(logic_changes(&bad, &bad).len(), 1);
        assert_eq!(logic_changes(&bad, &before).len(), 1);
        assert_eq!(logic_changes(&before, &bad).len(), 1);
    }
    source["frames"] = json!(11);
    assert_eq!(logic_changes(&before, &cases(&source, &trace)?).len(), 1);
    Ok(())
}
