//! Opt-in terrain presentation recipe. The same bounds apply to JSON from
//! Studio and to a map loaded directly. It does not own any movement costs.
use crate::rules::ini_parser::IniFile;
use serde::{Deserialize, Serialize};
use std::fmt::Write;

pub const SECTION: &str = "OreoTerrain";
/// This limit is in resolved cell coordinates, not the dimensions in [Map].
pub const MAX_GRID_SIDE: u16 = 1024;

#[derive(Debug, Copy, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Biome {
    #[default]
    Meadow,
    Tundra,
    Badlands,
    Volcanic,
    Coast,
}

/// A rock family can differ from the surface cover. Ice, in particular,
/// is a geological choice, not a side effect of a brief shower of snow.
#[derive(Debug, Copy, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RockStyle {
    Granite,
    Sandstone,
    Glacier,
    Basalt,
}

#[derive(Debug, Copy, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Weather {
    #[default]
    Clear,
    Rain,
    Snow,
    Seasons,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Layers {
    pub base: Option<String>,
    pub soil: Option<String>,
    pub rock: Option<String>,
    pub snow: Option<String>,
}

impl Layers {
    pub fn ordered(&self) -> [Option<&str>; 4] {
        [&self.base, &self.soil, &self.rock, &self.snow].map(|v| v.as_deref())
    }
}

/// Percentages are integral so the textual recipe is canonical. Missing
/// texture names select the internal, seeded material generator.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct Surface {
    pub biome: Biome,
    pub seed: u16,
    pub strength: u8,
    pub scale: u16,
    pub variation: u8,
    pub gravel: u8,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub geology: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rock_style: Option<RockStyle>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub snow_line: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lava_flow: Option<u8>,
    pub snow: Option<u8>,
    pub moisture: u8,
    pub weather: Weather,
    pub period: u32,
    pub tracks: bool,
    pub scars: bool,
    pub layers: Layers,
}

impl Default for Surface {
    fn default() -> Self {
        Self {
            biome: Biome::Meadow,
            seed: 0,
            strength: 100,
            scale: 100,
            variation: 65,
            gravel: 30,
            geology: None,
            rock_style: None,
            snow_line: None,
            lava_flow: None,
            snow: None,
            moisture: 35,
            weather: Weather::Clear,
            period: 5400,
            tracks: true,
            scars: true,
            layers: Layers::default(),
        }
    }
}

const DDS_KEYS: [&str; 4] = ["BaseDDS", "SoilDDS", "RockDDS", "SnowDDS"];

impl Surface {
    /// Respect existing artist-authored materials and constant-colour recipes.
    /// They opt into the new layer explicitly. No surface is applied to maps
    /// without an enabled [OreoTerrain] section.
    pub fn geology_strength(&self) -> u8 {
        self.geology.unwrap_or_else(|| {
            if self.variation == 0 || self.layers != Layers::default() {
                0
            } else {
                100
            }
        })
    }

    pub fn rock(&self) -> RockStyle {
        self.rock_style.unwrap_or(match self.biome {
            Biome::Badlands => RockStyle::Sandstone,
            Biome::Volcanic => RockStyle::Basalt,
            _ => RockStyle::Granite,
        })
    }

    pub fn vent_strength(&self) -> u8 {
        if self.biome == Biome::Volcanic && self.geology_strength() != 0 {
            self.lava_flow.unwrap_or(100)
        } else {
            0
        }
    }

    pub fn validate(&self) -> Result<(), &'static str> {
        if self.snow_line.is_some_and(|n| n > 14) {
            return Err("terrain SnowLine must be within 0..14");
        }
        if self.lava_flow.is_some_and(|n| n > 100) {
            return Err("terrain LavaFlow must be within 0..100");
        }
        if self.geology.is_some_and(|n| n > 100) {
            return Err("terrain Geology must be within 0..100");
        }
        if [
            self.strength,
            self.variation,
            self.gravel,
            self.moisture,
            self.snow.unwrap_or(0),
        ]
        .into_iter()
        .any(|v| v > 100)
        {
            return Err("strength, variation, gravel, snow and moisture must be within 0..100");
        }
        if !(20..=400).contains(&self.scale) {
            return Err("scale must be within 20..400 percent");
        }
        if !(240..=216000).contains(&self.period) {
            return Err("period must be within 240..216000 simulation frames");
        }
        for file in self.layers.ordered().into_iter().flatten() {
            if file.len() > 64
                || file.len() <= 4
                || !file.to_ascii_lowercase().ends_with(".dds")
                || !file.as_bytes()[..file.len() - 4]
                    .iter()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
            {
                return Err(
                    "DDS layer must be a single mod asset name (letters, digits, _ or -, up to 64 bytes including .dds)",
                );
            }
        }
        Ok(())
    }

    pub fn parse(ini: &IniFile) -> Result<Option<Self>, &'static str> {
        if !ini
            .section(SECTION)
            .is_some_and(|s| s.read_bool("Enabled", false))
        {
            return Ok(None);
        }
        Self::configured(ini)
    }

    /// The editor may pick up a previously disabled style. The renderer
    /// always uses parse(), including when the section is absent.
    pub fn configured(ini: &IniFile) -> Result<Option<Self>, &'static str> {
        let Some(s) = ini.section(SECTION) else {
            return Ok(None);
        };
        let mut v = Self::default();
        let string = |k| s.read_name(k, 128).map(|x| x.trim().to_owned());
        let layer = |k| string(k).filter(|v| !v.is_empty());
        v.layers = Layers {
            base: layer(DDS_KEYS[0]),
            soil: layer(DDS_KEYS[1]),
            rock: layer(DDS_KEYS[2]),
            snow: layer(DDS_KEYS[3]),
        };
        if let Some(name) = string("Biome") {
            v.biome = match name.to_ascii_lowercase().as_str() {
                "meadow" => Biome::Meadow,
                "tundra" => Biome::Tundra,
                "badlands" => Biome::Badlands,
                "volcanic" => Biome::Volcanic,
                "coast" => Biome::Coast,
                _ => return Err("unknown terrain biome"),
            };
        }
        if let Some(name) = string("RockStyle") {
            v.rock_style = match name.to_ascii_lowercase().as_str() {
                "auto" => None,
                "granite" => Some(RockStyle::Granite),
                "sandstone" => Some(RockStyle::Sandstone),
                "glacier" => Some(RockStyle::Glacier),
                "basalt" => Some(RockStyle::Basalt),
                _ => return Err("unknown terrain RockStyle"),
            };
        }
        if let Some(n) = string("Geology") {
            v.geology = Some(n.parse().map_err(|_| "invalid terrain Geology")?);
        }
        if let Some(n) = string("SnowLine") {
            v.snow_line = Some(n.parse().map_err(|_| "invalid terrain SnowLine")?);
        }
        if let Some(n) = string("LavaFlow") {
            v.lava_flow = Some(n.parse().map_err(|_| "invalid terrain LavaFlow")?);
        }
        if let Some(name) = string("Weather") {
            v.weather = match name.to_ascii_lowercase().as_str() {
                "clear" => Weather::Clear,
                "rain" => Weather::Rain,
                "snow" => Weather::Snow,
                "seasons" => Weather::Seasons,
                _ => return Err("unknown terrain weather"),
            };
        }
        macro_rules! number {
            ($key:literal,$dest:expr) => {
                if let Some(n) = string($key) {
                    $dest = n.parse().map_err(|_| concat!("invalid terrain ", $key))?;
                }
            };
        }
        number!("Seed", v.seed);
        number!("Strength", v.strength);
        number!("Scale", v.scale);
        number!("Variation", v.variation);
        number!("Gravel", v.gravel);
        number!("Moisture", v.moisture);
        number!("Period", v.period);
        if let Some(n) = string("Snow") {
            v.snow = Some(n.parse().map_err(|_| "invalid terrain Snow")?);
        }
        v.tracks = s.read_bool("Tracks", true);
        v.scars = s.read_bool("Scars", true);
        v.validate()?;
        Ok(Some(v))
    }

    pub fn section(&self) -> Result<String, &'static str> {
        self.validate()?;
        let mut s = format!(
            "[{SECTION}]\nEnabled=yes\nBiome={:?}\nSeed={}\nStrength={}\nScale={}\nVariation={}\nGravel={}\nMoisture={}\nWeather={:?}\nPeriod={}\nTracks={}\nScars={}\n",
            self.biome,
            self.seed,
            self.strength,
            self.scale,
            self.variation,
            self.gravel,
            self.moisture,
            self.weather,
            self.period,
            self.tracks,
            self.scars,
        );
        if let Some(n) = self.geology {
            let _ = writeln!(s, "Geology={n}");
        }
        if let Some(rock) = self.rock_style {
            let _ = writeln!(s, "RockStyle={rock:?}");
        }
        if let Some(n) = self.snow_line {
            let _ = writeln!(s, "SnowLine={n}");
        }
        if let Some(n) = self.lava_flow {
            let _ = writeln!(s, "LavaFlow={n}");
        }
        if let Some(n) = self.snow {
            let _ = writeln!(s, "Snow={n}");
        }
        for (k, name) in DDS_KEYS.into_iter().zip(self.layers.ordered()) {
            if let Some(name) = name {
                let _ = writeln!(s, "{k}={name}");
            }
        }
        Ok(s)
    }
}

#[cfg(all(test, tests_map))]
mod tests {
    use super::*;
    #[test]
    fn geology_is_optional_bounded_and_round_trips() {
        let read = |line: &str| {
            Surface::parse(&IniFile::from_str(&format!(
                "[OreoTerrain]\nEnabled=yes\n{line}\n"
            )))
        };
        assert_eq!(
            read("Biome=Badlands").unwrap().unwrap().rock(),
            RockStyle::Sandstone
        );
        assert_eq!(
            read("Biome=Volcanic").unwrap().unwrap().rock(),
            RockStyle::Basalt
        );
        assert_eq!(
            read("RockDDS=seam.dds")
                .unwrap()
                .unwrap()
                .geology_strength(),
            0
        );
        assert_eq!(read("Variation=0").unwrap().unwrap().geology_strength(), 0);
        assert_eq!(read("Geology=0").unwrap().unwrap().geology_strength(), 0);
        for invalid in [
            "Geology=-1",
            "Geology=101",
            "Geology=nan",
            "RockStyle=wood",
            "LavaFlow=101",
            "SnowLine=15",
            "SnowLine=-3",
        ] {
            assert!(read(invalid).is_err());
        }
        for name in ["granite", "SandStone", "Glacier", "Basalt", "Auto"] {
            let a = read(&format!(
                "Geology=79\nRockStyle={name}\nRockDDS=seam.dds\nSnowLine=5\nLavaFlow=39"
            ))
            .unwrap()
            .unwrap();
            assert_eq!(a.geology_strength(), 79);
            let b = Surface::parse(&IniFile::from_str(&a.section().unwrap()))
                .unwrap()
                .unwrap();
            assert_eq!(a, b);
            let json = serde_json::to_string(&a).unwrap();
            assert_eq!(serde_json::from_str::<Surface>(&json).unwrap(), a);
        }
    }
    #[test]
    fn maps_opt_in_explicitly_and_keep_the_spec() {
        for biome in [
            Biome::Tundra,
            Biome::Badlands,
            Biome::Volcanic,
            Biome::Meadow,
            Biome::Coast,
        ] {
            let mut s = Surface {
                biome,
                seed: 65535,
                tracks: false,
                weather: Weather::Seasons,
                snow: Some(78),
                ..Surface::default()
            };
            s.layers.snow = Some("Snow_1.dds".into());
            let text = s.section().unwrap();
            assert_eq!(
                Surface::parse(&IniFile::from_str(&text)).unwrap(),
                Some(s.clone())
            );
            let disabled = text.replace("Enabled=yes", "Enabled=no");
            let disabled = IniFile::from_str(&disabled);
            assert_eq!(Surface::parse(&disabled).unwrap(), None);
            assert_eq!(Surface::configured(&disabled).unwrap(), Some(s));
        }
        assert_eq!(Surface::parse(&IniFile::from_str("[Basic]")).unwrap(), None);
    }
    #[test]
    fn no_paths_or_invalid_inputs_from_maps() {
        for bad in [
            "Scale=0",
            "Strength=200",
            "Biome=unknown",
            "Gravel=-1",
            "Snow=101",
            "Period=0",
            "Weather=typo",
            "BaseDDS=../bad.dds",
            "SoilDDS=D:/outside.dds",
            "RockDDS=é.dds",
            "SnowDDS=texture.png",
        ] {
            assert!(
                Surface::parse(&IniFile::from_str(&format!(
                    "[OreoTerrain]\nEnabled=yes\n{bad}"
                )))
                .is_err(),
                "{bad}"
            );
        }
    }
}
