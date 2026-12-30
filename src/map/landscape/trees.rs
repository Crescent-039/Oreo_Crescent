//! Individually planted, non-blocking crowns. An ID names a procedural
//! variety, never a [Terrain] object, animation or external asset path.
use super::*;
use crate::rules::ini_parser::IniSection;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::str::FromStr;

const LIMIT: usize = 4096;
const INVALID_ID: &str = "expected tree id GWT01A through GWT16D";

/// Zero-based atlas index. Keep it typed so JSON, INI and rendering
/// always agree about both the family and the silhouette.
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub struct TreeId(u8);

impl FromStr for TreeId {
    type Err = &'static str;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let mut bytes: [u8; 6] = text.as_bytes().try_into().map_err(|_| INVALID_ID)?;
        bytes.make_ascii_uppercase();
        let [
            b'G',
            b'W',
            b'T',
            a @ b'0'..=b'1',
            b @ b'0'..=b'9',
            form @ b'A'..=b'D',
        ] = bytes
        else {
            return Err(INVALID_ID);
        };
        let family = (a - b'0') * 10 + (b - b'0');
        if !(1..=16).contains(&family) {
            return Err(INVALID_ID);
        }
        Ok(Self((family - 1) * 4 + (form - b'A')))
    }
}

impl fmt::Display for TreeId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "GWT{:02}{}",
            self.0 / 4 + 1,
            char::from(b'A' + self.0 % 4)
        )
    }
}

impl Serialize for TreeId {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for TreeId {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        String::deserialize(d)?
            .parse()
            .map_err(serde::de::Error::custom)
    }
}

#[derive(Debug, Copy, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tree {
    pub id: TreeId,
    pub at: [u16; 2],
    #[serde(default = "natural_scale")]
    pub scale: u8,
}

fn natural_scale() -> u8 {
    100
}

impl Tree {
    /// Ground-cover codes 0..4 are reserved for automatic growth.
    pub const HABITAT_START: u8 = 64;
    pub const HABITAT_END: u8 = Self::HABITAT_START + 63;

    pub fn habitat(&self) -> u8 {
        Self::HABITAT_START + self.id.0
    }

    pub fn is_habitat(code: u8) -> bool {
        (Self::HABITAT_START..=Self::HABITAT_END).contains(&code)
    }

    pub(super) fn check_all(trees: &[Self]) -> Result<(), &'static str> {
        if trees.len() > LIMIT {
            return Err("up to 4096 individually planted trees");
        }
        let mut occupied = BTreeSet::new();
        for tree in trees {
            if tree.at.into_iter().any(|p| p == 0 || p >= MAX_GRID_SIDE) {
                return Err("tree coordinates must be within the control grid");
            }
            if !(50..=150).contains(&tree.scale) {
                return Err("tree scale must be within 50..150 percent");
            }
            if !occupied.insert(tree.at) {
                return Err("only one planted tree per cell");
            }
        }
        Ok(())
    }

    fn index(key: &str) -> Option<usize> {
        let suffix = key.strip_prefix("Tree.")?;
        let index = suffix.parse::<usize>().ok()?;
        (index < LIMIT && index.to_string() == suffix).then_some(index)
    }

    pub fn key(key: &str) -> bool {
        Self::index(key).is_some()
    }

    pub(super) fn parse(section: &IniSection) -> Result<Vec<Self>, &'static str> {
        // Visit only present keys. Sparse indices are fine, but duplicate
        // physical keys must never make one authored tree silently disappear.
        let mut trees = BTreeMap::new();
        for key in section.physical_keys().filter(|k| k.starts_with("Tree.")) {
            let index = Self::index(key).ok_or("expected Tree.0 through Tree.4095")?;
            // Read the whole 511-byte INI line before checking length, so
            // a padded prefix cannot conceal a trailing field at the cut.
            let text = section.read_name(key, 512).ok_or("missing tree data")?;
            let mut parts = text.split(',').map(str::trim);
            let id = parts.next().ok_or(INVALID_ID)?.parse()?;
            let mut coord = || {
                parts
                    .next()
                    .and_then(|x| x.parse::<u16>().ok())
                    .ok_or("invalid tree coordinate")
            };
            let at = [coord()?, coord()?];
            let scale = match parts.next() {
                Some(v) => v.parse().map_err(|_| "invalid tree scale")?,
                None => natural_scale(),
            };
            if text.len() >= 127 || parts.next().is_some() {
                return Err("expected Tree.n=GWT01A,rx,ry[,scale]");
            }
            if trees.insert(index, Self { id, at, scale }).is_some() {
                return Err("duplicate Tree index");
            }
        }
        Ok(trees.into_values().collect())
    }

    pub(super) fn write(&self, s: &mut String, i: usize) {
        let [x, y] = self.at;
        let _ = write!(s, "Tree.{i}={},{x},{y}", self.id);
        if self.scale != natural_scale() {
            let _ = write!(s, ",{}", self.scale);
        }
        s.push('\n');
    }
}

#[cfg(all(test, tests_map))]
mod tests {
    use super::*;

    fn parse(rows: &str) -> Result<Surface, &'static str> {
        let ini = IniFile::from_str(&format!("[OreoTerrain]\nEnabled=yes\n{rows}\n"));
        Surface::parse(&ini)?.ok_or("missing style")
    }

    #[test]
    fn all_varieties_have_one_canonical_id_and_unique_root_code() {
        let mut rows = String::new();
        for family in 1..=16 {
            for (variant, form) in ['A', 'B', 'C', 'D'].into_iter().enumerate() {
                let i = (family - 1) * 4 + variant;
                writeln!(
                    rows,
                    "Tree.{i}=GWT{family:02}{form},{family},{}",
                    variant + 1
                )
                .unwrap();
            }
        }
        let style = parse(&rows).unwrap();
        assert_eq!(style.trees.len(), 64);
        assert!(style.has_trees() && style.has_vegetation());
        assert_eq!(style.forest, 0);
        for (i, tree) in style.trees.iter().enumerate() {
            assert_eq!(tree.habitat(), 64 + i as u8);
            assert!(Tree::is_habitat(tree.habitat()));
            assert_eq!(tree.scale, 100);
        }
        assert!(!Tree::is_habitat(63) && !Tree::is_habitat(128));
        assert!(style.section().unwrap().ends_with(&rows));
        let json = serde_json::to_value(&style).unwrap();
        assert_eq!(json["trees"][63]["id"], "GWT16D");
        assert_eq!(serde_json::from_value::<Surface>(json).unwrap(), style);
    }

    #[test]
    fn named_roots_round_trip_in_index_order_without_changing_unplanted_maps() {
        let base = Surface::default();
        assert!(!base.has_vegetation());
        assert!(!base.section().unwrap().contains("Tree."));
        assert!(serde_json::to_value(base).unwrap().get("trees").is_none());

        let s = parse("Tree.4095=GWT16D,1023,1,150\nTree.7=gwt08b, 17, 57, 50").unwrap();
        let ini = s.section().unwrap();
        assert!(ini.ends_with("Tree.0=GWT08B,17,57,50\nTree.1=GWT16D,1023,1,150\n"));
        assert_eq!(Surface::parse(&IniFile::from_str(&ini)).unwrap(), Some(s));
        let json = serde_json::json!({"trees":[{"id":"gwt03d","at":[2,3]}]});
        let style: Surface = serde_json::from_value(json).unwrap();
        assert!(style.section().unwrap().ends_with("Tree.0=GWT03D,2,3\n"));
    }

    #[test]
    fn a_full_garden_round_trips_and_cannot_extend_past_the_last_key() {
        let mut s = Surface::default();
        let id = "GWT02B".parse().unwrap();
        for i in 0..LIMIT {
            s.trees.push(Tree {
                id,
                at: [1 + (i % 64) as u16, 1 + (i / 64) as u16],
                scale: 100,
            });
        }
        let text = s.section().unwrap();
        assert!(text.ends_with("Tree.4095=GWT02B,64,64\n"));
        assert!(Surface::parse(&IniFile::from_str(&text)).unwrap().as_ref() == Some(&s));
        s.trees.push(Tree {
            id,
            at: [65, 1],
            scale: 100,
        });
        assert!(s.validate().is_err());
    }

    #[test]
    fn reject_ambiguous_plantings_and_invalid_bounds_in_both_editors() {
        for row in [
            "Tree.4096=GWT01A,7,9",
            "Tree.01=GWT01A,7,9",
            "Tree.1=GWT01A,7,9\nTree.1=GWT01B,7,10",
            "Tree.1=GWT01A,7,9\nTree.2=GWT16C,7,9",
            "Tree.1=GWT01A,0,1",
            "Tree.1=GWT01A,1,1024",
            "Tree.1=GWT01A,1,2,49",
            "Tree.1=GWT01A,1,2,151",
            "Tree.1=GWT01A,1,2,100,0",
            "Tree.1=GWT01A,4",
            "Tree.1=GWT01A,,3",
            "Tree.1=GWT01A,1,3,",
        ] {
            assert!(parse(row).is_err(), "{row}");
        }
        assert!(parse(&format!("Tree.1=GWT01A,5,7{},oops", " ".repeat(150))).is_err());
        for id in [
            "GWT00A",
            "GWT17A",
            "GWT01E",
            "GWT1A",
            "GWT-1C",
            "GWT01A.dds",
            "GWTéD",
        ] {
            assert!(parse(&format!("Tree.1={id},1,2")).is_err());
            let val = serde_json::json!({"trees":[{"id":id,"at":[1,2]}]});
            assert!(serde_json::from_value::<Surface>(val).is_err());
        }
        let json = serde_json::json!({"trees":[{"id":"GWT01A","at":[21,22]},{"id":"GWT01C","at":[21,22]}]});
        let mut style: Surface = serde_json::from_value(json).unwrap();
        assert!(style.section().is_err());
        style.trees[1].at = [22, 21];
        style.trees[1].scale = 49;
        assert!(style.section().is_err());
        style.trees[1].scale = 100;
        style.trees[0].at[1] = MAX_GRID_SIDE;
        assert!(style.section().is_err());
    }
}
