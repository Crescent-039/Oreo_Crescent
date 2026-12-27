//! Desktop adapters use bounded project IDs. Editing still goes through the
//! same revision-pinned transaction engine that a remote agent uses.
use super::*;

pub(super) fn inspect_map(s: &Service, p: &Value) -> Result<Value> {
    object(p, "id base")?;
    let map = field(p, "id")?;
    let img = transaction::snapshot(&s.ws, field(p, "base")?)?;
    let raw = pack::map_bytes(&img, map)?;
    let data = resolve_terrain(&s.ws, s.data.as_deref())?;
    let mut report = maps::analyze_with_data(raw, data.as_deref())?;
    if let Ok(mut pic) = maps::briefing(s, raw) {
        pic["map"] = json!(map);
        report["briefingMap"] = pic;
    }
    report["map"] = json!(map);
    report["base"] = p["base"].clone();
    Ok(report)
}

pub(super) fn inspect_asset(s: &mut Service, p: &Value) -> Result<Value> {
    object(p, "id")?;
    let mut result = s.call("asset.inspect", p)?;
    let output = result["recipe"]["output"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    if !output.is_empty()
        && let Ok(view) = s.call("visual.asset", &json!({"file":output}))
    {
        result["deployed"] = view;
    }
    Ok(result)
}
pub(super) fn build(s: &mut Service, p: &Value) -> Result<Value> {
    object(p, "base")?;
    let mut built = s.call("asset.build", p)?;
    if built["ok"] == true && built["edits"].as_array().is_some_and(|q| !q.is_empty()) {
        let plan = s.call(
            "project.plan",
            &json!({"base":built["base"],"edits":built["edits"]}),
        )?;
        built["candidate"] = plan["candidate"].clone();
        built["files"] = plan["files"].clone();
    }
    Ok(built)
}

pub(super) fn decorate(s: &mut Service, p: &Value) -> Result<Value> {
    object(p, "base map region style seed count")?;
    preview(s, "map.decorate", p)
}

pub(super) fn landscape(s: &mut Service, p: &Value) -> Result<Value> {
    let method = if p.get("map").is_some() {
        object(p, "base map expected surface")?;
        "map.surface"
    } else {
        object(p, "base name spec attempts")?;
        "map.search"
    };
    preview(s, method, p)
}

fn preview(s: &mut Service, method: &str, p: &Value) -> Result<Value> {
    let mut report = s.call(method, p)?;
    if report["ok"] == true {
        let params = json!({"base":p["base"],"edits":[report["edit"]]});
        let (_, img, plan) = transaction::proposal(&s.ws, s.data.as_deref(), &params)?;
        report["candidate"] = plan["candidate"].clone();
        report["edits"] = params["edits"].clone();
        report["files"] = plan["files"].clone();
        let map = field(&report, "map")?.to_owned();
        let bytes = pack::map_bytes(&img, &map)?;
        ensure!(
            sha256_hex(bytes) == report["sha256"],
            "map changed while preparing preview"
        );
        if let Ok(mut pic) = maps::briefing(s, bytes) {
            pic["map"] = json!(map);
            report["briefingMap"] = pic;
        }
    }
    Ok(report)
}

pub(super) fn publish(s: &mut Service, p: &Value) -> Result<Value> {
    object(p, "base edits candidate")?;
    let edits = p["edits"].as_array().context("missing proposal")?;
    ensure!(
        edits.len() == 1 && matches!(edits[0]["op"].as_str(), Some("assetBuild" | "map")),
        "expected one approved build or map edit"
    );
    let img = transaction::snapshot(&s.ws, field(p, "base")?)?;
    let mut args = p.clone();
    args["verify"] = json!(
        acceptance::has_cases(&img) || img.files.keys().any(|key| key.starts_with("Scenarios/"))
    );
    saved(s, "project.apply", &args)
}

// Return the editor model alongside a completed transaction. Edits can
// change a plugin's files list. Never silently adopt a later external edit
// or convert a successful write into an error if reloading failed.
pub(super) fn saved(s: &mut Service, method: &str, p: &Value) -> Result<Value> {
    let mut result = s.call(method, p)?;
    let rev = if method == "project.undo" {
        &result["revision"]
    } else {
        &result["transaction"]["revision"]
    };
    if let Some(next) = rev.as_str()
        && let Ok(document) = s.ws.dispatch("/api/open", b"{}")
        && transaction::snapshot(&s.ws, next).is_ok()
    {
        result["document"] = document;
    }
    Ok(result)
}

pub(super) fn report(s: &mut Service, p: &Value) -> Result<Value> {
    let mut r = s.call("quality.report", p)?;
    let output = s.ws.output()?;
    // Never follow the path stored in an editable artifact. Reconstruct
    // the only allowed frame path, validate its contents, then expose it.
    for check in r["checks"].as_array_mut().context("missing checks")? {
        if check["kind"] != "visual" {
            continue;
        }
        let shot = &mut check["result"];
        if let Ok(file) = visual::thumbnail(&output, shot) {
            shot["verifiedImage"] = json!(file);
        } else if let Some(obj) = shot.as_object_mut() {
            obj.remove("verifiedImage");
        }
    }
    Ok(r)
}
