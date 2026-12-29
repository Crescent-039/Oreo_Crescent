//! Explicit, offline workshop rehearsal. A private Play-* directory is the
//! only channel. Never expose a path, Lua evaluator or player save to a request.
//! The driver's commands go through the same simulation mailbox as HUD clicks.
use super::{Gameplay, developer, packet};
use crate::app::{AppState, GameScreen};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    io::Read as _,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use vera20k_wasm_ext::GameplayView;

type Outcome<T> = Result<T, String>;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    serial: u32,
    op: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    arg: i32,
    #[serde(default)]
    points: Vec<Point>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Point {
    key: String,
    value: i64,
}

impl Point {
    fn valid(&self) -> bool {
        match self.key.as_str() {
            "frame" => (1..=i64::from(u32::MAX)).contains(&self.value),
            k => {
                k.len() <= 112
                    && k.contains(':')
                    && k.bytes().all(|b| {
                        b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-' | b':')
                    })
            }
        }
    }
    fn hit(&self, frame: u32, values: &GameplayView) -> bool {
        if self.key == "frame" {
            i64::from(frame) >= self.value
        } else {
            values.get(0, &self.key) == Some(self.value)
        }
    }
}

#[derive(Default)]
struct Breakpoints {
    rows: Vec<Point>,
    above: u32,
}

impl Breakpoints {
    fn arm(&mut self, rows: Vec<Point>) -> Outcome<()> {
        if rows.len() > 24 || rows.iter().any(|p| !p.valid()) {
            return Err("断点最多 24 项，请检查字段或帧数".into());
        }
        self.rows = rows;
        self.above = 0;
        Ok(())
    }
    fn edge(&mut self, frame: u32, values: &GameplayView) -> Option<String> {
        let active = self.rows.iter().enumerate().fold(0_u32, |mask, (i, p)| {
            mask | (u32::from(p.hit(frame, values)) << i)
        });
        let rising = active & !self.above;
        self.above = active;
        self.rows
            .get(rising.trailing_zeros() as usize)
            .map(|p| format!("{} = {}", p.key, p.value))
    }
}

struct Checkpoint {
    file: PathBuf,
    frame: u32,
    logic: u32,
}

pub(crate) struct Rehearsal {
    dir: PathBuf,
    serial: u32,
    logic: u32,
    ack: Value,
    breakpoints: Breakpoints,
    reason: Option<String>,
    slots: BTreeMap<i32, Checkpoint>,
    pending: Option<(i32, u32)>,
    next_read: Instant,
    next_status: Instant,
}

fn read(dir: &Path) -> Option<Outcome<Request>> {
    let path = dir.join("rehearse.in");
    let mut file = fs::File::open(&path).ok()?;
    let mut bytes = Vec::new();
    let r = file.by_ref().take(8193).read_to_end(&mut bytes);
    drop(file);
    // The controller only sends one request at a time. An incomplete write
    // cannot be observed because the sender publishes using atomic rename.
    if fs::remove_file(path).is_err() {
        return None;
    }
    Some(if r.is_err() || bytes.len() > 8192 {
        Err("排练指令无效或过长".into())
    } else {
        serde_json::from_slice(&bytes).map_err(|e| e.to_string())
    })
}

fn hud(state: &mut AppState) -> Outcome<&mut Gameplay> {
    state
        .match_state
        .ui_modules
        .as_mut()
        .and_then(|ui| ui.gameplay.as_mut())
        .ok_or_else(|| "本关没有工坊界面".to_owned())
}
fn world(state: &AppState) -> Option<(u32, &GameplayView)> {
    let runtime = state.match_state.sim_runtime.runtime()?;
    let sim = &runtime.simulation;
    if sim.session().execution_topology().is_lockstep() {
        return None;
    }
    Some((
        sim.session().binary_frame(),
        sim.ext_modules().gameplay_view()?,
    ))
}

impl Rehearsal {
    pub(crate) fn open() -> anyhow::Result<Self> {
        let dir = std::env::current_dir()?.canonicalize()?;
        crate::entry::studio_session::validate(&dir, &std::env::current_exe()?.canonicalize()?)?;
        anyhow::ensure!(
            dir.file_name()
                .and_then(|f| f.to_str())
                .is_some_and(|s| s.starts_with("Play-Story-")),
            "expected private rehearsal folder"
        );
        let now = Instant::now();
        Ok(Self {
            dir,
            serial: 0,
            logic: 0,
            ack: Value::Null,
            breakpoints: Breakpoints::default(),
            reason: None,
            slots: BTreeMap::new(),
            pending: None,
            next_read: now,
            next_status: now,
        })
    }

    fn pause(&mut self, state: &mut AppState, enabled: bool) {
        state.match_state.debug_pause = enabled;
        state.diag.frame_step.consume();
        if !enabled {
            self.reason = None;
            state.platform.frame_pacer.reset_for_immediate_frame();
        }
        state.platform.window.request_redraw();
    }
    fn capture(&mut self, state: &mut AppState, slot: i32, frame: u32) -> Outcome<String> {
        let previous = self.slots.get(&slot).map(|s| s.file.as_path());
        let path = crate::app::persistence::commands::save_game(
            &state.platform,
            &state.renderer,
            &state.frontend.screen,
            &mut state.match_state,
            &state.persistence,
            &state.settings,
            &state.audio,
            &state.diag,
            &state.process_assets,
            &format!("StoryLab-{slot}"),
            previous,
        )
        .map_err(|e| format!("检查点保存失败 · {e}"))?;
        let file = path.canonicalize().map_err(|e| e.to_string())?;
        if !file.starts_with(&self.dir) {
            return Err("检查点路径不属于本次排练".into());
        }
        self.slots.insert(
            slot,
            Checkpoint {
                file,
                frame,
                logic: self.logic,
            },
        );
        Ok(format!("已记录检查点 {slot} · 第 {frame} 帧"))
    }

    fn apply(&mut self, state: &mut AppState, r: Request, frame: u32) -> Outcome<String> {
        match r.op.as_str() {
            "pause" => {
                self.pause(state, true);
                Ok("已暂停".into())
            }
            "play" => {
                self.pause(state, false);
                Ok("继续排练".into())
            }
            "step" => {
                self.pause(state, true);
                state.diag.frame_step.request();
                Ok("推进一帧".into())
            }
            "break" => {
                self.breakpoints.arm(r.points)?;
                self.reason = None;
                Ok(format!("已设置 {} 个断点", self.breakpoints.rows.len()))
            }
            "capture" if (1..=8).contains(&r.arg) => {
                self.pause(state, true);
                self.capture(state, r.arg, frame)
            }
            "restore" if (1..=8).contains(&r.arg) => {
                let point = self.slots.get(&r.arg).ok_or("检查点不存在")?;
                if point.logic != self.logic {
                    return Err("规则已变更，请从场景预设重新进入".into());
                }
                if !point.file.is_file() {
                    return Err("检查点文件不存在".into());
                }
                crate::app::persistence::commands::request_saved_game_load(
                    &state.platform,
                    &mut state.persistence,
                    point.file.clone(),
                );
                self.pending = Some((r.arg, point.frame));
                Ok("正在还原场景".into())
            }
            "ui" | "logic" => {
                let h = state
                    .match_state
                    .ui_modules
                    .as_mut()
                    .and_then(|ui| ui.gameplay.as_mut())
                    .ok_or("没有可重载的界面")?;
                let logic = r.op == "logic";
                let (msg, changed) = developer::reload(
                    h,
                    &mut state.match_state.sim_runtime,
                    state.process_assets.manager(),
                    logic,
                )?;
                if changed {
                    self.logic = self.logic.wrapping_add(1)
                }
                state.platform.window.request_redraw();
                Ok(msg.to_owned())
            }
            "send" => {
                let (_, values) = world(state).ok_or("模拟未加载")?;
                let schema = values
                    .get(-1, &format!("story.lab:cmd.{}", r.name))
                    .ok_or("排练命令没有注册")?;
                let slot = u8::try_from(schema >> 8).map_err(|_| "排练插件槽位错误")?;
                if schema & 255 != 0 {
                    return Err("只允许无目标的排练命令".into());
                }
                let bytes = packet(slot, &r.name, 0, 0, 0, r.arg).ok_or("排练命令编码失败")?;
                let h = hud(state)?;
                if h.packets.len() >= 8 {
                    return Err("指令队列已满".into());
                }
                h.packets.push(bytes);
                h.dirty = true;
                self.pause(state, false);
                Ok("已发送到排练插件并继续运行".into())
            }
            _ => Err("未知的排练命令或检查点编号".into()),
        }
    }
}

impl Rehearsal {
    fn status(&self, state: &AppState) -> Option<Value> {
        let (frame, values) = world(state)?;
        let vars: BTreeMap<_, _> = values.fields(0).take(768).collect();
        let traces: Vec<_> = values.trace().rev().take(20).collect();
        let errors: Vec<_> = values
            .faults()
            .map(|(slot, err)| format!("{slot} · {err}"))
            .take(8)
            .collect();
        let mut content = BTreeMap::new();
        let mut rev = 0;
        let mut layers = Vec::new();
        let mut labels = Vec::new();
        let mut feedback = None;
        if let Some(h) = state
            .match_state
            .ui_modules
            .as_ref()
            .and_then(|ui| ui.gameplay.as_ref())
        {
            rev = h.revision;
            feedback = h.feedback.as_ref().map(|(s, _)| s.as_str());
            for panel in &h.huds {
                for w in &panel.widgets {
                    if !w.hidden && !w.text.is_empty() && content.len() < 64 {
                        content.insert(
                            format!("{}:{}", panel.id, w.id),
                            w.text.chars().take(160).collect::<String>(),
                        );
                    }
                }
                for layer in &panel.ground {
                    layers.push((&layer.id, &layer.color, layer.radius))
                }
                for label in &panel.callouts {
                    labels.push((&label.id, &label.text))
                }
            }
        }
        let director = &state.match_state.match_presentation.story;
        let shot = director.shot.as_ref().map(|s| {
            json!({"mode":format!("{:?}",s.spec.mode),"elapsed":s.elapsed,"frames":s.spec.frames,
                "camera":s.spec.camera.len(),"weather":s.spec.weather.len(),"filter":s.spec.filter})
        });
        let slots: Vec<_> = self
            .slots
            .iter()
            .map(|(id, c)| json!({"id":id,"frame":c.frame,"usable":c.logic==self.logic}))
            .collect();
        Some(
            json!({"frame":frame,"paused":state.match_state.debug_pause,"breakpoint":self.reason,
            "ack":self.ack,"rules":self.logic,"revision":rev,"vars":vars,"text":content,
            "trace":traces,"faults":errors,"shot":shot,"feedback":feedback,"slots":slots,"layers":layers,"labels":labels}),
        )
    }
    fn write(&self, state: &AppState) {
        if let Some(data) = self.status(state) {
            let tmp = self.dir.join("rehearse.tmp");
            if fs::write(&tmp, data.to_string()).is_ok() {
                let _ = fs::rename(&tmp, self.dir.join("rehearse.json"));
            }
        }
    }

    fn pump(&mut self, state: &mut AppState) -> bool {
        if state.match_state.live_network.is_some()
            || state.match_state.match_diagnostics.is_replay_playback()
            || state.frontend.screen != GameScreen::InGame
        {
            return false;
        }
        let Some((frame, _)) = world(state) else {
            return false;
        };
        let now = Instant::now();
        let mut notify = false;
        if let Some((slot, target)) = self.pending.take() {
            self.pause(state, true);
            self.reason = None;
            self.ack = if frame == target {
                json!({"serial":self.serial,"ok":true,"message":format!("已还原检查点 {slot} · 第 {frame} 帧")})
            } else {
                json!({"serial":self.serial,"ok":false,"message":format!("恢复后的帧数不同，期望 {target}，实际 {frame}")})
            };
            notify = true;
        }
        if now >= self.next_read {
            self.next_read = now + Duration::from_millis(32);
            match read(&self.dir) {
                Some(Ok(r)) if r.serial > self.serial => {
                    self.serial = r.serial;
                    if r.op == "close" {
                        return true;
                    }
                    let result = if state.match_state.local_modal_paused() {
                        Err("请先关闭游戏内菜单或等待场景切换".to_owned())
                    } else {
                        self.apply(state, r, frame)
                    };
                    if self.pending.is_some() {
                        return false;
                    }
                    let ok = result.is_ok();
                    let msg = result.unwrap_or_else(|e| e);
                    log::info!(target:"gameplay","Story Lab #{} frame={} ok={} {}",self.serial,frame,ok,msg);
                    self.ack = json!({"serial":self.serial,"ok":ok,"message":msg});
                    notify = true;
                }
                Some(Err(e)) => log::warn!(target:"gameplay","Story Lab: {e}"),
                _ => {}
            }
        }
        if !self.breakpoints.rows.is_empty()
            && let Some((_, values)) = world(state)
            && let Some(reason) = self.breakpoints.edge(frame, values)
        {
            self.pause(state, true);
            self.reason = Some(reason);
            notify = true;
        }
        if notify || now >= self.next_status {
            self.next_status = now + Duration::from_millis(110);
            self.write(state);
        }
        false
    }

    pub(crate) fn service(state: &mut AppState) -> bool {
        let Some(mut session) = state.external_launch.rehearsal.take() else {
            return false;
        };
        let stop = session.pump(state);
        state.external_launch.rehearsal = Some(session);
        stop
    }
}

#[cfg(all(test, tests_app))]
mod tests {
    use super::*;
    #[test]
    fn rehearsal_stops_at_frame_once_and_only_rearms_below_it() {
        let mut b = Breakpoints::default();
        let v = GameplayView::default();
        let point = Point {
            key: "frame".into(),
            value: 80,
        };
        b.arm(vec![point.clone()]).unwrap();
        assert_eq!(b.edge(79, &v), None);
        assert!(b.edge(80, &v).is_some());
        assert_eq!(b.edge(81, &v), None);
        assert_eq!(b.edge(0, &v), None);
        assert!(b.edge(81, &v).is_some());
        assert!(b.arm(vec![point; 25]).is_err());
        assert_eq!(b.rows.len(), 1);
    }
    #[test]
    fn rehearsal_protocol_is_bounded_and_rejects_file_arguments() {
        assert!(
            serde_json::from_str::<Request>(r#"{"serial":1,"op":"restore","arg":1,"file":"foo"}"#)
                .is_err()
        );
        assert!(
            !Point {
                key: "bad/key".into(),
                value: 1
            }
            .valid()
        );
        assert!(
            Point {
                key: "story.radio:page".into(),
                value: 2
            }
            .valid()
        );
        assert!(
            !Point {
                key: "frame".into(),
                value: -5
            }
            .valid()
        );
    }
}
