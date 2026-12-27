//! Read-only, resumable projections. Every public field comes from an explicit
//! allowlist. Never return actor digests, leases, recipe keys or draft source.
use super::*;

struct Item {
    id: String,
    state: &'static str,
    reason: String,
}

pub(super) struct Row {
    pub id: String,
    pub ids: Vec<String>,
    pub can_start: bool,
    pub reason: String,
    state: &'static str,
    blocked_by: Vec<String>,
    items: Vec<Item>,
}

fn assess(
    plan: &Plan,
    r: &Requirement,
    index: &contracts::Inputs,
    audit: &evidence::Audit,
) -> (&'static str, String) {
    if plan.active.as_ref().is_some_and(|b| b.ids.contains(&r.id)) {
        return ("active", "正在协作组中处理".into());
    }
    if let Some(problem) = index.missing(r) {
        return ("uncovered", problem);
    }
    let Some(proof) = plan.proofs.get(&r.id) else {
        return ("ready", "尚无已实施的任务".into());
    };
    if let Some(reason) = audit.dirty.get(&r.id) {
        return ("stale", reason.clone());
    }
    let Some(original) = audit.archives.get(&proof.goal) else {
        return ("stale", "缺少原始实施证据".into());
    };
    if let Some(missing) = original.missing(r) {
        return ("uncovered", missing);
    }
    let Some(current) = &audit.current else {
        return (
            "retained",
            audit
                .issue
                .clone()
                .unwrap_or_else(|| "实施证据仍有效，当前工程尚待复测".into()),
        );
    };
    if let Some(missing) = current.missing(r) {
        return ("uncovered", missing);
    }
    ("passed", "实施已独立复核，当前工程的指定用例已通过".into())
}

pub(super) fn checklist(
    plan: &Plan,
    index: &contracts::Inputs,
    audit: &evidence::Audit,
) -> Result<Vec<Row>> {
    let mut finished = Ids::new();
    let ordered = plan.ordered_ids()?;
    let mut rows = vec![];
    for (group, deps) in plan.schedule()? {
        let blocked_by = deps.difference(&finished).cloned().collect::<Vec<_>>();
        let mut items = vec![];
        let mut ids = vec![];
        for id in &ordered {
            let r = plan.get(id)?;
            if r.group != group {
                continue;
            }
            let (mut state, mut reason) = assess(plan, r, index, audit);
            if !matches!(state, "passed" | "retained") {
                ids.push(id.clone());
                if !blocked_by.is_empty() && state == "ready" {
                    state = "blocked";
                    reason = format!("等待 {}", blocked_by.join("、"));
                }
            }
            items.push(Item {
                id: id.clone(),
                state,
                reason,
            });
        }
        let has = |state: &str| items.iter().any(|it| it.state == state);
        let state = if has("active") {
            "active"
        } else if !blocked_by.is_empty() {
            "blocked"
        } else if ids.is_empty() {
            finished.insert(group.clone());
            if has("retained") {
                "retained"
            } else {
                "passed"
            }
        } else if has("uncovered") {
            "uncovered"
        } else if has("stale") {
            "stale"
        } else {
            "ready"
        };
        // A new test file may be part of the very same batch. A requirement
        // with no named case, however, cannot be waived by a successful review.
        let targets = items
            .iter()
            .filter_map(|it| plan.get(&it.id).ok())
            .map(|r| r.target.as_str())
            .collect::<BTreeSet<_>>();
        let mut gap = None;
        for it in &items {
            if it.state != "uncovered" {
                continue;
            }
            let r = plan.get(&it.id)?;
            let creates_case = plan.proofs.get(&it.id).is_none()
                && (r.scenario.is_some() || r.acceptance.is_some())
                && r.files().iter().chain(&r.watch).all(|k| {
                    index.graph.definitions.contains_key(k) || targets.contains(k.as_str())
                });
            if !creates_case {
                gap = Some(it.reason.clone());
                break;
            }
        }
        let can_start = plan.active.is_none()
            && plan.pending.is_none()
            && !ids.is_empty()
            && blocked_by.is_empty()
            && gap.is_none();
        let reason = if !blocked_by.is_empty() {
            format!("等待 {}", blocked_by.join("、"))
        } else if let Some(problem) = gap {
            problem
        } else if state == "retained" {
            "等待当前工程的完整复测".into()
        } else if state == "passed" {
            "整组已验证".into()
        } else if state == "active" {
            "继续已创建的协作组".into()
        } else if !can_start {
            "等待当前协作或复测结束".into()
        } else {
            format!("可启动 {} 项任务", ids.len())
        };
        rows.push(Row {
            id: group,
            ids,
            can_start,
            reason,
            state,
            blocked_by,
            items,
        });
    }
    Ok(rows)
}

fn action(r: &Requirement, method: &str, reason: &str) -> Value {
    json!({"method":method,"group":r.group,"goal":null,"job":null,"requirement":r.id,
        "scenario":r.scenario,"acceptance":r.acceptance,"reason":reason})
}

fn active(s: &Service, plan: &Plan, b: &Batch, revision: &str) -> Result<Value> {
    let dir = storage::directory(&s.ws)?;
    if launch::pending(&dir, plan)? {
        let intent = b.launch.as_ref().context("missing start intent")?;
        let stale = intent.base != revision;
        let (method, reason) = if !intent.intact(&dir, plan)? {
            (
                "roadmap.abandon",
                "暂存目标校验失败，请用 withdraw=true、goalVersion=0 撤回未发布的批次",
            )
        } else if stale {
            (
                "roadmap.abandon",
                "工程已变化，请用 withdraw=true、goalVersion=0 撤回未发布的批次",
            )
        } else {
            (
                "roadmap.start",
                "目标尚未发布，由原协调者重送相同参数；若需更改，先用 withdraw=true、goalVersion=0 撤回",
            )
        };
        let mut next = action(plan.get(&b.ids[0])?, method, reason);
        next["goal"] = json!(b.goal);
        next["goalVersion"] = json!(0);
        next["phase"] = json!("starting");
        next["stale"] = json!(stale);
        next["requirements"] = json!(b.ids);
        if method == "roadmap.abandon" {
            next["withdraw"] = json!(true);
        }
        return Ok(next);
    }
    let g = storage::read(&dir, &s.ws.name, &b.goal)?;
    launch::verify_link(plan, b, &g)?;
    let c = board::context(&s.ws, &g)?;
    let method = match g.phase {
        _ if g.withdrawn() => "roadmap.abandon",
        Phase::Applying | Phase::Reverting => "director.recover",
        Phase::RolledBack => "roadmap.abandon",
        Phase::Testing if c["stale"] == true && !verify::finished(s, &g)? => "director.poll",
        _ if c["stale"] == true => "roadmap.abandon",
        Phase::Applied => "roadmap.record",
        _ => field(&c, "next")?,
    };
    let tasks = c["tasks"].as_array().context("no tasks in active goal")?;
    ensure!(tasks.len() == b.ids.len(), "active task count changed");
    let i = tasks
        .iter()
        .position(|t| match method {
            "director.claim" => {
                matches!(t["state"].as_str(), Some("ready" | "expired" | "reserved"))
            }
            "director.submit" => t["state"] == "claimed",
            _ => t["state"] != "submitted",
        })
        .unwrap_or(0);
    let r = plan.get(&b.ids[i])?;
    let reason = match method {
        "roadmap.abandon" if g.withdrawn() => "目标已撤回，继续完成计划解绑",
        "roadmap.abandon" => "工程已变化或目标已回滚，核对差异后解除关联",
        "roadmap.record" => "确认已落盘的候选与复核证据，登记本组结果",
        "director.recover" => "先核对中断的工程事务",
        "director.reopen" => "读取 director.context 中的失败诊断，修复后重测",
        "director.review" => "指定复核者逐项核对标准和实测证据",
        _ => "接续当前协作目标，先核对 director.context 的版本与任务租约",
    };
    let mut next = action(r, method, reason);
    next["goal"] = json!(b.goal);
    if g.withdrawn() {
        next["withdraw"] = json!(true);
    }
    for (from, to) in [
        ("version", "goalVersion"),
        ("job", "job"),
        ("candidate", "candidate"),
        ("evidence", "evidence"),
        ("state", "phase"),
        ("stale", "stale"),
    ] {
        next[to] = c[from].clone();
    }
    next["task"] = tasks[i]["id"].clone();
    next["serial"] = tasks[i]["serial"].clone();
    next["owner"] = tasks[i]["owner"].clone();
    next["tasks"] = json!(
        tasks
            .iter()
            .zip(&b.ids)
            .map(
                |(task, id)| json!({"requirement":id,"task":task["id"],"state":task["state"],
            "serial":task["serial"],"owner":task["owner"]})
            )
            .collect::<Vec<_>>()
    );
    Ok(next)
}

// An interrupted apply/rollback can leave an unreadable project or index.
// Give the coordinator the exact recovery target, never an estimated audit,
// a new write or an instruction to detach a partially applied transaction.
pub(super) fn interrupted(s: &Service, plan: &Plan, problem: anyhow::Error) -> Result<Value> {
    let Some(batch) = &plan.active else {
        return Err(problem);
    };
    let mut next = active(s, plan, batch, "")?;
    if next["method"] != "director.recover" {
        return Err(problem);
    }
    next["version"] = json!(plan.version);
    next["base"] = Value::Null;
    let brief = format!(
        "{} · 计划 {} v{}\n工程暂不可读，核对目标 {} v{} 的中断事务。先用 director.recover，无法安全恢复时检查 project.history。",
        plan.title, plan.id, plan.version, batch.goal, next["goalVersion"]
    );
    Ok(
        json!({"id":plan.id,"version":plan.version,"title":plan.title,"revision":null,
        "summary":null,"next":next,"brief":brief}),
    )
}

fn recommend(
    s: &Service,
    plan: &Plan,
    rows: &[Row],
    audit: &evidence::Audit,
    revision: &str,
) -> Result<Value> {
    if let Some(b) = &plan.active {
        return active(s, plan, b, revision);
    }
    if let Some(pending) = &plan.pending {
        let id = &pending.run.id;
        let stat = jobs::run(s, "status", &json!({"id":id}))?;
        let done = matches!(
            stat["state"].as_str(),
            Some("passed" | "failed" | "cancelled" | "interrupted" | "corrupt")
        );
        let mut next = action(
            &plan.requirements[0],
            if done {
                "roadmap.collect"
            } else {
                "job.status"
            },
            if done {
                "核对复测结果"
            } else {
                "等待隔离验证结束"
            },
        );
        next["job"] = json!(id);
        next["state"] = stat["state"].clone();
        return Ok(next);
    }
    if let Some(row) = rows.iter().find(|r| r.can_start) {
        let first = plan.get(&row.ids[0])?;
        if row.ids.iter().all(|id| audit.equivalent.contains(id))
            && reaffirm::eligible(plan, audit, first)
        {
            if let Some(latest) = reaffirm::fresh(plan, audit, first) {
                let mut next = action(
                    first,
                    "roadmap.reaffirm",
                    "对象和原验收条件未变，由复核者核对新的完整测试结果",
                );
                next["goal"] = json!(plan.proofs[&first.id].goal);
                next["job"] = json!(latest.job);
                next["evidence"] = json!(latest.evidence);
                next["reviewer"] = json!(plan.reviewer);
                return Ok(next);
            }
            return Ok(action(
                first,
                "roadmap.retest",
                "依赖有变化，先复测再核对原有实现",
            ));
        }
        let mut next = action(first, "roadmap.start", &row.reason);
        next["requirements"] = json!(row.ids);
        next["unchanged"] = json!(
            row.ids
                .iter()
                .filter(|id| audit.equivalent.contains(*id))
                .collect::<Vec<_>>()
        );
        return Ok(next);
    }
    let all = || rows.iter().flat_map(|r| r.items.iter());
    if let Some(item) = all().find(|it| it.state == "uncovered") {
        return Ok(action(plan.get(&item.id)?, "roadmap.revise", &item.reason));
    }
    if let Some(item) = all().find(|it| it.state == "retained") {
        return Ok(action(plan.get(&item.id)?, "roadmap.retest", &item.reason));
    }
    if let Some(item) = all().find(|it| it.state != "passed") {
        return Ok(action(plan.get(&item.id)?, "roadmap.status", &item.reason));
    }
    Ok(
        json!({"method":"complete","group":null,"goal":null,"job":null,"requirement":null,
        "scenario":null,"acceptance":null,"reason":"当前版本的全部要求已验证"}),
    )
}

fn brief(plan: &Plan, revision: &str, summary: &Value, reqs: &[Value], next: &Value) -> String {
    let mut lines = vec![
        format!("{} · 计划 {} v{}", plan.title, plan.id, plan.version),
        format!("工程 {} · {revision}", plan.project),
        format!(
            "通过 {}/{} · 已实施待复测 {} · 失效 {} · 缺验收 {}",
            summary["passed"],
            summary["total"],
            summary["retained"],
            summary["stale"],
            summary["uncovered"]
        ),
    ];
    if let Some(id) = next["goal"].as_str() {
        if let Some(version) = next["goalVersion"].as_u64() {
            lines.push(format!("继续目标 {id} · v{version}"));
        } else {
            lines.push(format!("核对原目标 {id}"));
        }
    }
    if let Some(job) = next["job"].as_str() {
        lines.push(format!("验证任务 {job}"));
    }
    lines.push(format!(
        "下一步 {} · {} · {}",
        next["method"].as_str().unwrap_or_default(),
        next["requirement"].as_str().unwrap_or("项目"),
        next["reason"].as_str().unwrap_or_default()
    ));
    for r in reqs.iter().filter(|r| r["state"] != "passed").take(6) {
        let reason = r["reason"]
            .as_str()
            .unwrap_or_default()
            .chars()
            .take(92)
            .collect::<String>();
        lines.push(format!(
            "{} {} · {} · {reason}",
            r["id"].as_str().unwrap_or_default(),
            r["title"].as_str().unwrap_or_default(),
            r["scenario"]
                .as_str()
                .or_else(|| r["acceptance"].as_str())
                .unwrap_or("未绑定")
        ));
    }
    lines.join("\n")
}

pub(super) fn status(
    s: &Service,
    plan: &Plan,
    img: &Image,
    index: &contracts::Inputs,
) -> Result<Value> {
    let audit = evidence::audit(s, plan, img, index)?;
    let rows = checklist(plan, index, &audit)?;
    let rev = img.revision();
    let mut next = recommend(s, plan, &rows, &audit, &rev)?;
    next["base"] = json!(rev);
    next["version"] = json!(plan.version);
    let mut reqs = vec![];
    let mut groups = vec![];
    let mut summary = json!({"total":plan.requirements.len(),"passed":0,"ready":0,"uncovered":0,
        "active":0,"blocked":0,"stale":0,"retained":0});
    for row in &rows {
        let group = plan
            .groups
            .iter()
            .find(|g| g.id == row.id)
            .context("unknown group")?;
        let last = plan.events.iter().rev().find(|e| e["group"] == row.id);
        let active = row.state == "active";
        let method = if active || next["group"] == row.id {
            field(&next, "method")?
        } else if row.can_start {
            "roadmap.start"
        } else {
            match row.state {
                "passed" => "complete",
                "retained" => "roadmap.retest",
                "uncovered" => "roadmap.revise",
                _ => "wait",
            }
        };
        groups.push(json!({"id":row.id,"title":group.title,"milestone":group.milestone,
            "after":group.after,"blockedBy":row.blocked_by,"state":row.state,"next":method,
            "reason":row.reason,"remaining":row.ids,"canStart":row.can_start,
            "goal":last.and_then(|entry|entry["goal"].as_str()),
            "job":if active {next["job"].as_str()}else{last.and_then(|entry|entry["job"].as_str())}}));
        for it in &row.items {
            let r = plan.get(&it.id)?;
            summary[it.state] = json!(summary[it.state].as_u64().unwrap_or_default() + 1);
            let mut data = serde_json::to_value(r)?;
            data["state"] = json!(it.state);
            data["reason"] = json!(it.reason);
            data["targets"] = json!([r.target]);
            data["milestone"] = json!(group.milestone);
            data["evidence"] = match plan.proofs.get(&r.id) {
                Some(proof) => json!({"goal":proof.goal,"task":proof.task,"job":proof.job,
                    "revision":proof.revision,"id":proof.evidence,
                    "renewed":proof.renewed.as_ref().map(|v|v.public()),
                    "quality":audit.archives.get(&proof.goal).and_then(|v|v.quality.as_ref()),
                    "verifiedBy":audit.current.as_ref().filter(|_|it.state=="passed").map(|v|&v.job)}),
                None => Value::Null,
            };
            reqs.push(data);
        }
    }
    let handoff = brief(plan, &rev, &summary, &reqs, &next);
    let latest = audit.current.as_ref().map(|c| {
        json!({"job":c.job,"evidence":c.evidence,
        "quality":c.quality,"completeQuality":c.complete,"revision":c.revision})
    });
    let out = json!({"project":plan.project,"id":plan.id,"title":plan.title,"version":plan.version,
        "updated":plan.updated,"goal":plan.goal,"revision":rev,"initial":plan.initial,
        "coordinator":plan.coordinator,"reviewer":plan.reviewer,"milestones":plan.milestones,
        "groups":groups,"requirements":reqs,"summary":summary,"next":next,"brief":handoff,
        "verified":latest,"verificationIssue":audit.issue,"complete":summary["passed"]==summary["total"],
        "history":&plan.events[plan.events.len().saturating_sub(16)..]});
    Ok(out)
}

// Read and validate the small plan files once, without checking job receipts,
// launching workers, or hashing the installation. Do not retain all full
// documents in memory. The caller decides which projects need a live audit.
fn inventory(ws: &Workspace) -> Result<Vec<Value>> {
    let mut items = vec![];
    for id in repository::ids(ws)? {
        let row = match repository::load(ws, &id) {
            Ok(plan) => {
                json!({"id":id,"title":plan.title,"version":plan.version,"updated":plan.updated})
            }
            Err(e) => json!({"id":id,"title":"计划暂不可读","version":0,"updated":0,
                "state":"error","diagnostic":short(&format!("{e:#}"))}),
        };
        items.push(row);
    }
    items.sort_by_key(|item| std::cmp::Reverse(item["updated"].as_u64().unwrap_or_default()));
    Ok(items)
}

pub(in super::super) fn desktop(s: &Service, selected: Option<&str>) -> Result<Value> {
    let mut items = inventory(&s.ws)?;
    let total = items.len();
    items.truncate(32);
    // Recheck the selected plan, including its complete evidence chain.
    // A title in the sidebar by itself never asserts that a plan passed.
    let mut valid = items.iter().filter(|row| row["state"] != "error");
    let chosen = valid
        .clone()
        .find(|row| row["id"].as_str() == selected)
        .or_else(|| valid.next());
    let plan = chosen
        .map(|row| run(s, "status", &json!({"id":row["id"]})))
        .transpose()?;
    let mut out = json!({"items":items,"total":total});
    if let Some(status) = plan {
        out["plan"] = status;
    }
    Ok(out)
}

pub(super) fn list(s: &Service, p: &Value) -> Result<Value> {
    let limit = number(p, "limit", 1, 128, 32)? as usize;
    let entries = inventory(&s.ws)?;
    let total = entries.len();
    if total == 0 {
        return Ok(json!({"items":[],"total":0}));
    }
    let img = Image::read(&s.ws)?;
    let index = contracts::Inputs::new(&img)?;
    let mut items = vec![];
    for entry in entries.into_iter().take(limit) {
        let id = field(&entry, "id")?;
        let read = repository::load(&s.ws, id).and_then(|plan| status(s, &plan, &img, &index));
        items.push(match read {
            Ok(row)=>json!({"id":id,"title":row["title"],"version":row["version"],"updated":row["updated"],
                "summary":row["summary"],"next":row["next"],"complete":row["complete"]}),
            Err(e)=>json!({"id":id,"title":"计划暂不可读","state":"error","complete":false,
                "summary":{},"diagnostic":short(&format!("{e:#}"))}),
        });
    }
    Ok(json!({"total":total,"items":items,"revision":img.revision()}))
}
