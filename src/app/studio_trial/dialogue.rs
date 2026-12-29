//! An adaptive radio test uses the same checked hit tests and cursor/buttons
//! as a fixed player script. No command or outcome is injected into a plugin.
use super::{Action, Driver, edge, input_plan::Dialogue};
use serde_json::{Value, json};

#[derive(Default)]
pub(in crate::app::studio_trial) struct Trail {
    current: (u16, u32),
    since: u32,
    pages: Vec<[u32; 3]>,
    limited: bool,
}

impl Trail {
    pub(in crate::app::studio_trial) fn observe(
        &mut self,
        tick: u32,
        page: Option<i64>,
        serial: Option<i64>,
    ) -> bool {
        let p = page.and_then(|n| u16::try_from(n).ok()).unwrap_or(0);
        let s = serial.and_then(|n| u32::try_from(n).ok()).unwrap_or(0);
        if self.current == (p, s) {
            return false;
        }
        self.current = (p, s);
        self.since = tick;
        if p != 0 {
            if self.pages.len() < 1024 {
                self.pages.push([tick, u32::from(p), s]);
            } else {
                self.limited = true;
            }
        }
        true
    }
    pub(in crate::app::studio_trial) fn empty(&self) -> bool {
        self.pages.is_empty()
    }
    pub(in crate::app::studio_trial) fn value(&self) -> Value {
        json!({"pages":self.pages,"limited":self.limited})
    }
}

#[derive(Default)]
pub(super) struct Navigation {
    current: (u16, u32),
    since: u32,
    handled: Option<(u16, u32)>,
    limited: bool,
}

impl Navigation {
    pub(super) fn receipt(&self, guide: &Dialogue, source: &[Value], size: [u32; 2]) -> Value {
        let mut steps = source.to_vec();
        let mut passed = !self.limited && size == [1280, 720];
        let mut pending = guide
            .answers
            .keys()
            .copied()
            .collect::<std::collections::BTreeSet<_>>();
        for row in &mut steps {
            let sent = row["sent"].as_array().map_or(&[][..], Vec::as_slice);
            if row["error"].is_null()
                && (sent.len() != 1
                    || sent[0]["plugin"] != "story.radio"
                    || sent[0]["command"] != "read"
                    || sent[0]["arg"] != row["expectedArg"])
            {
                row["error"] = json!("radio_packet_mismatch");
            }
            let ok = row["error"].is_null();
            if ok && row["answer"].as_u64().is_some_and(|n| n > 0) {
                pending.remove(&(row["page"].as_u64().unwrap_or_default() as u16));
            }
            row["passed"] = json!(ok);
            passed &= ok;
        }
        json!({"adaptive":true,"limited":self.limited,"passed":passed && pending.is_empty(),
            "pending":pending,"steps":steps,"size":size})
    }
}

impl Driver {
    pub(in crate::app::studio_trial) fn observe_dialogue(&mut self, trail: &Trail) {
        if self.dialogue.current != trail.current {
            self.dialogue.handled = None;
            self.dialogue.current = trail.current;
            self.dialogue.since = trail.since;
        }
    }

    pub(super) fn dialogue_input(
        &mut self,
        size: [u32; 2],
        widgets: impl FnOnce() -> Option<Value>,
    ) -> Vec<Action> {
        let template = &self.plan.inputs[0];
        let Some(guide) = &template.dialogue else {
            return vec![];
        };
        self.size = size;
        let state = &mut self.dialogue;
        let (page, serial) = state.current;
        if page == 0
            || serial == 0
            || state.handled == Some(state.current)
            || self.tick.saturating_sub(state.since) < guide.delay
        {
            return vec![];
        }
        state.handled = Some(state.current);
        let wanted = guide.answers.get(&page).copied();
        let hud = widgets().unwrap_or_default();
        let hits = hud["hits"].as_array().map_or(&[][..], Vec::as_slice);
        let visible = |id: &str| {
            hits.iter()
                .any(|h| h["id"] == id && h["plugin"] == "story.radio" && h["interactive"] == true)
        };
        let (widget, action, answer) = if wanted.is_some() || visible("answer1") {
            let slot = wanted.unwrap_or(1);
            (format!("answer{slot}"), u32::from(slot), slot)
        } else if guide.skip && visible("skip") {
            ("skip".into(), 4, 0)
        } else if guide.advance && visible("advance") {
            ("advance".into(), 0, 0)
        } else {
            return vec![];
        };
        if self.steps.len() >= 512 {
            state.limited = true;
            return vec![];
        }
        let mut click = template.clone();
        click.frame = self.tick;
        click.op = "click".to_owned();
        click.dialogue = None;
        click.widget = Some(widget.clone());
        click.command = Some("read".to_owned());
        let mut row = json!({"op":"click","frame":self.tick,"observed":self.tick,"page":page,
            "serial":serial,"answer":answer,"widget":widget,"plugin":"story.radio","sent":[],
            "expectedCommand":"read","expectedArg":u64::from(serial)*8+u64::from(action)});
        let events = match edge(&click, "story.radio", size, &mut row, || Some(hud)) {
            Ok(events) => events,
            Err(err) => {
                row["error"] = json!(err.to_string());
                vec![]
            }
        };
        // A 512-page story must fit in the one MiB private trial report.
        if let Some(obj) = row.as_object_mut() {
            obj.remove("hit");
        }
        self.steps.push(row);
        events
    }
}

#[cfg(all(test, tests_app))]
mod tests {
    use super::*;
    #[test]
    fn gameplay_studio_dialogue_counts_visits_and_requires_actual_answer() {
        let mut t = Trail::default();
        assert!(t.observe(5, Some(12), Some(2)));
        assert!(!t.observe(6, Some(12), Some(2)));
        assert!(t.observe(14, Some(12), Some(3)));
        assert_eq!(t.pages.len(), 2);
        let guide = Dialogue {
            delay: 5,
            answers: [(12, 2)].into(),
            advance: true,
            skip: false,
        };
        let check = |steps: &[Value]| {
            Navigation::default().receipt(&guide, steps, [1280, 720])["passed"] == true
        };
        assert!(!check(&[]));
        let mut row = json!({"page":12,"answer":2,"expectedArg":26,"sent":[{"plugin":"story.radio","command":"read","arg":25}]});
        assert!(!check(&[row.clone()]));
        row["sent"][0]["arg"] = json!(26);
        assert!(check(&[row]));
    }
}
