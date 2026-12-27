use super::*;
pub(super) fn action_fact(k: &str, label: &str, n: &str, icon: &str, tip: &str) -> Item {
    Item {
        sub: n.into(),
        ..item(k, label, icon, tip)
    }
}
fn source_list(v: &Value, field: &str) -> String {
    arr(v)
        .iter()
        .take(12)
        .filter_map(|r| {
            if field.is_empty() {
                r.as_str()
            } else {
                r[field].as_str()
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}
impl Desk {
    pub(super) fn home_page(&self, p: &mut Page, project: &Value) {
        let flow = self.flow();
        let campaign = flow["available"] == true;
        let idx = self.index();
        let scenarios = arr(&idx["scenarios"]).len();
        let goals = arr(&idx["cases"]).len();
        let title = if campaign {
            or(&flow["title"], s(&project["name"]))
        } else {
            s(&project["name"])
        };
        let intro = format!(
            "{} 个插件   /   {} 张地图   /   {} 个文件",
            arr(&project["plugins"]).len(),
            arr(&idx["maps"]).len(),
            int(&idx["files"])
        );
        p.heading(title, "PROJECT    /    OVERVIEW", &intro);
        if campaign {
            p.button(
                "section/play",
                "战役进度",
                "play",
                "查看教学、解锁关卡、切换难度与补给。进度按项目和档位独立保存。",
                true,
            );
        } else {
            p.button(
                "editor",
                "编辑玩法",
                "tree",
                "切换到行为树、时间轴、界面、参数与代码编辑器。",
                true,
            );
        }
        p.button(
            "play",
            "选图试玩",
            "map",
            "选择一个本地地图并直接启动游戏。此入口不改变战役进度。",
            false,
        );
        let marks = |m: &str, total: usize| {
            if total == 0 {
                "未配置".into()
            } else if let Some(j) = self.latest(m) {
                grade(&j["grades"][m])
            } else {
                format!("待测  {total}")
            }
        };
        let n = int(&self.overview["jobs"]["active"]);
        p.ui.metrics = model(vec![
            action_fact(
                "section/tests",
                "逻辑用例",
                &marks("test.suite", scenarios),
                "check",
                "当前项目版本最近一次完整逻辑测试。不包含玩家点击。",
            ),
            action_fact(
                "section/tests",
                "玩家验收",
                &marks("acceptance.suite", goals),
                "click",
                "鼠标或按键经实际界面发出指令，然后核对游戏里的状态与消耗。",
            ),
            action_fact(
                "section/jobs",
                "后台任务",
                &if n == 0 {
                    "空闲".into()
                } else {
                    format!("{n} 项进行中")
                },
                "clock",
                "来自本机不同开发会话的任务。查看队列、执行进度和结果。",
            ),
        ]);
        let priority = self.home_requirements(p);
        if self.jobs().is_empty() {
            p.list("从这里开始", "暂无任务", "运行一次测试即可在这里查看结果。");
            if goals > 0 {
                p.row(
                    self,
                    "goto/run/player",
                    "验收玩家操作",
                    &format!("{goals} 项验收    ·    真实鼠标、按键与游戏状态"),
                    "开始",
                    "click",
                    "按独立验收文件逐个运行，保留实机截图与错误原因。",
                );
            }
            if scenarios > 0 {
                p.row(
                    self,
                    "goto/run/logic",
                    "运行逻辑测试",
                    &format!("{scenarios} 个场景    ·    无窗口模拟与重放"),
                    "开始",
                    "check",
                    "运行所有脚本断言。结果与玩家验收分开记录。",
                );
            }
            p.row(
                self,
                "goto/section/catalog",
                "查找玩法内容",
                "查看技能、控件、字段约束与引用关系",
                "浏览",
                "link",
                "使用稳定标识查询具体对象及修改后应复测的目标。",
            );
            p.row(
                self,
                "goto/section/builds",
                "构建可运行的玩法包",
                "规则、界面、地图与素材",
                "打开",
                "cube",
                "按版本创建成品包，检查完整性和玩家输入。",
            );
            if goals == 0 {
                p.row(
                    self,
                    "goto/projects",
                    "打开示例项目",
                    "AegisLab 练习技能验收，SignalRun 体验战役",
                    "选择",
                    "folder",
                    "从同一 Mods 目录选择项目，也可创建自己的项目。",
                );
            }
        } else {
            p.list(
                "最近任务",
                "暂无记录",
                "提交测试或构建后，这里将显示进度和结果。",
            );
            for job in self.jobs().iter().take(8) {
                self.job_row(p, job)
            }
        }
        if priority {
            p.list(
                "待验证要求与项目任务",
                "尚未添加要求",
                "在研发验证里查看完整计划。",
            );
        }
        let note = &self.data()["notes"]["notes"][0];
        if campaign {
            let stage = arr(&flow["stages"])
                .iter()
                .find(|q| q["id"] == flow["stage"])
                .unwrap_or(&Value::Null);
            p.panel(
                "当前关卡",
                "CAMPAIGN",
                s(&stage["title"]),
                s(&stage["objective"]),
            );
            p.fact(
                "已通关",
                &format!("{} / {}", int(&flow["cleared"]), arr(&flow["stages"]).len()),
                "首通会在本地解锁后续内容。重复通关不再发放奖励。",
            );
            p.fact(
                "可用补给",
                &int(&flow["credits"]).to_string(),
                "在试玩与战役中可购买升级、装备。",
            );
            p.fact(
                "本地档案",
                super::play::slot_title(or(&flow["slot"], "default")),
                "每个档位单独保存关卡、装备与难度。",
            );
            p.body(s(&stage["briefing"]));
            if flow["canPlay"] == true {
                p.primary(
                    "flow/start",
                    or(&flow["playLabel"], "进入关卡"),
                    "play",
                    "按当前难度和配置直接进入本关，胜负由游戏上报。",
                );
            }
            p.action(
                "section/play",
                "关卡、难度与装备",
                "layers",
                "选择关卡、难度、补给与本地进度档位。",
            );
            p.action(
                "run/all",
                "运行项目回归",
                "check",
                "校验项目并执行已配置的逻辑和玩家验收。",
            );
        } else {
            p.panel(
                "版本检查",
                "SAVED PROJECT",
                if idx.is_null() {
                    "正在读取项目"
                } else if goals > 0 {
                    "玩家操作验收"
                } else {
                    "当前项目"
                },
                if goals > 0 {
                    "检查输入是否触发正确的指令，再核对游戏结果。"
                } else {
                    "独立场景可复测规则与脚本。F5 可直接选择地图试玩。"
                },
            );
            p.fact("当前版本", &short(self.base()), self.base());
            p.fact_action(
                "section/builds",
                "已构建",
                &format!("{} 个版本", int(&self.overview["packs"]["total"])),
                "从构建产物查看本地 .oreopak 文件。",
            );
            let check = self.latest("pack.inputs");
            p.fact(
                "成品包操作",
                &check.map_or("未运行".into(), |j| grade(&j["grades"]["pack.inputs"])),
                "只统计本版「验证并构建」中刚生成的成品包完整验收。历史包或单项报告请到后台任务查看。",
            );
            if note.is_object() {
                p.body(&format!("下一步\n{}", compact(s(&note["next"]), 140)));
                p.action(
                    "section/handoff",
                    "查看交接记录",
                    "file",
                    "查看上一次开发的目标、决策、问题与建议。",
                );
            } else if goals == 0 {
                p.body("尚未配置玩家验收。\n可从 AegisLab 参考按键、点击和技能消耗的测试。");
            } else {
                p.body("执行记录保存在本机。提交任务后可继续编辑，旧版本的报告会保留版本标记。");
            }
            p.primary(
                "run/all",
                "运行项目回归",
                "check",
                "检查已保存的工程、无窗口逻辑和全部已配置的玩家验收。",
            );
            p.action(
                "section/tests",
                "选择测试项",
                "list",
                "查看每个项目目标和分辨率，或只运行其中一项。",
            );
            p.action(
                "section/builds",
                "查看构建产物",
                "cube",
                "生成独立成品包，查看校验和成品包输入结果。",
            );
        }
    }
    pub(super) fn tests_page(&self, p: &mut Page) {
        let idx = self.index();
        let goals = arr(&idx["cases"]);
        let cases = arr(&idx["scenarios"]);
        let tab = if self.sub.is_empty() && goals.is_empty() && !cases.is_empty() {
            "logic"
        } else {
            if self.sub.is_empty() {
                "player"
            } else {
                &self.sub
            }
        };
        p.heading(
            "测试中心",
            "TESTS",
            "结果按项目版本记录。脚本测试、玩家操作与成品包各自判定。",
        );
        p.button(
            "section/jobs",
            "查看任务",
            "clock",
            "查看执行中和已完成的测试报告。",
            false,
        );
        p.button(
            "run/all",
            "全部运行",
            "play",
            "校验项目，运行已有逻辑用例和玩家验收。没有配置的项目显示为未配置。",
            true,
        );
        p.tab(
            "player",
            "玩家验收",
            "使用真实界面处理鼠标、按键、拖动，核对扣费、状态和冷却。",
            tab,
        );
        p.tab(
            "logic",
            "逻辑用例",
            "在可重放的模拟中直接驱动游戏逻辑，或在图形客户端对照。",
            tab,
        );
        let logic = tab == "logic";
        if logic {
            p.list(
                &format!("已保存的场景   /   {}", cases.len()),
                "暂无逻辑用例",
                "将场景 JSON 存入 Scenarios，或打开带测试的示例项目。",
            );
            for file in cases {
                let id = s(file).trim_start_matches("Scenarios/");
                p.row(
                    self,
                    id,
                    id.trim_end_matches(".json"),
                    s(file),
                    "模拟",
                    "check",
                    "选中后可单独模拟，或检查模拟与图形客户端的场景观察是否一致。",
                );
            }
        } else {
            p.list(
                &format!("独立验收目标   /   {}", goals.len()),
                "未配置玩家验收",
                "AegisLab 和 SignalRun 包含鼠标和快捷键示例。",
            );
            for case in goals {
                let id = s(&case["file"]);
                let detail = format!(
                    "{}   ·   {} 步输入   ·   {} 条断言",
                    id.trim_start_matches("Acceptance/"),
                    case["inputs"],
                    case["assertions"]
                );
                p.row(
                    self,
                    id,
                    s(&case["goal"]),
                    &detail,
                    &format!("{} 种分辨率", arr(&case["resolutions"]).len()),
                    "click",
                    s(&case["goal"]),
                );
            }
        }
        if self.selected.is_empty() {
            let method = if logic {
                "test.suite"
            } else {
                "acceptance.suite"
            };
            let got = self.latest(method);
            let count = if logic { cases.len() } else { goals.len() };
            let title = if count == 0 {
                "未配置".into()
            } else {
                got.map_or("尚未运行".into(), |j| grade(&j["grades"][method]))
            };
            p.panel(
                "当前版本",
                "LAST FULL RUN",
                &title,
                if logic {
                    "检查场景动作、断言与重放是否一致。"
                } else {
                    "只有目标可见、命中正确、发送预期指令并产生预期结果才通过。"
                },
            );
            p.fact("项目版本", &short(self.base()), self.base());
            p.fact(
                "配置项",
                &format!("{count} 项"),
                "仅列出工程中已保存的用例。",
            );
            if let Some(job) = got {
                p.fact(
                    "最近运行",
                    &time_since(&job["created"]),
                    "当前版本最近一轮完整测试的提交时间。",
                );
            }
            if count > 0 {
                p.primary(
                    if logic { "run/logic" } else { "run/player" },
                    "运行本组",
                    "play",
                    "交给本地工作进程执行，关闭工坊不会清空任务。",
                );
                p.body("选择左侧任意一项可查看具体内容并单项运行。");
            } else {
                p.primary(
                    "projects",
                    "打开示例项目",
                    "folder",
                    "从同级工程中选择 AegisLab 或 SignalRun。",
                );
            }
            p.action(
                "json/index",
                "查看验收索引",
                "code",
                "查看每项验收的绑定目标、摘要和完整版本号。",
            );
        } else if logic {
            p.panel(
                "用例详情",
                "SCENARIO",
                &self.selected,
                "模拟与实机对照复用同一份场景脚本。玩家按钮是否正确触发需单独验收。",
            );
            p.primary(
                &format!("run/logic-one/{}", self.selected),
                "运行单项模拟",
                "play",
                "独立加载当前场景，执行断言。",
            );
            p.action(
                &format!("run/parity/{}", self.selected),
                "实机与模拟对照",
                "swap",
                "分别执行客户端、模拟两条路径，比较动作与观察值。",
            );
        } else if let Some(case) = goals.iter().find(|c| c["file"] == self.selected) {
            let sizes = arr(&case["resolutions"])
                .iter()
                .map(|v| format!("{} × {}", v[0], v[1]))
                .collect::<Vec<_>>()
                .join("\n");
            p.panel(
                "目标详情",
                "PLAYER INPUT",
                s(&case["goal"]),
                s(&case["map"]),
            );
            p.fact(
                "玩家输入",
                &format!("{} 步", case["inputs"]),
                "只经客户端处理，不使用直接施法脚本。",
            );
            p.fact(
                "结果断言",
                &format!("{} 条", case["assertions"]),
                "包括最后一次玩家操作之后的状态检查。",
            );
            p.body(&format!(
                "分辨率\n{sizes}\n\n关联对象\n{}",
                source_list(&case["targets"], "")
            ));
            p.primary(
                &format!("run/player-one/{}", self.selected),
                "单项实机验收",
                "play",
                "运行该项目标的全部分辨率，保留实际发出的命令和截图。",
            );
            p.action(
                &format!("object/{}", self.selected),
                "查看引用与内容",
                "link",
                "在内容索引中打开这个目标。",
            );
        }
    }
    pub(super) fn catalog_page(&self, p: &mut Page) {
        let c = &self.data()["content"];
        p.heading(
            "内容索引",
            "CATALOG",
            "查找技能、控件、武器、按键和地图，查看依赖与受影响的测试。",
        );
        p.ui.searching = true;
        p.ui.query = self.search.as_str().into();
        p.ui.has_more = c["next"].is_string();
        if !self.cursors.is_empty() {
            p.button("previous", "上一页", "up", "返回上一页匹配对象。", false);
        }
        p.button(
            "editor",
            "编辑器",
            "tree",
            "返回当前的编辑位置，不改变已经选择的对象。",
            true,
        );
        p.list(
            &format!(
                "匹配 {} 项   /   第 {} 页",
                int(&c["total"]),
                self.cursors.len() + 1
            ),
            "没有匹配对象",
            "使用对象标识或名称的一部分。清空查询可查看所有对象。",
        );
        for o in arr(&c["items"]) {
            let k = s(&o["target"]);
            p.row(
                self,
                k,
                or(&o["label"], k.rsplit('/').next().unwrap_or(k)),
                k,
                label_id(s(&o["kind"])),
                match s(&o["kind"]) {
                    "widget" => "ui",
                    "hotkey" => "click",
                    "ability" => "bolt",
                    "unit" => "cube",
                    "map" => "map",
                    "stage" => "play",
                    "acceptance" | "scenario" => "check",
                    _ => "link",
                },
                k,
            );
        }
        let o = &self.info;
        if o["target"].is_string() {
            let impact = &o["impact"];
            let n = arr(&impact["scenarios"]).len() + arr(&impact["acceptance"]).len();
            let id = s(&o["target"]);
            p.panel("引用与影响", "DEPENDENCIES", or(&o["label"], id), id);
            p.fact("对象类型", label_id(s(&o["kind"])), or(&o["file"], id));
            p.fact(
                "可查字段",
                &o["fields"].as_object().map_or(0, |v| v.len()).to_string(),
                "查看类型、单位、约束和当前属性值。",
            );
            p.fact(
                "依赖 / 被引用",
                &format!("{} / {}", arr(&o["uses"]).len(), arr(&o["usedBy"]).len()),
                "直接使用的对象数量和反向引用数量。动态脚本还需要实机验证。",
            );
            p.fact(
                "建议复测",
                &format!("{n} 项"),
                "来自影响分析的场景和独立玩家验收。",
            );
            let mut body = String::new();
            for (name, key) in [("依赖", "uses"), ("被引用", "usedBy")] {
                if !arr(&o[key]).is_empty() {
                    body += &format!("{name}\n{}\n\n", source_list(&o[key], "object"));
                }
            }
            p.body(body.trim());
            if n > 0 {
                p.primary(
                    "run/affected",
                    "复测关联用例",
                    "check",
                    "运行依赖分析标出的逻辑场景和玩家验收。超过单次限制时运行整组。",
                );
            }
            if o["plugin"].is_string()
                && matches!(
                    s(&o["kind"]),
                    "widget"
                        | "ability"
                        | "behavior"
                        | "behaviorNode"
                        | "timeline"
                        | "role"
                        | "effect"
                        | "attribute"
                )
            {
                p.action(
                    "inspect",
                    "定位到编辑器",
                    "focus",
                    "定位到对应插件、控件或源码文件，保留已有草稿。",
                );
            }
            p.action(
                "json/object",
                "查看字段与原值",
                "code",
                "显示完整标识、类型、约束、当前值、引用路径和诊断。",
            );
        } else {
            p.panel(
                "内容关系",
                "REFERENCES",
                "选择一个对象",
                "同一对象在列表里的位置可以改变，引用仍由稳定标识定位。",
            );
            p.fact(
                "匹配项",
                &int(&c["total"]).to_string(),
                "按对象 ID 与标题搜索。",
            );
            p.fact(
                "解析提示",
                &arr(&c["diagnostics"]).len().to_string(),
                "对有歧义的 INI 和不支持的写法保留提示。",
            );
            p.body("例如，搜索 mirror 后选择反射按钮，可以查看触发的命令、快捷键和关联的验收项。动态 Lua 依赖需要结合实机测试判断。");
        }
    }
    pub(super) fn notes_page(&self, p: &mut Page) {
        p.heading(
            "开发记录",
            "HANDOFF",
            "项目本地保存的目标、结论和下一步。记录不会打进游戏包。",
        );
        p.button(
            "note",
            "添加记录",
            "plus",
            "写下当前结论和下一项行动，供后续开发者衔接。",
            true,
        );
        p.list(
            "最近交接",
            "还没有记录",
            "点击添加记录，或由 AI 调用 handoff.add 留下交接说明。",
        );
        let notes = arr(&self.overview["notes"]["notes"]);
        for n in notes {
            p.row(
                self,
                s(&n["id"]),
                s(&n["goal"]),
                s(&n["next"]),
                &time_since(&n["created"]),
                "file",
                s(&n["goal"]),
            );
        }
        if let Some(n) = notes
            .iter()
            .find(|r| r["id"] == self.selected)
            .or_else(|| notes.first())
        {
            p.panel("交接内容", "NEXT ACTION", s(&n["next"]), s(&n["goal"]));
            p.fact(
                "记录人",
                or(&n["author"], "本机开发者"),
                "来源于此记录中填写的作者。",
            );
            p.fact("对应版本", &abbreviated(&n["base"]), s(&n["base"]));
            let mut body = String::new();
            if n["decision"].is_string() {
                body += &format!("已决定\n{}\n\n", s(&n["decision"]));
            }
            if n["blocked"].is_string() {
                body += &format!("待解决\n{}\n\n", s(&n["blocked"]));
            }
            if n["job"].is_string() {
                body += &format!("关联任务\n{}", s(&n["job"]));
                p.action(
                    &format!("job/{}", s(&n["job"])),
                    "打开关联任务",
                    "list",
                    "读取这次交接引用的任务和报告。",
                );
            }
            p.body(body.trim());
        } else {
            p.panel(
                "下一步",
                "PROJECT NOTES",
                "给下一次开发留个起点",
                "记录已经定下的目标、已知问题和下一步，只在本机保存。",
            );
            p.primary("note", "添加第一条记录", "plus", "目标与下一步都不能为空。");
        }
    }
}
