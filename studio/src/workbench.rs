//! Native development workbench. Read models come from the same Forge
//! implementation as the CLI. The Slint thread never drives a simulation.
use super::*;
use std::{path::Path, time::Instant};

mod actions;
mod pages;
mod play;
mod player;
mod production;
mod reports;
mod research;
#[cfg(test)]
pub(super) use player::create_campaign;
pub use player::play_campaign;
mod view;
use view::*;

#[derive(Default)]
struct Request {
    method: String,
    args: Value,
    generation: u64,
}
#[derive(Default)]
pub(super) struct Desk {
    page: String,
    sub: String,
    selected: String,
    slot: String,
    search: String,
    cursors: Vec<String>,
    baseline: String,
    proof_base: String,
    last_edit: Value,
    composer: production::Composer,
    note_goal: String,
    lab_map: String,
    plan_id: String,
    overview: Value,
    info: Value,
    compare: Value,
    receipt: Value,
    step: usize,
    picture: usize,
    current: Option<Request>,
    pending: Option<Request>,
    pub(super) reload: bool,
    manual_refresh: bool,
    next: Option<Instant>,
    generation: u64,
}

impl Desk {
    fn new() -> Self {
        Self {
            page: "home".into(),
            slot: String::new(),
            reload: true,
            ..Default::default()
        }
    }
    fn set_location(&mut self, page: &str, sub: &str) {
        // Plans, repairs and blind runs share an "items" key with incompatible
        // schemas. Never let a new page act on the previous tab's snapshot.
        if (self.page != page || self.sub != sub)
            && let Some(data) = self.overview.as_object_mut()
        {
            data.remove("lab");
        }
        if self.page != page {
            self.manual_refresh = false;
            self.search.clear();
            self.cursors.clear();
            self.compare = Value::Null;
        }
        self.page = page.into();
        self.sub = sub.into();
    }
    fn navigate(&mut self, page: &str, sub: &str, w: &Editor) {
        self.set_location(page, sub);
        self.select("", w);
        self.reload = true;
        w.invoke_desk_first();
    }
    fn select(&mut self, id: &str, w: &Editor) {
        self.selected = id.into();
        self.info = Value::Null;
        self.receipt = Value::Null;
        self.step = 0;
        self.picture = 0;
        self.generation = self.generation.wrapping_add(1);
        w.invoke_desk_side();
    }
    fn call(&mut self, method: &str, args: Value) -> Result<()> {
        ensure!(
            self.pending.is_none()
                && self.current.as_ref().is_none_or(|q| q.method == "overview"
                    || matches!(
                        q.method.as_str(),
                        "catalog.query" | "job.status" | "job.result" | "pack.details"
                    )),
            "正在处理上一个操作，请稍候。"
        );
        self.pending = Some(Request {
            method: method.into(),
            args,
            generation: self.generation,
        });
        Ok(())
    }
    fn fail_overview(&mut self, message: &str) {
        self.overview = json!({"indexError":message});
        // A complete RPC failure is different from a partial index error.
        // Only the active research request has failed in this snapshot.
        if self.page == "research" {
            self.overview["lab"] = json!({"error":message});
        }
    }
    fn refresh_error(&self) -> Option<&str> {
        let data = self.data();
        data["lab"]["error"]
            .as_str()
            .or_else(|| data["indexError"].as_str())
            .or_else(|| data["flow"]["error"].as_str())
            .or_else(|| data["content"]["error"].as_str())
    }
    fn data(&self) -> &Value {
        &self.overview
    }
    fn index(&self) -> &Value {
        &self.overview["index"]
    }
    fn base(&self) -> &str {
        s(&self.index()["revision"])
    }
    fn focused_stage(&self) -> &str {
        if matches!(self.sub.as_str(), "" | "stages") && self.flow()["error"].is_null() {
            &self.selected
        } else {
            ""
        }
    }
    fn flow(&self) -> &Value {
        &self.overview["flow"]
    }
    fn jobs(&self) -> &[Value] {
        arr(&self.overview["jobs"]["jobs"])
    }
    fn selected_job(&self) -> &Value {
        self.jobs()
            .iter()
            .find(|v| v["id"] == self.selected)
            .unwrap_or(&Value::Null)
    }
    // Don't keep showing "queued" after a short job has finished between
    // polls. Only the selected row can update its own status in the footer.
    fn job_notice(&self, previous: &str) -> Option<String> {
        if self.page != "jobs" || self.selected.is_empty() || !self.receipt.is_null() {
            return None;
        }
        let job = self.selected_job();
        let next = job["state"].as_str()?;
        if next == previous {
            return None;
        }
        Some(format!(
            "{}    ·    {}",
            compact(job_name(job), 32),
            status(job)
        ))
    }
    fn latest(&self, method: &str) -> Option<&Value> {
        self.jobs().iter().find(|j| {
            j["revision"] == self.base()
                && j["grades"][method]["full"] == true
                && !matches!(s(&j["state"]), "cancelled" | "interrupted")
        })
    }
    fn recipe(&self, kind: &str, arg: &str) -> Result<(&'static str, Vec<Value>)> {
        let player = !arr(&self.index()["cases"]).is_empty();
        let logic = !arr(&self.index()["scenarios"]).is_empty();
        let one = |method: &str| json!({"method":method});
        let param = |method: &str, p: Value| json!({"method":method,"params":p});
        let result = match kind {
            "all" | "release" => {
                let mut steps = vec![one("project.check")];
                if logic {
                    steps.push(one("test.suite"));
                }
                if player {
                    steps.push(one("acceptance.suite"));
                }
                if kind == "release" {
                    steps.push(one("pack.build"));
                    steps.push(param("pack.verify", json!({"id":"$build"})));
                    if player {
                        steps.push(param("pack.inputs", json!({"id":"$build"})));
                    }
                }
                (
                    if kind == "release" {
                        "验证并构建"
                    } else {
                        "项目回归"
                    },
                    steps,
                )
            }
            "quality" => ("成品交付验收", self.quality_steps()?),
            "blind" | "replay" | "capture" => self.research_recipe(kind, arg)?,
            "navigation" => {
                let policy = &self.data()["control"];
                ensure!(
                    policy["revision"] == self.base(),
                    "地图策略已变化，请刷新项目。"
                );
                let selected: Vec<_> = arr(&policy["policy"]["navigation"])
                    .iter()
                    .filter(|r| r["map"] == arg)
                    .map(|r| param("map.playability", r.clone()))
                    .collect();
                ensure!(!selected.is_empty(), "此地图未定义实战验证。");
                ("地图实战验证", selected)
            }
            "build" => (
                "构建与完整性检查",
                vec![
                    one("pack.build"),
                    param("pack.verify", json!({"id":"$build"})),
                ],
            ),
            "logic" => {
                ensure!(logic, "项目没有 Scenarios 用例。");
                ("逻辑回归", vec![one("test.suite")])
            }
            "logic-one" => ("单项模拟", vec![param("sim.test", json!({"scenario":arg}))]),
            "parity" => (
                "实机与模拟对照",
                vec![param("test.parity", json!({"scenario":arg}))],
            ),
            "player" => {
                ensure!(
                    player,
                    "还没有玩家验收文件。可先打开 AegisLab 或 SignalRun。"
                );
                ("玩家验收", vec![one("acceptance.suite")])
            }
            "player-one" => (
                "单项玩家验收",
                vec![param("acceptance.run", json!({"case":arg}))],
            ),
            "affected" => {
                ensure!(
                    self.info["revision"] == self.base(),
                    "对象已更新，请重新选中它。"
                );
                let impact = &self.info["impact"];
                let mut steps = Vec::new();
                for file in arr(&impact["scenarios"]) {
                    if let Some(name) = s(file).strip_prefix("Scenarios/") {
                        steps.push(param("sim.test", json!({"scenario":name})));
                    }
                }
                for file in arr(&impact["acceptance"]) {
                    steps.push(param("acceptance.run", json!({"case":file})));
                }
                ensure!(!steps.is_empty(), "该对象没有直接关联的测试。");
                if steps.len() > 64 {
                    return self.recipe("all", "");
                }
                ("受影响的用例", steps)
            }
            "pack-inputs" => (
                "成品包键鼠验收",
                vec![param("pack.inputs", json!({"id":arg}))],
            ),
            "pack-check" => (
                "成品包完整性",
                vec![param("pack.verify", json!({"id":arg}))],
            ),
            "pack-play" => (
                "成品包实机检查",
                vec![param("pack.play", json!({"id":arg,"frames":120}))],
            ),
            _ => bail!("未知测试操作"),
        };
        Ok(result)
    }
}

impl Studio {
    pub(super) fn begin_desk(&mut self, w: &Editor) -> Result<()> {
        self.desk = Desk::new();
        w.set_desk(true);
        w.set_playing(false);
        w.invoke_desk_first();
        self.draw_desk(w);
        self.desk_tick(w)
    }
    fn draw_desk(&self, w: &Editor) {
        if !w.get_desk() {
            return;
        }
        let mut page = self.desk.page_view(&self.project);
        page.ui.outdated = self.desk.index()["document"].is_string()
            && self.desk.index()["document"] != self.base["revision"];
        page.ui.refresh = self.desk.current.is_some();
        w.set_work(page.finish());
    }
    pub(super) fn desk_tick(&mut self, w: &Editor) -> Result<()> {
        let now = Instant::now();
        if self.desk.current.is_some() {
            let out = (self.host)("workbench", Value::Null);
            if out.as_ref().is_ok_and(|v| v.is_null()) {
                return Ok(());
            }
            let q = self.desk.current.take().context("工坊查询已结束")?;
            let out = out?;
            let fresh = q.generation == self.desk.generation;
            if !fresh && q.method == "overview" {
                // Even a failed response belongs to the page that requested it.
                self.desk.reload = true;
            } else if let Some(err) = out["error"].as_str() {
                self.desk.next = Some(now + Duration::from_secs(10));
                if q.method == "overview" {
                    self.desk.manual_refresh = false;
                    self.desk.fail_overview(err);
                    if w.get_desk() {
                        w.set_feedback(format!("请检查项目    ·    {err}").into());
                        self.draw_desk(w);
                    }
                } else {
                    self.desk.reload = true;
                    bail!("{err}")
                }
            } else {
                let v = &out["value"];
                match q.method.as_str() {
                    "overview" => {
                        let mut merged = if q.args["live"] == true {
                            self.desk.overview.clone()
                        } else {
                            json!({})
                        };
                        for (k, row) in v.as_object().context("工作台数据格式无效")? {
                            merged[k] = row.clone()
                        }
                        let stamp = &v["researchStamp"];
                        if fresh
                            && q.args["live"] == true
                            && !stamp.is_null()
                            && *stamp != self.desk.data()["researchStamp"]
                        {
                            self.desk.reload = true;
                        }
                        if fresh
                            && q.args["live"] == false
                            && q.args["repair"].as_str().is_some_and(|id| {
                                self.desk.selected.strip_prefix("fix/") == Some(id)
                            })
                        {
                            self.desk.info = v["repairDetail"].clone();
                        }
                        let during = self.desk.flow()["running"] == true;
                        let active = self.desk.data()["jobs"]["active"].as_u64().unwrap_or(0);
                        let changed = merged != self.desk.overview;
                        if let Some(name) = merged["flow"]["slot"].as_str() {
                            self.desk.slot = name.into();
                        }
                        let prior = s(&self.desk.selected_job()["state"]).to_owned();
                        self.desk.overview = merged;
                        // If the request predates the refresh click, the next
                        // full overview is still pending. Wait for that one.
                        let refreshed =
                            !self.desk.reload && std::mem::take(&mut self.desk.manual_refresh);
                        if w.get_desk() {
                            if let Some(warning) = self.desk.flow()["preferenceWarning"].as_str() {
                                w.set_feedback(warning.into());
                            } else if let Some(note) = self.desk.job_notice(&prior) {
                                w.set_feedback(note.into());
                            } else if refreshed {
                                if let Some(err) = self.desk.refresh_error() {
                                    w.set_feedback(format!("请检查项目    ·    {err}").into());
                                } else {
                                    w.set_feedback(
                                        "已刷新当前页面    ·    编辑器草稿保持不变".into(),
                                    );
                                }
                            }
                        }
                        if !self.desk.data()["detail"].is_null() {
                            self.desk.info = self.desk.data()["detail"].clone();
                        }
                        if during && self.desk.flow()["running"] == false {
                            self.desk.reload = true;
                            w.set_feedback("对局已结束    ·    进度与结算已刷新".into());
                        }
                        if active > 0 && self.desk.data()["jobs"]["active"] == 0 {
                            self.desk.reload = true;
                        }
                        if changed || w.get_work().refresh {
                            self.draw_desk(w);
                        }
                        self.desk.next = Some(
                            now + Duration::from_millis(if self.desk.busy() { 760 } else { 4400 }),
                        );
                    }
                    "job.submit" | "job.retry" => {
                        if fresh {
                            self.desk.navigate("jobs", "", w);
                            self.desk.select(s(&v["id"]), w);
                        }
                        self.desk.reload = true;
                        w.set_feedback("已加入本地任务队列    ·    关闭工坊后仍可回来查看".into());
                    }
                    "job.cancel" => {
                        self.desk.reload = true;
                        w.set_feedback("已请求取消，保留已完成步骤的报告".into());
                    }
                    "job.result" if fresh => {
                        self.desk.receipt = v.clone();
                        self.desk.picture = 0;
                        w.invoke_desk_side();
                    }
                    method
                        if method.starts_with("production.")
                            || method.starts_with("quality.")
                            || matches!(
                                method,
                                "asset.diagnose" | "director.context" | "project.undo"
                            ) =>
                    {
                        self.production_result(w, &q, v, fresh)
                    }
                    "pack.menu" => {
                        w.set_feedback("已启动独立战役窗口    ·    使用成品包专属进度".into());
                    }
                    "job.status" | "catalog.query" | "pack.details" | "research.capture"
                    | "repair.status" | "blind.report" | "provenance.assets"
                        if fresh =>
                    {
                        self.desk.info = v.clone();
                    }
                    "pack.diff" if fresh => {
                        let count = arr(&v["changed"]).len();
                        if w.get_desk() {
                            w.set_feedback(
                                format!("版本对比完成    ·    {count} 个文件变化").into(),
                            );
                        }
                        self.desk.compare = v.clone();
                        self.desk.sub = "files".into();
                        self.desk.select("", w);
                        w.invoke_desk_first();
                    }
                    "pack.extract" => {
                        let msg = format!("已生成独立运行目录\n\n{}", s(&v["path"]));
                        self.message(w, "解包完成", &msg);
                    }
                    "handoff.add" => {
                        self.desk.reload = true;
                        self.desk.note_goal.clear();
                        w.set_feedback("交接记录已保存到本项目".into());
                    }
                    "flow.change" | "flow.start" => {
                        self.desk.reload = true;
                        if fresh && v["available"] == true {
                            self.desk.overview["flow"] = v.clone();
                        }
                        w.set_feedback(
                            if q.method == "flow.start" {
                                "正在启动本关    ·    对局结束后自动结算"
                            } else {
                                "已更新当前进度"
                            }
                            .into(),
                        );
                    }
                    _ => {}
                }
                if q.method != "overview" {
                    self.draw_desk(w)
                }
            }
        }
        if self.desk.pending.is_none()
            && w.get_desk()
            && !w.get_enlarged()
            && (self.desk.reload || self.desk.next.is_none_or(|t| now >= t))
        {
            let d = &self.desk;
            let mut args = json!({"section":d.page,"slot":d.slot,"live":!d.reload && d.busy()});
            if d.page == "research" || d.page == "home" {
                args["plan"] = json!(d.plan_id);
                if d.page == "research" {
                    args["tab"] = json!(d.research_tab());
                    if let Some(id) = d.selected.strip_prefix("fix/") {
                        args["repair"] = json!(id);
                    }
                }
                // Plan verification can hash gigabytes of game data. Poll
                // cheap invalidation hints, jobs and campaign progress first.
                args["idle"] = json!(!d.busy());
                args["live"] = json!(!d.reload);
            }
            if d.page == "production" {
                args["tab"] = json!(d.production_section());
            }
            if d.page == "catalog" {
                args["search"] = json!(d.search);
                if let Some(cursor) = d.cursors.last() {
                    args["after"] = json!(cursor);
                }
            }
            if d.page == "jobs" && !d.selected.is_empty() {
                args["job"] = json!(d.selected);
            }
            self.desk.reload = false;
            self.desk.call("overview", args)?;
        }
        if let Some(q) = self.desk.pending.take() {
            let status = (self.host)(
                "workbench",
                json!({"method":q.method,"params":q.args,
                "focus":self.desk.focused_stage()}),
            )?;
            ensure!(status["queued"] == true, "无法启动本地工作台。");
            self.desk.current = Some(q);
        }
        Ok(())
    }
    fn desk_submit(&mut self, op: &str, arg: &str) -> Result<()> {
        ensure!(
            self.base == self.project,
            "请先保存草稿，任务会按照已保存的版本运行。"
        );
        let base = self.desk.base();
        ensure!(!base.is_empty(), "请先检查项目索引。");
        let (label, steps) = self.desk.recipe(op, arg)?;
        if steps.iter().any(|v| {
            matches!(
                s(&v["method"]),
                "acceptance.run"
                    | "acceptance.suite"
                    | "pack.inputs"
                    | "pack.play"
                    | "blind.run"
                    | "blind.replay"
                    | "provenance.capture"
                    | "test.parity"
                    | "quality.run"
            )
        }) {
            ensure!(
                self.project["playable"] == true,
                "请把工坊放在 Oreo.exe 旁边并打开 Mods 下的项目。"
            );
        }
        self.desk.call(
            "job.submit",
            json!({"base":base,"label":label,"steps":steps,
            "keepGoing":matches!(op,"affected"|"all")}),
        )
    }
    fn flow_action(&mut self, w: &Editor, op: &str, id: &str) -> Result<()> {
        ensure!(self.base == self.project, "请先保存草稿。");
        let v = self.desk.flow();
        ensure!(
            v["version"].is_string() && v["running"] != true && !self.running,
            "请先等待当前对局结束或刷新关卡。"
        );
        let mut args = json!({"version":v["version"],"slot":v["slot"]});
        if op == "start" {
            ensure!(
                v["canPlay"] == true,
                "当前无法启动，请检查游戏与本关的状态。"
            );
            args["size"] = json!(appearance::size(w.global::<LaunchDisplay>()));
            return self.desk.call("flow.start", args);
        }
        args["action"] = json!(op);
        if !id.is_empty() {
            args["id"] = json!(id)
        }
        if op == "next" {
            self.desk.selected.clear();
        }
        self.desk.call("flow.change", args)
    }
}

#[cfg(test)]
#[test]
fn job_footer_reports_a_fast_result_only_for_the_selected_row() {
    let mut d = Desk::new();
    d.page = "jobs".into();
    d.selected = "build".into();
    d.overview = json!({"jobs":{"jobs":[
       {"id":"other","label":"其他任务","state":"failed"},
       {"id":"build","label":"构建检查","state":"passed"}
    ]}});
    assert_eq!(d.job_notice("").as_deref(), Some("构建检查    ·    通过"));
    assert_eq!(
        d.job_notice("queued").as_deref(),
        Some("构建检查    ·    通过")
    );
    assert!(d.job_notice("passed").is_none());
    d.selected = "missing".into();
    assert!(d.job_notice("").is_none());
    d.selected = "other".into();
    d.receipt = json!({"step":0});
    assert!(d.job_notice("working").is_none());
    d.receipt = Value::Null;
    d.page = "play".into();
    assert!(d.job_notice("working").is_none());
}
