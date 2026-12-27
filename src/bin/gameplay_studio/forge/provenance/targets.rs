//! Resolve the same slot for inspection and editing, by stable identifier.
//! The skill variant changes its command button, never the simulated effect.
use super::*;
use vera20k_core::sim::gameplay_sdk::presentation::{Hud, Kind};

pub(super) struct Skill {
    pub(super) ability: String,
    pub(super) command: String,
}

pub(super) enum Slot {
    Widget {
        plugin: String,
        widget: String,
        skill: Option<Skill>,
    },
    Unit {
        section: String,
        size: Option<u64>,
    },
    Missing,
}

fn nonempty(s: &str) -> Option<&str> {
    (!s.is_empty()).then_some(s)
}
fn part(v: &Value, key: &str) -> Result<String> {
    Ok(content::ident(field(v, key)?)?.to_owned())
}

pub(super) fn registration(image: &Image) -> Result<BTreeMap<String, Vec<String>>> {
    let mut table = BTreeMap::<String, Vec<String>>::new();
    for (id, roles) in &image.roles {
        if !roles.contains_key("data") {
            continue;
        }
        let data = image.json(id, "data")?;
        for file in data["files"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
        {
            table
                .entry(file.to_string())
                .or_default()
                .push(id.to_string());
        }
    }
    Ok(table)
}

fn ini<'a>(g: &'a Graph, file: &str, section: &str) -> Option<&'a Value> {
    g.definitions.get(&format!("{file}/{section}"))
}

pub(super) fn model_for(g: &Graph, section: &str) -> Option<String> {
    let source = ini(g, "rulesmd.ini", section)?;
    let stem = source["Image"]
        .as_str()
        .and_then(nonempty)
        .unwrap_or(section);
    let art = ini(g, "artmd.ini", stem)?;
    if art["Voxel"] == true {
        let model = art["Model"].as_str().and_then(nonempty);
        if let Some(file) = model
            && art["ModelSize"]
                .as_str()
                .and_then(|s| s.parse::<u32>().ok())
                .is_some_and(|n| (1..=1536).contains(&n))
        {
            return Some(file.to_owned());
        }
        return Some(format!("{stem}.vxl"));
    }
    let stem = art["Image"].as_str().and_then(nonempty).unwrap_or(stem);
    Some(format!("{stem}.shp"))
}

pub(super) fn widget_kind(kind: &str) -> bool {
    matches!(kind, "image" | "button")
}

impl Slot {
    pub(super) fn resolve(image: &Image, g: &Graph, t: &Value) -> Result<Self> {
        match field(t, "kind")? {
            "ui" => {
                object(t, "kind plugin widget")?;
                Ok(Self::Widget {
                    plugin: part(t, "plugin")?,
                    widget: part(t, "widget")?,
                    skill: None,
                })
            }
            "skill" => {
                object(t, "kind plugin ability widget?")?;
                let plugin = part(t, "plugin")?;
                let ability = part(t, "ability")?;
                // Read the actual nested declaration. An arbitrary top-level
                // data key like "abilities/Pulse" is not a registered ability.
                if image.role(&plugin, "data").is_err() {
                    return Ok(Self::Missing);
                }
                let data = image.json(&plugin, "data")?;
                let Some(command) = data["abilities"][&ability]["command"]
                    .as_str()
                    .and_then(nonempty)
                else {
                    return Ok(Self::Missing);
                };
                let widget = if t.get("widget").is_some() {
                    part(t, "widget")?
                } else {
                    let Some(layout) = g.definitions.get(&format!("{plugin}/@layout")) else {
                        return Ok(Self::Missing);
                    };
                    let mut widgets = layout
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter(|w| w["command"] == command && w["kind"] == "button")
                        .filter_map(|w| w["id"].as_str());
                    let Some(name) = widgets.next() else {
                        return Ok(Self::Missing);
                    };
                    ensure!(
                        widgets.next().is_none(),
                        "ambiguous ability buttons, specify widget"
                    );
                    name.to_owned()
                };
                Ok(Self::Widget {
                    plugin,
                    widget,
                    skill: Some(Skill {
                        ability,
                        command: command.into(),
                    }),
                })
            }
            "unit" => {
                object(t, "kind section modelSize?")?;
                let size = if t.get("modelSize").is_some() {
                    Some(number(t, "modelSize", 1, 1536, 1)?)
                } else {
                    None
                };
                let section = part(t, "section")?;
                if !image.files.contains_key("rulesmd.ini")
                    || !image.files.contains_key("artmd.ini")
                {
                    return Ok(Self::Missing);
                }
                Ok(Self::Unit { section, size })
            }
            _ => bail!("expected a ui, skill or unit target"),
        }
    }

    pub(super) fn registered(&self, image: &Image, file: &str) -> Result<bool> {
        let index = registration(image)?;
        let users = index.get(file);
        Ok(match self {
            Self::Widget { plugin, .. } => users.is_some_and(|ids| ids.contains(plugin)),
            _ => users.is_some(),
        })
    }

    fn node<'a>(&self, g: &'a Graph) -> Option<&'a Value> {
        match self {
            Self::Widget {
                plugin,
                widget,
                skill,
            } => {
                let w = g.definitions.get(&format!("{plugin}/@layout/{widget}"))?;
                if !w["kind"].as_str().is_some_and(widget_kind)
                    || skill
                        .as_ref()
                        .is_some_and(|s| w["kind"] != "button" || w["command"] != s.command)
                {
                    return None;
                }
                Some(w)
            }
            Self::Unit { section, .. } => {
                let body = ini(g, "rulesmd.ini", section)?;
                let registered = [
                    "VehicleTypes",
                    "AircraftTypes",
                    "BuildingTypes",
                    "InfantryTypes",
                ]
                .into_iter()
                .filter_map(|list| ini(g, "rulesmd.ini", list))
                .filter_map(Value::as_object)
                .any(|rows| rows.values().any(|id| id == section));
                (registered
                    || ["Strength", "Primary", "Secondary", "TechLevel"]
                        .iter()
                        .any(|k| body.get(k).is_some()))
                .then_some(body)
            }
            Self::Missing => None,
        }
    }

    pub(super) fn current(&self, g: &Graph) -> Option<String> {
        let row = self.node(g)?;
        match self {
            Self::Widget { .. } => row["image"].as_str().and_then(nonempty).map(str::to_owned),
            Self::Unit { section, .. } => model_for(g, section),
            Self::Missing => None,
        }
    }

    fn same_model_size(&self, g: &Graph, expected: &str) -> bool {
        if let Self::Unit {
            section,
            size: Some(n),
        } = self
        {
            let Some(source) = self.node(g) else {
                return false;
            };
            let stem = source["Image"]
                .as_str()
                .and_then(nonempty)
                .unwrap_or(section);
            return expected.to_ascii_lowercase().ends_with(".glb")
                && ini(g, "artmd.ini", stem).is_some_and(|v| v["ModelSize"] == n.to_string());
        }
        true
    }

    pub(super) fn status(&self, image: &Image, g: &Graph, expected: &str) -> Result<&'static str> {
        if self.node(g).is_none() {
            return Ok("missing-target");
        }
        if !image.files.contains_key(expected) {
            return Ok("missing-file");
        }
        if !self.registered(image, expected)? {
            return Ok("unregistered");
        }
        Ok(match self.current(g) {
            Some(actual)
                if actual.eq_ignore_ascii_case(expected) && self.same_model_size(g, expected) =>
            {
                "matched"
            }
            Some(_) => "mismatch",
            None => "unbound",
        })
    }

    pub(super) fn packed(
        &self,
        huds: &[Hud],
        image: &Image,
        expected: &str,
    ) -> Result<Option<String>> {
        match self {
            Self::Widget {
                plugin,
                widget,
                skill,
            } => {
                let Some(w) = huds
                    .iter()
                    .find(|h| h.id == *plugin)
                    .and_then(|h| h.widgets.iter().find(|w| w.id == *widget))
                else {
                    return Ok(None);
                };
                if !matches!(w.kind, Kind::Button | Kind::Image)
                    || skill
                        .as_ref()
                        .is_some_and(|s| w.kind != Kind::Button || w.command != s.command)
                {
                    return Ok(None);
                }
                Ok(nonempty(&w.image).map(str::to_owned))
            }
            Self::Unit { .. } => {
                let graph = Graph::new(image)?;
                Ok(if self.same_model_size(&graph, expected) {
                    self.current(&graph)
                } else {
                    None
                })
            }
            Self::Missing => Ok(None),
        }
    }

    pub(super) fn draw<'a>(&self, hud: &'a Value) -> Option<&'a Value> {
        match self {
            Self::Widget { plugin, widget, .. } => hud["images"]
                .as_array()?
                .iter()
                .find(|v| v["plugin"] == *plugin && v["widget"] == *widget),
            _ => None,
        }
    }

    pub(super) fn verify_pose(&self, image: &Image, stem: &str, details: &Value) -> Result<()> {
        let hva = format!("{stem}.hva");
        let entry = image
            .files
            .iter()
            .find(|(s, _)| s.eq_ignore_ascii_case(&hva))
            .context("VXL requires a matching registered HVA")?;
        ensure!(self.registered(image, entry.0)?, "unregistered HVA");
        let animation = assets::inspect_binding(entry.0, entry.1)?;
        let body = details["sections"]
            .as_array()
            .context("missing VXL sections")?;
        let pose = animation["sections"]
            .as_array()
            .context("missing HVA sections")?;
        ensure!(
            body.len() == pose.len()
                && body.iter().zip(pose).all(|(a, b)| a
                    .as_str()
                    .zip(b.as_str())
                    .is_some_and(|(a, b)| a.eq_ignore_ascii_case(b))),
            "HVA and VXL sections must match in name and order"
        );
        Ok(())
    }

    pub(super) fn edits(
        &self,
        image: &Image,
        g: &Graph,
        file: &str,
        details: &Value,
    ) -> Result<Vec<Value>> {
        let source = self
            .node(g)
            .context("no editable matching target or incompatible widget kind/command")?;
        let (stem, extension) = file
            .rsplit_once('.')
            .context("asset must have an extension")?;
        let ext = extension.to_ascii_lowercase();
        let mut edits = Vec::new();
        let mut put = |target: &str, fields: &Value, name: &str, value: Value| {
            let path = format!("/{name}");
            match fields.get(name) {
                Some(before) if *before != value => edits.push(
                    json!({"op":"set","target":target,"path":path,"expected":before,"value":value}),
                ),
                None => {
                    edits.push(json!({"op":"create","target":target,"path":path,"value":value}))
                }
                _ => {}
            }
        };
        match self {
            Self::Widget { plugin, widget, .. } => {
                ensure!(
                    matches!(ext.as_str(), "png" | "dds" | "webp"),
                    "HUD images require PNG, WebP or DDS"
                );
                put(
                    &format!("{plugin}/@layout/{widget}"),
                    source,
                    "image",
                    json!(file),
                );
            }
            Self::Unit { section, size } => {
                ensure!(
                    matches!(ext.as_str(), "vxl" | "shp" | "glb"),
                    "unit body expects VXL, SHP or GLB"
                );
                ensure!(
                    stem.len() <= 24 && content::ident(stem).is_ok(),
                    "unit basename exceeds the native image name limit"
                );
                ensure!(
                    size.is_some() == (ext == "glb"),
                    "supply modelSize in leptons for GLB only"
                );
                if ext == "vxl" {
                    self.verify_pose(image, stem, details)?;
                }
                let art = format!("artmd.ini/{stem}");
                let expected = if let Some(size) = size {
                    json!({"Voxel":true,"Model":file,"ModelSize":size.to_string()})
                } else {
                    json!({"Voxel":ext=="vxl"})
                };
                if let Some(existing) = g.definitions.get(&art) {
                    for (key, value) in expected.as_object().context("art fields")? {
                        let default_shp =
                            key == "Voxel" && ext == "shp" && existing.get(key).is_none();
                        ensure!(
                            default_shp || existing.get(key) == Some(value),
                            "shared ART section {art} has incompatible {key}. Use a distinct asset basename"
                        );
                    }
                    ensure!(
                        ext != "vxl" || existing.get("Model").is_none(),
                        "existing GLB has priority over VXL"
                    );
                    ensure!(
                        ext != "shp"
                            || existing["Image"]
                                .as_str()
                                .is_none_or(|s| s.eq_ignore_ascii_case(stem)),
                        "the ART section resolves a different SHP"
                    );
                } else {
                    ensure!(
                        ext != "shp",
                        "SHP requires a compatible project ART section with its original sequence data"
                    );
                    edits.push(json!({"op":"create","target":art,"value":expected}));
                }
                let name = format!("rulesmd.ini/{section}");
                if source["Image"] != stem {
                    let mut edit =
                        json!({"op":"create","target":name,"path":"/Image","value":stem});
                    if let Some(value) = source.get("Image") {
                        edit["op"] = json!("set");
                        edit["expected"] = value.clone();
                    }
                    edits.push(edit);
                }
            }
            Self::Missing => bail!("missing target"),
        }
        Ok(edits)
    }
}
