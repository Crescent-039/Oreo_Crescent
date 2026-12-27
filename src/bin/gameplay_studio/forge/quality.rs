//! Evidence is scoped to the exact source image, the authored policy, the
//! verified archive, the tool/runtime and the original asset inputs. Editing
//! a source, a package or a report cannot silently reuse a passing record.
use super::*;
use content::Image;
use preview::controls::Script;
use profile::Profile;
use transaction::{folder, home};

mod checks;
mod data;
mod findings;
mod pair;
mod profile;
mod records;
mod release;
#[cfg(test)]
mod tests;

pub(super) const POLICY: &str = "Quality.json";
const CAP: usize = 12 << 20;

pub(super) fn validate(raw: &[u8]) -> Result<()> {
    Profile::parse(serde_json::from_str(&normalized(raw)?)?)?;
    Ok(())
}

/// Keep post-play criteria in the editor, isolated from the playable archive.
pub(super) fn surveys(img: &Image) -> Result<Value> {
    let Some(raw) = img.files.get(POLICY) else {
        return Ok(json!({}));
    };
    let profile = Profile::parse(serde_json::from_str(&normalized(raw)?)?)?;
    Ok(json!(profile.blind_surveys))
}

/// Run the package QA readback without persisting a new quality policy.
/// This endpoint does not create or certify a quality receipt.
pub(super) fn capture(ws: &mut Workspace, archive: &Package, p: &Value) -> Result<Value> {
    let frame = number(p, "frame", 1, 3598, 1)? as u32;
    let seed = number(p, "seed", 1, i32::MAX as u64, 1592590337)? as u32;
    let map = field(p, "map")?;
    pack::map_bytes(&archive.image, map)?;
    let player: Option<Script> = p
        .get("player")
        .map(|v| serde_json::from_value(v.clone()))
        .transpose()?;
    if let Some(plan) = player.as_ref() {
        plan.validate(frame + 1)?;
    }
    let shot = profile::Shot {
        id: "probe".to_owned(),
        map: map.to_owned(),
        frame,
        seed,
        player,
        regions: vec![],
    };
    let mut evidence = checks::shot(ws, archive, &shot, None)?;
    evidence["package"] = archive.descriptor["id"].clone();
    evidence["compiled"] = json!(true);
    Ok(evidence)
}

fn describe() -> Value {
    json!({"version":1,"file":POLICY,"sample":profile::example("sample/breakwater.map"),
        "limits":"1..8 shots with 1..12 regions each, 1..6 workloads with 1..5 repeats, up to 12 complete journeys and 8 navigation suites.",
        "regions":{"occupied":["depth","surface","receiver","objects","bodies","shadows"],
        "covered":"objects vs settled bodies. Filter underlying type, kind or display id with owner. A missing body fails.",
        "contrast":"luma range 0..255","meanLuma":"mean display luminance 0..255, includes black pixels","lit":"nonzero display luminance pixels",
        "coordinates":"[left,top,width,height] on the named layer",
        "baseline":"Set maxChangedPermille and optional tolerance for a reviewed baseline receipt. Missing baselines fail closed."},
        "benchmarks":profile::COST.iter().map(|(n,p)|json!({"name":n,"field":p})).collect::<Vec<_>>(),
        "budgets":"Each repetition must pass. Timing is in ms. Memory in MiB. A null reading cannot satisfy a limit. GPU local and nonlocal are sampled WDDM charges, not board capacity.",
        "maxIncreasePercent":"Optional per-benchmark limits for max metrics, e.g. {maxTickP99Ms:20}. Requires 3..5 complete runs in each report with the same seed, map, timing and input script. Compare medians against a positive baseline. Missing or mismatched evidence cannot pass.",
        "requireSameLogic":"Compare scenario inventory, map, seed, observations, final hash and trace. No prior suite or missing evidence fails this gate.",
        "blindSurveys":"Optional map to observation settings (seed, frames, size, start, interval, markers, focus, destination). Separate from authored journeys. No commands or grading.",
        "journeys":"id, map, seed?, frames, outcome (won, lost, draw), minEndFrame?, maxEndFrame? (inclusive final report frames), player? using the compiled player protocol. A frame limit alone never proves completion.",
        "navigation":"Each entry is a map.playability request with map, checks, seed?, verifyReplay?.",
        "network":"requireNetwork=true runs the package twice on loopback. OREO_STUDIO_PAIR_ROOT must point to the dedicated local test installations at process startup. No caller-supplied network hosts.",
        "failure":"Failed checks include failure.code and failure.pointer, a JSON Pointer into quality.report. Summary checks and director handoff carry the same locator.",
        "workflow":["quality.plan","pack.build","quality.run","quality.report","quality.compare","quality.seal"],
        "gameData":"Hash top-level game archives, rules and art outside the package at the beginning and end. Client settings and spawn files are not game content.",
        "safe":"Sealing emits only package and redacted verification evidence, no game data, binaries, source or private logs. No publishing."})
}

fn plan(s: &Service) -> Result<Value> {
    let img = Image::read(&s.ws)?;
    let profile = Profile::read(&s.ws, &img)?;
    let need_baseline = profile.needs_baseline();
    Ok(
        json!({"revision":img.revision(),"declared":img.files.contains_key(POLICY),
        "policy":profile,"policySha256":img.files.get(POLICY).map(|v|sha256_hex(v)),
        "needBaseline":need_baseline,"networkAvailable":pair::configured(),
        "engineAvailable":s.ws.game.is_some(),
        "scenarios":img.files.keys().filter(|v|v.starts_with("Scenarios/")).count(),
        "acceptance":img.files.keys().filter(|v|v.starts_with("Acceptance/")).count(),
        "steps":[{"method":"pack.build"},{"method":"quality.run","params":{"id":"$build"}}]}),
    )
}

fn step(
    ws: &Workspace,
    checks: &mut Vec<Value>,
    total: usize,
    kind: &str,
    case: &str,
    result: Option<Result<Value>>,
) -> Result<()> {
    ws.task.check_cancel()?;
    let detail = result.map(|r| r.unwrap_or_else(|e| checks::failure(&e)));
    let state = match detail.as_ref() {
        Some(v) if v["ok"] == true => "passed",
        Some(_) => "failed",
        None => "skipped",
    };
    let mut row = json!({"kind":kind,"case":case,"state":state,"result":detail});
    if state == "failed" {
        row["failure"] = findings::first(checks.len(), kind, &row["result"]);
    }
    checks.push(row);
    ws.task.progress(kind, checks.len(), total)
}

fn match_case<'a>(report: &'a Value, kind: &str, case: &str) -> Option<&'a Value> {
    report["checks"]
        .as_array()?
        .iter()
        .find(|t| t["kind"] == kind && t["case"] == case && t["state"] == "passed")
        .map(|t| &t["result"])
}

fn verified_build(s: &mut Service, img: &Image, id: &str) -> Result<Package> {
    // Check the requested file *before* a rebuild could recreate a missing
    // artifact. Then ensure that our reproducible build is byte-identical.
    let path = pack::path(&s.ws, id)?;
    ensure!(plain(&path)?.is_file(), "missing package");
    let expected = pack::run(s, "build", &json!({"base":img.revision()}))?;
    ensure!(
        expected["id"] == id,
        "conflict: package does not match the current source. Rebuild before verification"
    );
    pack::decode(&path, Some(id))
}

fn select_baseline(profile: &Profile, requested: Option<&str>) -> Result<Option<String>> {
    if let (Some(pinned), Some(key)) = (&profile.baseline, requested) {
        ensure!(pinned == key, "cannot replace the pinned quality baseline");
    }
    Ok(profile
        .baseline
        .clone()
        .or_else(|| requested.map(str::to_owned)))
}

// Pin the effective baseline before handing work to any contributors. This
// also handles a quality policy added by a task in the same request.
pub(super) fn goal_baseline(
    ws: &Workspace,
    img: &Image,
    edit: Option<&Value>,
    requested: Option<&str>,
) -> Result<Option<String>> {
    let profile = if let Some(spec) = edit {
        Profile::parse(spec.clone())?
    } else {
        Profile::read(ws, img)?
    };
    let key = select_baseline(&profile, requested)?;
    ensure!(
        !profile.needs_baseline() || key.is_some(),
        "relative quality checks require qualityBaseline or Quality.json.baseline"
    );
    if let Some(id) = &key {
        let report = records::read(ws, id)?;
        ensure!(
            report["passed"] == true,
            "qualityBaseline must be a passing quality receipt"
        );
    }
    Ok(key)
}

fn run(s: &mut Service, p: &Value) -> Result<Value> {
    let id = field(p, "id")?;
    let img = Image::read(&s.ws)?;
    let rev = img.revision();
    if p.get("base").is_some() {
        ensure!(
            field(p, "base")? == rev,
            "conflict: expected source revision"
        );
    }
    let profile = Profile::read(&s.ws, &img)?;
    let requested = p
        .get("baseline")
        .map(|_| field(p, "baseline"))
        .transpose()?;
    let selected = select_baseline(&profile, requested)?;
    let baseline = selected.as_deref();
    let prior = baseline.map(|k| records::read(&s.ws, k)).transpose()?;
    ensure!(
        prior.as_ref().is_none_or(|r| r["passed"] == true),
        "a failed receipt is not a reviewed baseline"
    );
    ensure!(
        simulation::data_dir(&s.ws, s.data.as_deref())? == simulation::data_dir(&s.ws, None)?,
        "simulation and graphics must use the same game data"
    );
    let before = records::runtime(&s.ws)?;
    let archive = verified_build(s, &img, id)?;
    let ws = &mut s.ws;
    let total = profile.checks();
    let mut checks = vec![];
    ws.task.progress("package", 0, total)?;
    let asset = assets::gate(ws, &img);
    let fingerprint = asset
        .as_ref()
        .ok()
        .and_then(|v| v["fingerprint"].as_str())
        .map(str::to_owned);
    step(
        ws,
        &mut checks,
        total,
        "assets",
        "recipes",
        (!asset.as_ref().is_ok_and(|v| v["declared"] == false)).then(|| {
            asset.map(|mut a| {
                if let Some(obj) = a.as_object_mut() {
                    obj.remove("items");
                }
                a
            })
        }),
    )?;
    let layout = records::install(ws, &archive);
    step(ws, &mut checks, total, "package", "clean", Some(layout))?;
    let has_logic = img.files.keys().any(|k| k.starts_with("Scenarios/"));
    let logic = (has_logic || profile.require_same_logic).then(|| {
        ensure!(
            has_logic,
            "requireSameLogic requires at least one project scenario"
        );
        checks::logic(
            ws,
            s.data.as_deref(),
            &img,
            prior.as_ref().and_then(|p| match_case(p, "logic", "suite")),
            profile.require_same_logic,
        )
    });
    step(ws, &mut checks, total, "logic", "suite", logic)?;
    let inputs = acceptance::has_cases(&img).then(|| checks::accepted(ws, &img, &archive, id));
    step(ws, &mut checks, total, "players", "suite", inputs)?;
    for n in &profile.navigation {
        let map = field(n, "map")?;
        let results = checks::navigation(ws, s.data.as_deref(), &img, n);
        step(ws, &mut checks, total, "navigation", map, Some(results))?;
    }
    for shot in &profile.shots {
        ws.task.progress(&shot.id, checks.len(), total)?;
        let result = checks::shot(
            ws,
            &archive,
            shot,
            prior
                .as_ref()
                .and_then(|p| match_case(p, "visual", &shot.id)),
        );
        step(ws, &mut checks, total, "visual", &shot.id, Some(result))?;
    }
    for bench in &profile.benchmarks {
        let result = checks::bench(
            ws,
            &archive,
            bench,
            prior
                .as_ref()
                .and_then(|p| match_case(p, "performance", &bench.id)),
        );
        step(
            ws,
            &mut checks,
            total,
            "performance",
            &bench.id,
            Some(result),
        )?;
    }
    for run in &profile.journeys {
        ws.task.progress(&run.id, checks.len(), total)?;
        let result = checks::journey(ws, &archive, run);
        step(ws, &mut checks, total, "outcome", &run.id, Some(result))?;
    }
    let network = profile
        .require_network
        .then(|| pair::run(ws, s.data.as_deref(), &archive, &profile));
    step(ws, &mut checks, total, "network", "loopback", network)?;
    let fresh = (|| -> Result<Value> {
        transaction::snapshot(ws, &rev)?;
        archive.verify_unchanged(&pack::path(ws, id)?)?;
        ensure!(
            before == records::runtime(ws)?,
            "runtime changed during verification"
        );
        records::asset_inputs(ws, &img, fingerprint.as_deref())?;
        records::map_inputs(ws, &img, &checks)?;
        Ok(json!({"ok":true}))
    })();
    step(ws, &mut checks, total, "integrity", "inputs", Some(fresh))?;
    let passed = checks.iter().all(|c| c["state"] != "failed");
    let complete = passed
        && img.files.contains_key(POLICY)
        && (acceptance::has_cases(&img) || img.files.keys().any(|f| f.starts_with("Scenarios/")))
        && profile.journeys.iter().any(|r| r.outcome == "won");
    let assets = archive.descriptor["files"].clone();
    let report = json!({"version":1,"project":ws.name,"id":id,"revision":rev,"runtime":before,
        "policy":sha256_hex(&serde_json::to_vec(&profile)?),"assets":fingerprint,"baseline":baseline,
        "recorded":time_id().saturating_div(1_000_000) as u64,"ok":passed,"passed":passed,
        "complete":complete,"grade":if !passed{"failed"}else if complete{"playthrough"}else{"smoke"},
        "acceptance":img.acceptance(),"files":assets,"rules":archive.descriptor["rules"],
        "matchInputs":archive.descriptor["matchInputs"],"presentation":archive.descriptor["presentation"],
        "checks":checks});
    records::save(ws, &report)
}

/// Revalidate the immutable evidence against a queued candidate just before
/// publishing or approving it. Don't assume the current disk image is that candidate.
pub(super) fn current(s: &Service, receipt: &str, image: &Image) -> Result<Value> {
    records::current(&s.ws, receipt, image)
}

/// Check the identity of an archived receipt without claiming that an older
/// revision is current. Publication still goes through current().
pub(super) fn archived(ws: &Workspace, key: &str) -> Result<Value> {
    records::read(ws, key)
}

pub(super) fn dispatch(s: &mut Service, op: &str, p: &Value) -> Result<Value> {
    match op {
        "describe" => Ok(describe()),
        "plan" => plan(s),
        "run" => run(s, p),
        "list" => records::list(&s.ws, p),
        "report" => archived(&s.ws, field(p, "receipt")?),
        "compare" => records::compare(&s.ws, p),
        "check" => current(s, field(p, "receipt")?, &Image::read(&s.ws)?),
        "seal" => release::seal(s, p),
        _ => bail!("unknown quality method"),
    }
}
