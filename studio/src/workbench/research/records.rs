use super::*;

fn stage(r: &Value) -> &'static str {
    if r["next"] == "expired" {
        return "已超时";
    }
    if r["phase"] == "stopped" {
        return match reason(r) {
            "cancelled" => "已取消",
            "timeout" => "已超时",
            "repeated" => "同错停止",
            "exhausted" => "次数用尽",
            "clean" => "未复现",
            "conflict" => "存在冲突",
            "inconclusive" => "证据不足",
            "dependency" => "缺少依赖",
            _ => "已停止",
        };
    }
    if r["next"] == "stale" && r["phase"] != "rolled_back" && r["phase"] != "rejected" {
        return "版本变更";
    }
    match s(&r["phase"]) {
        "reproducing" => "复现中",
        "confirming" => "确认复现",
        "waiting" if r["executor"].is_null() => "待分配",
        "waiting" => "等候方案",
        "testing" => "验证中",
        "review" => "待复核",
        "approved" => "待写入",
        "applied" => "已写入",
        "applying" => "写入中",
        "rolled_back" => "已撤销",
        "reverting" => "撤销中",
        "rejected" => "未批准",
        "corrupt" => "记录损坏",
        _ => "已停止",
    }
}
fn reason(r: &Value) -> &str {
    s(&r["reason"]).split(':').next().unwrap_or("")
}

fn advice(r: &Value) -> &str {
    if r["next"] == "expired" {
        return "等待方案期间已超时，原工程保持不变。";
    }
    if r["phase"] == "stopped" {
        return match reason(r) {
            "clean" => "原用例已通过。请确认触发条件和故障版本。",
            "repeated" => {
                "两个不同方案出现同一故障，已停止重试。请对照首次与末次记录，改用其他思路。"
            }
            "exhausted" => "尝试次数已用尽。请先检查最后一个失败步骤。",
            "timeout" => "已达到时间上限。保留已完成步骤，未写入工程。",
            "dependency" => "请检查游戏数据、素材和程序路径，再重新验证。",
            "conflict" => "工程版本或验收范围已变动。请核对差异后重新建立任务。",
            "cancelled" => s(&r["reason"])
                .strip_prefix("cancelled: ")
                .unwrap_or("协调者已取消任务。"),
            "inconclusive" => "两次运行或缩减后的结果不一致，暂不接受补丁。",
            "transient" => "工作进程多次中断，请检查任务日志。",
            _ => s(&r["reason"]),
        };
    }
    match stage(r) {
        "版本变更" => "当前工程与验证版本不同。请核对差异，避免覆盖其他修改。",
        "待分配" => "故障已复现。请在开发服务里指定实施者。",
        "等候方案" if r["attempt"] != 0 => "前一方案未通过。请针对失败原因提出不同方案。",
        "等候方案" => "两个独立进程都复现了故障，等待实施者提交限定范围内的补丁。",
        "待复核" => "测试通过。请独立复核每条验收要求、改动范围和验证记录。",
        "待写入" => "复核通过，等待协调者确认写入。",
        "已写入" => "补丁已写入本地工程，仍可在开发服务中核对版本后撤销。",
        "已撤销" => "已还原到修复前的工程版本。",
        "未批准" => or(&r["review"]["reason"], "本次补丁未获批准。"),
        _ => s(&r["reason"]),
    }
}

fn receipt_label(j: &Value) -> String {
    let prefix = match s(&j["stage"]) {
        "reproducing" => "首次".to_owned(),
        "confirming" => "复查".to_owned(),
        _ => format!("方案 {}", int(&j["index"])),
    };
    let outcome = match s(&j["outcome"]) {
        "content" if j["stage"] == "testing" => "失败",
        "content" => "复现",
        "passed" => "通过",
        "running" => "执行中",
        "pending" => "排队中",
        "dependency" => "缺少依赖",
        "timeout" => "超时",
        "conflict" => "冲突",
        "cancelled" => "取消",
        "transient" => "中断",
        "inconclusive" => "未确认",
        _ => s(&j["outcome"]),
    };
    format!("{prefix} {outcome}")
}

fn policy(r: &Value) -> &'static str {
    match s(&r["mode"]) {
        "novice" => "首次接触",
        "cautious" => "谨慎探索",
        "rush" => "争分夺秒",
        "reference" => "对照路线",
        "guest" => "独立试玩",
        "replay" => "逐步回放",
        _ => "无法读取",
    }
}
fn ending(r: &Value) -> &'static str {
    match s(&r["outcome"]) {
        "won" => "胜利",
        "lost" => "失败",
        "limit" => "到达上限",
        _ => "未结算",
    }
}
fn at(x: &Value) -> String {
    x.as_u64()
        .map(|v| format!("第 {v} 帧"))
        .unwrap_or_else(|| "未观察到".into())
}
fn task(p: &mut Page, r: &Value) {
    if let Some(id) = r.as_str() {
        p.action(
            &format!("job/{id}"),
            "查看执行报告",
            "file",
            "打开关联的后台任务与实测证据。",
        );
    }
}
fn raw(p: &mut Page) {
    p.action(
        "json/research",
        "查看原始记录",
        "file",
        "核对详细数据，长报告可在本机服务按编号读取。",
    );
}
impl Desk {
    pub(super) fn repairs_page(&self, p: &mut Page) {
        p.list(
            "修复记录",
            "暂无故障记录",
            "由开发助手登记可复现的问题、验收标准与允许修改的文件。",
        );
        p.button(
            "refresh",
            "刷新记录",
            "list",
            "读取包括其他开发会话提交的修复和最新执行状态。",
            false,
        );
        for r in arr(&self.lab()["items"]) {
            let title = or(&r["title"], "无法读取的修复");
            p.row(
                self,
                &format!("fix/{}", s(&r["id"])),
                title,
                &format!(
                    "{}    ·    {} / {} 次尝试    ·    {}",
                    or(&r["executor"], "尚未指派"),
                    int(&r["attempt"]),
                    int(&r["attempts"]),
                    time_since(&r["updated"])
                ),
                stage(r),
                "check",
                advice(r),
            );
        }
        let r = &self.info;
        if !self.selected.starts_with("fix/") || r["phase"].is_null() {
            p.panel(
                "故障处理",
                "REPAIR",
                "先定位，再改动",
                "复现、验证与独立复核",
            );
            p.body("选择一项修复查看前后对比。候选方案只在副本中运行。实施者不能改写验收条件或批准自己的补丁，发布与撤销由协调者决定。");
            p.primary(
                "section/jobs",
                "打开后台任务",
                "list",
                "查看复现和测试任务的原始报告。",
            );
            return;
        }
        p.panel("修复详情", "REPAIR", s(&r["title"]), stage(r));
        p.fact(
            "实施者",
            or(&r["executor"], "尚未分配"),
            "只允许提交限定范围内的候选方案。",
        );
        p.fact("独立复核", or(&r["reviewer"], "未指定"), advice(r));
        p.fact(
            "尝试次数",
            &format!("{} / {}", int(&r["attempt"]), int(&r["attempts"])),
            "连续相同的失败会提前停止。",
        );
        let criteria = arr(&r["criteria"])
            .iter()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>()
            .join("\n");
        let proposal = arr(&r["options"])
            .iter()
            .find(|v| v["candidate"] == r["candidate"])
            .map(|v| s(&v["hypothesis"]))
            .unwrap_or("");
        let checks = arr(&r["jobs"])
            .iter()
            .map(receipt_label)
            .collect::<Vec<_>>()
            .join("  →  ");
        p.body(&format!(
            "{}\n{}\n\n验收要求\n{}\n\n{}\n{}",
            advice(r),
            proposal,
            criteria,
            checks,
            arr(&r["allow"])
                .iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join("\n")
        ));
        if let Some(first) = arr(&r["jobs"]).first() {
            p.primary(
                &format!("job/{}", s(&first["id"])),
                "查看初次复现",
                "search",
                "打开原故障的复现实测。",
            );
        }
        if let Some(last) = arr(&r["jobs"]).last().filter(|_| arr(&r["jobs"]).len() > 1) {
            task(p, &last["id"]);
        }
        raw(p);
    }

    pub(super) fn blind_page(&self, p: &mut Page) {
        let map = self.map_choice();
        p.list(
            &format!("试玩记录    ·    {map}"),
            "尚无试玩记录",
            "从上方开始三种策略的试玩，或接入独立玩家。",
        );
        for r in arr(&self.lab()["items"]) {
            let metrics = &r["metrics"];
            p.row(
                self,
                &format!("session/{}", s(&r["id"])),
                &format!("{}    /    {}", policy(r), or(&r["map"], "缺少地图")),
                &format!(
                    "{} 帧    ·    {} 次操作    ·    包 {}",
                    int(&r["frames"]),
                    int(&metrics["attempts"]),
                    abbreviated(&r["package"])
                ),
                if r["corrupt"] == true {
                    "已损坏"
                } else {
                    ending(r)
                },
                "play",
                "打开已结束的匿名录像和采样数据。参考路线和重复回放不计为新玩家。",
            );
        }
        let r = &self.info;
        if !self.selected.starts_with("session/") || r["id"].is_null() {
            p.panel("玩家视角", "BLIND PLAY", "三局独立试玩", map);
            p.fact(
                "决策方式",
                "可见文字与按钮",
                "隐藏命令、目标坐标、敌人位置和验收路线。",
            );
            let settings = &self.index()["blindSurveys"][map];
            let (interval, frames) = if settings.is_object() {
                (
                    settings["interval"].as_u64().unwrap_or(60),
                    settings["frames"].as_u64().unwrap_or(1800),
                )
            } else {
                (50, 1860)
            };
            p.fact(
                "观察间隔",
                &format!("{interval} 帧"),
                &format!("每局上限 {frames} 帧，终局后可查看真实输入与干预点。"),
            );
            if let Some(marker) = settings["markers"][0].as_str() {
                p.fact(
                    "首次达标提示",
                    marker,
                    "只在赛后查找这条提示，不会把目标答案交给试玩者。",
                );
            }
            p.body("新手优先听从提示，谨慎玩家权衡风险，抢时间的玩家优先找快路。\n\n这是界面可理解性测试。是否确实无路，还需核对地图、参考路线和实测结果。");
            p.primary(
                "refresh",
                "读取最新复盘",
                "list",
                "找回其他开发者与独立试玩者在此项目保存的记录。",
            );
            task(
                p,
                &self
                    .jobs()
                    .iter()
                    .find(|j| j["grades"]["blind.run"].is_object())
                    .unwrap_or(&Value::Null)["id"],
            );
            return;
        }
        let metrics = &r["metrics"];
        let stall = &metrics["longestStationarySample"];
        p.panel(
            "试玩详情",
            "PLAYBACK",
            &format!("{}    ·    {}", policy(r), ending(r)),
            s(&r["map"]),
        );
        p.fact(
            "首次提交",
            &at(&metrics["firstCommand"]),
            "按钮事件已到达提交端。游戏规则仍可能拒绝命令。",
        );
        if metrics["firstObjective"].is_number() {
            p.fact(
                "首次达标提示",
                &at(&metrics["firstObjective"]),
                "第一次看见指定标题的采样时刻。",
            );
        }
        p.fact(
            "结局帧",
            &at(&r["frames"]),
            "到达时间上限不能判为失败或通关。",
        );
        p.fact(
            "重复未提交",
            &int(&metrics["repeatedUnsubmitted"]).to_string(),
            "在同一点重复尝试，但没有发送指令。",
        );
        let pause = if stall.is_object() {
            format!(
                "{} 在 {} 停留 {} 帧，可能是主动等待。",
                s(&stall["type"]),
                stall["cell"],
                int(&stall["frames"])
            )
        } else {
            "没有持续两个观察间隔的停留记录。".to_owned()
        };
        let actions = arr(&r["trace"])
            .iter()
            .filter_map(|v| {
                let choice = v["choice"].as_u64()?;
                let caption = arr(&v["screen"]["buttons"])
                    .iter()
                    .find(|b| b["choice"] == choice)?;
                Some(format!("F{}    {}", int(&v["frame"]), s(&caption["text"])))
            })
            .take(12)
            .collect::<Vec<_>>()
            .join("\n");
        p.body(&format!(
            "{}\n\n{}\n\n成品包  {}",
            pause,
            actions,
            abbreviated(&r["package"])
        ));
        p.primary(
            &format!("run/replay/{}", s(&r["id"])),
            "重放并核对",
            "play",
            "使用记录中的原成品包、地图、种子和按钮序号，核对画面文字、友军、指令和结局。",
        );
        raw(p);
    }

    pub(super) fn trace_page(&self, p: &mut Page) {
        let map = self.map_choice();
        p.list(
            &format!("采样与素材    ·    {map}"),
            "还没有可追踪的记录",
            "选择采样帧号，或先在项目中登记图像与模型。",
        );
        for job in self
            .jobs()
            .iter()
            .filter(|j| j["grades"]["provenance.capture"]["latestCapture"].is_number())
            .take(16)
        {
            let grade = &job["grades"]["provenance.capture"];
            let key = format!("shot/{}/{}", s(&job["id"]), int(&grade["latestCapture"]));
            p.row(
                self,
                &key,
                "成品画面采样",
                &format!(
                    "{}    ·    包 {}",
                    time_since(&job["created"]),
                    abbreviated(&grade["package"])
                ),
                if job["revision"] == self.base() {
                    "本版"
                } else {
                    "历史"
                },
                "image",
                "打开校验后的实机画面、渲染时钟与提交记录。",
            );
        }
        for v in arr(&self.lab()["files"]) {
            let file = s(&v["file"]);
            p.row(
                self,
                &format!("file/{file}"),
                file,
                &format!(
                    "{} 处显式引用    ·    {}",
                    int(&v["referenceCount"]),
                    abbreviated(&v["sha256"])
                ),
                if v["registered"] != true {
                    "未登记"
                } else if v["referenceCount"] == 0 {
                    "待绑定"
                } else {
                    "已关联"
                },
                "link",
                "登记和绑定不能证明实际绘制。选择实机采样确认这一帧的提交记录。",
            );
        }
        let r = &self.info;
        if self.selected.starts_with("file/") && r["files"][0].is_object() {
            let file = &r["files"][0];
            p.panel("引用追踪", "ASSET", s(&file["file"]), "当前项目的显式引用");
            p.fact(
                "文件摘要",
                &abbreviated(&file["sha256"]),
                s(&file["sha256"]),
            );
            p.fact(
                "已登记",
                if file["registered"] == true {
                    "是"
                } else {
                    "否"
                },
                "登记后才可随插件交付。",
            );
            p.fact(
                "显式引用",
                &int(&file["referenceCount"]).to_string(),
                "未发现显式引用的文件也可能由脚本动态载入。",
            );
            if let Some(target) = file["references"][0]["target"].as_str() {
                p.body(target);
                p.primary(
                    &format!("object/{target}"),
                    "定位使用者",
                    "link",
                    "在内容索引中检查引用对象与关联用例。",
                );
            } else {
                p.body("没有找到显式使用者。请核对脚本中的动态引用，再决定是否补绑定。");
            }
            raw(p);
        } else if self.selected.starts_with("shot/") && r["clock"].is_object() {
            p.panel(
                "实机采样",
                "CAPTURE",
                &format!("第 {} 帧", int(&r["frame"])),
                &abbreviated(&r["package"]),
            );
            if let Some(file) = r["pictures"][0]["file"].as_str()
                && let Ok(img) = slint::Image::load_from_path(Path::new(file))
            {
                p.ui.image = img;
                p.ui.has_image = true;
                p.ui.image_title = "成品实机画面".into();
            }
            let clock = &r["clock"];
            p.fact(
                "模拟帧",
                &int(&clock["simulationTick"]).to_string(),
                "实际模拟时钟。",
            );
            p.fact(
                "外部进度",
                &int(&clock["externalProgress"]).to_string(),
                "离线试玩累计进度。",
            );
            p.fact(
                "画面对象",
                &int(&r["ownerCount"]).to_string(),
                "采样时的绘制对象数量。",
            );
            let used = arr(&r["assets"]["files"])
                .iter()
                .filter(|v| !arr(&v["submissions"]).is_empty())
                .filter_map(|v| v["file"].as_str())
                .take(12)
                .collect::<Vec<_>>();
            p.body(&if used.is_empty() {
                "本帧未取得可与素材对应的提交记录。".to_owned()
            } else {
                format!("本帧有提交记录\n{}", used.join("\n"))
            });
            raw(p);
            task(p, &r["job"]);
        } else {
            p.panel("运行追踪", "CAPTURE", "检查成品实际画面", map);
            p.body("先检查素材登记和引用，再按帧采集成品。画面中的光束、深度、对象与受光信息可以帮助区分绘制遮挡和内容配置错误。");
            p.primary(
                "refresh",
                "刷新采样与引用",
                "list",
                "读取最近的实机报告与素材。",
            );
            p.action(
                "section/catalog",
                "查询内容索引",
                "search",
                "按对象编号搜索源码引用。",
            );
        }
    }
}
