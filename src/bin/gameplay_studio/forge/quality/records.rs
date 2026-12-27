use super::*;

pub(super) fn root(ws: &Workspace) -> Result<PathBuf> {
    folder(&home(ws)?, "quality")
}
pub(super) fn file_hash(path: &Path) -> Result<String> {
    ensure!(plain(path)?.is_file(), "expected a regular file");
    pack::hash_file(&mut File::open(path)?)
}

fn inventory(
    dir: &Path,
    prefix: &str,
    depth: usize,
    list: &mut BTreeMap<String, String>,
) -> Result<()> {
    ensure!(
        depth <= 6 && plain(dir)?.is_dir(),
        "invalid render asset folder"
    );
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let key = format!(
            "{prefix}/{}",
            entry
                .file_name()
                .to_str()
                .context("non-UTF8 runtime filename")?
        );
        let path = entry.path();
        if plain(&path)?.is_dir() {
            inventory(&path, &key, depth + 1, list)?;
        } else {
            ensure!(list.len() < 8192, "runtime asset inventory too large");
            list.insert(key, file_hash(&path)?);
        }
    }
    Ok(())
}

pub(super) fn runtime(ws: &Workspace) -> Result<Value> {
    let exe = ws
        .game
        .as_deref()
        .context("quality requires a configured game executable")?;
    let root = exe.parent().context("engine directory")?;
    let mut files = BTreeMap::new();
    for part in ["RenderAssets", "RenderFilters", "languages"] {
        if check_path(root, Path::new(part), true)? {
            inventory(&root.join(part), part, 1, &mut files)?;
        }
    }
    for file in ["dxcompiler.dll", "dxil.dll", "config.toml"] {
        if check_path(root, Path::new(file), true)? {
            files.insert(file.into(), file_hash(&root.join(file))?);
        }
    }
    Ok(
        json!({"engine":file_hash(exe)?,"studio":file_hash(&std::env::current_exe()?)?,
        "resources":sha256_hex(&serde_json::to_vec(&files)?),"resourceCount":files.len(),
         "gameData":data::digest(&simulation::data_dir(ws,None)?)?}),
    )
}
pub(super) fn asset_inputs(ws: &Workspace, img: &Image, expected: Option<&str>) -> Result<()> {
    let check = assets::gate(ws, img)?;
    ensure!(
        check["ok"] == true && check["fingerprint"].as_str() == expected,
        "conflict: asset inputs or installed outputs have changed, rerun asset.audit"
    );
    Ok(())
}

// Only hash maps actually used by tests. In particular, game/*.map may
// live outside the project and may have changed since the run.
pub(super) fn map_inputs(ws: &Workspace, img: &Image, checks: &[Value]) -> Result<()> {
    let mut maps = BTreeMap::new();
    for check in checks.iter().filter(|v| v["state"] == "passed") {
        let r = &check["result"];
        match check["kind"].as_str() {
            Some("logic") => {
                let cases = r["cases"].as_object().context("missing logic cases")?;
                for (path, source) in &img.files {
                    let Some(name) = path.strip_prefix("Scenarios/") else {
                        continue;
                    };
                    let trial = scenario::Trial::parse(source)?;
                    let case = cases.get(name).context("missing scenario result")?;
                    img.verify_map_digest(ws, &mut maps, &trial.map, field(case, "map")?)?;
                }
            }
            Some("players") => {
                for case in r["source"]["cases"]
                    .as_array()
                    .context("missing input records")?
                {
                    img.verify_map_digest(
                        ws,
                        &mut maps,
                        field(case, "map")?,
                        field(case, "mapDigest")?,
                    )?;
                }
            }
            _ => {}
        }
    }
    Ok(())
}

pub(super) fn install(ws: &Workspace, archive: &Package) -> Result<Value> {
    let tmp = ws.validation_dir(&std::env::temp_dir())?;
    let location = tmp.path().join("Runtime");
    let id = field(&archive.descriptor, "id")?;
    let rep = pack::unpack(&pack::path(ws, id)?, &location)?;
    ensure!(
        rep["id"] == id && rep["files"] == archive.image.files.len(),
        "installed file count or identity differs"
    );
    let mut bytes = 0u64;
    for (path, data) in &archive.image.files {
        ensure!(
            file_hash(&location.join(path))? == sha256_hex(data),
            "bad installation: {path}"
        );
        bytes += data.len() as u64;
    }
    Ok(
        json!({"ok":true,"files":rep["files"],"expanded":bytes,"id":id,"standalone":archive.descriptor["campaign"].is_object()}),
    )
}

fn summary(report: &Value, receipt: &str) -> Value {
    let summaries = report["checks"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|check| {
            let res = &check["result"];
            let mut item =
                json!({"kind":check["kind"],"case":check["case"],"state":check["state"]});
            if let Some(f) = check.get("failure") {
                item["failure"] = f.clone();
            }
            for k in [
                "trial",
                "frame",
                "error",
                "screenshot",
                "expected",
                "frames",
                "total",
                "firstDifference",
            ] {
                if let Some(v) = res.get(k) {
                    item[k] = v.clone();
                }
            }
            item
        })
        .collect::<Vec<_>>();
    json!({"ok":report["ok"],"passed":report["passed"],"receipt":receipt,
        "id":report["id"],"revision":report["revision"],"recorded":report["recorded"],
        "grade":report["grade"],"complete":report["complete"],"baseline":report["baseline"],"checks":summaries})
}

pub(super) fn save(ws: &Workspace, report: &Value) -> Result<Value> {
    let raw = serde_json::to_vec_pretty(report)?;
    ensure!(raw.len() <= CAP, "quality receipt exceeds 12 MiB");
    let key = sha256_hex(&raw);
    let dir = root(ws)?;
    put_file(&dir, Path::new(&format!("{key}.json")), &raw)?;
    let result = read(ws, &key)?;
    Ok(summary(&result, &key))
}

pub(super) fn read(ws: &Workspace, key: &str) -> Result<Value> {
    pack::valid_id(key)?;
    let path = root(ws)?.join(format!("{key}.json"));
    let raw = read_bounded(&path, CAP).map_err(|error| {
        if error
            .downcast_ref::<std::io::Error>()
            .is_some_and(|cause| cause.kind() == std::io::ErrorKind::NotFound)
        {
            error.context("quality receipt missing")
        } else {
            error
        }
    })?;
    ensure!(sha256_hex(&raw) == key, "quality receipt damaged");
    let mut report: Value = serde_json::from_slice(&raw)?;
    ensure!(
        report["version"] == 1
            && report["project"] == ws.name
            && report["checks"].is_array()
            && report["passed"].is_boolean(),
        "wrong project or invalid report"
    );
    report["receipt"] = json!(key);
    Ok(report)
}

pub(super) fn list(ws: &Workspace, p: &Value) -> Result<Value> {
    let limit = number(p, "limit", 1, 64, 12)? as usize;
    let mut entries = vec![];
    for file in fs::read_dir(root(ws)?)?.take(8193) {
        let file = file?;
        let name = file.file_name();
        if let Some(id) = name.to_str().and_then(|v| v.strip_suffix(".json"))
            && pack::valid_id(id).is_ok()
        {
            entries.push((file.metadata()?.modified()?, id.to_owned()));
        }
    }
    ensure!(entries.len() <= 8192, "too many quality reports");
    entries.sort_unstable_by(|a, b| b.cmp(a));
    let mut reports = vec![];
    let rev = Image::read(ws).map(|i| i.revision()).ok();
    for (_, id) in entries.iter().take(limit) {
        match read(ws, id) {
            Ok(r) => {
                let mut view = summary(&r, id);
                view["revisionMatches"] = json!(rev.as_ref().is_some_and(|x| r["revision"] == *x));
                reports.push(view);
            }
            Err(e) => {
                reports.push(json!({"receipt":id,"grade":"damaged","error":format!("{e:#}")}))
            }
        }
    }
    Ok(json!({"revision":rev,"reports":reports,"total":entries.len(),"validatedRuntime":false}))
}

fn verify_coverage(r: &Value, img: &Image, profile: &Profile) -> Result<()> {
    ensure!(
        r["acceptance"] == img.acceptance()
            && r["policy"] == sha256_hex(&serde_json::to_vec(profile)?),
        "receipt does not match the current policy and acceptance files"
    );
    let mut expected = vec![
        ("assets", "recipes", r["assets"].is_string()),
        ("package", "clean", true),
    ];
    let logic = img.files.keys().any(|k| k.starts_with("Scenarios/"));
    let inputs = acceptance::has_cases(img);
    expected.push(("logic", "suite", logic));
    expected.push(("players", "suite", inputs));
    for suite in &profile.navigation {
        expected.push(("navigation", field(suite, "map")?, true));
    }
    for case in &profile.shots {
        expected.push(("visual", &case.id, true));
    }
    for case in &profile.benchmarks {
        expected.push(("performance", &case.id, true));
    }
    for case in &profile.journeys {
        expected.push(("outcome", &case.id, true));
        let proof = match_case(r, "outcome", &case.id).context("missing game outcome")?;
        ensure!(
            proof["ended"] == true
                && proof["report"]["result"] == case.outcome
                && proof["expected"] == case.outcome,
            "unverified settlement"
        );
    }
    expected.push(("network", "loopback", profile.require_network));
    expected.push(("integrity", "inputs", true));
    let checks = r["checks"].as_array().context("missing checks")?;
    ensure!(
        expected.len() == checks.len() && expected.len() == profile.checks(),
        "incomplete quality report"
    );
    for ((kind, case, required), check) in expected.into_iter().zip(checks) {
        ensure!(
            check["kind"] == kind
                && check["case"] == case
                && check["state"] == if required { "passed" } else { "skipped" },
            "missing or reordered evidence: {kind} {case}"
        );
    }
    let full = img.files.contains_key(POLICY)
        && (inputs || logic)
        && profile.journeys.iter().any(|r| r.outcome == "won");
    ensure!(
        r["complete"] == full && r["grade"] == if full { "playthrough" } else { "smoke" },
        "invalid release grade"
    );
    Ok(())
}

pub(super) fn current(ws: &Workspace, key: &str, img: &Image) -> Result<Value> {
    let r = read(ws, key)?;
    ensure!(
        r["passed"] == true && r["ok"] == true && r["revision"] == img.revision(),
        "stale or failed receipt"
    );
    ensure!(
        r["runtime"] == runtime(ws)?,
        "runtime changed since verification"
    );
    let spec = Profile::read(ws, img)?;
    verify_coverage(&r, img, &spec)?;
    map_inputs(ws, img, r["checks"].as_array().context("missing checks")?)?;
    if let Some(pinned) = &spec.baseline {
        ensure!(
            r["baseline"] == pinned.as_str(),
            "receipt does not use the pinned quality baseline"
        );
    }
    if spec.needs_baseline() || r["baseline"].is_string() {
        let previous = read(ws, field(&r, "baseline")?)?;
        ensure!(previous["passed"] == true, "unverified baseline");
        if spec.require_same_logic {
            let cases = |report: &Value| -> Result<serde_json::Map<String, Value>> {
                match_case(report, "logic", "suite")
                    .and_then(|v| v["cases"].as_object())
                    .filter(|m| !m.is_empty())
                    .cloned()
                    .context("missing baseline logic evidence")
            };
            ensure!(
                checks::logic_changes(&cases(&previous)?, &cases(&r)?).is_empty(),
                "changed or incomplete logic evidence"
            );
        }
        for shot in &spec.shots {
            if !shot
                .regions
                .iter()
                .any(|v| v.max_changed_permille.is_some())
            {
                continue;
            }
            let proof =
                match_case(&previous, "visual", &shot.id).context("missing reference frame")?;
            visual::verify_trial(&ws.output()?, proof, field(&previous, "id")?)?;
        }
    }
    let id = field(&r, "id")?;
    let archive = pack::decode(&pack::path(ws, id)?, Some(id))?;
    ensure!(
        archive.descriptor["files"] == r["files"],
        "runtime package inventory changed"
    );
    asset_inputs(ws, img, r["assets"].as_str())?;
    for c in r["checks"].as_array().unwrap() {
        ensure!(
            matches!(c["state"].as_str(), Some("skipped" | "passed")),
            "unverified quality check"
        );
        if c["state"] == "passed" {
            let res = &c["result"];
            ensure!(res["ok"] == true, "missing evidence in passed check");
            if c["kind"] == "visual" {
                visual::verify_trial(&ws.output()?, res, id)?;
            }
            if c["kind"] == "network" {
                pair::verify(ws, res)?;
            }
        }
    }
    Ok(r)
}

pub(super) fn median(r: &Value, path: &str) -> Option<f64> {
    let rows = r["runs"].as_array()?;
    let mut values = rows
        .iter()
        .map(|q| q["cost"].pointer(path)?.as_f64())
        .collect::<Option<Vec<_>>>()?;
    values.sort_by(f64::total_cmp);
    let m = values.len() / 2;
    if values.is_empty() {
        None
    } else if values.len().is_multiple_of(2) {
        Some((values[m - 1] + values[m]) * 0.5)
    } else {
        Some(values[m])
    }
}

pub(super) fn compare(ws: &Workspace, p: &Value) -> Result<Value> {
    let before = read(ws, field(p, "before")?)?;
    let after = read(ws, field(p, "after")?)?;
    let a = before["files"]
        .as_object()
        .context("missing earlier package inventory")?;
    let b = after["files"]
        .as_object()
        .context("missing later package inventory")?;
    let files = a
        .keys()
        .chain(b.keys())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .filter(|key| a.get(*key) != b.get(*key))
        .collect::<Vec<_>>();
    let mut changes = vec![];
    let old = before["checks"].as_array().unwrap();
    let new = after["checks"].as_array().unwrap();
    let same = |x: &Value, y: &Value| x["kind"] == y["kind"] && x["case"] == y["case"];
    for c in new {
        let earlier = old.iter().find(|r| same(r, c));
        let prev = earlier.unwrap_or(&Value::Null);
        let first = &prev["result"];
        let last = &c["result"];
        let mut item =
            json!({"kind":c["kind"],"case":c["case"],"before":prev["state"],"after":c["state"]});
        if prev["state"] == "passed" && c["state"] == "failed" {
            item["regression"] = json!(true);
        }
        if let Some(f) = c.get("failure") {
            item["failure"] = f.clone();
        }
        if c["kind"] == "outcome" {
            item["outcome"] = json!({"before":first["report"]["result"],"after":last["report"]["result"],
                "beforeFrame":first["report"]["frames"],"afterFrame":last["report"]["frames"]});
        }
        if c["kind"] == "performance"
            && first["settings"].is_string()
            && first["settings"] == last["settings"]
        {
            let mut metrics = vec![];
            for (name, path) in profile::COST {
                if let (Some(a), Some(b)) = (median(first, path), median(last, path)) {
                    metrics.push(json!({"name":name,"before":a,"after":b,"delta":b-a,
                        "percent":(a>0.).then(||(b-a)*100./a)}));
                }
            }
            item["metrics"] = json!(metrics);
            item["sameMap"] = json!(first["mapDigest"] == last["mapDigest"]);
        }
        if c["kind"] == "logic"
            && let Some(cases) = last["cases"].as_object()
        {
            let empty = serde_json::Map::new();
            let base = first["cases"].as_object().unwrap_or(&empty);
            item["changedCases"] = json!(checks::logic_changes(base, cases));
        }
        if c["kind"] == "visual"
            && first["settings"].is_string()
            && first["settings"] == last["settings"]
        {
            item["stateChanged"] = json!(first["stateHash"] != last["stateHash"]);
            let mut regions = vec![];
            for region in last["regions"].as_array().into_iter().flatten().take(12) {
                regions.push(
                    visual::delta(&ws.output()?, first, last, &region["spec"])
                        .unwrap_or_else(|e| checks::failure(&e)),
                );
            }
            item["regions"] = json!(regions);
        }
        changes.push(item);
    }
    let removed = old
        .iter()
        .filter(|r| !new.iter().any(|c| same(r, c)))
        .map(|r| json!({"kind":r["kind"],"case":r["case"]}))
        .collect::<Vec<_>>();
    Ok(
        json!({"before":p["before"],"after":p["after"],"changedFiles":files,"removed":removed,
        "sameRuntime":before["runtime"]==after["runtime"],"samePolicy":before["policy"]==after["policy"],
        "sameRules":before["rules"]==after["rules"],"sameMatchInputs":before["matchInputs"]==after["matchInputs"],
        "samePresentation":before["presentation"]==after["presentation"],"sameAcceptance":before["acceptance"]==after["acceptance"],
        "changes":changes}),
    )
}
