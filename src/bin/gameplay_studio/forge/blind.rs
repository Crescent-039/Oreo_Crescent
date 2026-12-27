//! Only an intact, already compiled package can enter blind play. A guest
//! token is scoped to two operations and a single hidden offline client.
//! The owner can inspect evidence after play but no guest sees a debug view.
use super::*;
use preview::controls::Script;
use serde::Serialize;
mod guest;
mod review;
pub(super) use guest::{Guest, act, finish, observe, open, permits};
pub(super) use review::{assess, list, replay, report};

pub(super) fn describe() -> Value {
    json!({"artifact":"pack.build id, project/<map> or sample/breakwater.map",
        "policies":["novice","cautious","rush"],
        "manual":"blind.open on a persistent owner service. Only give a tester the returned restricted token and host:port. Use blind.observe then blind.act with turn, choice (one enabled ordinal, omit to wait) and optional wait (1 to 64 observation intervals including this one). Poll until the next screen or game end.",
        "access":"Only cropped, legible captions, buttons, player briefing, current frame and normal match result. Never pass the service owner token. Guest errors are redacted. No arbitrary key, coordinate or game command.",
        "bounds":{"frames":[16,3600],"turns":64,"responseSeconds":240,"interval":[5,600]},
        "review":"blind.report and blind.assess after a run. Supply an explicit reference via blind.control. The optimistic static building test assumes no destruction or teleportation. No automatic balancing.",
        "limits":"Button-driven HUD journeys. Speech needs authored text captions. Screens are not an omniscient unit feed. A missed goal is not evidence of an impossible mission."})
}

#[derive(Serialize, Deserialize, Clone, PartialEq)]
#[serde(deny_unknown_fields)]
struct Setup {
    package: String,
    map: String,
    plugin: String,
    seed: u32,
    frames: u32,
    size: [u32; 2],
    start: u32,
    interval: u32,
    markers: Vec<String>,
    // Analysis filters are never forwarded to the game or a guest.
    #[serde(default)]
    focus: Vec<String>,
    #[serde(default)]
    destination: Option<[u16; 4]>,
}

fn load(ws: &Workspace, id: &str) -> Result<Package> {
    pack::decode(&pack::path(ws, id)?, Some(id))
}

fn prepare(s: &Service, p: &Value) -> Result<(Setup, Package)> {
    let id = field(p, "id")?;
    let archive = load(&s.ws, id)?;
    let map = field(p, "map")?;
    let _ = pack::map_bytes(&archive.image, map)?;
    let plugin = if p.get("plugin").is_some() {
        field(p, "plugin")?.to_owned()
    } else {
        flow::owner(&archive.image)?
            .or_else(|| {
                archive
                    .names
                    .first()
                    .and_then(|s| s.split_once('@').map(|(id, _)| id.to_owned()))
            })
            .context("missing plugin")?
    };
    ensure!(
        archive
            .names
            .iter()
            .any(|s| s.split_once('@').is_some_and(|(name, _)| name == plugin)),
        "gameplay plugin not in this package"
    );
    Ok((settings(id, map, plugin, p)?, archive))
}

/// A study can specify how observations are sampled and scored. Never
/// forward even a syntactically valid input script or a strategy choice.
pub(super) fn validate_survey(map: &str, p: &Value) -> Result<()> {
    let fields = p.as_object().context("expected blind survey")?;
    ensure!(
        !fields.is_empty()
            && fields.keys().all(|k| matches!(
                k.as_str(),
                "seed"
                    | "frames"
                    | "size"
                    | "start"
                    | "interval"
                    | "markers"
                    | "focus"
                    | "destination"
            )),
        "unexpected blind survey fields"
    );
    let spec = settings("", map, "survey.example".to_owned(), p)?;
    spec.schedule("novice")?;
    Ok(())
}

fn settings(id: &str, map: &str, plugin: String, p: &Value) -> Result<Setup> {
    let seed = number(p, "seed", 1, i32::MAX as u64, 1592590337)? as u32;
    let frames = number(p, "frames", 16, 3600, 1800)? as u32;
    let size =
        serde_json::from_value(p.get("size").cloned().unwrap_or_else(|| json!([1280, 720])))?;
    let start = number(p, "start", 1, u64::from(frames) - 4, 8)? as u32;
    let interval = number(p, "interval", 5, 600, 60)? as u32;
    let markers: Vec<String> =
        serde_json::from_value(p.get("markers").cloned().unwrap_or(json!([])))?;
    ensure!(
        markers.len() <= 12
            && markers.iter().all(|s| !s.trim().is_empty()
                && s.len() <= 128
                && !s.chars().any(char::is_control)),
        "invalid post-play markers"
    );
    let focus: Vec<String> = serde_json::from_value(p.get("focus").cloned().unwrap_or(json!([])))?;
    let destination: Option<[u16; 4]> = p
        .get("destination")
        .cloned()
        .map(serde_json::from_value)
        .transpose()?;
    ensure!(
        focus.len() <= 16
            && focus.iter().all(|s| !s.is_empty()
                && s.len() <= 64
                && s.chars()
                    .all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))),
        "invalid focus types"
    );
    ensure!(
        destination.is_none_or(|[x, y, a, b]| x <= a && y <= b && a < 1024 && b < 1024),
        "invalid destination rectangle"
    );
    Ok(Setup {
        package: id.into(),
        map: map.into(),
        plugin,
        seed,
        frames,
        size,
        start,
        interval,
        markers,
        focus,
        destination,
    })
}

impl Setup {
    fn schedule(&self, policy: &str) -> Result<Script> {
        ensure!(
            matches!(policy, "novice" | "cautious" | "rush" | "manual"),
            "invalid play style"
        );
        let mut inputs = vec![];
        for frame in (self.start..self.frames - 2).step_by(self.interval as usize) {
            inputs.push(json!({"frame":frame,"op":"turn","turn":{"policy":policy}}));
        }
        ensure!(inputs.len() <= 64, "too many turns, increase interval");
        self.script(&json!(inputs))
    }
    fn script(&self, inputs: &Value) -> Result<Script> {
        let script = Script {
            plugin: self.plugin.clone(),
            size: self.size,
            inputs: serde_json::from_value(inputs.clone())?,
        };
        script.validate(self.frames)?;
        Ok(script)
    }
    fn briefing(&self, archive: &Package) -> Result<Value> {
        let Some(src) = archive.image.files.get("flow.json") else {
            return Ok(Value::Null);
        };
        let flow: Value = serde_json::from_slice(src)?;
        let Some(stage) = flow["stages"]
            .as_array()
            .and_then(|rows| rows.iter().find(|v| v["map"] == self.map))
        else {
            return Ok(Value::Null);
        };
        Ok(
            json!({"title":stage["title"].as_str(),"objective":stage["objective"].as_str(),"briefing":stage["briefing"].as_str()}),
        )
    }
    fn execute(&self, s: &mut Service, archive: &Package, script: &Script) -> Result<Value> {
        s.ws.play_compiled(
            &self.map,
            self.frames,
            pack::map_bytes(&archive.image, &self.map)?,
            &archive.image,
            Some(self.seed),
            Some(script),
            archive.names.clone(),
        )
    }
}

pub(super) fn play(s: &mut Service, p: &Value, control: bool) -> Result<Value> {
    let (setup, archive) = prepare(s, p)?;
    let (mode, script) = if control {
        let script = setup.script(&p["inputs"])?;
        ensure!(
            script.inputs.iter().all(|v| v.turn.is_none())
                && script
                    .inputs
                    .iter()
                    .any(|v| matches!(v.op.as_str(), "click" | "key") && v.command.is_some()),
            "a reference needs a checked real input and cannot contain a blind turn"
        );
        ("reference", script)
    } else {
        let policy = field(p, "policy")?;
        ensure!(policy != "manual", "use blind.open for a guest");
        (policy, setup.schedule(policy)?)
    };
    let v = setup.execute(s, &archive, &script)?;
    review::publish(&s.ws, &setup, mode, &script, &v)
}
