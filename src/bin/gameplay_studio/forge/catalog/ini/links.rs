//! Project-only INI references. Registry membership and direct references
//! classify partial overrides without loading or rewriting any external MIX.
use super::super::super::index::Graph;
use super::*;

#[derive(Default)]
pub(in super::super::super) struct Directory {
    pub(in super::super) items: BTreeMap<String, Origin>,
    pub(in super::super) warnings: Vec<Value>,
    pub(in super::super) truncated: bool,
}
pub(in super::super) struct Origin {
    pub(in super::super) kind: &'static str,
    pub(in super::super) line: usize,
    pub(in super::super) lines: BTreeMap<String, usize>,
    pub(in super::super) issue: Option<String>,
}
fn registry(name: &str) -> Option<&'static str> {
    Some(match name {
        "VehicleTypes" | "InfantryTypes" | "AircraftTypes" | "BuildingTypes" => "unit",
        "Warheads" => "warhead",
        "WeaponTypes" => "weapon",
        "SuperWeaponTypes" => "superweapon",
        "Animations" => "animation",
        "ProjectileTypes" => "projectile",
        _ => return None,
    })
}
fn classify(file: &str, name: &str, part: &Section) -> &'static str {
    if file == "artmd.ini" {
        return "art";
    }
    if file != "rulesmd.ini" {
        return "section";
    }
    if registry(name).is_some() {
        return "registry";
    }
    let has = |fields: &[&str]| fields.iter().any(|k| part.keys.contains_key(*k));
    if has(&["Verses", "CellSpread", "InfDeath", "AnimList"]) {
        "warhead"
    } else if has(&[
        "Primary",
        "Secondary",
        "ElitePrimary",
        "TechLevel",
        "Strength",
        "Cost",
    ]) {
        "unit"
    } else if has(&["Damage", "Projectile", "Warhead", "Burst"]) {
        "weapon"
    } else if has(&["AA", "AG", "Arcing", "Inviso"]) {
        "projectile"
    } else {
        "section"
    }
}

type Assets = BTreeMap<String, Vec<String>>;
fn assets(image: &Image) -> Assets {
    let mut result = Assets::new();
    for key in image.files.keys() {
        if !key.contains('/')
            && content::role_kind(image, key) == "resource"
            && let Some((stem, _)) = key.rsplit_once('.')
        {
            for alias in [key, stem] {
                result
                    .entry(alias.to_ascii_lowercase())
                    .or_default()
                    .push(key.to_owned());
            }
        }
    }
    result
}
fn link_assets(g: &mut Graph, files: &Assets, from: &str, name: &str, path: &str) {
    if let Some(matches) = files.get(&name.to_ascii_lowercase()) {
        for file in matches {
            g.link(file.clone(), from, path);
        }
    }
}
fn refs(
    g: &mut Graph,
    files: &Assets,
    file: &str,
    name: &str,
    key: &str,
    value: &Value,
    types: &mut BTreeMap<String, &'static str>,
) {
    let Some(text) = value.as_str() else { return };
    let owner = format!("{file}/{name}");
    let path = format!("/{key}");
    let ty = if file == "rulesmd.ini" {
        registry(name).or_else(|| match key {
            "Explosion" | "DestroyAnim" | "AnimList" | "Anim" => "animation".into(),
            "Prerequisite" | "PrerequisiteOverride" => "unit".into(),
            _ => fields::reference(file, key),
        })
    } else {
        fields::reference(file, key)
    };
    let Some(kind) = ty else { return };
    for id in text.split(',').map(str::trim) {
        if !token(id) || id.eq_ignore_ascii_case("none") || id.eq_ignore_ascii_case("<none>") {
            continue;
        }
        match kind {
            "asset" => link_assets(g, files, &owner, id, &path),
            "art" => {
                g.link(format!("artmd.ini/{id}"), &owner, &path);
                link_assets(g, files, &owner, id, &path);
            }
            _ => {
                types.entry(id.to_owned()).or_insert(kind);
                g.link(format!("rulesmd.ini/{id}"), &owner, &path);
                if kind == "animation" {
                    g.link(format!("artmd.ini/{id}"), &owner, &path);
                    link_assets(g, files, &owner, id, &path);
                }
            }
        }
    }
}
impl Directory {
    fn warn(&mut self, file: &str, line: usize, msg: &str) {
        if self.warnings.len() < 128 {
            self.warnings
                .push(json!({"file":file,"line":line,"message":msg}));
        } else {
            self.truncated = true;
        }
    }
    pub(in super::super::super) fn build(image: &Image, g: &mut Graph) -> Result<Self> {
        let mut result = Self::default();
        let mut types = BTreeMap::new();
        let files = assets(image);
        // SDK asset names refer to a basename or a stem, case-insensitively.
        // Connect only actual references, retaining the original spelling.
        for alias in g
            .users
            .keys()
            .filter(|s| s.starts_with("@asset/") || s.starts_with("@image/"))
            .cloned()
            .collect::<Vec<_>>()
        {
            if let Some((_, stem)) = alias.split_once('/') {
                link_assets(g, &files, &alias, stem, "");
            }
        }
        for file in ["artmd.ini", "rulesmd.ini", "aimd.ini", "mod.ini"] {
            let Some(raw) = image.files.get(file) else {
                continue;
            };
            if image.roles.contains_key(file) {
                result.warn(
                    file,
                    0,
                    "identifier collides with a plugin; INI object edits disabled",
                );
                continue;
            }
            let doc = match parse(raw) {
                Ok(doc) => doc,
                Err(e) => {
                    result.warn(file, 0, &e.to_string());
                    result.truncated = true;
                    continue;
                }
            };
            for (line, issue) in doc.notices {
                result.warn(file, line, issue);
            }
            for (name, part) in doc.sections {
                let key = format!("{file}/{name}");
                let kind = classify(file, &name, &part);
                let issue = part.issue.clone();
                if let Some(reason) = &issue {
                    result.warn(file, part.line, &format!("[{name}] {reason}"));
                }
                let value = part.values(raw, file);
                for (field, v) in value.as_object().context("expected section")? {
                    refs(g, &files, file, &name, field, v, &mut types);
                    ensure!(g.edge_limit_ok(), "too many INI references");
                }
                // No explicit Image means the object usually resolves its own art.
                // Record the fallback only for a matching local section or file.
                if !part.keys.contains_key("Image") && matches!(file, "rulesmd.ini" | "artmd.ini") {
                    link_assets(g, &files, &key, &name, "");
                    if file == "rulesmd.ini"
                        && result.items.contains_key(&format!("artmd.ini/{name}"))
                    {
                        g.link(format!("artmd.ini/{name}"), &key, "");
                    }
                }
                g.link(key.clone(), file, "");
                result.items.insert(
                    key.clone(),
                    Origin {
                        kind,
                        line: part.line,
                        lines: part.keys.into_iter().map(|(k, e)| (k, e.line)).collect(),
                        issue,
                    },
                );
                g.definitions.insert(key, value);
            }
        }
        for (name, kind) in types {
            if let Some(info) = result.items.get_mut(&format!("rulesmd.ini/{name}"))
                && info.kind == "section"
            {
                info.kind = kind;
            }
        }
        Ok(result)
    }
}
