//! A read-only bridge between Studio evidence and reversible edits. No
//! injected gameplay code and no matching of records by file modification time.
use super::*;
use content::Image;
use index::Graph;
use vera20k_core::sim::gameplay_sdk::compiled;

mod inventory;
mod targets;

pub(super) fn describe() -> Value {
    json!({
        "version":1,
        "queries":[
            "sim.open(trace=true) followed by sim.step and provenance.rules / provenance.trace",
            "trial.run(visual=true) or provenance.capture(package, map, frame) followed by provenance.frame",
            "provenance.assets with file, target and optional package or verified trial + frame",
            "provenance.bind returns base, edits and candidate. project.probe before project.apply and project.undo."
        ],
        "targets":[
            {"kind":"ui","plugin":"test.beacon","widget":"lamp"},
            {"kind":"skill","plugin":"lab.arc","ability":"Arc","widget":"zap"},
            {"kind":"unit","section":"HTNK","modelSize":256}
        ],
        "binding":{
            "ui":"Image or Button, a registered PNG, WebP or DDS. The skill variant also checks the ability command and resolves its button.",
            "unit":"Project-owned rulesmd.ini section and artmd.ini. SHP requires existing art. VXL requires HVA. GLB requires modelSize in leptons. The new ART section uses the file stem.",
            "limits":"A declaration includes the file in the mod. An authored binding is not proof of a draw. Dynamic Lua and MIX fallbacks require a runtime observation."
        },
        "clock":"frame is a committed sim frame in provenance.trace, a requested capture in provenance.frame. visit also counts the terminal noncommitting call. Read each capture's clock before comparing different runs.",
        "join":"Stable entity IDs, order receipts, typed readbacks and source digests are direct evidence. Same-frame observations are context, not automatic causation.",
        "limits":{"traceRows":8192,"traceBytes":4194304,"hitsPerFrame":1024,"viewKeys":256,"probeFrames":4}
    })
}

pub(super) fn rules(s: &Service, p: &Value) -> Result<Value> {
    s.room()?.provenance_rules(p)
}
pub(super) fn trace(s: &Service, p: &Value) -> Result<Value> {
    s.room()?.provenance_trace(p)
}
pub(super) fn frame(s: &Service, p: &Value) -> Result<Value> {
    visual::evidence(&s.ws.output()?, p)
}
pub(super) fn capture(s: &mut Service, p: &Value) -> Result<Value> {
    let id = field(p, "package")?;
    let build = pack::decode(&pack::path(&s.ws, id)?, Some(id))?;
    quality::capture(&mut s.ws, &build, p)
}
pub(super) fn assets(s: &mut Service, p: &Value) -> Result<Value> {
    inventory::query(s, p)
}

// Both Image::read and pack::decode reject colliding logical names.
// Catalog lookups may use uppercase. Keep the exact stored path on output.
fn resource_key<'a>(image: &'a Image, name: &str) -> Option<&'a str> {
    image
        .files
        .get_key_value(name)
        .map(|(key, _)| key.as_str())
        .or_else(|| {
            image
                .files
                .keys()
                .find(|key| key.eq_ignore_ascii_case(name))
                .map(String::as_str)
        })
}

pub(super) fn bind(s: &Service, p: &Value) -> Result<Value> {
    let file = content::name(field(p, "file")?)?;
    let image = transaction::snapshot(&s.ws, field(p, "base")?)?;
    let file = resource_key(&image, file).context("file must exist in project content")?;
    let bytes = image
        .files
        .get(file)
        .context("file must exist in project content")?;
    let graph = Graph::new(&image)?;
    let slot = targets::Slot::resolve(&image, &graph, &p["target"])?;
    ensure!(
        slot.registered(&image, file)?,
        "declare the file via asset.build or the owning plugin's files first"
    );
    let details = assets::inspect_binding(file, bytes)?;
    let edits = slot.edits(&image, &graph, file, &details)?;
    ensure!(!edits.is_empty(), "target already bound");
    // Same snapshot, preconditions and project gate as any authored change.
    let request = json!({"base":p["base"],"edits":edits});
    let mut plan = pipeline::proposal(&s.ws, s.data.as_deref(), &request, false, false)?;
    plan["edits"] = json!(edits);
    plan["binding"] = json!({"target":p["target"],"file":file,"requestedFile":p["file"],"before":slot.current(&graph),
        "sha256":sha256_hex(bytes),"details":details,"scope":"authored","drawn":null,
        "undo":"Use project.undo with the new revision and the undo ID returned by project.apply"});
    Ok(plan)
}
