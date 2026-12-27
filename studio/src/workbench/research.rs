//! A read-only view of cross-session plans, isolated repairs and observations.
//! Play, replay and capture use the same limited background recipes as RPC.
//! Credentials and write approvals stay out of workbench state.
use super::*;

mod plans;
mod records;

impl Desk {
    pub(super) fn research_tab(&self) -> &'static str {
        match self.sub.as_str() {
            "repairs" => "repairs",
            "traces" => "traces",
            "blind" => "blind",
            _ => "plans",
        }
    }
    fn lab(&self) -> &Value {
        &self.data()["lab"]
    }
    fn lab_maps(&self) -> &[Value] {
        arr(&self.index()["playMaps"])
    }
    fn map_choice(&self) -> &str {
        let maps = self.lab_maps();
        let stage = arr(&self.flow()["stages"])
            .iter()
            .find(|v| v["id"] == self.flow()["stage"]);
        let current = stage.map(|v| s(&v["map"])).unwrap_or_default();
        maps.iter()
            .find(|v| **v == self.lab_map)
            .or_else(|| maps.iter().find(|v| **v == current))
            .or_else(|| maps.first())
            .map(s)
            .unwrap_or_default()
    }
    fn requirement(&self) -> &Value {
        let plan = &self.lab()["plan"];
        let id = self
            .selected
            .strip_prefix("req/")
            .unwrap_or_else(|| s(&plan["next"]["requirement"]));
        arr(&plan["requirements"])
            .iter()
            .find(|r| r["id"] == id)
            .unwrap_or(&Value::Null)
    }
    pub(super) fn research_detail(&self) -> &Value {
        match self.research_tab() {
            "plans" if self.requirement().is_object() => self.requirement(),
            "plans" => &self.lab()["plan"],
            _ if self.info.is_object() => &self.info,
            _ => self.lab(),
        }
    }
    pub(super) fn research_select(&mut self, w: &Editor, key: &str) -> Result<()> {
        let (op, id) = key.split_once('/').context("请重新选择一条记录。")?;
        match op {
            "plan" => {
                ensure!(
                    arr(&self.lab()["items"])
                        .iter()
                        .any(|item| item["id"] == id),
                    "计划已移除，请刷新。"
                );
                self.plan_id = id.to_owned();
                self.select("", w);
                self.reload = true;
                w.invoke_desk_first();
            }
            "req" => self.select(key, w),
            "fix" | "session" | "file" | "shot" => {
                self.select(key, w);
                match op {
                    "fix" => self.call("repair.status", json!({"id":id}))?,
                    "session" => self.call("blind.report", json!({"id":id,"trace":true}))?,
                    "file" => self.call("provenance.assets", json!({"file":id}))?,
                    _ => {
                        let (job, index) = id.split_once('/').context("截图记录缺少任务编号")?;
                        self.call(
                            "research.capture",
                            json!({"id":job,"step":index.parse::<usize>()?}),
                        )?;
                    }
                }
            }
            _ => bail!("找不到这项记录，请刷新。"),
        }
        Ok(())
    }
    pub(super) fn research_recipe(
        &self,
        kind: &str,
        arg: &str,
    ) -> Result<(&'static str, Vec<Value>)> {
        if kind == "replay" {
            ensure!(
                arr(&self.lab()["items"])
                    .iter()
                    .any(|r| r["id"] == arg && r["corrupt"] != true),
                "请选择一份有效回放。"
            );
            return Ok((
                "逐步回放核对",
                vec![json!({"method":"blind.replay","params":{"id":arg}})],
            ));
        }
        let map = self.map_choice();
        ensure!(!map.is_empty(), "此项目还没有可用地图。");
        let mut steps = vec![
            json!({"method":"pack.build"}),
            json!({"method":"pack.verify","params":{"id":"$build"}}),
        ];
        if kind == "capture" {
            let frame = arg.parse::<u32>()?;
            ensure!((1..=3598).contains(&frame), "请输入有效的帧号。");
            steps.push(json!({"method":"provenance.capture","params":{"package":"$build","map":map,"frame":frame}}));
            Ok(("成品画面追踪", steps))
        } else {
            ensure!(kind == "blind", "无此操作。");
            ensure!(
                self.index()["surveyError"].is_null(),
                "请先检查 Quality.json 的验证设置。"
            );
            let settings = &self.index()["blindSurveys"][map];
            for policy in ["novice", "cautious", "rush"] {
                let mut params = if settings.is_object() {
                    settings.clone()
                } else {
                    json!({"frames":1860,"start":12,"interval":50})
                };
                params["map"] = json!(map);
                params["id"] = json!("$build");
                params["policy"] = json!(policy);
                steps.push(json!({"method":"blind.run","params":params}));
            }
            Ok(("三种策略盲测", steps))
        }
    }
    pub(super) fn research_page(&self, p: &mut Page) {
        let tab = self.research_tab();
        for (id, label, tip) in [
            (
                "plans",
                "需求进度",
                "查看当前的未满足要求、对应场景、证据与下一步。",
            ),
            (
                "traces",
                "运行追踪",
                "从素材登记和控件引用追到成品实际提交的画面。",
            ),
            (
                "repairs",
                "修复队列",
                "检查复现结果、候选范围、独立复核与写入记录。",
            ),
            (
                "blind",
                "盲测复盘",
                "让三种策略分别试玩，复查停滞位置和操作回放。",
            ),
        ] {
            p.tab(id, label, tip, tab);
        }
        p.heading(
            "研发验证",
            "RESEARCH    /    PLAYTEST",
            "在已保存的项目中核对需求与实机证据。",
        );
        if matches!(tab, "blind" | "traces") {
            if self.lab_maps().len() > 1 {
                p.button(
                    "research/next",
                    "换张地图",
                    "map",
                    "切换本页的试玩地图。不会修改游戏或战役进度。",
                    false,
                );
            }
            if !self.map_choice().is_empty() {
                if tab == "blind" {
                    p.button("run/blind","开始盲测","play","将当前工程编译打包，在同一地图上分别启动三局静音试玩。不会运行参考路线或自动修改玩法。",true);
                } else {
                    p.button(
                        "research/frame",
                        "采样一帧",
                        "image",
                        "在当前地图进入静音对局，读取指定帧的画面、对象和资源提交。",
                        true,
                    );
                }
            }
        }
        match tab {
            "traces" => self.trace_page(p),
            "repairs" => self.repairs_page(p),
            "blind" => self.blind_page(p),
            _ => self.plans_page(p),
        }
    }
}

impl Studio {
    pub(super) fn research_action(&mut self, w: &Editor, key: &str) -> Result<()> {
        let d = &mut self.desk;
        match key {
            "next" => {
                let maps = d.lab_maps();
                ensure!(maps.len() > 1, "暂无其他可选地图。");
                let n = maps.iter().position(|m| m == d.map_choice()).unwrap_or(0);
                d.lab_map = s(&maps[(n + 1) % maps.len()]).to_owned();
                d.select("", w);
                w.set_feedback(format!("当前地图    ·    {}", d.map_choice()).into());
            }
            "frame" => {
                let map = d.map_choice().to_owned();
                self.modal(w,"text","desk-frame","追踪成品画面",
                    &format!("地图 {map}\n输入要查看的帧号（1 至 3598）。从开局静音运行到该帧，不发送指令。"),"开始采样",vec![]);
            }
            _ => {
                let (tab, selection) = key.split_once('/').unwrap_or((key, ""));
                ensure!(
                    matches!(tab, "plans" | "repairs" | "blind" | "traces"),
                    "请重新选择页面。"
                );
                d.navigate("research", tab, w);
                if !selection.is_empty() {
                    d.select(&format!("req/{selection}"), w);
                }
            }
        }
        Ok(())
    }
}
