//! Machine-readable field paths. Runtime constraints are still checked by
//! the project loader, including relationships between several fields.
use super::*;

pub(super) fn ini_examples() -> Value {
    let mut result = json!({});
    for key in [
        "Primary",
        "Secondary",
        "Warhead",
        "Projectile",
        "Strength",
        "Cost",
        "Damage",
        "Burst",
        "ROF",
        "Range",
        "Turret",
        "CellSpread",
        "Image",
    ] {
        result[key] = ini::schema("rulesmd.ini", key);
    }
    result
}

fn integer(lo: i64, hi: i64, unit: &str) -> Value {
    json!({"type":"integer","min":lo,"max":hi,"unit":unit})
}
fn widgets(value: &Value) -> Value {
    let mut result = json!({
        "/id":{"type":"identifier","immutable":true},
        "/kind":{"type":"enum","enum":["label","panel","button","bar","grid","list","cooldown","world","image"]},
        "/anchor":{"type":"enum","enum":["","top-left","bottom-left","top-right","bottom-right","center","bottom","top"]},
        "/text":{"type":"string","maxBytes":512},
        "/tooltip":{"type":"string","maxBytes":512},
        "/hotkey":{"type":"string","pattern":"^[A-Za-z0-9]?$","scope":"global"},
        "/image":{"type":"string","reference":"asset","maxBytes":96},
        "/command":{"type":"identifier","reference":"command"},
        "/drop":{"type":"identifier","reference":"command"},
        "/items":{"type":"array","maxItems":256,"itemMaxBytes":128}
    });
    if matches!(value["kind"].as_str(), Some("button" | "grid" | "list")) {
        result["/capture_hotkey"] = json!({
            "type":"boolean", "default":false, "requiresWhenTrue":{"path":"/hotkey","nonempty":true},
            "description":"启用后由该交互控件优先接收快捷键，避免同一次按键触发游戏原生指令。需要先设置单个字母或数字热键。"
        });
    }
    let mut set = |names: &str, schema: Value| {
        for key in names.split_whitespace() {
            result[format!("/{key}")] = schema.clone();
        }
    };
    set("x y", integer(-4096, 4096, "layoutPixels"));
    set("w h", integer(1, 4096, "layoutPixels"));
    set("columns", integer(0, 12, "count"));
    set("rows", integer(0, 16, "count"));
    set("pulse", integer(0, 100000, "frames"));
    set(
        "arg",
        integer(i32::MIN.into(), i32::MAX.into(), "commandArgument"),
    );
    set(
        "disabled hidden pass_through drag",
        json!({"type":"boolean"}),
    );
    set("bind maximum show_if enable_if", json!({"type":"binding"}));
    set(
        "color background",
        json!({"type":"hexColor","format":"#RRGGBB or #RRGGBBAA"}),
    );
    result
}
fn sdk(ws: &Workspace, section: &str) -> Result<Value> {
    contract::describe(ws, &json!({"section":section}))
}
fn unit(value: &Value) -> &'static str {
    if value["operation"] == "percent" {
        "basisPoints"
    } else if value["kind"] == "damage" || value["kind"] == "heal" {
        "hitPoints"
    } else {
        "attribute"
    }
}
fn value_type(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(n) if n.is_i64() || n.is_u64() => "integer",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}
pub(super) fn fields(
    ws: &Workspace,
    graph: &Graph,
    target: &str,
    kind: &str,
    value: &Value,
) -> Result<Value> {
    let mut all = json!({});
    if let Some(info) = graph.ini.items.get(target) {
        let (file, _) = target.split_once('/').context("missing INI file")?;
        for (key, line) in &info.lines {
            let mut def = ini::schema(file, key);
            def["line"] = json!(line);
            def["observedType"] = json!(value_type(&value[key]));
            all[format!("/{key}")] = def;
        }
        return Ok(all);
    }
    match kind {
        "stage" | "item" | "difficulty" => {
            all["/id"] =
                json!({"type":"identifier","pattern":"^[a-z][a-z0-9_-]{0,47}$","immutable":true});
            all["/title"] = json!({"type":"string","required":true,"maxChars":if kind=="difficulty"{64}else{80}});
            all["/stats"] = json!({"type":"object","maxProperties":32,"value":integer(-1_000_000,1_000_000,"stat")});
            if kind != "difficulty" {
                all["/requires"] = json!({"type":"array","reference":"stage","unique":true,"omitted":if kind=="stage"{"previousStage"}else{"empty"}});
            }
            if kind == "stage" {
                all["/reward"] = integer(0, 1_000_000, "credits");
                all["/map"] = json!({"type":"string","reference":"map"});
                all["/tutorial"] = json!({"type":"boolean","default":false});
                all["/objective"] = json!({"type":"string","required":true,"maxChars":160});
                all["/briefing"] = json!({"type":"string","maxChars":1024});
            } else {
                all["/description"] = json!({"type":"string","maxChars":256});
            }
            if kind == "item" {
                all["/cost"] = integer(0, 128_000_000, "credits");
                all["/kind"] = json!({"type":"enum","enum":["upgrade","gear"]});
                all["/needs"] =
                    json!({"type":"array","reference":"item","unique":true,"earlierOnly":true});
            }
        }
        "widget" => all = widgets(value),
        "ability" => {
            let table = sdk(ws, "ability")?;
            for (key, schema) in table.as_object().context("ability schema")? {
                all[format!("/{key}")] = schema.clone();
            }
            all["/cost/money"] = integer(0, 1_000_000_000, "credits");
            all["/cost/ammo"] = integer(0, 32767, "ammunition");
            for group in ["resources", "attributes"] {
                for (name, _) in value["cost"][group].as_object().into_iter().flatten() {
                    all[format!("/cost/{group}/{name}")] = integer(1, 1_000_000_000, name);
                }
            }
        }
        "effect" => {
            let effects = sdk(ws, "effect")?;
            if let Some(name) = value["kind"].as_str() {
                let schema = &effects[name];
                if schema["timed"] == true {
                    all["/duration"] = integer(1, 1_000_000, "frames");
                    if name == "periodic" {
                        all["/period"] =
                            integer(1, value["duration"].as_i64().unwrap_or(1_000_000), "frames");
                    }
                    all["/maxStacks"] =
                        integer(1, if value["policy"] == "stack" { 16 } else { 1 }, "count");
                }
                if let (Some(min), Some(max)) =
                    (schema["value"][0].as_i64(), schema["value"][1].as_i64())
                {
                    all["/value"] = integer(min, max, unit(value));
                }
            }
        }
        "timeline" => all["/duration"] = integer(1, 36000, "frames"),
        "behavior" => {
            all["/interval"] = integer(1, 3600, "frames");
            all["/root"] = json!({"type":"identifier","reference":"behaviorNode"});
            all["/nodes"] = json!({"type":"array","minItems":1,"maxItems":128,"itemId":"id"});
        }
        "behaviorNode" => {
            all["/id"] = json!({"type":"identifier","immutable":true});
            let node = value["kind"].as_str().unwrap_or_default();
            match node {
                "wait" | "cooldown" => all["/frames"] = integer(1, 1_000_000, "frames"),
                "healthBelow" => all["/percent"] = integer(0, 100, "percent"),
                "inRange" | "findEnemy" => {
                    all["/radius"] = integer(1, 128, "cells");
                    if node == "findEnemy" {
                        all["/tag"] = json!({"type":"identifier","reference":"tag"});
                    }
                }
                "cast" | "canCast" => {
                    all["/name"] =
                        json!({"type":"identifier","reference":"ability","activeOnly":true})
                }
                "hasTag" => all["/name"] = json!({"type":"identifier","reference":"tag"}),
                "play" => all["/name"] = json!({"type":"identifier","reference":"timeline"}),
                "move" | "attackMove" => {
                    all["/point"] = json!({"type":"enum","enum":["home","goal","target"]})
                }
                _ => (),
            }
            if matches!(node, "sequence" | "selector" | "not" | "cooldown") {
                let max = if matches!(node, "not" | "cooldown") {
                    1
                } else {
                    24
                };
                all["/children"] =
                    json!({"type":"array","reference":"behaviorNode","minItems":1,"maxItems":max});
            }
        }
        "archetype" => {
            all["/type"] = json!({"type":"identifier","reference":"unit"});
            all["/auto"] = json!({"type":"boolean","default":false,"requiresWhenTrue":{"path":"/type","nonempty":true}});
            all["/components"] =
                json!({"type":"object","maxProperties":32,"reference":"component"});
            all["/attributes"] =
                json!({"type":"object","maxProperties":16,"reference":"attribute"});
            all["/abilities"] =
                json!({"type":"array","maxItems":32,"reference":"ability","unique":true});
            all["/tags"] = json!({"type":"array","maxItems":32,"reference":"tag","unique":true});
            all["/behavior"] = json!({"type":"identifier","reference":"behavior"});
        }
        "component" => {
            for (k, field) in value.as_object().into_iter().flatten() {
                let lo = field["min"].as_i64().unwrap_or(-1_000_000_000);
                let hi = field["max"].as_i64().unwrap_or(1_000_000_000);
                if field.is_object() {
                    all[format!("/{k}/initial")] = integer(lo, hi, "componentValue");
                    for bound in ["min", "max"] {
                        all[format!("/{k}/{bound}")] =
                            integer(-1_000_000_000, 1_000_000_000, "componentValue");
                    }
                } else {
                    all[format!("/{k}")] = integer(lo, hi, "componentValue");
                }
            }
        }
        "resource" | "attribute" => {
            let lo = value["min"].as_i64().unwrap_or(0);
            let hi =
                value["max"]
                    .as_i64()
                    .unwrap_or(if kind == "attribute" { 100 } else { 1_000_000 });
            all["/initial"] = integer(lo, hi, "points");
            all["/period"] = integer(1, 1_000_000, "frames");
            all["/max"] = integer(-1_000_000_000, 1_000_000_000, "points");
            if kind == "attribute" {
                all["/min"] = integer(-1_000_000_000, 1_000_000_000, "points");
                all["/regen"] = integer(-1_000_000_000, 1_000_000_000, "pointsPerPeriod");
            } else {
                all["/income"] = integer(-1_000_000_000, 1_000_000_000, "pointsPerPeriod");
            }
        }
        _ => (),
    }
    if let Some(map) = value.as_object() {
        for (key, entry) in map {
            let path = format!("/{key}");
            if all.get(&path).is_none() {
                all[&path] = json!({"type":value_type(entry)});
            }
        }
    }
    Ok(all)
}
