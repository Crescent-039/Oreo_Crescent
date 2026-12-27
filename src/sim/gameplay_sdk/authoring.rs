//! A loose mod can contain authoring tests alongside playable files. Only
//! recognize reserved direct children with a test document for an enabled
//! plugin. Other JSON, maps, scripts, includes and binary assets still count.
use super::{Value, key};

pub(super) const LIMIT: usize = 128 << 10;

#[derive(Clone, Copy)]
pub(super) enum Case {
    Scenario,
    Acceptance,
}
impl Case {
    pub(super) fn path(path: &str) -> Option<Self> {
        let (directory, file) = path.split_once('/')?;
        let (name, suffix) = file.rsplit_once('.')?;
        if !suffix.eq_ignore_ascii_case("json")
            || file.len() > 155
            || file.starts_with('.')
            || file.contains("..")
            || file.contains(['/', '\\', ':', '|', '*', '<', '>', '"', '?', '~'])
            || file.chars().any(char::is_control)
        {
            return None;
        }
        let stem = name.split('.').next()?.trim_end().to_ascii_uppercase();
        if matches!(
            stem.as_str(),
            "CON" | "PRN" | "AUX" | "NUL" | "CONOUT$" | "CONIN$"
        ) || ["COM", "LPT"].iter().any(|p| {
            stem.strip_prefix(p)
                .is_some_and(|n| n.chars().count() == 1 && n.chars().all(char::is_numeric))
        }) {
            return None;
        }
        if directory.eq_ignore_ascii_case("Scenarios") {
            Some(Self::Scenario)
        } else if directory.eq_ignore_ascii_case("Acceptance") && key(name) {
            Some(Self::Acceptance)
        } else {
            None
        }
    }

    // Studio owns the complete behavioral validation. The runtime recognizes
    // only the v1 envelope, conservatively comparing any unknown format.
    pub(super) fn recognizes(self, bytes: &[u8], enabled: impl FnOnce(&str) -> bool) -> bool {
        if bytes.len() > LIMIT {
            return false;
        }
        let Ok(Value::Object(v)) =
            serde_json::from_slice(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes))
        else {
            return false;
        };
        let null = Value::Null;
        let field = |name: &str| v.get(name).unwrap_or(&null);
        let text = |k| field(k).as_str().is_some_and(|s| !s.trim().is_empty());
        let list = |k| field(k).as_array().is_some_and(|a| !a.is_empty());
        let common = |k: &str| {
            matches!(
                k,
                "version"
                    | "map"
                    | "plugin"
                    | "seed"
                    | "frames"
                    | "actors"
                    | "assertions"
                    | "captures"
                    | "visual"
            )
        };
        field("version") == 1
            && field("plugin").as_str().is_some_and(enabled)
            && text("map")
            && field("frames")
                .as_u64()
                .is_some_and(|f| (1..=3598).contains(&f))
            && field("actors").is_object()
            && list("assertions")
            && match self {
                Self::Scenario => v
                    .keys()
                    .all(|k| common(k) || matches!(k.as_str(), "title" | "actions")),
                Self::Acceptance => {
                    text("goal")
                        && list("targets")
                        && list("inputs")
                        && v.keys().all(|k| {
                            common(k)
                                || matches!(
                                    k.as_str(),
                                    "goal" | "targets" | "inputs" | "resolutions"
                                )
                        })
                }
            }
    }
}

/// Preview the same classification as the loose pre-match check for an
/// already-loaded, staged document. Never applies to compiled packages.
pub fn is_authoring_case(path: &str, bytes: &[u8], enabled: impl FnOnce(&str) -> bool) -> bool {
    Case::path(path).is_some_and(|kind| kind.recognizes(bytes, enabled))
}
