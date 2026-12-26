//! The menu remembers which profile to open. This preference never affects
//! explicit API calls, the profile version, the game or the published package.
use super::*;

const NAMES: [&str; 3] = ["default", "second", "third"];

pub(super) fn definition(ws: &Workspace) -> Result<Option<Campaign>> {
    if let Some(package) = &ws.package {
        return Ok(Some(Campaign::read(
            package
                .image
                .files
                .get("flow.json")
                .context("no campaign")?,
        )?));
    }
    if !check_path(&ws.root, Path::new("flow.json"), true)? {
        return Ok(None);
    }
    Ok(Some(Campaign::read(&read_bounded(
        &ws.root.join("flow.json"),
        LIMIT,
    )?)?))
}

pub(in super::super) fn entries(ws: &Workspace) -> Result<Value> {
    let Some(c) = definition(ws)? else {
        return Ok(json!({"available":false,"slots":[]}));
    };
    let slots = NAMES.map(|name| {
        Slot::query(ws, &c, name).and_then(|p| p.summary(&c))
            .unwrap_or_else(|e| json!({"slot":name,"error":format!("{e:#}").chars().take(300).collect::<String>()}))
    });
    Ok(json!({"available":true,"id":c.id,"season":c.season,"slots":slots}))
}

pub(in super::super) fn saved(ws: &Workspace) -> Option<String> {
    let home = transaction::home(ws).ok()?;
    let bytes = read_bounded(&home.join("menu-slot.txt"), 16).ok()?;
    let value = std::str::from_utf8(&bytes).ok()?;
    NAMES.contains(&value).then(|| value.to_owned())
}

pub(in super::super) fn remember(ws: &Workspace, name: &str) -> Result<()> {
    ensure!(NAMES.contains(&name), "unknown menu slot");
    let home = transaction::home(ws)?;
    let path = Path::new("menu-slot.txt");
    if check_path(&home, path, true)? {
        ensure!(
            plain(&home.join(path))?.is_file(),
            "invalid slot preference"
        );
    }
    replace_file(&home.join(path), name.as_bytes())
}
