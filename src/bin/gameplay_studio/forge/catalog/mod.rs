//! A typed, searchable view over the same in-memory Image used to plan,
//! test, publish and undo. Never resolve arbitrary paths supplied by an API client.
use super::*;
use content::Image;
use index::Graph;
pub(super) mod ini;
pub(super) mod named;
mod schema;
#[cfg(test)]
mod tests;

pub(super) fn canonical(target: &str) -> String {
    if let Some((plugin, tail)) = target.split_once('/') {
        if tail == "$layout" || tail.starts_with("$layout/") {
            return format!("{plugin}/@layout{}", &tail["$layout".len()..]);
        }
        if tail == "$data" {
            return format!("{plugin}/@data");
        }
    }
    target.to_owned()
}

/// Preserve the ordinary anyhow cause chain so optimistic conflicts keep
/// their transport code, even when a client also wants an exact field path.
#[derive(Debug)]
pub(super) struct Site(Value);
impl std::fmt::Display for Site {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if let Some(i) = self.0["index"].as_u64() {
            write!(f, "edit {i}")?;
        } else {
            write!(f, "candidate validation")?;
        }
        for key in ["target", "path"] {
            if let Some(v) = self.0[key].as_str() {
                write!(f, " {v:?}")?;
            }
        }
        Ok(())
    }
}
pub(super) fn site(index: Option<usize>, edit: &Value) -> Site {
    let mut data = json!({"phase":if index.is_some(){"edit"}else{"validate"},"index":index});
    for key in ["op", "target", "path", "name", "plugin", "role"] {
        if let Some(text) = edit[key].as_str() {
            data[key] = json!(text.chars().take(512).collect::<String>());
        }
    }
    Site(data)
}
pub(super) fn check_site(edits: &[Value]) -> Site {
    if let [edit] = edits {
        site(None, edit)
    } else {
        let mut info = site(None, &Value::Null);
        info.0["editCount"] = json!(edits.len());
        info
    }
}
pub(super) fn failure(error: &anyhow::Error) -> Option<Value> {
    let mut data = error.downcast_ref::<Site>()?.0.clone();
    data["reason"] = json!(error.root_cause().to_string());
    Some(data)
}

pub(super) fn describe() -> Value {
    json!({
        "version":1,
        "read":"catalog.query {target} or project.index {target}. Search with catalog.query {kind?,plugin?,search?,limit?,after?}.",
        "write":"Use the returned target and field path with project.plan, project.probe, project.verify and project.apply. base and candidate are content digests.",
        "order":"Resolve IDs anew for each edit. Named create accepts before or after (sibling ID), default append. Rename as create plus remove and explicitly update dependents. Immutable acceptance is never rewritten.",
        "limits":{"acceptance":64,"acceptanceBytes":131072,"iniSectionCount":8192,"iniKeys":196608,"iniLineBytes":511,"results":256,"edits":160},
        "scope":"Project declarations only. Missing local INI sections may be provided by the base game. Runtime Lua commands and dynamic bindings need input and scenario tests.",
        "identifiers":{
            "widget":"<plugin>/@layout/<id>",
            "ability":"<plugin>/abilities/<id>",
            "behaviorNode":"<plugin>/behaviors/<tree>/nodes/<id>",
            "tag":"<plugin>/tags/<id>",
            "command":"<plugin>/commands/<id>",
            "hotkey":"@hotkey/<uppercase letter or digit>",
            "ini":"<mod.ini|rulesmd.ini|artmd.ini|aimd.ini>/<Section>",
            "asset":"<declared filename>",
            "scenario":"Scenarios/<id>.json",
            "acceptance":"Acceptance/<id>.json",
            "stage":"flow.json/<id>",
            "difficulty":"flow.json/difficulties/<id>",
            "item":"flow.json/items/<id>"
        },
        "fields":"catalog.query {target} returns field paths, type, origin and units when known. See engine.describe for the complete SDK contract.",
        "ini":"Case-sensitive physical keys. Unknown fields use strings. Integers, decimal numbers and booleans use JSON scalars. Duplicate or ambiguous declarations require explicit source repair.",
        "examples":[
            {"op":"set","target":"lab.aegis/@layout/mirror","path":"/text","expected":"Z   反射  25","value":"Z   反射  30"},
            {"op":"create","target":"lab.aegis/@layout/hint","before":"mirror","value":{"id":"hint","kind":"label","w":90,"h":18,"text":"Ready"}},
            {"op":"set","target":"lab.aegis/abilities/Mirror","path":"/cost/attributes/charge","expected":25,"value":30},
            {"op":"set","target":"lab.aegis/behaviors/Duel/nodes/close","path":"/radius","expected":6,"value":7},
            {"op":"set","target":"rulesmd.ini/APOC","path":"/Primary","expected":"120mmx","value":"LabCannon"},
            {"op":"create","target":"rulesmd.ini/LabCannon","value":{"Damage":42,"ROF":55,"Warhead":"AP","Projectile":"Cannon","Range":6.5}}
        ],
        "iniFields":schema::ini_examples()
    })
}

fn kind<'a>(
    graph: &Graph,
    image: &Image,
    target: &'a str,
) -> (&'static str, Option<&'a str>, Option<&'a str>) {
    if !graph.definitions.contains_key(target) {
        return ("external", None, None);
    }
    if let Some(entry) = graph.ini.items.get(target) {
        return (entry.kind, None, None);
    }
    if target.starts_with("@hotkey/") {
        return ("hotkey", None, None);
    }
    if target.starts_with("flow.json/") {
        return (
            if target.starts_with("flow.json/items/") {
                "item"
            } else if target.starts_with("flow.json/difficulties/") {
                "difficulty"
            } else {
                "stage"
            },
            None,
            None,
        );
    }
    if target.starts_with("Scenarios/") {
        return ("scenario", None, None);
    }
    if target.starts_with("Acceptance/") {
        return ("acceptance", None, None);
    }
    if target.starts_with("Maps/") {
        return ("map", None, None);
    }
    if let Some((plugin, rest)) = target.split_once('/')
        && image.roles.contains_key(plugin)
    {
        let (k, role) = match rest.split_once('/') {
            Some(("@layout", _)) => ("widget", Some("layout")),
            Some(("commands", _)) => ("command", None),
            Some(("behaviors", name)) if name.contains("/nodes/") => ("behaviorNode", Some("data")),
            Some((group, _)) => (
                match group {
                    "abilities" => "ability",
                    "components" => "component",
                    "attributes" => "attribute",
                    "resources" => "resource",
                    "archetypes" => "archetype",
                    "effects" => "effect",
                    "behaviors" => "behavior",
                    "timelines" => "timeline",
                    "statBindings" => "statBinding",
                    "tags" => "tag",
                    _ => "data",
                },
                Some("data"),
            ),
            None if rest.starts_with('@') => ("role", rest.strip_prefix('@')),
            _ => ("data", Some("data")),
        };
        return (k, Some(plugin), role);
    }
    (
        if ini::managed(target) {
            "ini"
        } else if target == "flow.json" {
            "flow"
        } else if !image.files.contains_key(target) {
            "external"
        } else if target == "rules.lua" {
            "source"
        } else {
            "asset"
        },
        None,
        None,
    )
}
fn describe_node(image: &Image, graph: &Graph, target: &str) -> Value {
    let (kind, plugin, role) = kind(graph, image, target);
    let mut source = json!({"target":target,"kind":kind});
    if let Some(owner) = plugin {
        source["plugin"] = json!(owner);
        if let Some(r) = role
            && let Ok(file) = image.role(owner, r)
        {
            source["file"] = json!(file);
            source["role"] = json!(r);
            if kind == "role" {
                source["label"] = json!(match r {
                    "manifest" => "插件清单",
                    "simulation" => "模拟脚本",
                    "presentation" => "界面脚本",
                    "data" => "玩法数据",
                    "layout" => "界面布局",
                    "editor" => "工坊编辑信息",
                    custom => custom,
                });
            }
        }
    } else if let Some(info) = graph.ini.items.get(target) {
        source["file"] = json!(target.split('/').next());
        source["line"] = json!(info.line);
        if let Some(issue) = &info.issue {
            source["warning"] = json!(issue);
        }
    } else if matches!(kind, "stage" | "item" | "difficulty") {
        source["file"] = json!("flow.json");
    } else if image.files.contains_key(target) {
        source["file"] = json!(target);
    }
    if let Some((owner, caption)) = source["file"]
        .as_str()
        .and_then(|file| graph.documents.get(file))
    {
        source["plugin"] = json!(owner);
        if !caption.is_empty() {
            source["label"] = json!(caption);
        }
    }
    let value = graph.definitions.get(target);
    if let Some(text) = value.and_then(|v| {
        v["text"]
            .as_str()
            .or_else(|| v["Name"].as_str())
            .or_else(|| v["title"].as_str())
    }) {
        source["label"] = json!(text.chars().take(160).collect::<String>());
    }
    source
}

pub(super) fn query(ws: &Workspace, p: &Value) -> Result<Value> {
    let image = Image::read(ws)?;
    let graph = Graph::new(&image)?;
    let mut reply = if p.get("target").is_some() {
        object(p, "target")?;
        let mut item = graph.inspect(p)?;
        let target = field(&item, "target")?.to_owned();
        let meta = describe_node(&image, &graph, &target);
        let label = field(&meta, "kind")?;
        if let Some(file) = meta["file"].as_str()
            && let Some(raw) = image.files.get(file)
        {
            item["sha256"] = json!(sha256_hex(raw));
            if matches!(label, "flow" | "scenario" | "acceptance") || target.ends_with("/@data") {
                item["value"] = serde_json::from_str(&normalized(raw)?)?;
            }
        }
        let fields = schema::fields(ws, &graph, &target, label, &item["value"])?;
        item["fields"] = fields;
        item["write"] = json!(if meta.get("warning").is_some() {
            "repairSource"
        } else if graph.ini.items.contains_key(&target) {
            "iniFields"
        } else {
            match label {
                "flow" => "flow",
                "asset" => "asset",
                "map" => "map",
                "widget" | "behaviorNode" | "tag" | "stage" | "item" | "difficulty" => "named",
                "scenario" | "acceptance" | "command" | "hotkey" | "external" => "readOnly",
                "role" if target.ends_with("/@layout") || target.ends_with("/@data") => "fields",
                "role"
                    if target.ends_with("/@simulation") || target.ends_with("/@presentation") =>
                {
                    "source"
                }
                "role" | "source" => "readOnly",
                "ini" => "ini",
                _ => "fields",
            }
        });
        item.as_object_mut()
            .context("expected node")?
            .extend(meta.as_object().context("expected metadata")?.clone());
        item
    } else {
        let param = |name: &str| -> Result<&str> {
            if p.get(name).is_none() {
                return Ok("");
            }
            let value = field(p, name)?;
            ensure!(value.len() <= 512, "{name} exceeds 512 bytes");
            Ok(value)
        };
        let limit = number(p, "limit", 1, 256, 48)? as usize;
        let kind = param("kind")?;
        let plugin = param("plugin")?;
        let search = param("search")?.to_lowercase();
        let after = param("after")?;
        let mut rows = vec![];
        let mut total = 0;
        let mut more = false;
        for target in graph.definitions.keys() {
            let row = describe_node(&image, &graph, target);
            if !kind.is_empty() && row["kind"] != kind
                || !plugin.is_empty() && row["plugin"] != plugin
            {
                continue;
            }
            if !search.is_empty()
                && ![Some(target.as_str()), row["label"].as_str()]
                    .into_iter()
                    .flatten()
                    .any(|v| v.to_lowercase().contains(&search))
            {
                continue;
            }
            total += 1;
            if target.as_str() <= after {
                continue;
            }
            if rows.len() < limit {
                rows.push(row)
            } else {
                more = true;
            }
        }
        let next = if more {
            rows.last().and_then(|v| v["target"].as_str())
        } else {
            None
        };
        json!({"items":rows,"total":total,"next":next})
    };
    reply["revision"] = json!(image.revision());
    reply["diagnostics"] = json!(graph.ini.warnings);
    reply["truncated"] = json!(graph.ini.truncated);
    Ok(reply)
}
