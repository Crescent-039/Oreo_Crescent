//! Explicit Story Workshop preflight. Static --check stays syntax-only.
//! Run registration in an isolated SDK VM. Leave map actions to actual trials.
use super::{Project, check, scene::Scene};
use serde_json::{Value, json};
use std::path::Path;

fn validate_track(v: &Value) -> Result<(), String> {
    serde_json::from_value::<Scene>(v.clone())
        .map_err(|e| e.to_string())?
        .validate()
}

fn page_shot(page: &Value, skies: &Value) -> Result<(), String> {
    let Some(mut shot) = page.get("shot").cloned() else {
        return Ok(());
    };
    let plan = shot.as_object_mut().ok_or("shot must be an object")?;
    plan.entry("frames")
        .or_insert_with(|| page.get("frames").cloned().unwrap_or(json!(90)));
    // The radio resolves a numbered subject to its local actor, retaining
    // the authored fallback waypoint. It never accepts a raw entity handle.
    if let Some(keys) = plan.get_mut("camera").and_then(Value::as_array_mut) {
        for key in keys {
            let key = key.as_object_mut().ok_or("expected a camera key")?;
            if key.contains_key("follow") {
                return Err("use a subject ID, not a runtime handle".into());
            }
            if let Some(id) = key.remove("subject")
                && !matches!(id.as_u64(), Some(1..=4))
            {
                return Err("subject must be in 1..4".into());
            }
        }
    }
    if let Some(keys) = plan.get_mut("weather").and_then(Value::as_array_mut) {
        for frame in keys {
            let frame = frame.as_object_mut().ok_or("expected a weather key")?;
            if let Some(name) = frame.remove("sky") {
                let sky = name
                    .as_str()
                    .and_then(|id| skies.get(id))
                    .and_then(Value::as_object)
                    .ok_or_else(|| format!("unknown sky {name}"))?;
                for (key, base) in sky {
                    if key == "args" && frame.contains_key(key) {
                        let args = frame[key]
                            .as_object_mut()
                            .ok_or("expected filter arguments")?;
                        for (k, v) in base.as_object().ok_or("expected preset arguments")? {
                            args.entry(k.clone()).or_insert_with(|| v.clone());
                        }
                    } else {
                        frame.entry(key.clone()).or_insert_with(|| base.clone());
                    }
                }
            }
        }
    }
    validate_track(&shot)
}

pub fn validate(root: &Path) -> Result<(String, u64), String> {
    let report = check::validate_directory(root)?;
    let project = Project::read(root)?;
    let legacy = if root.join("rules.lua").exists() {
        Some(super::read_text(root, "rules.lua", super::MAX_PROJECT)?)
    } else {
        None
    };
    for plugin in &project.plugins {
        let content = &plugin.data["hud"];
        if plugin.id == "story.radio" {
            if let Some(nodes) = content["nodes"].as_array() {
                for node in nodes {
                    page_shot(node, &content["skies"])
                        .map_err(|e| format!("story.radio / {} · {e}", node["id"]))?;
                }
            }
        }
        if let Some(list) = content.get("storyClips") {
            for (i, clip) in list
                .as_array()
                .ok_or("storyClips must be a list")?
                .iter()
                .enumerate()
            {
                validate_track(clip)
                    .map_err(|e| format!("{} / storyClips[{}] · {e}", plugin.id, i + 1))?;
            }
        }
    }
    let bytes = project
        .bundle(legacy.as_deref().map(str::as_bytes))?
        .ok_or("missing story plugin")?;
    let cost = vera20k_wasm_ext::check_gameplay_init(&bytes, crate::sim::ext_modules::ONCE_BUDGET)?;
    Ok((report, cost))
}

#[cfg(all(test, tests_sim_c_g))]
mod tests {
    use super::*;

    #[test]
    fn shot_preflight_applies_weather_then_checks_overrides_and_subjects() {
        let mut page = json!({"id":"alarm","frames":30,"shot":{"mode":"guide",
            "camera":[{"subject":1,"waypoint":6,"at":0}],
            "weather":[{"at":0,"sky":"fog","snow":120}]}});
        let skies = json!({"fog":{"snow":80,"ambient":45}});
        page_shot(&page, &skies).unwrap();
        page["shot"]["weather"][0]["snow"] = json!(205);
        assert!(page_shot(&page, &skies).unwrap_err().contains("snow"));
        page["shot"]["weather"][0]
            .as_object_mut()
            .unwrap()
            .remove("snow");
        assert!(page_shot(&page, &Value::Null).is_err());
        page["shot"]["camera"][0]["subject"] = json!(8);
        assert!(page_shot(&page, &skies).is_err());
    }

    #[test]
    fn registration_catches_bad_data_without_running_the_match() {
        let tmp = tempfile::tempdir().unwrap();
        let p = super::super::tests::plugin(tmp.path(), "Suite", "suite", "");
        std::fs::write(tmp.path().join("mod.ini"), "[Mod]\nName=Test\n").unwrap();
        std::fs::write(
            p.join("logic.lua"),
            "function on_start() error('no scenario') end",
        )
        .unwrap();
        assert!(validate(tmp.path()).unwrap().1 > 0);
        std::fs::write(p.join("logic.lua"), "error('undefined shot here')").unwrap();
        check::validate_directory(tmp.path()).unwrap();
        assert!(
            validate(tmp.path())
                .unwrap_err()
                .contains("undefined shot here")
        );
    }
}
