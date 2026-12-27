//! Typed, plugin-qualified references. Keep the full-suite fallback for
//! arbitrary Lua expressions and computed names.
use super::*;
use content::Image;
const GROUPS: &[&str] = &[
    "components",
    "attributes",
    "resources",
    "archetypes",
    "effects",
    "abilities",
    "behaviors",
    "timelines",
    "statBindings",
];

#[derive(Default)]
pub(super) struct Graph {
    pub(super) definitions: BTreeMap<String, Value>,
    // Document nodes keep their byte identity as the indexed value. Their
    // plugin and caption are also searchable without parsing JSON per row.
    pub(super) documents: BTreeMap<String, (String, String)>,
    pub(super) ini: catalog::ini::Directory,
    pub(super) users: BTreeMap<String, BTreeSet<String>>,
    paths: BTreeMap<(String, String), BTreeSet<String>>,
    lua: BTreeSet<String>,
}

fn reference(v: &Value, k: &str) -> Option<&'static str> {
    Some(match k {
        "effects" | "effect" => "effects",
        "cue" | "linkCue" | "endCue" => "timelines",
        "ability" | "abilities" => "abilities",
        "behavior" => "behaviors",
        "archetype" => "archetypes",
        "attribute" => "attributes",
        "tags" | "tag" | "required" | "blocked" | "targetRequired" | "targetBlocked" => "tags",
        "name" => match v["kind"]
            .as_str()
            .or_else(|| v["metric"].as_str())
            .or_else(|| v["op"].as_str())?
        {
            "cast" | "canCast" | "grant" | "granted" | "casting" | "cancel" | "revoke"
            | "cooldown" | "charges" | "capacity" | "recharge" => "abilities",
            "hasTag" | "tag" | "untag" => "tags",
            "play" => "timelines",
            "attribute" | "attributeBase" => "attributes",
            "resource" => "resources",
            "component" => "components",
            "effect" | "dispel" => "effects",
            "ai" if v.get("metric").is_none() => "behaviors",
            _ => return None,
        },
        _ => return None,
    })
}
impl Graph {
    pub(super) fn edge_limit_ok(&self) -> bool {
        self.paths.len() <= 65536
    }
    pub(super) fn link(&mut self, target: String, from: &str, path: &str) {
        self.users
            .entry(target.clone())
            .or_default()
            .insert(from.into());
        self.paths
            .entry((target, from.into()))
            .or_default()
            .insert(path.into());
    }
    fn refs(&mut self, id: &str, from: &str, v: &Value, path: &str) {
        let record = |name: &str| format!("{path}/{name}");
        match v {
            Value::Object(o) => {
                for (k, x) in o {
                    if k == "name"
                        && v["metric"] == "event"
                        && let Some((kind, key)) = x.as_str().and_then(|n| n.split_once('.'))
                    {
                        let group = if kind.starts_with("OnAbility") || kind == "OnChargeRestored" {
                            Some("abilities")
                        } else if kind.starts_with("OnEffect") {
                            Some("effects")
                        } else {
                            None
                        };
                        if let Some(group) = group {
                            self.link(format!("{id}/{group}/{key}"), from, &record(k));
                        }
                    }
                    if let Some(group) = reference(v, k) {
                        for n in x
                            .as_str()
                            .into_iter()
                            .chain(x.as_array().into_iter().flatten().filter_map(Value::as_str))
                        {
                            self.link(format!("{id}/{group}/{n}"), from, &record(k));
                        }
                    }
                    if matches!(k.as_str(), "attributes" | "resources" | "components")
                        && let Some(m) = x.as_object()
                    {
                        for n in m.keys() {
                            self.link(format!("{id}/{k}/{n}"), from, &format!("{path}/{k}/{n}"));
                        }
                    }
                    if matches!(k.as_str(), "command" | "drop")
                        && let Some(n) = x.as_str().filter(|n| !n.is_empty())
                    {
                        let cmd = format!("{id}/commands/{n}");
                        if from.starts_with(&format!("{id}/abilities/")) {
                            self.definitions
                                .insert(cmd.clone(), json!({"binding":"ability","target":from}));
                            self.link(from.into(), &cmd, &record(k));
                        } else {
                            // A widget can use a command registered dynamically by Lua.
                            // A test can refer to a missing command. Preserve
                            // that edge without creating a runtime declaration.
                            if !from.starts_with("Acceptance/") && !from.starts_with("Scenarios/") {
                                self.definitions
                                    .entry(cmd.clone())
                                    .or_insert_with(|| json!({"binding":"runtime"}));
                            }
                            self.link(cmd, from, &record(k));
                        }
                    }
                    if matches!(k.as_str(), "image" | "asset" | "warhead" | "type")
                        && let Some(n) = x.as_str().filter(|n| !n.is_empty())
                    {
                        self.link(format!("@{k}/{n}"), from, &record(k));
                        let local = match k.as_str() {
                            "type" | "warhead" => format!("rulesmd.ini/{n}"),
                            "asset" => format!("artmd.ini/{n}"),
                            _ => n.to_owned(),
                        };
                        self.link(local, from, &record(k));
                    }
                    self.refs(id, from, x, &record(k));
                }
            }
            Value::Array(items) => {
                for (i, x) in items.iter().enumerate() {
                    self.refs(id, from, x, &format!("{path}/{i}"));
                }
            }
            _ => (),
        }
    }
    fn widgets(&mut self, id: &str, from: &str, items: &Value) -> Result<()> {
        for item in items.as_array().context("expected layout list")? {
            let name = content::ident(field(item, "id")?)?;
            let target = format!("{from}/{name}");
            ensure!(
                self.definitions
                    .insert(target.clone(), item.clone())
                    .is_none(),
                "ambiguous widget {target}"
            );
            self.link(target.clone(), from, &format!("/@{name}"));
            self.refs(id, &target, item, "");
            if let Some(key) = item["hotkey"].as_str().filter(|k| !k.is_empty()) {
                let hotkey = format!("@hotkey/{}", key.to_ascii_uppercase());
                self.link(target.clone(), &hotkey, "/hotkey");
                let users = self.definitions.entry(hotkey).or_insert_with(|| json!([]));
                users
                    .as_array_mut()
                    .context("expected hotkey list")?
                    .push(json!(target));
            }
        }
        Ok(())
    }
    fn nodes(&mut self, id: &str, tree: &str, value: &Value) -> Result<()> {
        if let Some(first) = value["root"].as_str() {
            self.link(format!("{tree}/nodes/{first}"), tree, "/root");
        }
        for node in value["nodes"].as_array().into_iter().flatten() {
            let name = content::ident(field(node, "id")?)?;
            let target = format!("{tree}/nodes/{name}");
            ensure!(
                self.definitions
                    .insert(target.clone(), node.clone())
                    .is_none(),
                "ambiguous behavior node {target}"
            );
            self.link(target.clone(), tree, &format!("/nodes/@{name}"));
            self.refs(id, &target, node, "");
            for child in node["children"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
            {
                self.link(format!("{tree}/nodes/{child}"), &target, "/children");
            }
        }
        Ok(())
    }
    fn document(&mut self, path: &str, data: &Value) -> Result<()> {
        if let Some(plugin) = data["plugin"].as_str() {
            self.link(format!("{plugin}/@manifest"), path, "/plugin");
            let label = data["title"]
                .as_str()
                .or_else(|| data["goal"].as_str())
                .unwrap_or("");
            self.documents.insert(
                path.to_owned(),
                (plugin.to_owned(), label.chars().take(160).collect()),
            );
        }
        if let Some(map) = data["map"]
            .as_str()
            .and_then(|m| m.strip_prefix("project/"))
        {
            self.link(format!("Maps/{map}"), path, "/map");
        }
        if path.starts_with("Acceptance/") {
            let plugin = field(data, "plugin")?;
            self.refs(plugin, path, data, "");
            for (i, t) in data["targets"].as_array().into_iter().flatten().enumerate() {
                if let Some(t) = t.as_str() {
                    self.link(catalog::canonical(t), path, &format!("/targets/{i}"));
                }
            }
            for (i, input) in data["inputs"].as_array().into_iter().flatten().enumerate() {
                if let Some(widget) = input["widget"].as_str().filter(|s| !s.is_empty()) {
                    self.link(
                        format!("{plugin}/@layout/{widget}"),
                        path,
                        &format!("/inputs/{i}/widget"),
                    );
                }
                if let Some(key) = input["key"].as_str().filter(|s| !s.is_empty()) {
                    self.link(
                        format!("@hotkey/{}", key.to_ascii_uppercase()),
                        path,
                        &format!("/inputs/{i}/key"),
                    );
                }
            }
        }
        if path == "flow.json" {
            self.flow(path, data)?;
        }
        Ok(())
    }
    fn flow(&mut self, path: &str, data: &Value) -> Result<()> {
        let owner = field(data, "plugin")?;
        for group in ["stages", "items", "difficulties"] {
            let mut previous: Option<String> = None;
            for item in data[group].as_array().into_iter().flatten() {
                let id = field(item, "id")?;
                let target = if group == "stages" {
                    format!("{path}/{id}")
                } else {
                    format!("{path}/{group}/{id}")
                };
                ensure!(
                    self.definitions
                        .insert(target.clone(), item.clone())
                        .is_none(),
                    "ambiguous flow target {target}"
                );
                self.link(target.clone(), path, &format!("/{group}/@{id}"));
                if group == "stages" {
                    self.document(&target, item)?;
                    self.link(format!("{owner}/@manifest"), &target, "/plugin");
                    // Omitting 'requires' chains to the previous stage. An
                    // explicit [] instead declares a new, independent entry.
                    if item["requires"].is_null()
                        && let Some(predecessor) = previous.take()
                    {
                        self.link(predecessor, &target, "/requires");
                    }
                    previous = Some(target.clone());
                }
                for (kind, prefix) in [("requires", ""), ("needs", "items/")] {
                    for (i, requirement) in item[kind].as_array().into_iter().flatten().enumerate()
                    {
                        if let Some(required) = requirement.as_str() {
                            self.link(
                                format!("{path}/{prefix}{required}"),
                                &target,
                                &format!("/{kind}/{i}"),
                            );
                        }
                    }
                }
            }
        }
        Ok(())
    }
    pub fn new(image: &Image) -> Result<Self> {
        let mut g = Self::default();
        for (id, roles) in &image.roles {
            for (role, file) in roles {
                if !image.files.contains_key(file) {
                    continue;
                }
                let from = format!("{id}/@{role}");
                match role.as_str() {
                    "manifest" => {
                        let manifest =
                            Manifest::parse(&image.text(file)?).map_err(anyhow::Error::msg)?;
                        ensure!(
                            manifest.id == *id,
                            "manifest id changed while reading {file}"
                        );
                        let mut requirements = BTreeMap::new();
                        for (required, version) in manifest.dependencies {
                            g.link(
                                format!("{required}/@manifest"),
                                &from,
                                &format!("/dependencies/{required}"),
                            );
                            requirements.insert(required, version.to_string());
                        }
                        for name in manifest.runtime.keys() {
                            g.link(format!("{id}/@{name}"), &from, &format!("/runtime/{name}"));
                        }
                        g.definitions.insert(from,json!({"sha256":sha256_hex(&image.files[file]),
                            "version":manifest.version.to_string(),"dependencies":requirements,
                            "conflicts":manifest.conflicts,"runtime":manifest.runtime,"settings":manifest.settings,
                            "budget":manifest.budget,"critical":manifest.critical}));
                    }
                    "data" => {
                        g.definitions
                            .insert(from, json!(sha256_hex(&image.files[file])));
                        let data = image.json(id, role)?;
                        for (group, values) in data.as_object().context("data must be an object")? {
                            let group_key = format!("{id}/{group}");
                            if GROUPS.contains(&group.as_str())
                                && let Some(items) = values.as_object()
                            {
                                for (n, v) in items {
                                    let key = format!("{group_key}/{n}");
                                    if group == "statBindings" {
                                        g.link(format!("{id}/attributes/{n}"), &key, "");
                                    }
                                    if group == "behaviors" {
                                        g.nodes(id, &key, v)?;
                                    }
                                    g.refs(id, &key, v, "");
                                    g.definitions.insert(key, v.clone());
                                }
                            } else {
                                if group == "tags"
                                    && let Some(items) = values.as_array()
                                {
                                    for t in items.iter().filter_map(Value::as_str) {
                                        g.definitions.insert(format!("{id}/tags/{t}"), json!(true));
                                    }
                                }
                                if group == "files" {
                                    for file in values
                                        .as_array()
                                        .into_iter()
                                        .flatten()
                                        .filter_map(Value::as_str)
                                    {
                                        g.link(file.to_owned(), &group_key, "");
                                    }
                                }
                                if group != "tags" {
                                    g.refs(id, &group_key, values, "");
                                }
                                g.link(
                                    group_key.clone(),
                                    &format!("{id}/@data"),
                                    &format!("/{group}"),
                                );
                                g.definitions.insert(group_key, values.clone());
                            }
                        }
                    }
                    "layout" => {
                        let layout = image.json(id, role)?;
                        g.widgets(id, &from, &layout)?;
                        g.refs(id, &from, &layout, "");
                        g.definitions.insert(from, layout);
                    }
                    "simulation" | "presentation" => {
                        g.lua.insert(from.clone());
                        g.definitions
                            .insert(from, json!(sha256_hex(&image.files[file])));
                    }
                    _ => {
                        g.definitions
                            .insert(from, json!(sha256_hex(&image.files[file])));
                    }
                }
            }
        }
        for (path, v) in &image.files {
            if path.starts_with("Acceptance/") || path == "flow.json" {
                let data: Value = serde_json::from_str(&normalized(v)?)?;
                g.document(path, &data)?;
                g.definitions.insert(path.clone(), json!(sha256_hex(v)));
                continue;
            }
            if path.starts_with("Scenarios/") {
                let data: Value = serde_json::from_str(&normalized(v)?)?;
                let owner = field(&data, "plugin")?;
                g.document(path, &data)?;
                g.refs(owner, path, &data, "");
                g.definitions.insert(path.clone(), json!(sha256_hex(v)));
            } else if !path.starts_with("Plugins/") {
                g.definitions.insert(path.clone(), json!(sha256_hex(v)));
                if !path.contains('/') {
                    g.link(path.clone(), &format!("@image/{path}"), "");
                }
            }
        }
        g.ini = catalog::ini::Directory::build(image, &mut g)?;
        ensure!(
            g.definitions.len() <= 32768 && g.edge_limit_ok(),
            "dependency graph too large"
        );
        Ok(g)
    }
    pub fn inspect(&self, p: &Value) -> Result<Value> {
        if p.get("target").is_none() {
            return Ok(
                json!({"objects":self.definitions.keys().collect::<Vec<_>>(),"edges":self.paths.len(),
                "dynamicLua":self.lua,"precision":"structured references only. Dynamic callbacks require regression tests."}),
            );
        }
        let target = catalog::canonical(field(p, "target")?);
        let target = target.as_str();
        let edge = |other: &str, paths: &BTreeSet<String>| json!({"object":other,"paths":paths,"indexed":self.definitions.contains_key(other)});
        let mut uses = Vec::new();
        let mut used_by = Vec::new();
        for ((to, from), paths) in &self.paths {
            if from == target {
                uses.push(edge(to, paths));
            }
            if to == target {
                used_by.push(edge(from, paths));
            }
        }
        ensure!(
            !uses.is_empty() || !used_by.is_empty() || self.definitions.contains_key(target),
            "unknown object"
        );
        Ok(
            json!({"target":target,"value":self.definitions.get(target),"uses":uses,"usedBy":used_by,
            "impact":self.impact(self,BTreeSet::from([target.to_owned()]))}),
        )
    }
    pub fn changes(&self, next: &Graph) -> Value {
        let mut delta: BTreeSet<_> = self
            .definitions
            .keys()
            .chain(next.definitions.keys())
            .filter(|k| self.definitions.get(*k) != next.definitions.get(*k))
            .cloned()
            .collect();
        // Moving a stage can change its implicit predecessor without
        // changing a byte of that stage's own definition.
        for edge in self.paths.keys().chain(next.paths.keys()) {
            if edge.1.starts_with("flow.json/")
                && self.paths.contains_key(edge) != next.paths.contains_key(edge)
            {
                delta.insert(edge.1.clone());
            }
        }
        self.impact(next, delta)
    }
    fn impact(&self, next: &Graph, changes: BTreeSet<String>) -> Value {
        let mut visited = changes.clone();
        let mut stack: Vec<_> = changes.iter().cloned().collect();
        while let Some(key) = stack.pop() {
            for graph in [self, next] {
                if let Some(users) = graph.users.get(&key) {
                    for name in users {
                        if visited.insert(name.clone()) {
                            stack.push(name.clone());
                        }
                    }
                }
            }
        }
        let tests = visited
            .iter()
            .filter(|k| k.starts_with("Scenarios/"))
            .collect::<Vec<_>>();
        let acceptance = visited
            .iter()
            .filter(|k| k.starts_with("Acceptance/"))
            .collect::<Vec<_>>();
        let widgets = visited
            .iter()
            .filter(|k| k.contains("/@layout/"))
            .collect::<Vec<_>>();
        let stages = visited
            .iter()
            .filter(|k| {
                k.strip_prefix("flow.json/")
                    .is_some_and(|name| !name.contains('/'))
            })
            .collect::<Vec<_>>();
        let items = visited
            .iter()
            .filter(|k| k.starts_with("flow.json/items/"))
            .collect::<Vec<_>>();
        let difficulties = visited
            .iter()
            .filter(|k| k.starts_with("flow.json/difficulties/"))
            .collect::<Vec<_>>();
        json!({"changed":changes,"affected":visited,"scenarios":tests,"acceptance":acceptance,
            "widgets":widgets,"stages":stages,"items":items,"difficulties":difficulties,
            "dynamicLua":self.lua.union(&next.lua).collect::<Vec<_>>(),"requireFullSuite":true})
    }
}
