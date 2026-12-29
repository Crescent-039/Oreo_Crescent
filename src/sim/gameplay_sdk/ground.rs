//! Ground guides are static map annotations. All the game-specific rules
//! (when to activate or retire them) live in the workshop, never on the GPU.
use serde::Deserialize;
use std::collections::BTreeSet;

#[derive(Debug, Copy, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Shape {
    Circle,
    Box,
    Route,
}

fn yes() -> bool {
    true
}
fn full() -> u8 {
    100
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Guide {
    pub id: String,
    pub kind: Shape,
    pub points: Vec<i32>,
    #[serde(default)]
    pub radius: Option<u8>,
    pub color: String,
    #[serde(default = "full")]
    pub opacity: u8,
    #[serde(default = "yes")]
    pub animated: bool,
}

pub(super) fn validate(list: &[Guide]) -> Result<(), String> {
    if list.len() > 24 {
        return Err("at most 24 ground guides per HUD".into());
    }
    let mut keys = BTreeSet::new();
    for g in list {
        let ok = match g.kind {
            Shape::Circle => g.points.len() == 1 && matches!(g.radius, Some(1..=24)),
            Shape::Box => g.points.len() == 2 && g.radius.is_none(),
            Shape::Route => (2..=16).contains(&g.points.len()) && g.radius.is_none(),
        };
        if !ok
            || !super::key(&g.id)
            || !keys.insert(g.id.as_str())
            || g.points.iter().any(|&p| p < 0)
            || g.points.windows(2).any(|pair| pair[0] == pair[1])
            || !(1..=100).contains(&g.opacity)
            || g.color.len() != 7
            || !g.color.starts_with('#')
            || !g.color.as_bytes()[1..].iter().all(u8::is_ascii_hexdigit)
        {
            return Err(format!("invalid or duplicate ground guide {}", g.id));
        }
    }
    Ok(())
}

#[cfg(all(test, tests_sim_c_g))]
mod tests {
    use super::*;
    use serde_json::{Value, json};
    #[test]
    fn gameplay_sdk_ground_rejects_invalid_or_ambiguous_guides() {
        let check =
            |v| serde_json::from_value::<Vec<Guide>>(v).is_ok_and(|list| validate(&list).is_ok());
        let a = json!({"id":"road","kind":"route","points":[0,2,3],"color":"#ffaacc"});
        assert!(check(json!([])));
        assert!(check(
            json!([a,{"id":"north","kind":"box","points":[0,1],"color":"#79E9CD","animated":false},
        {"id":"a","kind":"circle","points":[0],"radius":24,"color":"#abCD01","opacity":1}])
        ));
        assert!(!check(json!([a, a])));
        let many: Vec<_> = (0..25)
            .map(|i| json!({"id":format!("r{i}"),"kind":"route","points":[1,2],"color":"#aabbcc"}))
            .collect();
        assert!(check(json!(&many[..24])));
        assert!(!check(json!(many)));
        for part in [
            json!({"points":[1,1]}),
            json!({"points":[2,-1]}),
            json!({"points":[1]}),
            json!({"points":(0..17).collect::<Vec<_>>()}),
            json!({"radius":4}),
            json!({"kind":"circle","points":[1],"radius":25}),
            json!({"kind":"circle","points":[0]}),
            json!({"kind":"box"}),
            json!({"color":"#abcdef00"}),
            json!({"opacity":101}),
            json!({"animated":1}),
            json!({"id":"bad id"}),
            json!({"command":"move"}),
        ] {
            let mut v: Value = a.clone();
            v.as_object_mut()
                .unwrap()
                .extend(part.as_object().unwrap().clone());
            assert!(!check(json!([v])));
        }
    }
}
