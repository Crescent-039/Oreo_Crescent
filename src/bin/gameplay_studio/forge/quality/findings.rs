//! Small, machine-readable pointers to the first actionable piece of
//! evidence in each failed check. The full result stays in the receipt.
use super::*;

fn failed(items: &Value) -> Option<(usize, &Value)> {
    items
        .as_array()?
        .iter()
        .enumerate()
        .find(|(_, v)| v["ok"] == false)
}

fn locate(kind: &str, r: &Value) -> (&'static str, String, Value) {
    match kind {
        "outcome" if r["report"].is_object() => {
            let code = if r["inputsPassed"] == false {
                "input"
            } else if r["ended"] != true {
                "unfinished"
            } else if r["report"]["result"] != r["expected"] {
                "outcome"
            } else if r["timing"]["ok"] == false {
                "endFrame"
            } else {
                "runtime"
            };
            return (
                code,
                "/report".into(),
                json!({"actual":r["report"]["result"],"expected":r["expected"],
                "frame":r["report"]["frames"],"timing":r["timing"]}),
            );
        }
        "visual" => {
            if let Some((i, zone)) = failed(&r["regions"]) {
                let code = if zone["eligibleBodies"] == 0 {
                    "missingBody"
                } else if zone["delta"]["withinBudget"] == false {
                    "pixelsChanged"
                } else {
                    "region"
                };
                return (
                    code,
                    format!("/regions/{i}"),
                    json!({"expected":zone["spec"],
                    "actual":zone["observed"],"changed":zone["delta"]["changed"],"frame":r["frame"]}),
                );
            }
        }
        "performance" => {
            if let Some((i, run)) = failed(&r["runs"]) {
                if let Some((j, v)) = failed(&run["check"]["limits"]) {
                    return (
                        if v["available"] == false {
                            "unavailable"
                        } else {
                            "budget"
                        },
                        format!("/runs/{i}/check/limits/{j}"),
                        v.clone(),
                    );
                }
                return (
                    "incompleteRun",
                    format!("/runs/{i}"),
                    json!({"frames":run["frames"]}),
                );
            }
            if let Some((i, v)) = failed(&r["relative"]) {
                return ("relativeBudget", format!("/relative/{i}"), v.clone());
            }
        }
        "players" => {
            for variant in ["source", "compiled"] {
                if let Some((i, case)) = failed(&r[variant]["cases"]) {
                    let mut tail = format!("/{variant}/cases/{i}");
                    let mut info = json!({"file":case["file"]});
                    if let Some((j, run)) = failed(&case["runs"]) {
                        tail.push_str(&format!("/runs/{j}"));
                        info["size"] = run["size"].clone();
                        info["trial"] = run["trial"].clone();
                    }
                    return ("playerCase", tail, info);
                }
            }
        }
        "logic" => {
            if let Some((name, _)) = r["cases"]
                .as_object()
                .and_then(|all| all.iter().find(|(_, c)| c["ok"] == false))
            {
                let ptr = name.replace('~', "~0").replace('/', "~1");
                return (
                    "scenario",
                    format!("/cases/{ptr}"),
                    json!({"scenario":name}),
                );
            }
            if let Some(name) = r["changedSinceBaseline"].get(0) {
                return (
                    "logicDrift",
                    "/changedSinceBaseline/0".into(),
                    json!({"scenario":name}),
                );
            }
        }
        "navigation" => {
            if let Some((i, c)) = failed(&r["cases"]) {
                return (
                    "navigation",
                    format!("/cases/{i}"),
                    json!({"stage":c["stage"]}),
                );
            }
        }
        "network" => {
            for key in ["firstDifference", "firstFailure"] {
                if let Some(v) = r.get(key).filter(|v| !v.is_null()) {
                    return (
                        "synchronization",
                        format!("/{key}"),
                        json!({"frame":v["frame"],"status":r["status"]}),
                    );
                }
            }
        }
        _ => {}
    }
    ("check", String::new(), json!({}))
}

pub(super) fn first(i: usize, kind: &str, r: &Value) -> Value {
    let (code, tail, mut info) = locate(kind, r);
    info["code"] = json!(code);
    info["pointer"] = json!(format!("/checks/{i}/result{tail}"));
    info
}

#[test]
fn pointers_resolve_to_the_original_failure() {
    let records = [
        (
            "logic",
            "scenario",
            json!({"cases":{"demo/a~b":{"ok":false}}}),
        ),
        (
            "performance",
            "budget",
            json!({"runs":[{"ok":false,"check":{"limits":[{"ok":true},{"metric":"maxWorkingSetMiB","ok":false}]}}]}),
        ),
        (
            "performance",
            "relativeBudget",
            json!({"relative":[{"ok":false}]}),
        ),
        (
            "visual",
            "missingBody",
            json!({"regions":[{"ok":false,"eligibleBodies":0}]}),
        ),
        (
            "visual",
            "pixelsChanged",
            json!({"regions":[{"ok":false,"delta":{"withinBudget":false}}]}),
        ),
        (
            "network",
            "synchronization",
            json!({"firstFailure":{"frame":5}}),
        ),
        (
            "players",
            "playerCase",
            json!({"source":{"cases":[{"ok":false,"runs":[{"ok":false}]}]}}),
        ),
        (
            "outcome",
            "endFrame",
            json!({"ended":true,"expected":"won","report":{"result":"won","frames":20},"timing":{"ok":false}}),
        ),
        (
            "navigation",
            "navigation",
            json!({"cases":[{"stage":"ore","ok":false}]}),
        ),
        ("integrity", "check", json!({"error":"changed"})),
    ];
    for (key, code, r) in records {
        let finding = first(1, key, &r);
        let report = json!({"checks":[{},{"result":r}]});
        assert_eq!(finding["code"], code);
        assert!(
            report
                .pointer(finding["pointer"].as_str().unwrap())
                .is_some()
        );
    }
}
