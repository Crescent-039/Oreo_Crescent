//! Stable selectors for the SDK arrays whose entries have an identity.
//! Resolve each selector against the latest staged bytes, never against
//! an index captured from the pre-edit project.
use super::*;
use content::{Image, ident, modify};

pub(in super::super) fn handles(target: &str) -> bool {
    let fields = target.split('/').take(5).collect::<Vec<_>>();
    match fields.as_slice() {
        ["flow.json", _, ..] | [_, "@layout", _, ..] => true,
        [_, "behaviors", _, "nodes", name] | [_, "tags" | "$layout", name, ..] => {
            ident(name).is_ok()
        }
        _ => false,
    }
}

fn identifier(item: &Value, tag: bool) -> Result<&str> {
    if tag {
        ident(item.as_str().context("expected tag identifier")?)
    } else {
        ident(field(item, "id")?)
    }
}
fn positions(values: &[Value], tag: bool) -> Result<BTreeMap<&str, usize>> {
    let mut result = BTreeMap::new();
    for (i, value) in values.iter().enumerate() {
        let name = identifier(value, tag)?;
        ensure!(result.insert(name, i).is_none(), "ambiguous id {name}");
    }
    Ok(result)
}
fn mutate(values: &mut Vec<Value>, name: &str, tag: bool, p: &Value) -> Result<()> {
    let op = field(p, "op")?;
    ensure!(
        matches!(op, "create" | "set" | "remove" | "append"),
        "invalid operation on named element"
    );
    let ids = positions(values, tag)?;
    let current = ids.get(name).copied();
    let before = p.get("before").is_some();
    let after = p.get("after").is_some();
    ensure!(!(before && after), "choose before or after");
    let whole = p.get("path").is_none();
    if op == "create" && whole {
        ensure!(current.is_none(), "conflict: duplicate id {name}");
        ensure!(p.get("expected").is_none(), "create checks absence");
        let mut pos = values.len();
        if before || after {
            let anchor = field(p, if before { "before" } else { "after" })?;
            pos = *ids
                .get(anchor)
                .with_context(|| format!("missing anchor id {anchor}"))?
                + usize::from(after);
        }
        let new = if tag {
            ensure!(p["value"] == true, "create a named tag with value true");
            json!(name)
        } else {
            ensure!(
                identifier(&p["value"], false)? == name,
                "value.id must match target"
            );
            p["value"].clone()
        };
        values.insert(pos, new);
        return Ok(());
    }
    ensure!(
        !before && !after,
        "position only applies to creating a named element"
    );
    let pos = current.with_context(|| format!("unknown id {name}"))?;
    let expected = p.get("expected");
    if whole && op == "remove" {
        ensure!(p.get("value").is_none(), "remove takes no value");
        let old = if tag {
            &Value::Bool(true)
        } else {
            &values[pos]
        };
        ensure!(
            expected.is_none_or(|x| x == old),
            "conflict: expected value changed at {name}"
        );
        values.remove(pos);
        return Ok(());
    }
    ensure!(!tag, "tags support create and remove only");
    let path = if whole {
        vec![]
    } else {
        field(p, "path")?
            .strip_prefix('/')
            .context("use /field/subfield")?
            .split('/')
            .collect::<Vec<_>>()
    };
    let patch = if op == "remove" {
        ensure!(p.get("value").is_none(), "remove takes no value");
        Value::Null
    } else {
        p.get("value").context("missing value")?.clone()
    };
    modify(&mut values[pos], &path, op, expected, patch)?;
    ensure!(
        identifier(&values[pos], false)? == name,
        "stable id cannot be reassigned; create the new id and remove the old one in one plan"
    );
    Ok(())
}

pub(in super::super) fn edit(image: &mut Image, p: &Value) -> Result<()> {
    object(p, "op target path? value? expected? before? after?")?;
    let target = field(p, "target")?;
    let parts = target.split('/').collect::<Vec<_>>();
    if parts[0] == "flow.json" {
        ensure!(
            !image.roles.contains_key("flow.json"),
            "ambiguous flow identifier"
        );
        let (group, id) = match parts.as_slice() {
            [_, id] => ("stages", *id),
            [_, group @ ("difficulties" | "items"), id] => (*group, *id),
            _ => bail!("use flow.json/<stage> or flow.json/<items|difficulties>/<id>"),
        };
        let mut flow: Value = serde_json::from_str(&image.text("flow.json")?)?;
        let fields = flow.as_object_mut().context("expected flow object")?;
        let entries = fields
            .entry(group)
            .or_insert_with(|| json!([]))
            .as_array_mut()
            .context("expected flow array")?;
        mutate(entries, ident(id)?, false, p)?;
        return image.write_json("flow.json".to_owned(), &flow);
    }
    let plugin = ident(parts[0])?;
    let role = if matches!(parts[1], "@layout" | "$layout") {
        "layout"
    } else {
        "data"
    };
    let mut json = image.json(plugin, role)?;
    let (array, name, tag) = match parts.as_slice() {
        [_, "@layout" | "$layout", id] => (&mut json, *id, false),
        [_, "behaviors", tree, "nodes", id] => {
            let value = json
                .get_mut("behaviors")
                .and_then(|v| v.get_mut(*tree))
                .and_then(|v| v.get_mut("nodes"))
                .context("unknown behavior or missing nodes")?;
            (value, *id, false)
        }
        [_, "tags", id] => {
            let dict = json.as_object_mut().context("data must be an object")?;
            (dict.entry("tags").or_insert_with(|| json!([])), *id, true)
        }
        _ => bail!("invalid stable target, put the field in path"),
    };
    mutate(
        array.as_array_mut().context("expected array")?,
        ident(name)?,
        tag,
        p,
    )?;
    image.write_json(image.role(plugin, role)?.to_owned(), &json)
}
