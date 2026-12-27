use super::*;

fn reason(err: &str) -> &str {
    match err {
        "widget_not_visible" => "控件缺失或不可见",
        "widget_occluded" => "操作位置被其他控件遮挡",
        "unexpected_visible_widget" => "应当隐藏的控件仍在显示",
        "widget_not_interactive" => "该控件仅供显示，不能点击",
        "hotkey_shadowed" => "快捷键由其他控件优先接收",
        "world_label_not_screen_widget" => "世界标签无法按屏幕控件检查",
        "widget_clipped" => "控件超出画面",
        "caption_mismatch" => "显示文字不符",
        "widget_enabled_mismatch" => "可用状态不符",
        "command_mismatch" | "binding_mismatch" => "指令不符",
        "hotkey_binding_mismatch" => "快捷键不符",
        "command_not_submitted" => "指令未发出",
        "unexpected_command_count" => "重复或遗漏指令",
        "argument_mismatch" => "指令参数不符",
        "disabled_widget_submitted_command" => "禁用控件仍触发命令",
        s => s,
    }
}
fn diagnostic(v: &Value) -> Option<String> {
    if let Some(e) = v["error"].as_str().filter(|s| !s.is_empty()) {
        return Some(compact(e, 450));
    }
    if v["ok"] == true {
        return None;
    }
    for k in ["cases", "runs"] {
        if let Some(r) = arr(&v[k]).iter().find(|r| r["ok"] == false) {
            let why = diagnostic(r).unwrap_or_else(|| "请查看完整报告".into());
            let context = if r["size"].is_array() {
                format!("{} × {}", r["size"][0], r["size"][1])
            } else {
                or(&r["file"], or(&r["title"], "")).into()
            };
            return Some(format!("{context}\n{why}"));
        }
    }
    let first = &v["firstFailure"];
    if first.is_object() {
        let q = if first["detail"].is_object() {
            &first["detail"]
        } else {
            first
        };
        if q["assertion"].is_object() {
            let a = &q["assertion"];
            return Some(format!(
                "第 {} 帧   ·   {} {}\n预期 {} {}   /   实际 {}",
                a["frame"],
                s(&a["metric"]),
                s(&a["name"]),
                or(&a["op"], "="),
                a["value"],
                q["actual"]
            ));
        }
        let mut text = reason(or(
            &q["error"],
            or(&first["reason"], "未收到完整的输入和状态报告"),
        ))
        .to_owned();
        if q["frame"].is_number() {
            text = format!("第 {} 帧   ·   {text}", q["frame"]);
        }
        if q["hit"]["id"].is_string() {
            text += &format!("\n目标    {}", s(&q["hit"]["id"]));
        }
        if q["blocker"]["id"].is_string() {
            text += &format!("\n遮挡    {}", s(&q["blocker"]["id"]));
        }
        if q["sent"][0]["command"].is_string() {
            text += &format!("\n实发    {}", s(&q["sent"][0]["command"]));
        }
        return Some(text);
    }
    if v["assertions"].is_array() {
        return Some(trial_detail(v));
    }
    if v["result"].is_object() {
        return diagnostic(&v["result"]);
    }
    None
}

impl Desk {
    pub(super) fn job_row(&self, p: &mut Page, j: &Value) {
        let current = j["revision"] == self.base();
        let kind = if current {
            if j["rendered"] == true {
                "图形"
            } else {
                "无窗口"
            }
        } else if j["base"] == self.base() {
            "候选版本"
        } else {
            "历史版本"
        };
        let title = job_name(j);
        let progress = if active(j) {
            let step = &j["progress"];
            let portion = if int(&step["total"]) > 0 {
                int(&step["done"]) as f64 / int(&step["total"]) as f64
            } else {
                0.
            };
            ((int(&j["finished"]) as f64 + portion) * 100.0 / int(&j["total"]).max(1) as f64)
                .clamp(0., 100.) as i32
        } else {
            -1
        };
        let detail = format!(
            "{kind}   ·   {}   ·   {} / {} 步",
            time_since(&j["created"]),
            int(&j["finished"]),
            int(&j["total"])
        );
        let glyph = match s(&j["state"]) {
            "passed" => "check",
            "failed" | "interrupted" | "corrupt" => "info",
            "cancelled" => "stop",
            _ => "clock",
        };
        p.row(
            self,
            s(&j["id"]),
            title,
            &detail,
            status(j),
            glyph,
            &format!(
                "{}   /   {}\n点击查看各步骤、失败原因与实机截图。",
                short(s(&j["id"])),
                method_label(s(&j["method"]))
            ),
        );
        if let Some(row) = p.rows.last_mut() {
            row.progress = progress;
        }
    }
    fn report_view(&self, p: &mut Page) {
        let v = &self.receipt;
        let result = &v["result"];
        let images = arr(&v["pictures"]);
        let steps = arr(&self.info["results"]);
        p.panel(
            "步骤报告",
            &format!("STEP    {:02} / {:02}", self.step + 1, steps.len()),
            method_label(s(&v["method"])),
            if v["ok"] == true {
                "本步骤通过"
            } else {
                "本步骤未通过"
            },
        );
        if let Some(pic) = images.get(self.picture)
            && let Ok(img) = slint::Image::load_from_path(Path::new(s(&pic["file"])))
        {
            p.ui.image = img;
            p.ui.has_image = true;
            p.ui.image_title = format!(
                "{:02}/{:02}     {} x {}     F{}",
                self.picture + 1,
                images.len(),
                pic["width"],
                pic["height"],
                pic["frame"]
            )
            .into();
            if images.len() > 1 {
                p.action(
                    "image",
                    "下一张截图",
                    "image",
                    "循环查看实机帧。点击图像可放大，Esc 返回。",
                );
            }
        }
        if v["method"] == "quality.run"
            && let Some(id) = result["receipt"].as_str()
        {
            p.fact("验收报告", &short(id), id);
            p.primary(
                &format!("prod/open/{id}"),
                "打开验收记录",
                "shield",
                "查看各检查项、实机画面、性能数据或封装已通过的成品版本。",
            );
        }
        if result["total"].is_number() {
            p.fact(
                "通过数",
                &format!("{} / {}", int(&result["passed"]), int(&result["total"])),
                "本步骤的用例通过数和总数。",
            );
        }
        if let Some(detail) = diagnostic(v) {
            p.body(&format!("首个异常\n{detail}"));
        } else if v["method"] == "pack.build" || v["method"] == "pack.verify" {
            p.fact("包编号", &abbreviated(&result["id"]), s(&result["id"]));
            p.fact(
                "文件数",
                &format!("{}", int(&result["fileCount"])),
                "成品包中的文件数，不包含编辑资料和玩家进度。",
            );
            p.body("这里验证的是包结构和完整性。玩家实际操作另行验收。");
        } else if let Some(runs) = result["runs"].as_array() {
            let lines = runs
                .iter()
                .map(|r| {
                    format!(
                        "{} × {}    {} 步输入",
                        r["size"][0],
                        r["size"][1],
                        int(&r["steps"])
                    )
                })
                .collect::<Vec<_>>()
                .join("\n");
            p.body(&lines);
        } else if result["cases"].is_array() {
            let lines = arr(&result["cases"])
                .iter()
                .take(12)
                .map(|v| {
                    format!(
                        "{}   {}",
                        if v["ok"] == true { "✓" } else { "×" },
                        or(&v["goal"], or(&v["title"], or(&v["name"], s(&v["file"]))))
                    )
                })
                .collect::<Vec<_>>()
                .join("\n");
            p.body(&lines);
        }
        if steps.len() > 1 {
            p.action(
                "step/next",
                "下一个步骤",
                "right",
                "循环查看其他步骤的执行证据。",
            );
        }
        p.action(
            "json/result",
            "详细报告",
            "file",
            "查看结果、动作和断言的原始记录。",
        );
        p.action(
            "back-job",
            "返回任务",
            "list",
            "返回任务概况，可以选择其他报告或重试。",
        );
    }
    pub(super) fn task_page(&self, p: &mut Page) {
        let count = int(&self.overview["jobs"]["active"]);
        p.heading(
            "后台任务",
            "JOBS",
            &format!("{count} 项活动任务    /    可跨会话查看进度与结果"),
        );
        p.button("note", "写记录", "file", "保存项目目标和下一步。", false);
        p.button(
            "section/tests",
            "新建测试",
            "plus",
            "在测试中心选择用例或执行整组验收。",
            true,
        );
        p.tab("", "全部", "显示所有近期任务。", &self.sub);
        p.tab(
            "active",
            "进行中",
            "包括正在排队、正在运行和取消中的任务。",
            &self.sub,
        );
        p.tab(
            "failed",
            "需处理",
            "只显示失败或意外中断的任务。",
            &self.sub,
        );
        p.tab("passed", "已通过", "每个步骤都已通过的任务。", &self.sub);
        p.list(
            &format!(
                "近期任务   /   共 {} 项",
                int(&self.overview["jobs"]["total"])
            ),
            "暂无匹配任务",
            "选择其他筛选条件，或从测试中心提交任务。",
        );
        for j in self.jobs() {
            let show = match self.sub.as_str() {
                "active" => active(j),
                "failed" => matches!(s(&j["state"]), "interrupted" | "failed" | "corrupt"),
                "passed" => j["state"] == "passed",
                _ => true,
            };
            if show {
                self.job_row(p, j);
            }
        }
        if self.receipt.is_object() {
            return self.report_view(p);
        }
        let local = self.selected_job();
        let j = if self.info["id"] == self.selected {
            &self.info
        } else {
            local
        };
        if !j.is_object() {
            p.panel(
                "任务详情",
                "LOCAL QUEUE",
                "选择一个任务",
                "关闭工坊后，已经提交的任务仍会执行。重新打开同一项目即可找回记录。",
            );
            p.fact(
                "无窗口并行",
                "2 个",
                "无窗口作业共享两个执行名额，互不共享模拟状态。",
            );
            p.fact(
                "图形队列",
                "1 个",
                "同一输出目录的图形作业依次进入实机环境。",
            );
            p.body("取消只影响所选任务。重试会创建新记录，保留首次执行的证据。");
            p.primary(
                "section/tests",
                "打开测试中心",
                "check",
                "选择当前工程的独立目标或逻辑用例。",
            );
            return;
        }
        let results = arr(&j["results"]);
        let running = active(j);
        let failed = matches!(s(&j["state"]), "failed" | "interrupted");
        let curr = j["base"] == self.base();
        let tag = if !curr {
            "历史版本"
        } else if j["revision"] != self.base() {
            "候选版本"
        } else {
            "当前版本"
        };
        p.panel(
            "任务详情",
            &format!("JOB  /  {}", abbreviated(&j["id"])),
            job_name(j),
            &format!("{tag}    ·    {}", status(j)),
        );
        if j["state"] == "corrupt" {
            p.body(&format!(
                "无法读取此任务的记录。文件已保留，其他任务可以正常使用。\n\n{}\n\n任务编号  {}",
                s(&j["error"]),
                s(&j["id"])
            ));
            return;
        }
        p.fact("版本", &abbreviated(&j["revision"]), s(&j["revision"]));
        p.fact(
            "完成进度",
            &format!("{} / {} 步", int(&j["finished"]), int(&j["total"])),
            "步骤完成数包括已终止的失败步骤。",
        );
        if running {
            p.fact("当前操作", method_label(s(&j["method"])), s(&j["method"]));
            let stage = &j["progress"];
            if stage["done"].is_number() {
                p.fact(
                    "本步进度",
                    &format!("{} / {}", stage["done"], stage["total"]),
                    s(&stage["detail"]),
                );
            }
            p.body(or(
                &stage["detail"],
                "任务正在执行，可以切换页面继续其他工作。",
            ));
            if j["coordinator"] == "repair" {
                p.fact(
                    "修复队列",
                    "由协调者管理",
                    "请由修复协调者在修复记录中发起取消。",
                );
            } else if j["state"] != "cancelling" {
                p.action(
                    "cancel-job",
                    "取消此任务",
                    "stop",
                    "停止此任务并保留已有报告。其他任务不会被终止。",
                );
            }
        } else {
            let mut body = String::new();
            if !s(&j["error"]).is_empty() {
                body += &format!("{}\n\n", compact(s(&j["error"]), 360));
            }
            if !curr {
                body += "当前工程已经变更。需基于新版本重新创建任务。\n\n";
            }
            if !results.is_empty() {
                for (i, r) in results.iter().enumerate().take(6) {
                    p.fact_action(
                        &format!("step/{i}"),
                        method_label(s(&r["method"])),
                        &grade(r),
                        &format!("点击查看第 {} 步报告，耗时 {} ms。", i + 1, int(&r["ms"])),
                    );
                }
                p.primary(
                    if failed { "step/failed" } else { "step/0" },
                    if failed {
                        "查看失败步骤"
                    } else {
                        "查看执行报告"
                    },
                    "eye",
                    "查看步骤、实机测试截图、首个不符环节和详细数据。",
                );
            }
            p.body(body.trim());
            if curr && !j["coordinator"].is_string() {
                p.action(
                    "retry-job",
                    if failed {
                        "按原参数重试"
                    } else {
                        "再次运行"
                    },
                    "refresh",
                    "以相同输入启动独立任务。如果基础版本不同将拒绝复跑。",
                );
            }
        }
        if self.info.is_object() {
            p.action(
                "json/job",
                "执行记录",
                "file",
                "查看任务编号、候选摘要和各步骤文件摘要。",
            );
        }
    }
    pub(super) fn builds_page(&self, p: &mut Page) {
        let data = &self.overview;
        let comparing = self.page == "diff";
        let packs = arr(&data["packs"]["packages"]);
        if comparing {
            p.heading(
                "版本对比",
                "COMPARE",
                "选择两个已构建版本，查看规则、表现和文件的差异。",
            );
            p.button(
                "section/builds",
                "去构建",
                "cube",
                "打开构建和成品检查。",
                true,
            );
            p.tab(
                "",
                "选择版本",
                "选一个成品包作为起点，再选择要对比的版本。",
                &self.sub,
            );
            if self.compare["changed"].is_array() {
                p.tab(
                    "files",
                    "差异文件",
                    "查看两份包中实际不同的文件。",
                    &self.sub,
                );
            }
            p.tab(
                "changes",
                "修改记录",
                "查看通过工程事务写入的历史记录。不会恢复或覆盖任何文件。",
                &self.sub,
            );
        } else {
            p.heading(
                "构建产物",
                "BUILDS",
                "导出按钮生成 ZIP。这里生成经过校验的 .oreopak。",
            );
            p.button(
                "run/build",
                "快速构建",
                "cube",
                "构建并检查完整性。跳过实机操作与逻辑测试。",
                false,
            );
            p.button(
                "run/release",
                "验证构建",
                "check",
                "运行已配置的逻辑和玩家验收，成功后构建、验证，再检查成品包键鼠操作。",
                true,
            );
        }
        if comparing && self.sub == "files" {
            let v = &self.compare;
            let files = arr(&v["changed"]);
            p.list(
                &format!("差异文件    /    {}", files.len()),
                "文件完全一致",
                "两份包的内容相同。",
            );
            for file in files {
                let path = s(file);
                p.row(
                    self,
                    path,
                    path,
                    if path == "Gameplay.ogc" {
                        "游戏逻辑"
                    } else if path == "Interface.ogc" {
                        "界面与表现"
                    } else {
                        "资源文件"
                    },
                    "已变更",
                    "file",
                    path,
                );
            }
            p.panel(
                "差异摘要",
                "A   /   B",
                &format!("{} 个文件变化", files.len()),
                &format!(
                    "{}    →    {}",
                    abbreviated(&v["from"]),
                    abbreviated(&v["to"])
                ),
            );
            for (key, title, tip) in [
                ("sameRules", "编译规则", "编译后的游戏规则。"),
                ("samePresentation", "界面与表现", "编译界面与表现素材。"),
                (
                    "sameMatchInputs",
                    "联机输入",
                    "这里只对比包内模组输入，不代表引擎和地图的全部联机校验。",
                ),
            ] {
                p.fact(
                    title,
                    if v[key] == true {
                        "一致"
                    } else {
                        "有变化"
                    },
                    tip,
                );
            }
            p.body("联机输入仅比较包内内容。引擎、外部依赖与地图需分别核对。");
            p.action(
                "json/delta",
                "查看对比详情",
                "file",
                "查看包编号和全部文件路径。",
            );
            return;
        }
        if comparing && self.sub == "changes" {
            p.list(
                "按项目事务查看",
                "暂无事务",
                "通过 project.apply 书写工程后可在此查看修改文件。",
            );
            for entry in arr(&data["history"]["journals"]) {
                let id = s(&entry["undo"]);
                p.row(
                    self,
                    id,
                    &format!(
                        "{}    →    {}",
                        abbreviated(&entry["base"]),
                        abbreviated(&entry["candidate"])
                    ),
                    &format!("{} 个文件", int(&entry["count"])),
                    if entry["matches"] == true {
                        "当前版本"
                    } else {
                        "过往版本"
                    },
                    "branch",
                    "查看事务写入的文件。此面板只读。",
                );
                if id == self.selected {
                    p.panel(
                        "记录详情",
                        "TRANSACTION",
                        &abbreviated(&entry["candidate"]),
                        "变动的文件",
                    );
                    p.body(
                        &arr(&entry["files"])
                            .iter()
                            .map(s)
                            .collect::<Vec<_>>()
                            .join("\n"),
                    );
                }
            }
            if self.selected.is_empty() {
                p.panel(
                    "修改记录",
                    "HISTORY",
                    "选择一次改动",
                    "这里展示通过 Forge 写入的事务。编辑器草稿和 Git 提交历史单独管理。",
                );
            }
            return;
        }
        p.list(
            &format!("本地成品包    /    {}", int(&data["packs"]["total"])),
            "还未生成成品包",
            "按当前项目版本开始第一次构建。",
        );
        for (i, row) in packs.iter().enumerate() {
            let id = s(&row["id"]);
            let current = self.jobs().iter().any(|j| {
                j["grades"]["pack.build"]["package"] == id && j["revision"] == self.base()
            });
            p.row(
                self,
                id,
                &format!("{}.oreopak", short(id)),
                &format!(
                    "{}   ·   {}",
                    size(int(&row["bytes"])),
                    time_since(&row["time"])
                ),
                if comparing && id == self.baseline {
                    "对比起点"
                } else if current {
                    "当前项目"
                } else if i == 0 {
                    "最近生成"
                } else {
                    "已生成"
                },
                "cube",
                s(&row["path"]),
            );
        }
        let picked = packs.iter().find(|o| o["id"] == self.selected);
        if let Some(entry) = picked {
            let id = s(&entry["id"]);
            p.panel(
                "构建详情",
                "OREOPAK",
                &short(id),
                &size(int(&entry["bytes"])),
            );
            p.fact_action(
                &format!("path/{id}"),
                "文件路径",
                "查看位置",
                "点击打开可复制的完整本地路径。",
            );
            if comparing {
                if !self.baseline.is_empty() && id != self.baseline {
                    p.fact("对比起点", &short(&self.baseline), &self.baseline);
                    p.primary(
                        &format!("compare/{id}"),
                        "比较这两个版本",
                        "swap",
                        "逐块读取两份包并核对内容，分类显示变化。",
                    );
                }
                p.action(
                    &format!("base/{id}"),
                    "设为对比起点",
                    "check",
                    "选定起点后，再选择第二个版本。",
                );
            } else {
                if self.info["id"] != id {
                    p.body("正在读取成品包并核对文件…");
                    return;
                }
                if self.info["verified"] != true {
                    p.body(&format!(
                        "此包未通过校验。可以重新构建或选择其他版本。\n\n{}",
                        compact(s(&self.info["error"]), 410)
                    ));
                    p.action(
                        &format!("run/pack-check/{id}"),
                        "记录校验结果",
                        "check",
                        "生成独立记录，方便定位问题。",
                    );
                    return;
                }
                let campaign = &self.info["campaign"];
                p.fact(
                    "文件校验",
                    &format!("{} 项通过", int(&self.info["fileCount"])),
                    "已核对内容摘要、规则和界面数据。玩家操作与实机运行需另行验证。",
                );
                let can_open = campaign.is_object() && self.data()["playable"] == true;
                if campaign.is_object() {
                    p.fact("战役", s(&campaign["title"]), s(&campaign["title"]));
                    p.body(&format!(
                        "{} 关   /   {} 种难度\n成品包使用独立进度，和源工程分开保存。",
                        int(&campaign["stages"]),
                        int(&campaign["difficulties"])
                    ));
                    if can_open {
                        p.primary(
                            &format!("campaign/{id}"),
                            "打开战役菜单",
                            "play",
                            "从当前成品包打开独立窗口。选择档位、关卡和装备后再开局。",
                        );
                    }
                } else {
                    p.body("已完成文件校验。请继续检查成品包中的实际操作。");
                }
                if !arr(&self.index()["cases"]).is_empty() {
                    let k = format!("run/pack-inputs/{id}");
                    let tip = "使用独立目标在成品包上重放鼠标与按键，不插入测试脚本。";
                    if can_open {
                        p.action(&k, "验收成品包操作", "click", tip)
                    } else {
                        p.primary(&k, "验收成品包操作", "click", tip)
                    }
                }
                p.action(
                    &format!("run/pack-check/{id}"),
                    "校验完整性",
                    "check",
                    "逐一验证包内文件和运行时记录。",
                );
                p.action(
                    &format!("run/pack-play/{id}"),
                    "启动实机检查",
                    "play",
                    "静音加载包内第一张项目地图或内置地图并运行 120 帧。",
                );
                p.action(
                    &format!("extract/{id}"),
                    "解包到独立目录",
                    "folder",
                    "将可运行的模组文件提取到 StudioOutput 下，不会覆盖项目。",
                );
                p.action(
                    &format!("base/{id}"),
                    "作为对比起点",
                    "swap",
                    "与另一个已生成的版本对比。",
                );
            }
        } else if comparing {
            p.panel(
                "对比起点",
                "VERSIONS",
                if self.baseline.is_empty() {
                    "请选择起点"
                } else {
                    "请选择另一个版本"
                },
                &self.baseline,
            );
            if packs.len() < 2 {
                p.body("至少需要两个内容不同的成品包。相同内容的构建会复用相同编号。");
            }
        } else {
            p.panel(
                "构建方式",
                "OUTPUT",
                "验证后构建",
                "根据已保存的版本运行测试，再生成编译后的规则和界面。",
            );
            p.fact(
                "逻辑用例",
                &format!("{} 项", arr(&self.index()["scenarios"]).len()),
                "不存在的用例不会被认定为已通过。",
            );
            p.fact(
                "玩家验收",
                &format!("{} 项", arr(&self.index()["cases"]).len()),
                "有独立目标时，还会在成品包上检查实际键鼠操作。",
            );
            p.body("快捷构建适合开发途中检查打包结果。要给测试员试用，建议先做验证构建。");
            p.action(
                "section/jobs",
                "查看构建任务",
                "list",
                "检查各步骤结论和失败记录。",
            );
            p.action(
                "export",
                "导出 ZIP",
                "export",
                "沿用编辑器的可编辑项目导出方式。",
            );
        }
    }
}
