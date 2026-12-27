use super::*;

fn badge(r: &Value) -> &'static str {
    match s(&r["state"]) {
        "passed" if r["retained"] == true => "沿用",
        "passed" => "已通过",
        "stale" => "需重测",
        "active" => "进行中",
        "uncovered" => "无覆盖",
        "ready" => "可开始",
        "blocked" => "等前置",
        _ => "待验证",
    }
}
fn count(plan: &Value) -> String {
    let t = &plan["summary"];
    format!("{} / {} 项通过", int(&t["passed"]), int(&t["total"]))
}
fn waiting(plan: &Value) -> Vec<&Value> {
    let mut list: Vec<_> = arr(&plan["requirements"]).iter().collect();
    list.sort_by_key(|v| {
        (
            v["id"] != plan["next"]["requirement"],
            match s(&v["state"]) {
                "stale" => 0,
                "active" => 1,
                "ready" => 2,
                "uncovered" => 3,
                "blocked" => 4,
                "passed" => 6,
                _ => 5,
            },
        )
    });
    list
}
impl Desk {
    fn test_map<'a>(&'a self, r: &Value) -> Option<&'a str> {
        let name = s(&r["scenario"]).trim_start_matches("Scenarios/");
        let case = s(&r["acceptance"]).trim_start_matches("Acceptance/");
        let logic = self.index()["scenarioMaps"][name].as_str();
        let player = arr(&self.index()["cases"])
            .iter()
            .find(|v| s(&v["file"]).trim_start_matches("Acceptance/") == case)
            .and_then(|v| v["map"].as_str());
        logic
            .or(player)
            .filter(|name| self.lab_maps().iter().any(|v| v == name))
    }
    pub(in super::super) fn home_requirements(&self, p: &mut Page) -> bool {
        let plan = &self.lab()["plan"];
        if plan.is_null() {
            if let Some(issue) = self.lab()["error"].as_str() {
                p.row(
                    self,
                    "goto/section/research",
                    "无法核对计划",
                    &compact(issue, 90),
                    "检查",
                    "info",
                    issue,
                );
            } else if self.lab().is_object() && !self.lab_maps().is_empty() {
                p.row(
                    self,
                    "goto/research/blind",
                    "新手能看懂这关吗",
                    "只看玩家界面，复查三种策略的操作与结果",
                    "盲测",
                    "play",
                    "选择地图后在成品包中独立试玩，不发放战役奖励。",
                );
            }
            return false;
        }
        let n = &plan["next"];
        let pending = waiting(plan).into_iter().find(|v| v["state"] != "passed");
        let Some(row) = pending else {
            p.row(
                self,
                "goto/section/research",
                or(&plan["title"], "项目计划"),
                &count(plan),
                if plan["complete"] == true {
                    "完成"
                } else {
                    "核对"
                },
                "check",
                s(&n["reason"]),
            );
            return false;
        };
        let title = format!("{}    {}", s(&row["id"]), s(&row["title"]));
        let sub = format!(
            "{}    ·    {}",
            count(plan),
            or(&n["reason"], s(&row["reason"]))
        );
        let proof = &row["evidence"];
        p.row(
            self,
            &format!("goto/research/plans/{}", s(&row["id"])),
            &title,
            &sub,
            badge(row),
            "list",
            &format!(
                "{}\n{}\n{}",
                s(&row["success"]),
                s(&row["reason"]),
                s(&row["boundary"])
            ),
        );
        if let Some(map) = self.test_map(row) {
            p.row(
                self,
                &format!("goto/map/{map}"),
                "试玩对应场景",
                &format!(
                    "{}    ·    {}",
                    map,
                    or(&row["scenario"], s(&row["acceptance"]))
                ),
                "启动",
                "play",
                "在已保存的地图直接开始，不自动照着验收脚本操作，也不会改变战役进度。",
            );
        }
        if let Some(job) = proof["job"].as_str().or_else(|| n["job"].as_str()) {
            p.row(
                self,
                &format!("goto/job/{job}"),
                "核对关联证据",
                &format!("{}    ·    {}", short(job), s(&row["reason"])),
                "任务",
                "file",
                "核对这条要求最后关联的任务。过期证据不能代表当前版本。",
            );
        }
        true
    }
    pub(super) fn plans_page(&self, p: &mut Page) {
        let plan = &self.lab()["plan"];
        let items = arr(&self.lab()["items"]);
        p.button(
            "refresh",
            "核对证据",
            "check",
            "按当前文件与验收记录重新核对，校验完整游戏数据时会稍慢。",
            false,
        );
        p.list(
            "里程碑与要求",
            "尚未创建项目计划",
            "让开发助手通过 roadmap.create 登记需求、前置条件与验收场景。",
        );
        if items.len() > 1 || plan.is_null() {
            for item in items {
                let key = s(&item["id"]);
                p.row(
                    self,
                    &format!("plan/{key}"),
                    or(&item["title"], "不可用的计划"),
                    &format!("第 {} 版    ·    {}", int(&item["version"]), short(key)),
                    if plan["id"] == key {
                        "当前"
                    } else {
                        "切换"
                    },
                    "layers",
                    or(&item["diagnostic"], "读取这份计划并核对关联证据。"),
                );
            }
        }
        if !plan.is_object() {
            p.panel(
                "计划",
                "ROADMAP",
                "从目标到实测",
                "把实施与判定条件分开保存。",
            );
            p.body("为每条要求登记成功、失败与边界条件，关联场景或玩家验收。已有项目可以先检查素材与界面，或用三种策略试玩。");
            p.primary("research/blind", "打开盲测", "play", "打开试玩与复盘列表。");
            p.action("section/tests", "查看用例", "check", "查看逻辑与玩家用例。");
            return;
        }
        p.list(
            &format!("{}    ·    {}", compact(s(&plan["title"]), 17), count(plan)),
            "没有要求",
            "检查所选计划。",
        );
        for r in waiting(plan) {
            let id = s(&r["id"]);
            p.row(
                self,
                &format!("req/{id}"),
                &format!("{id}    {}", s(&r["title"])),
                &format!(
                    "{}   /   {}    ·    {}",
                    s(&r["milestone"]),
                    s(&r["group"]),
                    s(&r["reason"])
                ),
                badge(r),
                if r["state"] == "passed" {
                    "check"
                } else {
                    "list"
                },
                &format!("{}\n{}", s(&r["success"]), s(&r["reason"])),
            );
        }
        let r = self.requirement();
        let next = &plan["next"];
        if !r.is_object() {
            p.panel("计划进度", "MILESTONES", s(&plan["title"]), &count(plan));
            p.fact(
                "当前版本",
                &format!("第 {} 版", int(&plan["version"])),
                s(&plan["revision"]),
            );
            p.fact(
                "证据过期",
                &int(&plan["summary"]["stale"]).to_string(),
                "内容或验收发生变化，旧证据待复核。",
            );
            p.fact(
                "缺少覆盖",
                &int(&plan["summary"]["uncovered"]).to_string(),
                "没有关联验收的要求会一直保留在此处。",
            );
            p.body(or(&plan["verificationIssue"], s(&next["reason"])));
        } else {
            let tip = s(&r["reason"]);
            p.panel("要求与证据", s(&r["id"]), s(&r["title"]), badge(r));
            p.fact(
                "下一步",
                if r["id"] == next["requirement"] {
                    or(&next["reason"], tip)
                } else {
                    tip
                },
                tip,
            );
            p.fact("改动范围", s(&r["target"]), &pretty(&r["targets"]));
            if let Some(job) = r["evidence"]["job"].as_str() {
                p.fact_action(
                    &format!("job/{job}"),
                    "关联任务",
                    &short(job),
                    "查看最后一份关联证据，包括已过期的历史任务。",
                );
            } else {
                p.fact("关联任务", "等待证据", "没有通过验收时不能计为完成。");
            }
            p.body(&format!(
                "{}\n\n失败条件\n{}\n\n改动边界\n{}",
                s(&r["success"]),
                s(&r["failure"]),
                s(&r["boundary"])
            ));
            if let Some(map) = self.test_map(r) {
                p.primary(
                    &format!("map/{map}"),
                    "试玩对应场景",
                    "play",
                    &format!("直接进入 {map}。不运行脚本或结算战役。"),
                );
            }
            if let Some(id) = r["acceptance"].as_str().filter(|id| !id.is_empty()) {
                p.action(&format!("run/player-one/{id}"), "复测玩家操作", "click", id);
            }
            if let Some(id) = r["scenario"].as_str().filter(|id| !id.is_empty()) {
                p.action(
                    &format!("run/logic-one/{}", id.trim_start_matches("Scenarios/")),
                    "复测逻辑",
                    "check",
                    id,
                );
            }
        }
        p.action(
            "json/research",
            "查看记录",
            "file",
            "查看服务返回的要求、依赖、状态和证据编号。",
        );
    }
}
