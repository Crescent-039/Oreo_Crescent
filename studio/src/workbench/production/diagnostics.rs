use super::*;

pub(super) fn outcome(r: &Value) -> &str {
    match s(r) {
        "won" => "胜利",
        "lost" => "失败",
        "draw" => "平局",
        "left" => "未结算",
        _ => "无结果",
    }
}

pub(super) fn zone_name(z: &Value) -> String {
    let spec = &z["spec"];
    let kind = match (s(&z["layer"]), s(&spec["metric"])) {
        ("objects", "covered") => "遮挡像素",
        ("objects", _) => "可见轮廓",
        ("bodies", _) => "物体本体",
        ("shadows", _) => "投影",
        ("depth", _) => "深度覆盖",
        ("world", "contrast") => "场景对比度",
        ("world", "meanLuma") => "场景平均亮度",
        (_, "meanLuma") => "平均亮度",
        ("uiDelta", _) => "界面变化",
        ("surface", _) => "表面",
        ("receiver", _) => "受光面",
        ("lightDelta", _) => "光照变化",
        ("glow", _) => "炫光",
        ("beam", _) => "光束",
        ("spill", _) => "溢出光",
        ("water", _) => "水面",
        ("final", _) => "最终画面",
        (layer, _) => layer,
    };
    if let Some(owner) = spec["owner"].as_str() {
        format!("{owner} · {kind}")
    } else {
        kind.to_owned()
    }
}

pub(super) fn range(z: &Value) -> String {
    let spec = &z["spec"];
    let mut msg = match (spec["min"].as_u64(), spec["max"].as_u64()) {
        (Some(a), Some(b)) => format!("预计 {a} 至 {b}"),
        (Some(a), None) => format!("至少 {a}"),
        (None, Some(b)) => format!("至多 {b}"),
        _ => "请查看具体检查条件".into(),
    };
    if let Some(val) = z["eligibleBodies"].as_u64() {
        msg.push_str(&format!("，对象本体共 {val} 个像素"));
    }
    if let Some(val) = z["delta"]["changed"].as_u64() {
        msg.push_str(&format!("，与起点相差 {val} 个像素"));
    }
    msg
}

fn metric(k: &str) -> &str {
    match k {
        "maxTickP99Ms" => "模拟帧 P99 (ms)",
        "maxDrawP99Ms" => "绘制 P99 (ms)",
        "maxPresentP99Ms" => "画面 P99 (ms)",
        "maxPresentP95Ms" => "画面 P95 (ms)",
        "maxWorkingSetMiB" => "峰值内存 (MiB)",
        "maxGpuLocalMiB" => "本地显存 (MiB)",
        "maxGpuNonlocalMiB" => "共享显存 (MiB)",
        "minMobile" => "移动单位",
        "minPictures" => "画面数",
        "minTicks" => "模拟帧数",
        s => s,
    }
}

fn limit(test: &Value) -> String {
    let key = s(&test["metric"]);
    let label = metric(key);
    let Some(limit) = test["limit"].as_f64() else {
        return format!("{label} 缺少有效基线");
    };
    match test["actual"].as_f64() {
        Some(v) => format!(
            "{label} 实测 {v:.2}，{} {limit:.2}",
            if key.starts_with("min") {
                "至少"
            } else {
                "不得超过"
            }
        ),
        None => format!("未能采集{label}，检查无法通过"),
    }
}

pub(super) fn reason(c: &Value) -> String {
    let r = &c["result"];
    if let Some(err) = r["error"].as_str() {
        return compact(err, 320);
    }
    if let Some(d) = r["firstDifference"].as_object() {
        return format!("第 {} 帧首次不一致    {}", int(&d["frame"]), s(&d["field"]));
    }
    if let Some(zone) = arr(&r["regions"]).iter().find(|v| v["ok"] != true) {
        let area = zone_name(zone);
        if let Some(error) = zone["error"].as_str() {
            return format!("{area}    {}", compact(error, 200));
        }
        if zone["eligibleBodies"] == 0 {
            return format!("第 {} 帧找不到目标本体，无法检查{area}", r["frame"]);
        }
        if zone["delta"]["withinBudget"] == false {
            return format!(
                "第 {} 帧{area}变化超限，{} / {} 像素变化",
                r["frame"], zone["delta"]["changed"], zone["delta"]["pixels"]
            );
        }
        return format!(
            "第 {} 帧{area}实测 {}，{}",
            r["frame"],
            zone["observed"],
            range(zone)
        );
    }
    if let Some((i, run)) = arr(&r["runs"])
        .iter()
        .enumerate()
        .find(|(_, v)| v["ok"] != true)
    {
        if let Some(rule) = arr(&run["check"]["limits"])
            .iter()
            .find(|m| m["ok"] != true)
        {
            return format!("第 {} 轮    {}", i + 1, limit(rule));
        }
        return format!(
            "第 {} 轮未完成采样或输入校验，结束于第 {} 帧",
            i + 1,
            int(&run["frames"])
        );
    }
    if let Some(rule) = arr(&r["relative"]).iter().find(|m| m["ok"] != true) {
        return limit(rule);
    }
    if c["kind"] == "outcome" {
        if r["inputsPassed"] == false {
            return "玩家操作未全部生效，请先检查输入记录。".into();
        }
        if r["timing"]["ok"] == false {
            return format!(
                "结束于第 {} 帧，应在 {} 至 {} 帧之间结算。",
                int(&r["report"]["frames"]),
                int(&r["timing"]["min"]),
                int(&r["timing"]["max"])
            );
        }
        return format!(
            "第 {} 帧期望{}，实际{}",
            r["report"]["frames"],
            outcome(&r["expected"]),
            outcome(&r["report"]["result"])
        );
    }
    if let Some(key) = arr(&r["changedSinceBaseline"]).first() {
        return format!("与基准不同的场景    {}", s(key));
    }
    if let Some(cases) = r["cases"].as_object() {
        if let Some((file, case)) = cases.iter().find(|(_, v)| v["ok"] != true) {
            return format!(
                "{file}    {}",
                compact(&case["firstFailure"].to_string(), 140)
            );
        }
    }
    if let Some(bad) = arr(&r["cases"]).iter().find(|v| v["ok"] != true) {
        return format!(
            "{}    {}",
            s(&bad["check"]["kind"]),
            or(&bad["error"], "请检查指令回放")
        );
    }
    problem(r)
}

#[test]
fn missing_pixels_and_failed_limits_are_distinct() {
    let sample = json!({"kind":"visual","result":{"frame":26,"regions":[
        {"layer":"objects","spec":{"metric":"covered","owner":"GAPOWR"},"eligibleBodies":0,"ok":false}]}});
    assert!(reason(&sample).contains("找不到目标本体"));
    let perf = json!({"kind":"performance","result":{"runs":[{"ok":false,"check":{"limits":[
        {"metric":"maxWorkingSetMiB","limit":128,"actual":512,"ok":false}]}}]}});
    assert!(reason(&perf).contains("512.00"));
    assert!(reason(&perf).contains("128.00"));
}
