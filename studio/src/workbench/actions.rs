use super::*;

impl Studio {
    fn inspect_target(&mut self, w: &Editor) -> Result<()> {
        ensure!(
            self.desk.info["revision"] == self.desk.base()
                && self.desk.index()["document"] == self.base["revision"],
            "项目已更新，请先重新载入。"
        );
        let id = s(&self.desk.info["plugin"]);
        let plugin = arr(&self.project["plugins"])
            .iter()
            .position(|q| q["id"] == id)
            .context("当前对象没有可打开的插件")?;
        let object = self.desk.info.clone();
        self.plugin = plugin;
        let kind = s(&object["kind"]);
        let target = s(&object["target"]);
        let role = s(&object["role"]);
        self.doc.clear();
        self.tab = match kind {
            "widget" => 2,
            "behavior" | "behaviorNode" => 0,
            "timeline" => 1,
            _ => 4,
        };
        let mut ids = target.split('/');
        let name = ids.nth(2).unwrap_or("");
        if self.tab <= 1 {
            self.doc = name.into()
        }
        if self.tab == 4 {
            self.role = if !role.is_empty() { role } else { "data" }.into();
        }
        self.reset();
        if self.tab == 2 {
            if let Ok(layout) = self.parse("layout")
                && let Some(pos) = arr(&layout).iter().position(|v| v["id"] == name)
            {
                self.selected = pos;
            }
        } else if self.tab == 0
            && kind == "behaviorNode"
            && let Ok(data) = self.parse("data")
            && let Some(pos) = arr(&data["behaviors"][name]["nodes"])
                .iter()
                .position(|v| v["id"] == target.rsplit('/').next().unwrap_or(""))
        {
            self.selected = pos;
        }
        w.invoke_reset_pan();
        w.set_query("".into());
        w.set_desk(false);
        w.set_feedback(format!("已定位    ·    {target}").into());
        self.show(w)
    }
    fn desk_show_json(&mut self, w: &Editor, key: &str) {
        let d = &self.desk;
        let (title, v) = match key {
            "production" => ("检查与交接明细", &d.info),
            "research" => ("验证记录", d.research_detail()),
            "policy" => ("交付验收计划", &d.data()["control"]),
            "object" => ("字段类型、引用与限制", &d.info),
            "delta" => ("版本差异", &d.compare),
            "flow" => ("档案、条件与结算", &d.overview["flow"]),
            "job" => ("任务执行记录", &d.info),
            "index" => ("验收目标与文件索引", d.index()),
            _ => ("步骤执行报告", &d.receipt),
        };
        let mut body = if v["briefingMap"].is_object() {
            let mut plain = v.clone();
            if let Some(o) = plain.as_object_mut() {
                o.remove("briefingMap");
            }
            pretty(&plain)
        } else {
            pretty(v)
        };
        if body.len() > 64 << 10 {
            body = body.chars().take(23000).collect::<String>()
                + "\n… 详情过长，可用 job.result 读取完整记录。";
        }
        self.message(w, title, &body);
    }
    fn desk_select(&mut self, w: &Editor, id: &str) -> Result<()> {
        if self.desk.page == "production"
            && let Some(action) = id.strip_prefix("land/")
        {
            return self.landscape_action(w, action);
        }
        if self.desk.page == "home" {
            if let Some(key) = id.strip_prefix("goto/") {
                return self.desk_do(w, key);
            }
            self.desk.navigate("jobs", "", w);
        }
        let d = &mut self.desk;
        if d.page == "production" {
            return d.production_select(w, id);
        }
        if d.page == "research" {
            return d.research_select(w, id);
        }
        d.select(id, w);
        match d.page.as_str() {
            "jobs" => d.call("job.status", json!({"id":id}))?,
            "builds" => d.call("pack.details", json!({"id":id}))?,
            "play" if !d.focused_stage().is_empty() => d.reload = true,
            "catalog" => d.call("catalog.query", json!({"target":id}))?,
            _ => {}
        }
        Ok(())
    }
    fn desk_do(&mut self, w: &Editor, key: &str) -> Result<()> {
        let (op, arg) = key.split_once('/').unwrap_or((key, ""));
        match op {
            "editor" | "reload" | "play" | "projects" | "export" | "help" | "check" => {
                return self.desk_action(w, op, "");
            }
            "prod" => return self.production_action(w, arg),
            "land" => return self.landscape_action(w, arg),
            "research" => return self.research_action(w, arg),
            "section" => return self.desk_action(w, "page", arg),
            "more" => {
                let d = &mut self.desk;
                let cursor = s(&d.overview["content"]["next"]);
                if !cursor.is_empty() {
                    d.cursors.push(cursor.to_owned());
                }
                d.navigate("catalog", "", w);
            }
            "previous" => {
                self.desk.cursors.pop();
                self.desk.navigate("catalog", "", w);
            }
            "map" => {
                ensure!(self.base == self.project, "请先保存草稿。");
                ensure!(
                    arr(&self.desk.index()["playMaps"]).iter().any(|v| v == arg),
                    "请重新选择地图。"
                );
                self.start(w, arg)?;
            }
            "job" => {
                self.desk.navigate("jobs", "", w);
                self.desk_select(w, arg)?;
            }
            "refresh" => {
                self.desk.reload = true;
                self.desk.manual_refresh = true;
                w.set_feedback("正在读取磁盘上的最新状态".into());
            }
            "inspect" => return self.inspect_target(w),
            "json" => self.desk_show_json(w, arg),
            "note" => self.modal(
                w,
                "text",
                "note-goal",
                "添加开发记录",
                "写下本次的开发目标或刚刚确认的结论。内容只保存在此项目的本地记录中。",
                "下一步",
                vec![],
            ),
            "cancel-job" => {
                ensure!(active(self.desk.selected_job()), "此任务已经结束。");
                self.modal(
                    w,
                    "message",
                    "job-stop",
                    "取消这个后台任务",
                    "当前步骤可能正在运行。取消后将保留已经完成的步骤和报告，其他任务会继续运行。",
                    "取消此任务",
                    vec![],
                );
            }
            "retry-job" => {
                self.desk
                    .call("job.retry", json!({"id":self.desk.selected}))?;
            }
            "step" => {
                let d = &mut self.desk;
                let count = arr(&d.info["results"]).len();
                ensure!(count > 0, "尚无已完成的步骤");
                let n = match arg {
                    "next" => (d.step + 1) % count,
                    "failed" => arr(&d.info["results"])
                        .iter()
                        .position(|r| r["ok"] == false)
                        .unwrap_or(count - 1),
                    _ => arg.parse::<usize>()?,
                };
                d.step = n;
                d.call("job.result", json!({"id":d.selected,"step":n}))?;
            }
            "image" => {
                let n = arr(&self.desk.receipt["pictures"]).len();
                self.desk.picture = (self.desk.picture + 1) % n.max(1)
            }
            "back-job" => {
                self.desk.receipt = Value::Null;
                w.invoke_desk_side();
            }
            "base" => {
                self.desk.baseline = arg.into();
                self.desk.navigate("diff", "", w);
                self.desk.compare = Value::Null;
                w.set_feedback("已设为起点    ·    再选择另一个构建版本".into());
            }
            "compare" => {
                ensure!(
                    !self.desk.baseline.is_empty() && arg != self.desk.baseline,
                    "请选择另一个版本。"
                );
                self.desk
                    .call("pack.diff", json!({"id":self.desk.baseline,"other":arg}))?;
            }
            "extract" => self.desk.call("pack.extract", json!({"id":arg}))?,
            "campaign" => {
                ensure!(
                    self.desk.selected == arg
                        && self.desk.info["id"] == arg
                        && self.desk.info["campaign"].is_object(),
                    "请重新选择要启动的成品包"
                );
                self.desk.call("pack.menu", json!({"id":arg}))?;
                w.set_feedback("正在核对成品包并打开战役".into());
            }
            "slot" => {
                self.desk.slot = arg.into();
                self.desk.overview["flow"] = Value::Null;
                self.desk.navigate("play", "", w);
            }
            "flow" => {
                let (action, id) = arg.split_once('/').unwrap_or((arg, ""));
                self.flow_action(w, action, id)?;
            }
            "run" => {
                let (recipe, id) = arg.split_once('/').unwrap_or((arg, ""));
                self.desk_submit(recipe, id)?;
                w.set_feedback("正在为已保存版本创建任务".into());
            }
            "path" => {
                let path = arr(&self.desk.overview["packs"]["packages"])
                    .iter()
                    .find(|v| v["id"] == arg)
                    .and_then(|v| v["path"].as_str())
                    .context("未找到此构建")?
                    .to_owned();
                self.message(w, "成品包位置", &path);
            }
            "object" => {
                self.desk.navigate("catalog", "", w);
                self.desk.search = arg.into();
                self.desk.cursors.clear();
                self.desk_select(w, arg)?;
            }
            _ => bail!("未知工作台操作"),
        }
        Ok(())
    }
    pub(crate) fn desk_confirm(&mut self, w: &Editor, id: &str, text: &str) -> Result<()> {
        match id {
            "note-goal" => {
                ensure!(!text.trim().is_empty(), "请输入目标或结论。");
                self.desk.note_goal = text.trim().into();
                self.modal(
                    w,
                    "text",
                    "note-next",
                    "下一步做什么",
                    "写下下一次要执行的操作或待解决的问题，方便 AI 或其他开发者接手。",
                    "保存记录",
                    vec![],
                );
                return Ok(());
            }
            "note-next" => {
                ensure!(!text.trim().is_empty(), "请输入后续行动。");
                self.desk.call(
                    "handoff.add",
                    json!({"base":self.desk.base(),"goal":self.desk.note_goal,
                    "next":text.trim(),"author":"Studio"}),
                )?;
            }
            "desk-frame" => {
                let frame = text
                    .trim()
                    .parse::<u32>()
                    .context("请输入帧号，范围为 1 到 3598。")?;
                ensure!((1..=3598).contains(&frame), "请输入 1 到 3598 内的帧号。");
                self.desk_submit("capture", &frame.to_string())?;
            }
            "terrain-value" => self.terrain_confirm(w, text)?,
            "prod-apply" | "prod-undo" | "prod-region" => self.production_confirm(id, text)?,
            "job-stop" => self
                .desk
                .call("job.cancel", json!({"id":self.desk.selected}))?,
            _ => bail!("未知操作"),
        }
        self.close(w);
        self.desk_tick(w)
    }
    pub(crate) fn desk_action(&mut self, w: &Editor, k: &str, v: &str) -> Result<()> {
        if !self.dialog.is_empty() {
            return Ok(());
        }
        match k {
            "open" => {
                self.commit_fields()?;
                self.show(w)?;
                w.set_desk(true);
                w.set_playing(false);
                w.set_feedback("工作台读取已保存的项目    ·    Ctrl + 2 打开编辑器".into());
                self.desk.reload = true;
            }
            "editor" => {
                w.set_desk(false);
                w.set_feedback("编辑器    ·    Ctrl + 1 返回工作台".into());
                w.invoke_focus_workspace();
                return self.show(w);
            }
            "projects" | "play" | "help" | "reload" | "check" | "export" => {
                return self.act(w, k, v);
            }
            "page" => {
                self.desk.navigate(v, "", w);
                w.set_feedback("工作台读取已保存的项目    ·    Ctrl + 2 打开编辑器".into());
            }
            "sub" => {
                let page = self.desk.page.clone();
                self.desk.navigate(&page, v, w);
                if page == "production" {
                    w.set_feedback("制作与验收    ·    列表来自已保存的工程".into());
                }
            }
            "query" => {
                self.desk.search = v.trim().into();
                self.desk.cursors.clear();
                self.desk.navigate("catalog", "", w);
            }
            "select" => self.desk_select(w, v)?,
            "do" => self.desk_do(w, v)?,
            _ => bail!("未知工作台入口"),
        }
        self.draw_desk(w);
        self.desk_tick(w)
    }
}
