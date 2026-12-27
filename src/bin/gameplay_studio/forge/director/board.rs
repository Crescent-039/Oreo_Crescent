//! Public projections deliberately omit secrets, lease digests and source
//! payloads. Only director.plan returns full edit data on explicit request.
use super::*;

fn task_state(g: &Goal, t: &Task, at: u64) -> &'static str {
    if t.candidate.is_some() {
        "submitted"
    } else if g.withdrawn() {
        "closed"
    } else if !g.ready(t) {
        "blocked"
    } else if t.expires > at && t.lease_hash.is_some() {
        "claimed"
    } else if t.expires > at && t.reserved.is_some() {
        "reserved"
    } else if t.lease_hash.is_some() {
        "expired"
    } else {
        "ready"
    }
}

fn row(g: &Goal, rev: &str, at: u64) -> Value {
    let phase = g.phase;
    let applied = matches!(phase, Phase::Applied | Phase::Reverting);
    let expected = if applied {
        g.candidate.as_deref().unwrap_or_default()
    } else {
        &g.base
    };
    let stale = expected != rev;
    let done = g.tasks.iter().filter(|t| t.candidate.is_some()).count();
    let next = match phase {
        Phase::Applying | Phase::Reverting => "director.recover",
        Phase::RolledBack => "closed",
        _ if stale => "project.index",
        Phase::Work
            if done == g.tasks.len() && g.test_plan.iter().any(|v| v["blocked"] == true) =>
        {
            "director.create"
        }
        Phase::Work if done == g.tasks.len() => "director.combine",
        Phase::Work
            if g.tasks
                .iter()
                .any(|t| matches!(task_state(g, t, at), "ready" | "expired" | "reserved")) =>
        {
            "director.claim"
        }
        Phase::Work => "director.submit",
        Phase::Combined => "director.test",
        Phase::Testing => "director.poll",
        Phase::Failed | Phase::Rejected | Phase::Conflict => "director.reopen",
        Phase::Review => "director.review",
        Phase::Approved => "director.apply",
        Phase::Applied => "complete",
    };
    let (state, next) = if g.withdrawn() {
        (json!("withdrawn"), "closed")
    } else {
        (json!(phase), next)
    };
    json!({"id":g.id,"goal":g.goal,"state":state,"version":g.version,"updated":g.updated,
        "base":g.base,"revision":rev,"stale":stale,"candidate":g.candidate,
        "coordinator":g.coordinator,"reviewer":g.reviewer,"done":done,"total":g.tasks.len(),
        "next":next,"job":g.run.as_ref().map(|r|&r.id),"saved":applied && !stale,
        "canRollback":phase==Phase::Applied && !stale})
}

fn gates(g: &Goal) -> Value {
    let submitted = g.tasks.iter().all(|t| t.candidate.is_some());
    let planned = g
        .test_plan
        .iter()
        .filter_map(|v| v["method"].as_str())
        .collect::<Vec<_>>();
    let steps = if g.steps.is_empty() {
        planned
    } else {
        g.steps.iter().map(String::as_str).collect()
    };
    let blocked = g.test_plan.iter().any(|v| v["blocked"] == true);
    let verified = g.evidence.is_some();
    let approved = g.review["approved"] == true;
    json!([
        {"id":"combine","after":g.tasks.iter().map(|t|&t.id).collect::<Vec<_>>(),
            "method":"director.combine","ready":submitted && !blocked && g.phase==Phase::Work,"done":g.combined.is_some()},
        {"id":"test","after":["combine"],"method":"director.test","ready":g.phase==Phase::Combined,
            "done":verified,"steps":steps,"baseline":g.baseline,"qualityBaseline":g.quality_baseline},
        {"id":"review","after":["test"],"method":"director.review","ready":g.phase==Phase::Review,
            "done":approved,"reviewer":g.reviewer},
        {"id":"apply","after":["review"],"method":"director.apply","ready":g.phase==Phase::Approved,
            "done":g.phase==Phase::Applied}
    ])
}

fn clip(value: &str, limit: usize) -> String {
    let mut chars = value.chars();
    let mut part: String = chars
        .by_ref()
        .take(limit)
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    if chars.next().is_some() {
        part.push('…');
    }
    part
}

// Keep the most recent handoff and failure records discoverable after a
// repair clears the live diagnostic. Their original job IDs remain usable.
fn issues(g: &Goal) -> Vec<Value> {
    let mut items = vec![];
    for event in g.history.iter().rev() {
        let diagnostic = &event["diagnostic"];
        let message = match event["op"].as_str() {
            Some("release") => event["next"].as_str(),
            Some("reopen") => event["reason"].as_str(),
            Some("review") if event["state"] == "rejected" => event["reason"].as_str(),
            Some("poll" | "combine") if diagnostic.is_object() => ["reason", "error", "kind"]
                .iter()
                .find_map(|k| diagnostic[*k].as_str()),
            Some("apply_failed" | "rollback_failed") => event["op"].as_str(),
            _ => None,
        };
        if let Some(message) = message {
            items.push(
                json!({"version":event["version"],"at":event["at"],"op":event["op"],
                "task":event["task"],"agent":event["agent"],"job":event["job"],
                "scenario":diagnostic.get("scenario").or_else(||diagnostic["first"].get("scenario")),
                "frame":diagnostic.get("frame").or_else(||diagnostic["first"].get("frame")),
                "message":clip(message,192)}),
            );
        }
        if items.len() >= 6 {
            break;
        }
    }
    items
}

// A copyable handoff for a new local conversation. Construct from a small
// allowlist. Never dump RPC parameters, arbitrary diagnostics or recipe bytes.
fn brief(g: &Goal, view: &Value, at: u64) -> String {
    let state = view["state"].as_str().unwrap_or("unknown");
    let next = view["next"].as_str().unwrap_or("director.context");
    let revision = view["revision"]
        .as_str()
        .filter(|s| !s.is_empty())
        .unwrap_or("暂不可读");
    let mut lines = vec![
        format!("Forge 协作交接 · {}", clip(&g.project, 64)),
        format!("目标 {} · v{} · {state}", g.id, g.version),
        clip(&g.goal, 160),
        format!(
            "协调 {} · 复核 {} · 已提交 {}/{}",
            g.coordinator,
            g.reviewer,
            view["done"],
            g.tasks.len()
        ),
        format!("当前工程 {revision}"),
    ];
    if revision != g.base {
        lines.push(format!("原始工程 {}", g.base));
    }
    if let Some(id) = &g.candidate {
        lines.push(format!("候选 {id}"));
    }
    if let Some(run) = &g.run {
        lines.push(format!("验证任务 {} · 第 {} 次", run.id, run.attempt + 1));
    }
    if let Some(id) = &g.evidence {
        lines.push(format!("证据 {id}"));
    }
    if view["stale"] == true {
        lines.push("工程版本已变化或读取失败，请先核对外部改动。".into());
    }
    let who = match next {
        "director.review" => g.reviewer.as_str(),
        "director.claim" | "director.submit" => "编辑者",
        "director.poll" => "任一协作者",
        "complete" | "closed" => "已结束",
        _ => g.coordinator.as_str(),
    };
    lines.push(format!("下一步 {next} · {who}"));
    lines.push("接手前用目标编号重新读 director.context，核对版本和租约。".into());
    if !g.diagnostic.is_null() {
        let message = ["reason", "error", "kind"]
            .iter()
            .find_map(|key| g.diagnostic[*key].as_str())
            .unwrap_or("查看 diagnostic");
        lines.push(format!("诊断 {}", clip(message, 96)));
    }
    if let Some(issue) = view["issues"].as_array().and_then(|xs| xs.first())
        && let Some(message) = issue["message"].as_str()
    {
        let at = match (issue["scenario"].as_str(), issue["frame"].as_u64()) {
            (Some(name), Some(frame)) => format!(" · {} 第 {frame} 帧", clip(name, 42)),
            _ => String::new(),
        };
        lines.push(format!(
            "最近交接或问题（v{}{at}） {}",
            issue["version"],
            clip(message, 72)
        ));
    }
    let methods = g
        .test_plan
        .iter()
        .filter_map(|v| v["method"].as_str())
        .collect::<Vec<_>>()
        .join(" + ");
    if !methods.is_empty() {
        lines.push(format!("必测 {methods}"));
    }
    for item in &g.test_plan {
        if item["blocked"] == true {
            lines.push("缺少验收覆盖，请将逻辑场景或玩家验收加入新目标。".into());
        } else if (item["method"] == "quality.run" || item["kind"] == "assetBuild")
            && let Some(why) = item["reason"].as_str()
        {
            lines.push(format!("依据 {}", clip(why, 52)));
        }
    }
    let criteria = g
        .criteria
        .iter()
        .take(3)
        .map(|s| clip(s, 52))
        .collect::<Vec<_>>()
        .join(" / ");
    lines.push(format!("验收节选（共 {} 项） {criteria}", g.criteria.len()));
    for decision in &g.decisions[g.decisions.len().saturating_sub(2)..] {
        lines.push(format!("决定 {}", clip(decision, 72)));
    }
    for task in &g.tasks {
        let state = task_state(g, task, at);
        let name = match state {
            "reserved" => task.reserved.as_deref(),
            "claimed" | "submitted" => task.owner.as_deref(),
            _ => None,
        }
        .unwrap_or("—");
        let after = if task.after.is_empty() {
            String::new()
        } else {
            format!(" · 依赖 {}", task.after.join(","))
        };
        lines.push(format!(
            "{} #{} · {state} · {name}{after} · {}",
            task.id,
            task.serial,
            clip(&task.title, 42)
        ));
    }
    for task in &g.tasks {
        if let Some(note) = &task.next {
            lines.push(format!("{} 留言 {}", task.id, clip(note, 56)));
        }
    }
    let value = lines.join("\n");
    if value.chars().count() > 2400 {
        format!("{}…", value.chars().take(2399).collect::<String>())
    } else {
        value
    }
}

// A broken external edit must not hide the last valid context or cause a
// successful lease response to disappear. An unreadable revision is stale.
fn current(ws: &Workspace) -> (String, Option<String>) {
    match Image::read(ws) {
        Ok(img) => (img.revision(), None),
        Err(e) => (String::new(), Some(short(&format!("{e:#}")))),
    }
}

pub(super) fn context(ws: &Workspace, g: &Goal) -> Result<Value> {
    let at = now();
    let (rev, problem) = current(ws);
    let mut out = row(g, &rev, at);
    out["projectError"] = json!(problem);
    out["testPlan"] = json!(g.test_plan);
    out["issues"] = json!(issues(g));
    let handoff = brief(g, &out, at);
    out["brief"] = json!(handoff);
    let tasks = g
        .tasks
        .iter()
        .map(|t| {
            let active = t.expires > at;
            json!({"id":t.id,"title":t.title,"target":t.target,"state":task_state(g,t,at),
            "serial":t.serial,"after":t.after,"inferred":t.inferred,"impact":t.impact,
            "owner":t.owner.as_ref().filter(|_|active||t.candidate.is_some()),
            "to":t.reserved.as_ref().filter(|_|active),"expires":t.expires,"next":t.next,
            "hasDraft":t.draft.is_some(),"draftCandidate":t.draft_candidate,
            "checkpoint":t.checkpoint,"candidate":t.candidate})
        })
        .collect::<Vec<_>>();
    out["tasks"] = json!(tasks);
    out["gates"] = gates(g);
    if (out["stale"] == true || g.withdrawn())
        && let Some(gates) = out["gates"].as_array_mut()
    {
        for gate in gates {
            gate["ready"] = json!(false);
        }
    }
    out["decisions"] = json!(g.decisions);
    out["criteria"] = json!(g.criteria);
    out["impact"] = g.impact.clone();
    out["quality"] = json!(g.quality);
    out["baseline"] = json!(g.baseline);
    out["qualityBaseline"] = json!(g.quality_baseline);
    out["attempt"] = json!(g.run.as_ref().map(|r| r.attempt));
    out["retries"] = json!(g.retries);
    out["autonomous"] = json!(g.autonomous);
    out["evidence"] = json!(g.evidence);
    out["receipt"] = g.receipt.clone();
    out["review"] = g.review.clone();
    out["diagnostic"] = g.diagnostic.clone();
    out["undo"] = json!(g.undo);
    out["history"] = json!(&g.history[g.history.len().saturating_sub(12)..]);
    out["now"] = json!(at);
    Ok(out)
}

pub(super) fn list(ws: &Workspace, dir: &Path, p: &Value) -> Result<Value> {
    let limit = number(p, "limit", 1, 128, 32)? as usize;
    let (rev, problem) = current(ws);
    let at = now();
    let mut rows = vec![];
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let file = entry.file_name();
        let Some(id) = file
            .to_str()
            .and_then(|s| s.strip_suffix(".json"))
            .filter(|s| hex(s, 32))
        else {
            continue;
        };
        ensure!(rows.len() < 4096, "director inventory exceeds 4096 goals");
        let view = match storage::read(dir, &ws.name, id) {
            Ok(g) => row(&g, &rev, at),
            Err(e) => json!({"id":id,"goal":"记录无法读取","state":"corrupt","stale":true,
                "diagnostic":short(&format!("{e:#}")),"updated":0}),
        };
        rows.push(view);
    }
    rows.sort_by_key(|r| std::cmp::Reverse(r["updated"].as_u64().unwrap_or(0)));
    let total = rows.len();
    rows.truncate(limit);
    Ok(json!({"goals":rows,"total":total,"revision":rev,"projectError":problem}))
}
