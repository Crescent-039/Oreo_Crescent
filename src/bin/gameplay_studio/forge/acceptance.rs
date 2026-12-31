//! Independent, add-only player journeys. No direct simulation actions or
//! precomputed success values. The client routes the input through its own
//! HUD and the ordinary trial observer checks what changed afterwards.
use super::*;
use content::Image;
use preview::controls::{Edge, Script};
use scenario::Trial;

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Case {
    version: u32,
    goal: String,
    targets: Vec<String>,
    plugin: String,
    map: String,
    #[serde(default = "default_seed")]
    seed: u32,
    frames: u32,
    #[serde(default = "sizes")]
    resolutions: Vec<[u32; 2]>,
    actors: Value,
    inputs: Vec<Edge>,
    assertions: Vec<Value>,
    #[serde(default)]
    captures: Vec<u32>,
    #[serde(default)]
    visual: bool,
}
fn default_seed() -> u32 {
    1592590337
}
fn sizes() -> Vec<[u32; 2]> {
    vec![[1280, 720]]
}

impl Case {
    fn parse(spec: &Value) -> Result<Self> {
        ensure!(
            serde_json::to_vec(spec)?.len() <= 128 << 10,
            "acceptance file exceeds 128 KiB"
        );
        let c: Self = serde_json::from_value(spec.clone())?;
        ensure!(
            c.inputs.iter().all(|v| v.turn.is_none()),
            "blind decisions cannot replace acceptance assertions"
        );
        ensure!(
            c.version == 1
                && (1..=200).contains(&c.goal.trim().chars().count())
                && !c.goal.chars().any(char::is_control),
            "expected version=1 and a printable goal"
        );
        ensure!(
            (1..=64).contains(&c.targets.len())
                && c.targets
                    .iter()
                    .all(|k| !k.is_empty() && k.len() <= 512 && !k.chars().any(char::is_control)),
            "supply stable targets"
        );
        ensure!(
            (1..=4).contains(&c.resolutions.len())
                && c.resolutions.iter().collect::<BTreeSet<_>>().len() == c.resolutions.len(),
            "expected 1..4 distinct resolutions"
        );
        let trial = c.trial()?;
        for &size in &c.resolutions {
            c.script(size).validate(trial.frames)?;
        }
        let last = c.inputs.last().context("missing input")?.frame;
        ensure!(
            c.inputs
                .iter()
                .any(|i| matches!(i.op.as_str(), "click" | "drag" | "key")),
            "a player journey must take an action"
        );
        ensure!(
            c.assertions
                .iter()
                .any(|a| a["frame"].as_u64().is_some_and(|t| t > u64::from(last))),
            "a state assertion must follow the last input"
        );
        Ok(c)
    }
    fn trial(&self) -> Result<Trial> {
        Trial::parse(&serde_json::to_vec(&json!({
            "version":1,"plugin":self.plugin,"map":self.map,"seed":self.seed,"frames":self.frames,
            "actors":self.actors,"actions":[],"assertions":self.assertions,"captures":self.captures,
            "visual":self.visual
        }))?)
    }
    fn script(&self, size: [u32; 2]) -> Script {
        Script {
            size,
            plugin: self.plugin.clone(),
            inputs: self.inputs.clone(),
        }
    }
}
pub(super) fn case_map(raw: &[u8]) -> Result<String> {
    Ok(Case::parse(&serde_json::from_str(&normalized(raw)?)?)?.map)
}
pub(super) fn validate(spec: &Value) -> Result<()> {
    Case::parse(spec).map(|_| ())
}
pub(super) fn describe() -> Value {
    json!({"version":1,"directory":"Acceptance/","add":{"op":"acceptance","name":"mirror","spec":"object as below"},
    "rules":["Use the same actor and assertion format as a trial, but no direct actions. Inputs run after the indicated HUD frame. A later game-state assertion is required.",
        "Widgets use their visible, evaluated hit rectangle. A scripted widget step may specify plugin to target another HUD. The case plugin still owns the assertions. Use item for a grid or list. A later panel covering the interaction point is an error.",
        "command on click/key/drag means exactly one outgoing accepted packet from the selected HUD plugin, optionally with arg. Check consequences with assertions. On check or a disabled widget it checks the binding.",
        "Coordinates are client pixels. To box-select use drag with point, to and minSelected. Specify toItem instead of to for inventory items.",
        "Use acceptance.run with a spec or a stored filename, acceptance.suite for all. project.verify and protected project.apply include all player checks."],
    "limits":{"steps":64,"cases":64,"resolutions":4,"min":[800,600],"max":[3840,2160],"frames":3598},
    "inputFields":["frame","op","plugin","widget","point","to","button","key","item","toItem","command","arg","visible","enabled","text","minSelected"],
    "operations":["check","click","key","move","drag"],"key":"ASCII letter or digit","button":["left","right"],
    "example":serde_json::from_str::<Value>(include_str!("../../../../examples/gameplay/AegisLab/Acceptance/mirror.json")).expect("validated example")})
}

pub(super) fn list(image: &Image) -> Result<Value> {
    let mut rows = Vec::new();
    for (file, raw) in &image.files {
        if !file.starts_with("Acceptance/") {
            continue;
        }
        let spec: Value = serde_json::from_str(&normalized(raw)?)?;
        let c = Case::parse(&spec).with_context(|| file.clone())?;
        rows.push(json!({"file":file,"goal":c.goal,"targets":c.targets,"map":c.map,"inputs":c.inputs.len(),
            "assertions":c.assertions.len(),"resolutions":c.resolutions,"digest":sha256_hex(raw)}));
    }
    Ok(json!({"revision":image.revision(),"acceptance":image.acceptance(),"cases":rows}))
}

fn first_error(report: &Value) -> Value {
    let player = &report["preview"]["probe"]["player"];
    if let Some(s) = player["steps"]
        .as_array()
        .and_then(|v| v.iter().find(|s| s["passed"] != true))
    {
        return json!({"stage":"input","detail":s});
    }
    if player["passed"] != true {
        return json!({"stage":"input","reason":"missing or incomplete input evidence"});
    }
    if let Some(q) = report["assertions"]
        .as_array()
        .and_then(|v| v.iter().find(|v| v["passed"] != true))
    {
        return json!({"stage":"state","detail":q});
    }
    json!({"stage":"preview","report":report["preview"]["report"],"errors":report["preview"]["script_errors"]})
}
fn one(ws: &mut Workspace, raw: &Value, file: &str, brief: bool) -> Result<Value> {
    let c = Case::parse(raw)?;
    let map = sha256_hex(&ws.map_bytes(&c.map)?);
    let mut runs = Vec::new();
    let mut ok = true;
    let spec = serde_json::to_vec(raw)?;
    for &size in &c.resolutions {
        ws.task.progress(file, runs.len(), c.resolutions.len())?;
        let mut trial = c.trial()?;
        trial.player = Some(c.script(size));
        trial.expected_map = Some(map.clone());
        let result = ws.run_plan(&spec, None, trial);
        let row = match result {
            Ok(r) => {
                let pass = r["ok"] == true;
                ok &= pass;
                let mut row = json!({"size":size,"ok":pass,"status":if pass{"passed"}else{"failed"},
                    "trial":r["trial"],"report":r["report"],
                    "firstFailure":if pass{Value::Null}else{first_error(&r)},
                    "steps":r["preview"]["probe"]["player"]["steps"].as_array().map(Vec::len),
                    "captures":r["captures"].as_array().map(|xs|xs.iter().map(|v|json!({"frame":v["frame"],"file":v["file"]})).collect::<Vec<_>>())});
                if !brief {
                    row["input"] = r["preview"]["probe"]["player"].clone();
                    row["assertions"] = r["assertions"].clone();
                    if c.visual {
                        row["visualFrames"] = fx::frames(&r)?.into();
                    }
                }
                row
            }
            Err(e) => {
                ok = false;
                json!({"size":size,"ok":false,"status":"inconclusive","error":format!("{e:#}")})
            }
        };
        runs.push(row);
    }
    let status = if ok {
        "passed"
    } else if runs.iter().any(|r| r["status"] == "failed") {
        "failed"
    } else {
        "inconclusive"
    };
    Ok(
        json!({"ok":ok,"status":status,"goal":c.goal,"file":file,"map":c.map,"mapDigest":map,"seed":c.seed,
        "specDigest":sha256_hex(&spec),"runs":runs,"saved":false}),
    )
}

pub(super) fn has_cases(image: &Image) -> bool {
    image.files.keys().any(|k| k.starts_with("Acceptance/"))
}
pub(super) fn suite(ws: &mut Workspace, img: &Image) -> Result<Value> {
    let mut cases = Vec::new();
    for (file, raw) in &img.files {
        if !file.starts_with("Acceptance/") {
            continue;
        }
        let spec: Value = serde_json::from_str(&normalized(raw)?)?;
        match one(ws, &spec, file, true) {
            Ok(v) => cases.push(v),
            Err(e) => cases.push(
                json!({"ok":false,"file":file,"status":"inconclusive","error":format!("{e:#}")}),
            ),
        }
    }
    let passed = cases.iter().filter(|c| c["ok"] == true).count();
    let status = if cases.is_empty() {
        "not_run"
    } else if passed == cases.len() {
        "passed"
    } else if cases.iter().any(|c| c["status"] == "failed") {
        "failed"
    } else {
        "inconclusive"
    };
    if status == "passed" {
        img.verify_test_maps(ws, &cases)?;
    }
    Ok(
        json!({"revision":img.revision(),"acceptance":img.acceptance(),"ok":status=="passed",
       "status":status,"passed":passed,"total":cases.len(),"cases":cases}),
    )
}
pub(super) fn run(ws: &Workspace, p: &Value, single: bool) -> Result<Value> {
    let img = Image::read(ws)?;
    let rev = img.revision();
    if let Some(expected) = p.get("base") {
        ensure!(
            expected == &rev,
            "conflict: acceptance needs the current revision"
        )
    }
    let (_hold, mut staged) = img.isolated(ws)?;
    let mut out = if single {
        if let Some(name) = p["case"].as_str() {
            let file = if name.starts_with("Acceptance/") {
                name.to_owned()
            } else {
                format!("Acceptance/{name}")
            };
            let raw = img.text(&file)?;
            one(&mut staged, &serde_json::from_str(&raw)?, &file, false)?
        } else {
            one(&mut staged, &p["case"], "<inline>", false)?
        }
    } else {
        suite(&mut staged, &img)?
    };
    transaction::snapshot(ws, &rev)?;
    if single && out["ok"] == true {
        img.verify_test_maps(ws, [&out])?;
    }
    out["revision"] = json!(rev);
    Ok(out)
}

// Replay the protected *inputs* against the actual compiled files. Neither
// test Lua nor alternate actor spawns are inserted into a released package.
// This can prove dispatch and visible UI state. Only the independent source
// suite checks simulation observations such as the final charge and cooldown.
pub(super) fn published_inputs(
    ws: &mut Workspace,
    archive: &Image,
    plugins: &[String],
    p: &Value,
) -> Result<Value> {
    let source = Image::read(ws)?;
    let rev = source.revision();
    if let Some(base) = p.get("base") {
        ensure!(
            base == &rev,
            "conflict: current acceptance revision required"
        )
    }
    let filter = p.get("case").map(|_| field(p, "case")).transpose()?;
    let mut cases = vec![];
    for (file, raw) in &source.files {
        let Some(name) = file.strip_prefix("Acceptance/") else {
            continue;
        };
        if filter.is_some_and(|k| k != name && k != file) {
            continue;
        }
        let spec: Value = serde_json::from_str(&normalized(raw)?)?;
        let c = Case::parse(&spec)?;
        let bytes = if c.map == "sample/breakwater.map" {
            Some(preview::SAMPLE)
        } else {
            c.map
                .strip_prefix("project/")
                .and_then(|rel| archive.files.get(&format!("Maps/{rel}")))
                .map(|v| v.as_ref())
        };
        let mut runs = vec![];
        for &size in &c.resolutions {
            ws.task.progress(file, runs.len(), c.resolutions.len())?;
            let result = bytes.context("map is not in this package").and_then(|map| {
                ws.play_compiled(
                    &c.map,
                    c.frames,
                    map,
                    archive,
                    Some(c.seed),
                    Some(&c.script(size)),
                    plugins.to_vec(),
                )
            });
            let row = match result {
                Ok(r) => {
                    let input = &r["probe"]["player"];
                    let first = input["steps"]
                        .as_array()
                        .and_then(|v| v.iter().find(|q| q["passed"] != true));
                    json!({"ok":r["ok"]==true && r["inputsPassed"]==true,"size":size,"compiled":r["compiled"],"inputsPassed":r["inputsPassed"],
                        "firstFailure":first,"steps":input["steps"].as_array().map(Vec::len),"report":r["report"]})
                }
                Err(e) => json!({"ok":false,"size":size,"error":format!("{e:#}")}),
            };
            runs.push(row);
        }
        cases.push(json!({"file":file,"goal":c.goal,"map":c.map,"seed":c.seed,"ok":runs.iter().all(|q|q["ok"]==true),"runs":runs}));
    }
    if filter.is_some() {
        ensure!(!cases.is_empty(), "unknown acceptance case")
    }
    transaction::snapshot(ws, &rev)?;
    let passed = cases.iter().filter(|q| q["ok"] == true).count();
    Ok(
        json!({"id":p["id"],"scope":"compiled player input and HUD only","stateAssertions":false,"revision":rev,
        "acceptance":source.acceptance(),"cases":cases,"total":cases.len(),"passed":passed,
        "ok":!cases.is_empty() && passed==cases.len(),"status":if cases.is_empty(){"not_run"}else if passed==cases.len(){"passed"}else{"failed"}}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn gameplay_studio_player_rejects_bypass_and_out_of_bounds() -> Result<()> {
        let spec = describe()["example"].clone();
        validate(&spec)?;
        for (field, value) in [
            ("actions", json!([{"op":"cast"}])),
            ("targets", json!([])),
            ("resolutions", json!([[1280, 720], [1280, 720]])),
            ("resolutions", json!([[7680, 4320]])),
        ] {
            let mut bad = spec.clone();
            bad[field] = value;
            assert!(validate(&bad).is_err());
        }
        for inputs in [
            json!([{"frame":1,"op":"key","key":"F4"}]),
            json!([{"frame":1,"op":"click","point":[-1,0]}]),
            json!([{"frame":1,"op":"click","widget":"mirror"},{"frame":1,"op":"click","widget":"mirror"}]),
            json!([{"frame":1,"op":"check","widget":"mirror"}]),
            json!([{"frame":1,"op":"cast","widget":"mirror"}]),
        ] {
            let mut bad = spec.clone();
            bad["inputs"] = inputs;
            assert!(validate(&bad).is_err())
        }
        Ok(())
    }
}
