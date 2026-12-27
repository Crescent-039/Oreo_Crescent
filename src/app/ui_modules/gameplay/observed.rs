//! Match controls against the same draw and hit lists the player sees.
//! Disabled unless an isolated local game has an input plan.
use super::{Gameplay, Hit, Kind, Rect, Shape, inset};
use serde_json::{Value, json};
use std::ops::Range;

pub(super) struct Paint {
    pub(super) hud: usize,
    pub(super) node: usize,
    pub(super) rect: Rect,
    pub(super) disabled: bool,
    pub(super) hits: Range<usize>,
    pub(super) shapes: Range<usize>,
    pub(super) world: Option<usize>,
}

const MAX_NODES: usize = 2048;

impl Gameplay {
    pub(in crate::app::ui_modules) fn observe_controls(&mut self, active: bool) {
        if active != self.paint.is_some() {
            self.paint = active.then(Vec::new);
            self.dirty = true;
        }
    }

    // Observe the owning widget's paint range. An overlapping label with the
    // same rect must never accidentally satisfy the expected button text.
    fn observe_node(&self, paint: &Paint, target: Option<(usize, &Hit)>) -> Value {
        let hud = &self.huds[paint.hud];
        let w = &hud.widgets[paint.node];
        let rect = target.map_or(paint.rect, |(_, h)| h.rect);
        let item = target.map_or(0, |(_, h)| h.item);
        let enabled = !target.map_or(paint.disabled, |(_, h)| h.disabled);
        let text = if let Some(i) = paint.world {
            Some(self.world[i].1.as_str())
        } else {
            self.shapes[paint.shapes.clone()]
                .iter()
                .find_map(|s| match s {
                    Shape::Text(r, value, ..) if item == 0 || *r == inset(rect, 3) => {
                        Some(value.as_str())
                    }
                    _ => None,
                })
        };
        let key_owner = target.is_some_and(|(i, _)| {
            !w.hotkey.is_empty()
                && self
                    .key_target(&w.hotkey, true)
                    .or_else(|| self.key_target(&w.hotkey, false))
                    == Some(i)
        });
        json!({"plugin":hud.id,"id":w.id,"rect":rect,"enabled":enabled,
            "interactive":target.is_some(),"world":w.kind==Kind::World,
            "command":w.command,"key":w.hotkey,"keyOwner":key_owner,"item":item,
            "text":text.map(|t|t.chars().take(512).collect::<String>())})
    }

    /// Called only for a scheduled edge. Do not emit captions in ordinary dumps.
    pub(in crate::app::ui_modules) fn trial_widgets(&self) -> Value {
        let Some(frames) = &self.paint else {
            return json!({"hits":[],"truncated":true});
        };
        let mut hits = Vec::new();
        for paint in frames {
            if hits.len() + paint.hits.len().max(1) > MAX_NODES {
                return json!({"hits":[],"truncated":true});
            }
            if paint.hits.is_empty() {
                hits.push(self.observe_node(paint, None));
            } else {
                for i in paint.hits.clone() {
                    hits.push(self.observe_node(paint, Some((i, &self.hits[i]))));
                }
            }
        }
        json!({"hits":hits,"truncated":false})
    }
}
