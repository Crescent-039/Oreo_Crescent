//! The workbench reads verified service views. No local copy of credentials
//! and no approval, proposal or publish path in the operator's dashboard.
use super::*;

pub(super) fn index(image: &content::Image, out: &mut Value) {
    let mut scenarios = serde_json::Map::new();
    for (path, bytes) in &image.files {
        if let Some(name) = path.strip_prefix("Scenarios/")
            && let Ok(data) = serde_json::from_str::<Value>(
                std::str::from_utf8(bytes)
                    .unwrap_or("")
                    .trim_start_matches('\u{feff}'),
            )
            && let Some(map) = data["map"].as_str()
        {
            scenarios.insert(name.into(), json!(map));
        }
    }
    out["scenarioMaps"] = Value::Object(scenarios);
    let mut maps = image
        .files
        .keys()
        .filter_map(|name| name.strip_prefix("Maps/"))
        .map(|id| format!("project/{id}"))
        .collect::<BTreeSet<_>>();
    maps.insert("sample/breakwater.map".to_owned());
    out["playMaps"] = json!(maps);
    // A broken policy should not disable the rest of the editor.
    match quality::surveys(image) {
        Ok(settings) => out["blindSurveys"] = settings,
        Err(err) => out["surveyError"] = json!(format!("{err:#}")),
    }
}

// Changes published by other service sessions should invalidate an open
// page even if they didn't run a job on this desktop. Metadata is only an
// invalidation hint. Every full refresh still verifies the actual records.
pub(super) fn stamp(s: &Service, p: &Value, response: &Value) -> Result<Value> {
    let home = transaction::home(&s.ws)?;
    let mut times = Vec::new();
    for path in ["roadmaps", "director", "director/repairs", "blind"] {
        let m = std::fs::symlink_metadata(home.join(path))
            .ok()
            .and_then(|m| m.modified().ok())
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_nanos().to_string());
        times.push(m);
    }
    let flow = &response["flow"];
    // Never re-read the project just for this hint during a play session.
    let rev = if let Some(v) = flow["projectRevision"].as_str() {
        v.to_owned()
    } else if let Some(v) = response["index"]["revision"].as_str() {
        v.to_owned()
    } else if p["idle"] == true && flow["running"] != true {
        content::Image::read(&s.ws)?.revision()
    } else {
        return Ok(Value::Null);
    };
    Ok(json!([rev, times]))
}

pub(super) fn summary(s: &mut Service, p: &Value) -> Value {
    let mut query = |method: &str, args: Value| {
        s.call(method, &args)
            .unwrap_or_else(|e| json!({"error":format!("{e:#}")}))
    };
    match p["tab"].as_str() {
        Some("repairs") => query("repair.list", json!({"limit":64})),
        Some("traces") => query("provenance.assets", json!({"limit":128})),
        Some("blind") => query("blind.list", json!({"limit":64})),
        _ => director::roadmap_desktop(s, p["plan"].as_str())
            .unwrap_or_else(|e| json!({"error":format!("{e:#}")})),
    }
}

pub(super) fn capture(s: &mut Service, p: &Value) -> Result<Value> {
    let receipt = s.call("job.result", &json!({"id":p["id"],"step":p["step"]}))?;
    ensure!(
        receipt["ok"] == true && receipt["method"] == "provenance.capture",
        "未找到成功的追踪记录"
    );
    let r = &receipt["result"];
    let q = json!({"trial":r["trial"],"frame":r["frame"]});
    let mut frame = s.call("provenance.frame", &q)?;
    ensure!(
        frame["package"] == r["package"] && frame["compiled"] == true,
        "截图和成品包的关联已失效"
    );
    frame["assets"] = s.call(
        "provenance.assets",
        &json!({"package":r["package"],"trial":r["trial"],"frame":r["frame"],"limit":128}),
    )?;
    let mut results = Vec::new();
    pictures(
        &s.ws,
        &json!({"captures":[{"file":frame["screenshot"],"frame":frame["frame"]}]}),
        &mut results,
    )?;
    frame["pictures"] = json!(results);
    frame["job"] = p["id"].clone();
    Ok(frame)
}
