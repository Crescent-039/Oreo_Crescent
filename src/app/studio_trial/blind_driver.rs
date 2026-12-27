//! Blind turns use the live cropped HUD and ordinary mouse dispatch. The
//! policy receives the exact same redacted view as a remote playtester.
//! Unit samples, paint diagnostics, receipts and commands remain private.
use super::{Action, Driver, ElementState, MouseButton, input_plan::Turn};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};

impl Driver {
    pub(in crate::app::studio_trial) fn turn_due(&self, tick: u32) -> bool {
        self.plan
            .inputs
            .get(self.steps.len())
            .is_some_and(|v| v.turn.is_some() && v.frame == tick)
    }
    pub(in crate::app::studio_trial) fn record_units(
        &mut self,
        sim: &crate::sim::world::Simulation,
        tick: u32,
    ) {
        let Some(owner) = sim.session().current_house() else {
            self.observation = Value::Null;
            return;
        };
        let troops=sim.entities().iter_sorted().filter(|(_,e)|e.owner()==owner && e.is_active()
            && e.is_alive() && !e.in_limbo() && !e.is_warped_out() && !e.passenger_role().is_inside_transport())
            .take(33).map(|(_,e)|json!({"id":e.stable_id(),"type":sim.interner().resolve(e.type_ref()),
                "cell":[e.position.rx(),e.position.ry()],"hp":e.health.current(), "mobile":e.category()!=crate::map::entities::EntityCategory::Structure})).collect::<Vec<_>>();
        self.observation = json!({"frame":tick,"simulationTick":sim.session().tick(),"binaryFrame":sim.session().binary_frame(),"sampled":troops.len()>32,"own":troops.iter().take(32).collect::<Vec<_>>()});
    }
}

// Fixed names beneath a validated hidden Studio game. The host can only
// choose a displayed ordinal or let a bounded number of observations pass.
pub(super) struct Mailbox {
    root: std::path::PathBuf,
    index: usize,
    wait: usize,
    closed: bool,
}
impl Mailbox {
    pub(super) fn new(path: &std::path::Path) -> Self {
        Self {
            root: path.to_owned(),
            index: 0,
            wait: 0,
            closed: false,
        }
    }
    fn ask(&mut self, screen: &Value, frame: u64) -> Result<Option<usize>> {
        use std::{
            fs,
            time::{Duration, Instant},
        };
        ensure!(!self.closed, "blind controller disconnected");
        if self.wait > 0 {
            self.wait -= 1;
            return Ok(None);
        }
        self.index += 1;
        let n = self.index;
        self.closed = true;
        let tmp = self.root.join(format!("panel-{n}.tmp"));
        let mut f = fs::File::create_new(&tmp)?;
        serde_json::to_writer(&mut f, &json!({"turn":n,"frame":frame,"screen":screen}))?;
        drop(f);
        fs::rename(tmp, self.root.join(format!("panel-{n}.json")))?;
        let path = self.root.join(format!("reply-{n}.json"));
        let start = Instant::now();
        while !path.try_exists()? {
            ensure!(
                start.elapsed() < Duration::from_secs(240),
                "blind response timed out"
            );
            std::thread::sleep(Duration::from_millis(35));
        }
        let info = fs::symlink_metadata(&path)?;
        ensure!(info.is_file() && info.len() <= 256, "invalid blind reply");
        #[derive(serde::Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Reply {
            turn: usize,
            choice: Option<usize>,
            wait: usize,
        }
        let reply: Reply = serde_json::from_slice(&fs::read(path)?)?;
        ensure!(
            reply.turn == n
                && reply.wait <= 63
                && reply.choice.is_none_or(|x| (1..=48).contains(&x)),
            "invalid blind turn"
        );
        self.wait = reply.wait;
        self.closed = false;
        Ok(reply.choice)
    }
}

struct Projection {
    view: Value,
    // Indexed by the public button ordinal. Never accept a caller's coordinates.
    points: Vec<Option<[i32; 2]>>,
    hidden: Vec<Value>,
    captions: Vec<Value>,
}
fn project(hud: &Value, size: [u32; 2]) -> Result<Projection> {
    ensure!(hud["truncated"] == false, "unavailable HUD");
    let nodes = hud["hits"].as_array().context("missing HUD controls")?;
    let mut labels = vec![];
    let mut buttons = vec![];
    let mut captions = vec![];
    let mut hidden = vec![];
    let mut points = vec![];
    let mut bytes = 0usize;
    let mut limited = false;
    for node in nodes {
        if node["world"] == true {
            continue;
        }
        let [x, y, w, h] = super::rect(node)?;
        let on_screen = w > 0
            && h > 0
            && x >= 0
            && y >= 0
            && x.saturating_add(w) <= size[0] as i32
            && y.saturating_add(h) <= size[1] as i32;
        if !on_screen || node["obscured"] != false {
            if hidden.len() < 24 && (node["text"].is_string() || node["button"] == true) {
                hidden.push(json!({"widget":node["id"],"plugin":node["plugin"],"rect":node["rect"],"reason":if !on_screen{"clipped"}else{"covered"},"by":node["cover"]}));
            }
            continue;
        }
        let Some(caption) = node["caption"].as_str().filter(|s| !s.trim().is_empty()) else {
            continue;
        };
        if bytes + caption.len() > 3072 || labels.len() >= 72 || buttons.len() >= 48 {
            limited = true;
            break;
        }
        bytes += caption.len();
        if captions.len() < 36 {
            captions.push(json!({"id":node["id"],"plugin":node["plugin"],"text":caption}));
        }
        if node["button"] == true && node["interactive"] == true {
            let center = super::center(node)?;
            let top = nodes
                .iter()
                .rev()
                .find(|n| n["interactive"] == true && super::inside(n, center));
            let enabled = node["enabled"] == true && top.is_some_and(|v| std::ptr::eq(v, node));
            points.push(enabled.then_some(center));
            buttons.push(json!({"choice":points.len(),"text":caption,"available":enabled}));
        } else {
            labels.push(json!(caption));
        }
    }
    let view = json!({"labels":labels,"buttons":buttons,"limited":limited});
    ensure!(
        serde_json::to_vec(&view)?.len() <= 5500,
        "public HUD exceeds turn limit"
    );
    Ok(Projection {
        view,
        points,
        hidden,
        captions,
    })
}

/// Private observation clock, independent of how often a policy chooses an
/// action. Only first appearances of already cropped public labels are kept.
/// The pilot never sees this history or any developer-supplied marker.
#[derive(Default)]
pub(super) struct LabelClock {
    first: std::collections::BTreeMap<String, u32>,
    through: u32,
    changed: Option<u32>,
    bytes: usize,
    limited: bool,
}
impl LabelClock {
    pub(super) fn ready(&self, frame: u32) -> bool {
        frame > self.through
    }
    pub(super) fn changed_at(&self, frame: u32) -> bool {
        self.changed.is_some_and(|n| frame == n.saturating_add(1))
    }
    pub(super) fn sample(&mut self, frame: u32, hud: Option<&Value>, size: [u32; 2]) {
        if !self.ready(frame) {
            return;
        }
        self.through = frame;
        let Some(projection) = hud.and_then(|v| project(v, size).ok()) else {
            self.limited = true;
            return;
        };
        if projection.view["limited"] == true {
            self.limited = true;
        }
        for text in projection.view["labels"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
        {
            if self.first.contains_key(text) {
                continue;
            }
            if self.first.len() >= 1024 || self.bytes + text.len() > 64 * 1024 {
                self.limited = true;
                break;
            }
            self.bytes += text.len();
            self.first.insert(text.to_owned(), frame);
            self.changed = Some(frame);
        }
    }
    pub(super) fn report(&self) -> Value {
        json!({"firstVisible":self.first,"limited":self.limited,"through":self.through})
    }
}

pub(super) fn decide(
    pilot: &mut Pilot,
    turn: &Turn,
    hud: Option<Value>,
    observation: &Value,
    size: [u32; 2],
    row: &mut Value,
    port: Option<&mut Mailbox>,
) -> Result<Vec<Action>> {
    let screen = project(&hud.context("no active HUD")?, size)?;
    let (choice, reason) = if let Some(m) = port {
        (
            m.ask(
                &screen.view,
                row["frame"].as_u64().context("missing decision frame")?,
            )?,
            "guest",
        )
    } else if turn.policy == "manual" {
        (turn.choice.map(usize::from), "manual")
    } else {
        pilot.choose(&turn.policy, &screen.view)
    };
    row["screen"] = screen.view;
    row["choice"] = json!(choice);
    row["reason"] = json!(reason);
    row["obscured"] = json!(screen.hidden);
    row["captions"] = json!(screen.captions);
    row["observation"] = observation.clone();
    let Some(n) = choice else { return Ok(vec![]) };
    let point = screen
        .points
        .get(n.checked_sub(1).context("invalid ordinal")?)
        .copied()
        .flatten()
        .context("unavailable button")?;
    row["point"] = json!(point);
    Ok(vec![
        Action::Cursor(point),
        Action::Button(MouseButton::Left, ElementState::Pressed),
        Action::Button(MouseButton::Left, ElementState::Released),
    ])
}

// A small deterministic language heuristic, not a reference input sequence.
// No identifiers, coordinates, deadlines, command names or actor state.
#[derive(Default)]
pub(super) struct Pilot {
    recent: std::collections::BTreeMap<String, usize>,
    rounds: usize,
}

fn any(text: &str, words: &[&str]) -> bool {
    words.iter().any(|v| text.contains(v))
}

impl Pilot {
    fn choose(&mut self, policy: &str, screen: &Value) -> (Option<usize>, &'static str) {
        self.rounds += 1;
        let labels = screen["labels"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default();
        let lines = labels
            .iter()
            .filter_map(Value::as_str)
            .map(|s| s.split_whitespace().collect::<String>().to_lowercase())
            .collect::<Vec<_>>();
        let text = lines.join(" ");
        let night = lines
            .iter()
            .any(|v| v.starts_with("夜") || v.starts_with("入夜·") || v.starts_with("night"));
        let risk = any(
            &text,
            &[
                "发现", "暴露", "隐蔽", "危险", "警戒", "expos", "detect", "danger",
            ],
        );
        let light_on = any(&text, &["灯开", "灯亮", "已开灯", "lighton", "lamp:on"]);
        let mut best = None;
        let mut best_score = 0i32;
        for option in screen["buttons"].as_array().into_iter().flatten() {
            if option["available"] != true {
                continue;
            }
            let Some(n) = option["choice"].as_u64() else {
                continue;
            };
            let raw = option["text"].as_str().unwrap_or_default();
            let label = raw.split_whitespace().collect::<String>().to_lowercase();
            let age = self.recent.get(&label).map(|t| self.rounds - t);
            if age.is_some_and(|v| v < 3) {
                continue;
            }
            let toggle = any(&label, &["灯", "开关", "照明", "light", "toggle", "lamp"]);
            let sustain = any(
                &label,
                &["维修", "医疗", "治疗", "补给", "加血", "heal", "resupply"],
            );
            let alternate = any(&label, &["绕", "改道", "侧翼", "备用", "detour", "bypass"]);
            let direct = any(
                &label,
                &[
                    "抢修", "修复", "出发", "前进", "进攻", "继续", "开始", "go", "start",
                    "proceed", "repair",
                ],
            );
            let avoid = any(
                &label,
                &["投降", "放弃", "自毁", "结束游戏", "surrender", "quit"],
            );
            let (score, reason) = if avoid {
                (0, "avoid_exit")
            } else if toggle {
                if night && risk && light_on && policy != "novice" {
                    (105, "night_exposure")
                } else if policy == "cautious" && risk && light_on {
                    (86, "reduce_exposure")
                } else {
                    (0, "keep_setting")
                }
            } else if sustain {
                match policy {
                    "cautious" => (95, "protect_damaged"),
                    "rush" => (32, "recover_in_transit"),
                    _ => (46, "use_available_help"),
                }
            } else if alternate {
                match policy {
                    "rush" => (90, "move_immediately"),
                    "cautious" => (36, "alternative"),
                    _ => (38, "visible_alternative"),
                }
            } else if direct {
                (72, "advance_visible_goal")
            } else if age.is_none() {
                (18, "explore_control")
            } else {
                (0, "already_tried")
            };
            if score > best_score {
                best_score = score;
                best = Some((n as usize, label, reason));
            }
            if policy == "novice" && best_score > 0 {
                break;
            }
        }
        if let Some((n, label, reason)) = best {
            self.recent.insert(label, self.rounds);
            (Some(n), reason)
        } else {
            (None, "observe")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn projects_only_painted_public_text_and_never_debug_ids() {
        let hud = json!({"truncated":false,"hits":[
            {"rect":[5,5,50,20],"caption":"显示…","text":"显示隐藏全文","id":"secret","key":"X","command":"probe","obscured":false},
            {"rect":[5,5,50,20],"caption":"被遮挡","obscured":true},
            {"rect":[5,5,50,20],"caption":"虚拟","world":true,"obscured":false},
            {"rect":[795,100,40,20],"caption":"越界","obscured":false},
            {"rect":[10,80,120,30],"button":true,"interactive":true,"enabled":true,"caption":"继续","obscured":false},
            {"rect":[10,80,120,30],"interactive":true,"enabled":false,"obscured":false}]});
        let p = project(&hud, [800, 600]).unwrap();
        assert_eq!(
            p.view,
            json!({"labels":["显示…"],"buttons":[{"choice":1,"text":"继续","available":false}],"limited":false})
        );
        assert_eq!(p.points, [None]);
    }
    #[test]
    fn caption_onsets_use_visible_ticks_even_between_decisions() {
        let mut clock = LabelClock::default();
        let hud = json!({"truncated":false,"hits":[
            {"rect":[2,5,50,20],"caption":"arrived","obscured":false},
            {"rect":[2,35,50,20],"caption":"hidden","obscured":true},
            {"rect":[2,65,50,20],"caption":"go","button":true,"interactive":true,"obscured":false}
        ]});
        clock.sample(29, Some(&hud), [800, 600]);
        assert!(clock.changed_at(30));
        clock.sample(36, Some(&hud), [800, 600]);
        assert_eq!(clock.report()["firstVisible"], json!({"arrived":29}));
        assert!(!clock.changed_at(37));
    }
    #[test]
    fn public_policy_uses_labels_and_availability_only() {
        let mut s = json!({"labels":["夜间 探照灯 开","危险"],"buttons":[
            {"choice":1,"text":"退出","available":false},{"choice":2,"text":"前进","available":true},
            {"choice":3,"text":"开关灯","available":true}]});
        let mut pilot = Pilot::default();
        assert_eq!(pilot.choose("cautious", &s).0, Some(3));
        assert_eq!(pilot.choose("cautious", &s).0, Some(2));
        s["buttons"][2]["available"] = json!(false);
        assert_eq!(Pilot::default().choose("cautious", &s).0, Some(2));
    }
}
