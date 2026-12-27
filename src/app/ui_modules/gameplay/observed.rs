//! Match controls against the same draw and hit lists the player sees.
//! Disabled unless an isolated local game has an input plan.
use super::{Gameplay, Hit, Kind, Rect, Shape, inset};
use crate::app::presentation::layout_parts::hud_line;
use crate::render::bit_font::BitFont;
use serde_json::{Value, json};
use std::ops::Range;
fn overlap(a: Rect, b: Rect) -> bool {
    a[0] < b[0] + b[2] && a[0] + a[2] > b[0] && a[1] < b[1] + b[3] && a[1] + a[3] > b[1]
}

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
    fn observe_node(
        &self,
        paint: &Paint,
        target: Option<(usize, &Hit)>,
        font: Option<&BitFont>,
    ) -> Value {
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
        // Derive public captions from the same text primitive, crop and font
        // placement as paint_overlay. Treat any later opaque overlap on the
        // actual text as unreadable; never leak even a partly covered hint.
        let projected = font.and_then(|font| {
            self.shapes[paint.shapes.clone()].iter().find_map(|s| {
                if let Shape::Text([x, y, w, h], source, color, center) = s
                    && color[3] > 0
                    && *w > 0
                    && *h > 0
                    && Some(source.as_str()) == text
                {
                    let label = hud_line(font, source, *w);
                    let width = font.text_width(&label) as i32;
                    let height = font.cell_height() as i32;
                    let dx = if *center { (*w - width).max(0) / 2 } else { 0 };
                    let dy = (*h - height).max(0) / 2;
                    Some((label, [x + dx, y + dy, width, height]))
                } else {
                    None
                }
            })
        });
        let cover = projected
            .as_ref()
            .and_then(|(_, r)| {
                self.shapes[paint.shapes.end..]
                    .iter()
                    .position(|s| match s {
                        Shape::Fill(area, c) => c[3] >= 224 && overlap(*r, *area),
                        Shape::Image(area, _) => overlap(*r, *area),
                        Shape::Text(area, _, c, _) => c[3] >= 224 && overlap(*r, *area),
                    })
            })
            .map(|i| paint.shapes.end + i);
        let cover_node = cover
            .and_then(|index| {
                self.paint
                    .as_ref()?
                    .iter()
                    .find(|p| p.shapes.contains(&index))
            })
            .map(|p| &self.huds[p.hud].widgets[p.node].id);
        let key_owner = target.is_some_and(|(i, _)| {
            !w.hotkey.is_empty()
                && self
                    .key_target(&w.hotkey, true)
                    .or_else(|| self.key_target(&w.hotkey, false))
                    == Some(i)
        });
        json!({"plugin":hud.id,"id":w.id,"rect":rect,"enabled":enabled,
            "interactive":target.is_some(),"world":w.kind==Kind::World,
            "caption":projected.as_ref().map(|v|&v.0),"obscured":cover.is_some(),"cover":cover_node,
            "button":target.is_some() && !w.command.is_empty(),
            "command":w.command,"key":w.hotkey,"keyOwner":key_owner,"item":item,
            "text":text.map(|t|t.chars().take(512).collect::<String>())})
    }

    /// Called only for a scheduled edge. Do not emit captions in ordinary dumps.
    #[cfg(all(test, tests_app))]
    pub(in crate::app::ui_modules) fn trial_widgets(&self) -> Value {
        self.observed_widgets(None)
    }
    pub(in crate::app::ui_modules) fn observed_widgets(&self, font: Option<&BitFont>) -> Value {
        let Some(frames) = &self.paint else {
            return json!({"hits":[],"truncated":true});
        };
        let mut hits = Vec::new();
        for paint in frames {
            if hits.len() + paint.hits.len().max(1) > MAX_NODES {
                return json!({"hits":[],"truncated":true});
            }
            if paint.hits.is_empty() {
                hits.push(self.observe_node(paint, None, font));
            } else {
                for i in paint.hits.clone() {
                    hits.push(self.observe_node(paint, Some((i, &self.hits[i])), font));
                }
            }
        }
        json!({"hits":hits,"truncated":false})
    }
}
