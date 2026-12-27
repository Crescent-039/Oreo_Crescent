use super::*;

fn grade(v: &Value) -> &'static str {
    match s(&v["grade"]) {
        "playthrough" => "实战通过",
        "smoke" => "基础通过",
        "damaged" => "已损坏",
        "failed" => "未通过",
        _ => "待检查",
    }
}
fn name(v: &Value) -> &'static str {
    match s(&v["kind"]) {
        "package" => "干净安装",
        "assets" => "素材一致性",
        "logic" => "玩法断言",
        "players" => "玩家操作",
        "visual" => "画面检查",
        "performance" => "性能采样",
        "network" => "双端同步",
        "integrity" => "文件复核",
        "navigation" => "通行与生产",
        "outcome" => "对局结果",
        _ => "检查",
    }
}
fn verdict(v: &Value) -> &'static str {
    match s(v) {
        "passed" => "通过",
        "failed" => "未通过",
        "skipped" => "未运行",
        _ => "无记录",
    }
}
fn unit(v: &Value, u: &str) -> String {
    v.as_f64()
        .map_or_else(|| "未采集".into(), |n| format!("{n:.1} {u}"))
}

impl Desk {
    pub(in super::super) fn quality_page(&self, p: &mut Page) {
        let qa = &self.data()["quality"];
        let plan = &self.data()["control"];
        let reports = arr(&qa["reports"]);
        let r = &self.info;
        p.heading(
            "交付验收",
            "PRODUCTION   /   03",
            &format!(
                "{} 份本地记录    /    {}",
                int(&qa["total"]),
                if plan["declared"] == true {
                    "按项目策略验收"
                } else {
                    "默认基础检查"
                }
            ),
        );
        if r["checks"].is_array() {
            self.quality_report(p, r);
            return;
        }
        if r["changes"].is_array() {
            self.quality_diff(p, r);
            return;
        }
        p.button(
            "json/policy",
            "验收计划",
            "list",
            "查看本轮会测试的地图、区域、帧数、预算和胜负要求。",
            false,
        );
        p.button(
            "run/quality",
            "构建验收",
            "check",
            "构建一次，再用同一个包运行完整检查。后台实测启用静音，可到后台任务查看进度。",
            true,
        );
        p.list(
            "验收记录",
            "还没有成品验收记录",
            "构建验收会保留每个检查项、截图和成品包指纹。",
        );
        for record in reports {
            let id = s(&record["receipt"]);
            let passed = arr(&record["checks"])
                .iter()
                .filter(|a| a["state"] == "passed")
                .count();
            let current = if record["revisionMatches"] == true {
                "同项目版本"
            } else {
                "历史版本"
            };
            let title = if record["grade"] == "damaged" {
                format!("报告  {}", short(id))
            } else {
                format!("成品包   {}", abbreviated(&record["id"]))
            };
            p.row(
                self,
                &format!("proof/{id}"),
                &title,
                &format!(
                    "{}   ·   {}   ·   {passed} 项通过",
                    time_since(&record["recorded"]),
                    current
                ),
                if self.proof_base == id {
                    "比较起点"
                } else {
                    grade(record)
                },
                if record["ok"] == true {
                    "check"
                } else {
                    "info"
                },
                &format!(
                    "单击查看该次验收的检查项。工程摘要相同仍须复核原始素材和运行环境。\n{id}"
                ),
            );
        }
        if self.diagnostic(p, "quality") || self.diagnostic(p, "control") {
            return;
        }
        let v = &plan["policy"];
        p.panel(
            "验收计划",
            "QUALITY   /   LOCAL",
            if v["journeys"].as_array().is_some_and(|a| !a.is_empty()) {
                "实战验收"
            } else {
                "基础检查"
            },
            "检查已保存版本，结果仅保存在本机。",
        );
        p.fact(
            "逻辑与操作",
            &format!(
                "{} + {} 组",
                int(&plan["scenarios"]),
                int(&plan["acceptance"])
            ),
            "前者验证规则，后者用真实输入检查玩家操作和界面。",
        );
        p.fact(
            "画面与性能",
            &format!(
                "{} + {} 组",
                arr(&v["shots"]).len(),
                arr(&v["benchmarks"]).len()
            ),
            "分两次启动游戏。性能计时不会包含抓图开销。",
        );
        p.fact(
            "关卡结算",
            &format!("{} 局", arr(&v["journeys"]).len()),
            "达到退出帧不能代替实际结算。",
        );
        p.fact(
            "双端联机",
            if v["requireNetwork"] != true {
                "未要求"
            } else if plan["networkAvailable"] == true {
                "已配置"
            } else {
                "缺少目录"
            },
            "本机双端逐帧对比。需由启动环境指定固定测试目录，服务不接受任意主机地址。",
        );
        if !self.proof_base.is_empty() {
            p.fact_action(
                "prod/unpin",
                "取消比较起点",
                &short(&self.proof_base),
                &self.proof_base,
            );
        }
        p.body("封包要求项目已声明验收策略，有玩法或输入用例，并在成品对局中实际获胜。未配置的检查会单独标注。");
        p.action(
            "section/jobs",
            "查看后台任务",
            "list",
            "打开任务队列，检查进度或重试失败步骤。",
        );
    }

    fn quality_report(&self, p: &mut Page, r: &Value) {
        let key = s(&r["receipt"]);
        p.button(
            "prod/reset",
            "记录列表",
            "list",
            "返回全部验收记录。",
            false,
        );
        p.button(
            "prod/verify",
            "复核证据",
            "shield",
            "重新校验引擎、资源、成品包、工程版本及留存的图层和联机证据。",
            true,
        );
        p.list(
            &format!("{}   /   {}", grade(r), abbreviated(&r["id"])),
            "没有检查项",
            "点击条目查看通过条件、数据或失败原因。",
        );
        for (i, row) in arr(&r["checks"]).iter().enumerate() {
            let a = &row["result"];
            let mut title = name(row).to_owned();
            if matches!(
                s(&row["kind"]),
                "outcome" | "visual" | "performance" | "navigation"
            ) {
                title.push_str(&format!("    /    {}", s(&row["case"])));
            }
            let summary = match s(&row["state"]) {
                "failed" => compact(&diagnostics::reason(row), 66),
                "skipped" if row["kind"] == "assets" => "未声明素材配方".to_owned(),
                "skipped" => "这份策略未运行此项".to_owned(),
                _ => match s(&row["kind"]) {
                    "assets" if a["declared"] == false => "未声明外部配方".into(),
                    "visual" => format!(
                        "第 {} 帧   ·   {} 个区域   ·   {} 层",
                        int(&a["frame"]),
                        arr(&a["regions"]).len(),
                        arr(&a["layers"]).len()
                    ),
                    "performance" => {
                        let cost = &a["runs"][0]["cost"];
                        format!(
                            "画面 P99   {}   ·   模拟 P99   {}",
                            unit(&cost["present_p99_ms"], "ms"),
                            unit(&cost["tick_p99_ms"], "ms")
                        )
                    }
                    "network" => format!("从第 0 帧起逐帧一致   ·   {} 帧", int(&a["frames"])),
                    "logic" | "navigation" => {
                        format!("{}/{} 项通过", int(&a["passed"]), int(&a["total"]))
                    }
                    "players" => format!(
                        "{} 组输入   ·   已验证成品界面",
                        int(&a["compiled"]["total"])
                    ),
                    "outcome" => format!(
                        "第 {} 帧结算   ·   {}",
                        int(&a["report"]["frames"]),
                        diagnostics::outcome(&a["report"]["result"])
                    ),
                    "package" => format!(
                        "{} 个文件   ·   {}",
                        int(&a["files"]),
                        size(int(&a["expanded"]))
                    ),
                    _ => format!("版本    {}", abbreviated(&r["revision"])),
                },
            };
            p.row(
                self,
                &format!("line/{i}"),
                &title,
                &summary,
                verdict(&row["state"]),
                if row["state"] == "passed" {
                    "check"
                } else {
                    "info"
                },
                &summary,
            );
        }
        if let Some(row) = self
            .selected
            .strip_prefix("line/")
            .and_then(|t| t.parse::<usize>().ok())
            .and_then(|i| arr(&r["checks"]).get(i))
        {
            details(p, row);
            p.action(
                "json/production",
                "查看全部数据",
                "file",
                "显示本次检查的原始测量值、失败帧和证据标识。",
            );
            p.action(
                "prod/summary",
                "返回验收概况",
                "list",
                "恢复整份报告的封装和对比操作。",
            );
            return;
        }
        let current = r["revision"] == self.base();
        p.panel(
            "验收概况",
            &format!("BUILD    {}", abbreviated(&r["id"])),
            grade(r),
            if r["rechecked"] == true && current {
                "当前工程与实测证据一致"
            } else if current {
                "与已保存的项目版本一致"
            } else {
                "这是历史版本"
            },
        );
        p.fact("验收记录", &short(key), key);
        p.fact("工程版本", &abbreviated(&r["revision"]), s(&r["revision"]));
        p.fact(
            "引擎版本",
            &abbreviated(&r["runtime"]["engine"]),
            s(&r["runtime"]["engine"]),
        );
        p.body(if r["passed"] != true {
            "选择未通过的项目查看原因，修复后再运行一次构建验收。"
        } else if r["complete"] == true {
            "已验证完整对局。封装前会重新检查当前文件，只在本机生成 ZIP。"
        } else {
            "这份报告仅证明已执行的项目通过，仍需完整关卡胜利和项目验收策略才能封装。"
        });
        if current && r["complete"] == true {
            p.primary(
                "prod/seal",
                "封装本地 ZIP",
                "export",
                "只包含已验证的成品包和可分享的验收摘要，不含原始素材、运行日志或游戏本体。",
            );
        }
        if !self.proof_base.is_empty() && self.proof_base != key {
            p.action(
                "prod/diff",
                "与起点比较",
                "swap",
                "检查画面区域、文件、逻辑和计时的变化。",
            );
        } else {
            p.action(
                "prod/pin",
                "作为比较起点",
                "swap",
                "返回记录列表，再选一份报告与此处比较。",
            );
        }
        p.action(
            "json/production",
            "全部数据",
            "file",
            "查看报告的完整结构。较长内容可用 quality.report 读取。",
        );
    }

    fn quality_diff(&self, p: &mut Page, r: &Value) {
        p.button(
            "prod/reset",
            "记录列表",
            "list",
            "返回报告列表并保留对比起点。",
            false,
        );
        p.list(
            "两次验收对照",
            "没有可对照的记录",
            "同一测试配置下比较。性能使用重复运行的中位数。",
        );
        for (i, c) in arr(&r["changes"]).iter().enumerate() {
            let mut sub = format!("{}  →  {}", verdict(&c["before"]), verdict(&c["after"]));
            if let Some(delta) = arr(&c["metrics"])
                .iter()
                .find(|m| m["name"] == "maxPresentP99Ms")
            {
                sub = format!(
                    "P99    {} → {}",
                    unit(&delta["before"], "ms"),
                    unit(&delta["after"], "ms")
                );
            }
            if let Some(zone) = arr(&c["regions"]).first() {
                sub = format!(
                    "{}    ·    {} 像素变化",
                    s(&zone["layer"]),
                    int(&zone["changed"])
                );
            }
            p.row(
                self,
                &format!("line/{i}"),
                name(c),
                &sub,
                if c["regression"] == true {
                    "回退"
                } else {
                    verdict(&c["after"])
                },
                "swap",
                &sub,
            );
        }
        p.panel(
            "两次验收",
            "COMPARE",
            &format!("{} 个文件变化", arr(&r["changedFiles"]).len()),
            &format!(
                "{} → {}",
                abbreviated(&r["before"]),
                abbreviated(&r["after"])
            ),
        );
        for (key, n) in [
            ("sameRules", "玩法规则"),
            ("samePresentation", "表现层"),
            ("sameRuntime", "引擎和资源"),
            ("samePolicy", "验收策略"),
        ] {
            p.fact(
                n,
                if r[key] == true {
                    "相同"
                } else {
                    "有变化"
                },
                "只表示两次实测对应的摘要是否一致。",
            );
        }
        let files = arr(&r["changedFiles"])
            .iter()
            .take(8)
            .map(s)
            .collect::<Vec<_>>()
            .join("\n");
        p.body(&files);
        if let Some(row) = self
            .selected
            .strip_prefix("line/")
            .and_then(|v| v.parse::<usize>().ok())
            .and_then(|i| arr(&r["changes"]).get(i))
        {
            p.body(&compact(
                &serde_json::to_string_pretty(row).unwrap_or_default(),
                620,
            ));
        }
        p.action(
            "json/production",
            "对比明细",
            "file",
            "查看所有可比较的项目、已移除的检查和变化区域。",
        );
    }
}

fn details(p: &mut Page, row: &Value) {
    let r = &row["result"];
    p.panel(
        "检查明细",
        &format!("CASE    {}", s(&row["case"])),
        name(row),
        verdict(&row["state"]),
    );
    if row["state"] == "skipped" {
        p.body("本次没有运行该检查，详见验收计划。");
        return;
    }
    match s(&row["kind"]) {
        "performance" => {
            let runs = arr(&r["runs"]);
            let a = runs
                .iter()
                .find(|v| v["ok"] == false)
                .or_else(|| runs.first())
                .unwrap_or(&Value::Null);
            let cost = &a["cost"];
            p.fact(
                "画面间隔 P99",
                &unit(&cost["present_p99_ms"], "ms"),
                "相邻两次战场画面交付之间的墙钟时间，包含等待。",
            );
            p.fact(
                "绘制 P99",
                &unit(&cost["draw_wall_p99_ms"], "ms"),
                "一张画面从开始绘制到交给显示端的耗时。",
            );
            p.fact(
                "模拟帧 P99",
                &unit(&cost["tick_p99_ms"], "ms"),
                "单个模拟帧的执行耗时。",
            );
            p.fact(
                "峰值内存",
                &unit(&cost["resources"]["peak_working_set_mib"], "MiB"),
                "操作系统记录的进程峰值工作集。",
            );
            p.fact(
                "本地显存",
                &unit(&cost["resources"]["peak_gpu_local_mib"], "MiB"),
                "驱动提供的本进程本地显存周期采样峰值。",
            );
            p.body(&format!(
                "剔除开局 {} 帧。共 {} 轮，优先显示失败轮次。预算明细包含每轮的原始测量值。",
                int(&r["warmup"]),
                runs.len()
            ));
        }
        "visual" => {
            thumb(
                p,
                &r["verifiedImage"],
                &format!("{}   /   第 {} 帧", s(&r["map"]), int(&r["frame"])),
            );
            for zone in arr(&r["regions"]) {
                p.fact(
                    &diagnostics::zone_name(zone),
                    &format!(
                        "{}  {}",
                        zone["observed"],
                        if zone["ok"] == true { "✓" } else { "×" }
                    ),
                    &diagnostics::range(zone),
                );
            }
        }
        "network" => {
            p.fact(
                "同步帧数",
                &int(&r["frames"]).to_string(),
                "从第 0 帧开始，包含双方完成退出时的附加帧。",
            );
            p.fact(
                "随机调用",
                &int(&r["draws"]).to_string(),
                "脚本记录的随机调用总数，顺序摘要逐帧核对。",
            );
            p.fact(
                "事件",
                &int(&r["events"]).to_string(),
                "脚本处理的事件数和顺序均需一致。",
            );
            p.body("本机固定双端回环测试，无法代表公网延迟和跨设备连接表现。");
        }
        "outcome" => {
            p.body(&format!(
                "期望 {}，实际 {}。第 {} 帧结束。",
                diagnostics::outcome(&r["expected"]),
                diagnostics::outcome(&r["report"]["result"]),
                int(&r["report"]["frames"])
            ));
            if r["timing"].is_object() {
                p.fact(
                    "结算范围",
                    &format!(
                        "{} 至 {} 帧",
                        int(&r["timing"]["min"]),
                        int(&r["timing"]["max"])
                    ),
                    "结算帧包括胜负判定后的退场时间，过早或过晚结束都将标为失败。",
                );
            }
        }
        "navigation" => {
            for c in arr(&r["cases"]).iter().take(10) {
                p.fact(
                    s(&c["check"]["kind"]),
                    &format!("{} 帧", int(&c["frames"])),
                    or(&c["error"], "查看明细可获取指令记录。"),
                );
            }
        }
        _ => p.body(&compact(
            &serde_json::to_string_pretty(r).unwrap_or_default(),
            530,
        )),
    }
    if row["state"] == "failed" {
        p.body(&diagnostics::reason(row));
    }
}
