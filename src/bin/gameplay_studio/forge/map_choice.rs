//! A recommendation is a hint from an authored definition, never permission
//! to load a file. Only reorder IDs already in the trusted map inventory.
use super::*;

pub(in super::super) fn prefer(ws: &Workspace, maps: &mut [String]) -> Option<Value> {
    let mut promote = |id: &str, kind: &str, source: &str| {
        let at = maps.iter().position(|name| name == id)?;
        maps[..=at].rotate_right(1);
        Some(json!({"id":id,"kind":kind,"source":source}))
    };
    if let Some(id) = flow::opening_map(ws)
        && let Some(chosen) = promote(&id, "campaign", "flow.json")
    {
        return Some(chosen);
    }
    // Look at bounded definitions only. A broken or missing case remains
    // diagnosable by project.check but must not make the map picker unusable.
    for folder in ["Acceptance", "Scenarios"] {
        let Ok(files) = ws.test_files(folder) else {
            continue;
        };
        for (name, path) in files {
            let Ok(raw) = read_bounded(&path, 128 << 10) else {
                continue;
            };
            let (kind, id) = if folder == "Acceptance" {
                let Some(stem) = name.strip_suffix(".json") else {
                    continue;
                };
                if content::ident(stem).is_err() {
                    continue;
                }
                ("acceptance", acceptance::case_map(&raw))
            } else {
                ("scenario", scenario::Trial::parse(&raw).map(|p| p.map))
            };
            if let Ok(id) = id
                && let Some(chosen) = promote(&id, kind, &format!("{folder}/{name}"))
            {
                return Some(chosen);
            }
        }
    }
    None
}

#[cfg(test)]
#[test]
fn gameplay_studio_recommends_only_declared_available_maps() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("Mods").join("Demo");
    create_project(&path)?;
    let game = dir.path().join("Oreo.exe");
    fs::write(&game, b"test stub")?;
    fs::create_dir(dir.path().join("Maps"))?;
    fs::write(dir.path().join("Maps/world.map"), b"map")?;
    let ws = Workspace::open(&path, Some(&game), false)?;
    let base = ws.map_list()?;
    assert!(base["recommendation"].is_null());
    fs::create_dir_all(path.join("Scenarios"))?;
    fs::write(path.join("Scenarios/broken.json"), b"broken")?;
    fs::write(
        path.join("Scenarios/example.json"),
        include_bytes!("../../../../examples/gameplay/EngineLab/Scenarios/arc.json"),
    )?;
    let suggested = ws.map_list()?;
    assert_eq!(suggested["maps"][0], "sample/breakwater.map");
    assert_eq!(suggested["recommendation"]["kind"], "scenario");
    assert!(
        suggested["maps"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "game/world.map")
    );
    fs::create_dir_all(path.join("Acceptance"))?;
    fs::write(
        path.join("Acceptance/mirror.json"),
        include_bytes!("../../../../examples/gameplay/AegisLab/Acceptance/mirror.json"),
    )?;
    // The sample's missing project/range.map must not be inserted by a hint.
    assert_eq!(ws.map_list()?, suggested);
    fs::create_dir_all(path.join("Maps"))?;
    fs::write(path.join("Maps/range.map"), b"map")?;
    let choice = ws.map_list()?;
    assert_eq!(choice["maps"][0], "project/range.map");
    assert_eq!(choice["recommendation"]["kind"], "acceptance");
    fs::write(
        path.join("flow.json"),
        include_bytes!("../../../../examples/gameplay/SignalRun/flow.json"),
    )?;
    let campaign = ws.map_list()?;
    assert_eq!(campaign["maps"][0], "sample/breakwater.map");
    assert_eq!(campaign["recommendation"]["kind"], "campaign");
    Ok(())
}
