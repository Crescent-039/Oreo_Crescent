//! Bounded input for the hidden, verified offline Studio driver. There are
//! deliberately no window handles, OS keys, filenames or shell operations.
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};

#[derive(Deserialize, Serialize, Debug, Clone)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(crate) struct Script {
    pub plugin: String,
    pub size: [u32; 2],
    pub inputs: Vec<Edge>,
}

#[derive(Deserialize, Serialize, Debug, Clone)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(crate) struct Edge {
    pub frame: u32,
    /// The actor/assertion plug-in can differ from the owner of a HUD control.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub plugin: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub turn: Option<Turn>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dialogue: Option<Dialogue>,
    pub op: String,
    pub widget: Option<String>,
    pub item: Option<i32>,
    pub point: Option<[i32; 2]>,
    pub to: Option<[i32; 2]>,
    pub to_item: Option<i32>,
    pub button: Option<String>,
    pub key: Option<String>,
    pub command: Option<String>,
    pub arg: Option<i32>,
    pub enabled: Option<bool>,
    pub visible: Option<bool>,
    pub text: Option<String>,
    pub min_selected: Option<u32>,
}

/// Decisions are restricted to buttons in the rendered HUD. There is
/// deliberately no widget name, game command, input point or script payload.
#[derive(Deserialize, Serialize, Debug, Clone)]
#[serde(deny_unknown_fields)]
pub(crate) struct Turn {
    pub policy: String,
    pub choice: Option<u16>,
}

/// Adaptive script for the isolated workshop player. Only visible radio
/// controls are eligible. There are no command names or coordinates here.
#[derive(Deserialize, Serialize, Debug, Clone)]
#[serde(deny_unknown_fields)]
pub(crate) struct Dialogue {
    pub answers: std::collections::BTreeMap<u16, u8>,
    pub delay: u32,
    pub advance: bool,
    pub skip: bool,
}

impl Script {
    pub(crate) fn validate(&self, frames: u32) -> Result<()> {
        let name = |s: &str| {
            (1..=64).contains(&s.len())
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
        };
        let [width, height] = self.size;
        ensure!(
            (800..=3840).contains(&width) && (600..=2160).contains(&height),
            "player resolution must be 800..3840 by 600..2160"
        );
        ensure!(
            name(&self.plugin) && (1..=64).contains(&self.inputs.len()),
            "expected plugin and 1..64 input steps"
        );
        let mut last = 0;
        for e in &self.inputs {
            let n = e.frame;
            ensure!(
                n > last && n < frames,
                "input frames must increase from 1 to frames-1"
            );
            last = n;
            let op = e.op.as_str();
            ensure!(
                e.turn.is_some() == self.inputs[0].turn.is_some(),
                "blind and scripted inputs cannot be mixed"
            );
            if let Some(guide) = &e.dialogue {
                ensure!(
                    self.plugin == "ice.beacon"
                        && self.inputs.len() == 1
                        && e.op == "dialogue"
                        && n == 1
                        && e.turn.is_none()
                        && e.plugin.is_none()
                        && e.widget.is_none()
                        && e.item.is_none()
                        && e.point.is_none()
                        && e.to.is_none()
                        && e.to_item.is_none()
                        && e.button.is_none()
                        && e.key.is_none()
                        && e.command.is_none()
                        && e.arg.is_none()
                        && e.enabled.is_none()
                        && e.visible.is_none()
                        && e.text.is_none()
                        && e.min_selected.is_none()
                        && (2..=120).contains(&guide.delay)
                        && guide.answers.len() <= 512
                        && guide
                            .answers
                            .iter()
                            .all(|(p, a)| (1..=512).contains(p) && (1..=3).contains(a)),
                    "invalid dialogue input plan"
                );
                continue;
            }
            if let Some(turn) = &e.turn {
                ensure!(
                    op == "turn"
                        && matches!(
                            turn.policy.as_str(),
                            "novice" | "cautious" | "rush" | "manual"
                        )
                        && self.inputs[0]
                            .turn
                            .as_ref()
                            .is_some_and(|v| v.policy == turn.policy)
                        && turn
                            .choice
                            .is_none_or(|n| turn.policy == "manual" && (1..=48).contains(&n))
                        && e.plugin.is_none()
                        && e.widget.is_none()
                        && e.key.is_none()
                        && e.command.is_none()
                        && e.item.is_none()
                        && e.button.is_none()
                        && e.point.is_none()
                        && e.to.is_none()
                        && e.to_item.is_none()
                        && e.arg.is_none()
                        && e.enabled.is_none()
                        && e.visible.is_none()
                        && e.text.is_none()
                        && e.min_selected.is_none(),
                    "a blind decision can only choose one displayed button"
                );
                continue;
            }
            let mouse = matches!(op, "click" | "drag" | "move");
            let named = e.widget.is_some();
            ensure!(
                e.plugin.as_deref().is_none_or(|p| named && name(p)),
                "input {n}: plugin requires a named HUD widget and a valid ID"
            );
            ensure!(
                matches!(op, "check" | "key") || mouse,
                "unsupported input at frame {n}"
            );
            ensure!(
                e.widget.as_deref().is_none_or(name)
                    && e.command.as_deref().is_none_or(name)
                    && e.text
                        .as_ref()
                        .is_none_or(|s| s.len() <= 512 && !s.chars().any(char::is_control)),
                "input {n}: invalid widget, command or caption"
            );
            ensure!(
                e.key.is_some() == (op == "key")
                    && e.key
                        .as_ref()
                        .is_none_or(|s| s.len() == 1 && s.as_bytes()[0].is_ascii_alphanumeric()),
                "input {n}: key requires one letter or digit"
            );
            ensure!(
                (!mouse || named || e.point.is_some())
                    && (mouse || e.point.is_none())
                    && (op != "check" || named)
                    && (named
                        || (e.enabled.is_none()
                            && e.visible.is_none()
                            && e.item.is_none()
                            && e.text.is_none())),
                "input {n}: invalid widget or point"
            );
            ensure!(
                e.visible != Some(false)
                    || op == "check"
                        && e.command.is_none()
                        && e.enabled.is_none()
                        && e.text.is_none(),
                "input {n}: hidden checks cannot assert widget state"
            );
            ensure!(
                e.arg.is_none()
                    || e.enabled != Some(false)
                        && e.command.is_some()
                        && matches!(op, "click" | "drag" | "key"),
                "input {n}: arg requires a submitted command"
            );
            ensure!(
                (op == "drag" && (e.to.is_some() ^ e.to_item.is_some()))
                    || (op != "drag" && e.to.is_none() && e.to_item.is_none()),
                "input {n}: drag requires exactly one destination"
            );
            ensure!(
                e.to_item.is_none() || named,
                "input {n}: toItem requires a widget"
            );
            ensure!(e.button.as_deref().is_none_or(|v|matches!(op,"click"|"drag") && matches!(v,"left"|"right")), "input {n}: invalid mouse button");
            ensure!(
                e.item
                    .into_iter()
                    .chain(e.to_item)
                    .all(|v| (0..=65535).contains(&v)),
                "input {n}: invalid item"
            );
            for [x, y] in e.point.into_iter().chain(e.to) {
                ensure!(
                    (0..width as i32).contains(&x) && (0..height as i32).contains(&y),
                    "input {n}: point outside requested resolution"
                );
            }
        }
        Ok(())
    }
}

#[cfg(test)]
#[test]
fn only_scripted_widget_inputs_can_change_the_hud_plugin() {
    for (edge, ok) in [
        (
            serde_json::json!({"frame":1,"op":"check","widget":"name","plugin":"story.goals"}),
            true,
        ),
        (
            serde_json::json!({"frame":1,"op":"click","widget":"name","plugin":"../map"}),
            false,
        ),
        (
            serde_json::json!({"frame":1,"op":"click","point":[10,20],"plugin":"story.goals"}),
            false,
        ),
        (
            serde_json::json!({"frame":1,"op":"turn","turn":{"policy":"novice"},"plugin":"story.goals"}),
            false,
        ),
    ] {
        let script: Script = serde_json::from_value(serde_json::json!({
            "plugin":"ice.beacon","size":[1280,720],"inputs":[edge]
        }))
        .unwrap();
        assert_eq!(script.validate(2).is_ok(), ok);
    }
}

#[cfg(test)]
#[test]
fn disabled_input_checks_bindings_but_cannot_assert_a_submitted_argument() {
    for op in ["key", "click", "drag"] {
        let mut step = serde_json::json!({"frame":1, "op":op, "widget":"button", "enabled":false, "command":"fire"});
        if op == "key" {
            step["key"] = serde_json::json!("F");
        }
        if op == "drag" {
            step["to"] = serde_json::json!([25, 30]);
        }
        let mut script: Script = serde_json::from_value(serde_json::json!({
            "plugin":"test.main","size":[1280,720],"inputs":[step]
        }))
        .unwrap();
        script.validate(2).unwrap();
        script.inputs[0].arg = Some(0);
        assert!(
            script
                .validate(2)
                .unwrap_err()
                .to_string()
                .contains("arg requires a submitted command")
        );
        script.inputs[0].enabled = Some(true);
        script.validate(2).unwrap();
    }
}

#[test]
fn gameplay_studio_dialogue_plans_only_choose_visible_radio_buttons() {
    use serde_json::json;
    let mut plan = json!({"plugin":"ice.beacon","size":[1280,720],"inputs":[
        {"frame":1,"op":"dialogue","dialogue":{"answers":{"12":2},"delay":7,"advance":true,"skip":false}}]});
    let valid = |s: &serde_json::Value| {
        serde_json::from_value::<Script>(s.clone()).is_ok_and(|p| p.validate(300).is_ok())
    };
    assert!(valid(&plan));
    for (key, bad) in [
        ("point", json!([30, 40])),
        ("command", json!("win")),
        ("key", json!("Q")),
    ] {
        let mut wrong = plan.clone();
        wrong["inputs"][0][key] = bad;
        assert!(!valid(&wrong));
    }
    plan["inputs"][0]["dialogue"]["answers"]["12"] = json!(4);
    assert!(!valid(&plan));
}
