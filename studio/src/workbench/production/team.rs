use super::*;

fn phase(row: &Value) -> &str {
    match s(&row["state"]) {
        "work" => "分工中",
        "conflict" => "冲突",
        "combined" => "待验证",
        "testing" => "验证中",
        "failed" => "需修复",
        "review" => "待复核",
        "rejected" => "未获批准",
        "approved" => "已批准",
        "applying" => "写入中",
        "applied" => "已写入",
        "reverting" => "撤销中",
        "rolled_back" => "已恢复",
        "ready" => "可领取",
        "submitted" => "已提交",
        "reserved" => "已指派",
        "expired" => "占用到期",
        "claimed" => "进行中",
        "blocked" => "等待依赖",
        "corrupt" => "记录损坏",
        other => other,
    }
}
fn instruction(r: &Value) -> &str {
    match s(&r["next"]) {
        "director.combine" => "合并候选改动",
        "director.claim" => "分配可领取的任务",
        "director.submit" => "提交实现",
        "director.test" => "启动联合检查",
        "director.poll" => "读取验证结果",
        "director.reopen" => "修复并重新验证",
        "director.review" => "独立复核",
        "director.apply" => "确认候选后写入",
        "complete" => "本轮完成",
        "closed" => "本轮已关闭，工程已恢复",
        "project.index" => "核对工程当前版本",
        "director.create" => "补充验收条件后重新分工",
        "director.recover" => "核对写入记录",
        _ => or(&r["next"], "查看进展"),
    }
}

fn target(row: &Value) -> String {
    let v = s(&row["target"]);
    if let Some(key) = v.strip_prefix("assetBuild/") {
        format!("素材组 {}", short(key))
    } else if let Some((_, control)) = v.split_once("/@layout/") {
        format!("控件 {control}")
    } else if let Some(map) = v.strip_prefix("Maps/") {
        map.to_owned()
    } else {
        compact(v, 32)
    }
}

fn task_title(row: &Value) -> String {
    let title = s(&row["title"]);
    let main = title.split_once(" · ").map_or(title, |t| t.0);
    compact(main, 54)
}

impl Desk {
    pub(in super::super) fn team_page(&self, p: &mut Page) {
        let list = &self.data()["team"];
        let goal = &self.info;
        p.heading(
            "AI 协作",
            "PRODUCTION   /   04",
            &format!(
                "{} 个开发目标    /    分工、验证、复核与交接",
                int(&list["total"])
            ),
        );
        if !goal["tasks"].is_array() {
            p.list(
                "本机开发目标",
                "本工程暂无协作记录",
                "在开发服务中通过 director.create 规划目标，工坊会显示进度和关键决策。",
            );
            for g in arr(&list["goals"]) {
                let key = s(&g["id"]);
                let summary = format!(
                    "{}   ·   已提交 {} / {}   ·   {}",
                    s(&g["coordinator"]),
                    int(&g["done"]),
                    int(&g["total"]),
                    if g["stale"] == true {
                        "工程已变化"
                    } else {
                        instruction(g)
                    }
                );
                p.row(
                    self,
                    &format!("goal/{key}"),
                    &compact(s(&g["goal"]), 88),
                    &summary,
                    phase(g),
                    "tree",
                    &format!("{}\n{}\n{key}", s(&g["goal"]), summary),
                );
                if int(&g["total"]) > 0
                    && let Some(row) = p.rows.last_mut()
                {
                    row.progress = (100 * int(&g["done"]) / int(&g["total"])).min(100) as i32;
                }
            }
            if self.diagnostic(p, "team") {
                return;
            }
            p.panel(
                "接力开发",
                "DIRECTOR",
                "跨会话接手",
                "选择目标，查看任务依赖和下一步操作。",
            );
            p.body("工坊展示项目的本地协作记录。AI 通过开发服务领取、交接和提交任务。验证后，由独立角色逐项复核。交接简报不提供任务令牌或身份密钥。");
            p.action(
                "prod/agents",
                "接入说明",
                "help",
                "查看如何分工、交叉检查和恢复中断的任务。",
            );
            p.action(
                "section/handoff",
                "开发记录",
                "file",
                "查看之前的手工记录与决策。",
            );
            return;
        }
        p.button(
            "prod/reset",
            "目标列表",
            "list",
            "回到协作目标列表。",
            false,
        );
        p.button(
            "prod/context",
            "更新状态",
            "refresh",
            "只刷新当前目标，不会改变占用、审批或其他成员的工作。",
            false,
        );
        p.button(
            "prod/brief",
            "交接简报",
            "copy",
            "生成可复制给下一次对话的简报。需要复制时使用弹窗中的复制按钮。",
            true,
        );
        let prev = arr(&list["goals"]).iter().find(|v| v["id"] == goal["id"]);
        let stale = prev.is_some_and(|a| {
            a["version"] != goal["version"]
                || a["revision"] != goal["revision"]
                || a["next"] != goal["next"]
        });
        p.list(
            &format!("{}    /    {} 项已提交", phase(goal), int(&goal["done"])),
            "暂无任务",
            "领取任务需要在开发服务中使用对应的身份。",
        );
        for (i, row) in arr(&goal["tasks"]).iter().enumerate() {
            let owner = row["owner"]
                .as_str()
                .or_else(|| row["to"].as_str())
                .unwrap_or("待分配");
            let deps = arr(&row["after"])
                .iter()
                .map(s)
                .collect::<Vec<_>>()
                .join(" + ");
            let summary = if deps.is_empty() {
                format!("{owner}   ·   {}", target(row))
            } else {
                format!("{owner}   ·   依赖 {deps}")
            };
            p.row(
                self,
                &format!("line/{i}"),
                &task_title(row),
                &summary,
                phase(row),
                if row["candidate"].is_string() {
                    "check"
                } else {
                    "branch"
                },
                s(&row["target"]),
            );
        }
        for (idx, g) in arr(&goal["gates"]).iter().enumerate() {
            let title = match s(&g["id"]) {
                "combine" => "合并并检查冲突",
                "test" => "联合验证",
                "review" => "独立复核",
                _ => "受控写入",
            };
            let status = if goal["state"] == "rolled_back" && g["id"] == "apply" {
                "已撤销"
            } else if g["done"] == true {
                "已完成"
            } else if g["ready"] == true {
                "可执行"
            } else {
                "等待前序"
            };
            p.row(
                self,
                &format!("gate/{idx}"),
                title,
                s(&g["method"]),
                status,
                "shield",
                "选择查看进入条件、验证步骤或复核结论。",
            );
        }
        if let Some(row) = self
            .selected
            .strip_prefix("line/")
            .and_then(|t| t.parse::<usize>().ok())
            .and_then(|i| arr(&goal["tasks"]).get(i))
        {
            p.panel("任务详情", s(&row["id"]), &task_title(row), phase(row));
            p.fact("目标", &target(row), s(&row["target"]));
            p.fact(
                "成员",
                row["owner"]
                    .as_str()
                    .or_else(|| row["to"].as_str())
                    .unwrap_or("待分配"),
                "任务由领取者认领，可在本地服务中移交。",
            );
            p.fact(
                "前置任务",
                &arr(&row["after"]).len().to_string(),
                &arr(&row["after"])
                    .iter()
                    .map(s)
                    .collect::<Vec<_>>()
                    .join(" / "),
            );
            p.fact(
                "任务版本",
                &int(&row["serial"]).to_string(),
                "每个任务独立更新，提交时核对版本以免覆盖其他成员的修改。",
            );
            if row["candidate"].is_string() {
                p.fact(
                    "候选版本",
                    &abbreviated(&row["candidate"]),
                    s(&row["candidate"]),
                );
            }
            p.body(or(
                &row["next"],
                or(&row["checkpoint"], "没有尚待接手的留言。"),
            ));
            p.action(
                "prod/summary",
                "返回目标概况",
                "tree",
                "查看整个目标、失败原因与复核进度。",
            );
        } else if let Some(g) = self
            .selected
            .strip_prefix("gate/")
            .and_then(|v| v.parse::<usize>().ok())
            .and_then(|i| arr(&goal["gates"]).get(i))
        {
            p.panel(
                "联合检查",
                s(&g["id"]),
                s(&g["method"]),
                if g["done"] == true {
                    "已完成"
                } else if g["ready"] == true {
                    "可以执行"
                } else {
                    "等待前置步骤"
                },
            );
            p.fact(
                "依赖条件",
                &arr(&g["after"])
                    .iter()
                    .map(s)
                    .collect::<Vec<_>>()
                    .join(" + "),
                "所有前置操作必须在同一版本完成。",
            );
            if g["id"] == "review" {
                p.fact(
                    "复核人",
                    s(&goal["reviewer"]),
                    "复核人不能兼任协调者或任务实现者。",
                );
                p.fact(
                    "验收条件",
                    &arr(&goal["criteria"]).len().to_string(),
                    "审批需要逐项关联验证证据。",
                );
                p.body(or(&goal["review"]["reason"], "尚未收到复核意见。"));
            } else if g["id"] == "test" {
                p.body(
                    &arr(&g["steps"])
                        .iter()
                        .map(s)
                        .collect::<Vec<_>>()
                        .join("\n"),
                );
            } else {
                p.fact(
                    "当前版本",
                    &abbreviated(&goal["revision"]),
                    s(&goal["revision"]),
                );
                p.fact(
                    "候选版本",
                    &abbreviated(&goal["candidate"]),
                    s(&goal["candidate"]),
                );
                p.body(if goal["stale"] == true {
                    "工程内容已变化，需要重新核对基础版本。"
                } else {
                    "确认写入和回滚都要通过身份与版本检查。"
                });
            }
            p.action(
                "prod/summary",
                "返回目标概况",
                "tree",
                "查看下一步与协作进度。",
            );
        } else {
            p.panel(
                "目标概况",
                &format!(
                    "V{}   /   {}",
                    int(&goal["version"]),
                    abbreviated(&goal["id"])
                ),
                &compact(s(&goal["goal"]), 64),
                if stale {
                    "已有新进展，请更新状态"
                } else if goal["stale"] == true {
                    "工程已变化"
                } else {
                    instruction(goal)
                },
            );
            p.fact(
                "协调",
                s(&goal["coordinator"]),
                "可以起草和分配任务，独立复核通过后才能写入。",
            );
            p.fact("复核", s(&goal["reviewer"]), "需要独立身份与逐项证据。");
            p.fact(
                "判定条件",
                &format!("{} 条", arr(&goal["criteria"]).len()),
                "查看明细可检查每条验收条件。",
            );
            p.fact(
                "保留决策",
                &format!("{} 条", arr(&goal["decisions"]).len()),
                "已记录的协作决策会随目标保留。",
            );
            if let Some(issue) = arr(&goal["issues"]).first() {
                let mark = issue["frame"]
                    .as_u64()
                    .map(|n| format!("  第 {n} 帧"))
                    .unwrap_or_default();
                p.body(&format!(
                    "最近记录{mark}\n{}\n{}",
                    s(&issue["scenario"]),
                    s(&issue["message"])
                ));
            } else {
                p.body(&compact(s(&goal["goal"]), 480));
            }
        }
        if let Some(job) = goal["job"].as_str() {
            p.action(
                &format!("job/{job}"),
                "查看验证任务",
                "list",
                "检查联合验证各步骤的结果。",
            );
        }
        p.action(
            "json/production",
            "协作明细",
            "code",
            "查看目标、版本、判定依据与提交历史。",
        );
    }
}
