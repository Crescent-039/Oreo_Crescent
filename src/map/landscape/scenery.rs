//! Small immutable surface annotations. No path, file or simulation hook.
use super::*;
use crate::rules::ini_parser::IniSection;

pub const LIMIT: usize = 32;

#[derive(Debug, Copy, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Feature {
    Rail,
    Drain,
    Hedge,
    Quay,
    Falls,
}

#[derive(Debug, Copy, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Scenery {
    pub kind: Feature,
    pub from: [u16; 2],
    pub to: [u16; 2],
}

impl Scenery {
    pub(super) fn check(&self) -> Result<(), &'static str> {
        let [x, y] = self.from;
        let [u, v] = self.to;
        let length = x.abs_diff(u).max(y.abs_diff(v));
        if !((x == u) ^ (y == v))
            || [x, y, u, v]
                .into_iter()
                .any(|p| p == 0 || p >= MAX_GRID_SIDE)
            || length > 256
            || self.kind == Feature::Falls && length > 14
        {
            return Err(
                "scenery needs a 1..256 step axis-aligned line within the control grid, falls at most 14 steps",
            );
        }
        Ok(())
    }

    pub fn cells(&self) -> impl Iterator<Item = [u16; 2]> {
        let [x, y] = self.from;
        let [u, v] = self.to;
        (0..=x.abs_diff(u).max(y.abs_diff(v))).map(move |d| {
            [
                x.min(u) + d.min(x.abs_diff(u)),
                y.min(v) + d.min(y.abs_diff(v)),
            ]
        })
    }

    pub fn key(k: &str) -> bool {
        k.strip_prefix("Scenery.").is_some_and(|suffix| {
            suffix
                .parse::<usize>()
                .is_ok_and(|idx| idx < LIMIT && idx.to_string() == suffix)
        })
    }

    pub(super) fn parse(section: &IniSection) -> Result<Vec<Self>, &'static str> {
        let mut lines = Vec::new();
        for i in 0..LIMIT {
            let key = format!("Scenery.{i}");
            let Some(text) = section.read_name(&key, 128) else {
                continue;
            };
            let mut items = text.split(',').map(str::trim);
            let kind = match items.next() {
                Some("Rail") => Feature::Rail,
                Some("Drain") => Feature::Drain,
                Some("Hedge") => Feature::Hedge,
                Some("Quay") => Feature::Quay,
                Some("Falls") => Feature::Falls,
                _ => return Err("unknown scenery type"),
            };
            let mut coord = || {
                items
                    .next()
                    .and_then(|v| v.parse::<u16>().ok())
                    .ok_or("invalid scenery coordinate")
            };
            let from = [coord()?, coord()?];
            let to = [coord()?, coord()?];
            if items.next().is_some() || text.len() >= 127 {
                return Err("too many scenery coordinates");
            }
            lines.push(Self { kind, from, to });
        }
        if section
            .keys()
            .any(|key| key.starts_with("Scenery.") && !Self::key(key))
        {
            return Err("expected Scenery.0 through Scenery.31");
        }
        Ok(lines)
    }
}

#[cfg(all(test, tests_map))]
#[test]
fn scenic_lines_round_trip_without_becoming_objects() {
    let mut style = Surface::default();
    style.scenery.push(Scenery {
        kind: Feature::Rail,
        from: [500, 550],
        to: [404, 550],
    });
    assert_eq!(style.scenery[0].cells().count(), 97);
    let ini = style.section().unwrap();
    assert_eq!(
        Surface::parse(&IniFile::from_str(&ini)).unwrap(),
        Some(style)
    );
    for bad in [
        "Scenery.32=Rail,1,2,1,5",
        "Scenery.0=Rail,1,2,1,1024",
        "Scenery.2=Hedge,4,6,5,7",
        "Scenery.1=Falls,1,2,20,2",
        "Scenery.0=Rail,1,1,1,1",
        "Scenery.0=Quay,7,2,1,2,0",
    ] {
        let file = IniFile::from_str(&format!("[OreoTerrain]\nEnabled=yes\n{bad}\n"));
        assert!(Surface::parse(&file).is_err(), "{bad}");
    }
}
