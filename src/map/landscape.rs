//! Opt-in terrain presentation recipe. The same bounds apply to JSON from
//! Studio and to a map loaded directly. It does not own any movement costs.
use crate::rules::ini_parser::IniFile;
use serde::{Deserialize, Serialize};
use std::fmt::Write;

mod scenery;
mod trees;
pub use scenery::{Feature, Scenery};
pub use trees::{Tree, TreeId};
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
    Storm,
    Blizzard,
    Snow,
    Seasons,
    Sandstorm,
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
    /// Keep the map's terrain and water art under the procedural plants.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub keep_ground: bool,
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
    // Rendering only. Leave legacy authored terrain byte-identical when zero.
    pub forest: u8,
    pub understory: u8,
    pub wind: u8,
    pub gusts: u8,
    pub clouds: u8,
    pub reflections: u8,
    pub life: u8,
    pub wear: u8,
    pub precipitation: u8,
    pub current: i8,
    pub day_cycle: u32,
    pub season_offset: u8,
    /// Material and contact details. Surface erosion is visual only, separate
    /// from the number of heightmap erosion passes in a Forge landform.
    pub relief: u8,
    pub ecology: u8,
    pub erosion: u8,
    pub craters: u8,
    /// -1 keeps marks for this match, 0 uses their individual lifetimes.
    pub retention: i32,
    pub weathering: u8,
    pub shore_detail: u8,
    pub slope_contrast: u8,
    pub sun_shadows: u8,
    pub air_depth: u8,
    pub water_motion: u8,
    pub contact_fx: u8,
    pub detail_budget: u8,
    /// Visual cover on flat, green LAT fields. Never adds resource tiles.
    pub crop_rows: u8,
    /// Percentage of the solar arc at frame zero. Zero and 100 are noon.
    pub day_offset: u8,
    /// World-aligned visual lines on existing cells. No movement or collision changes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub scenery: Vec<Scenery>,
    /// Authored tree roots in resolved map cells, independent of forest density.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub trees: Vec<Tree>,
}

impl Default for Surface {
    fn default() -> Self {
        Self {
            biome: Biome::Meadow,
            seed: 0,
            strength: 100,
            keep_ground: false,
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
            forest: 0,
            understory: 0,
            wind: 0,
            gusts: 0,
            clouds: 0,
            reflections: 0,
            life: 0,
            wear: 0,
            precipitation: 0,
            current: 0,
            day_cycle: 0,
            season_offset: 0,
            relief: 72,
            ecology: 65,
            erosion: 70,
            craters: 85,
            retention: 0,
            weathering: 80,
            shore_detail: 75,
            slope_contrast: 85,
            sun_shadows: 75,
            air_depth: 40,
            water_motion: 76,
            contact_fx: 78,
            detail_budget: 85,
            crop_rows: 0,
            day_offset: 0,
            scenery: vec![],
            trees: vec![],
        }
    }
}

const DDS_KEYS: [&str; 4] = ["BaseDDS", "SoilDDS", "RockDDS", "SnowDDS"];

impl Surface {
    pub fn has_trees(&self) -> bool {
        self.forest != 0 || !self.trees.is_empty()
    }

    pub fn has_vegetation(&self) -> bool {
        self.has_trees() || self.understory != 0
    }

    /// Respect existing artist-authored materials and constant-colour recipes.
    /// They opt into the new layer explicitly. No surface is applied to maps
    /// without an enabled [OreoTerrain] section.
    pub fn geology_strength(&self) -> u8 {
        if self.keep_ground {
            return 0;
        }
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
            self.forest,
            self.understory,
            self.wind,
            self.gusts,
            self.clouds,
            self.reflections,
            self.life,
            self.wear,
            self.precipitation,
            self.relief,
            self.ecology,
            self.erosion,
            self.craters,
            self.weathering,
            self.shore_detail,
            self.slope_contrast,
            self.sun_shadows,
            self.air_depth,
            self.water_motion,
            self.contact_fx,
            self.detail_budget,
            self.crop_rows,
            self.day_offset,
        ]
        .into_iter()
        .any(|v| v > 100)
        {
            return Err("terrain percentages must be within 0..100");
        }
        if !(-1..=216000).contains(&self.retention) {
            return Err(
                "retention must be -1 (match), 0 (per mark) or 1..216000 simulation frames",
            );
        }
        if !(-100..=100).contains(&self.current) || self.season_offset > 3 {
            return Err("current must be -100..100 and seasonOffset must be 0..3");
        }
        if self.day_cycle != 0 && !(240..=216000).contains(&self.day_cycle) {
            return Err("dayCycle must be zero or 240..216000 simulation frames");
        }
        if !(20..=400).contains(&self.scale) {
            return Err("scale must be within 20..400 percent");
        }
        if !(240..=216000).contains(&self.period) {
            return Err("period must be within 240..216000 simulation frames");
        }
        if self.scenery.len() > scenery::LIMIT {
            return Err("up to 32 scenery lines");
        }
        for line in &self.scenery {
            line.check()?;
        }
        Tree::check_all(&self.trees)?;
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
                "storm" => Weather::Storm,
                "sandstorm" => Weather::Sandstorm,
                "blizzard" => Weather::Blizzard,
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
        number!("Forest", v.forest);
        number!("Understory", v.understory);
        number!("Wind", v.wind);
        number!("Gusts", v.gusts);
        number!("Clouds", v.clouds);
        number!("Reflections", v.reflections);
        number!("Life", v.life);
        number!("Wear", v.wear);
        number!("Precipitation", v.precipitation);
        number!("Current", v.current);
        number!("DayCycle", v.day_cycle);
        number!("SeasonOffset", v.season_offset);
        number!("Relief", v.relief);
        number!("Ecology", v.ecology);
        number!("Erosion", v.erosion);
        number!("Craters", v.craters);
        number!("Retention", v.retention);
        number!("Weathering", v.weathering);
        number!("ShoreDetail", v.shore_detail);
        number!("SlopeContrast", v.slope_contrast);
        number!("SunShadows", v.sun_shadows);
        number!("AirDepth", v.air_depth);
        number!("WaterMotion", v.water_motion);
        number!("ContactFX", v.contact_fx);
        number!("ContactFx", v.contact_fx);
        number!("DetailBudget", v.detail_budget);
        number!("CropRows", v.crop_rows);
        number!("DayOffset", v.day_offset);
        if let Some(n) = string("Snow") {
            v.snow = Some(n.parse().map_err(|_| "invalid terrain Snow")?);
        }
        v.scenery = Scenery::parse(s)?;
        v.trees = Tree::parse(s)?;
        v.tracks = s.read_bool("Tracks", true);
        v.scars = s.read_bool("Scars", true);
        v.keep_ground = s.read_bool("KeepGround", false);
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
        if self.keep_ground {
            s.push_str("KeepGround=yes\n");
        }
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
        for (key, value) in [
            ("Forest", i64::from(self.forest)),
            ("Understory", i64::from(self.understory)),
            ("Wind", i64::from(self.wind)),
            ("Gusts", i64::from(self.gusts)),
            ("Clouds", i64::from(self.clouds)),
            ("Reflections", i64::from(self.reflections)),
            ("Life", i64::from(self.life)),
            ("Wear", i64::from(self.wear)),
            ("Precipitation", i64::from(self.precipitation)),
            ("Current", i64::from(self.current)),
            ("DayCycle", i64::from(self.day_cycle)),
            ("SeasonOffset", i64::from(self.season_offset)),
            ("Retention", i64::from(self.retention)),
        ] {
            if value != 0 {
                let _ = writeln!(s, "{key}={value}");
            }
        }
        // Omit the defaults to keep existing recipes byte-stable. Zero
        // explicitly disables each material detail and must round-trip.
        let defaults = Self::default();
        for (key, value, default) in [
            ("Relief", self.relief, defaults.relief),
            ("Ecology", self.ecology, defaults.ecology),
            ("Erosion", self.erosion, defaults.erosion),
            ("Craters", self.craters, defaults.craters),
            ("Weathering", self.weathering, defaults.weathering),
            ("ShoreDetail", self.shore_detail, defaults.shore_detail),
            (
                "SlopeContrast",
                self.slope_contrast,
                defaults.slope_contrast,
            ),
            ("SunShadows", self.sun_shadows, defaults.sun_shadows),
            ("AirDepth", self.air_depth, defaults.air_depth),
            ("WaterMotion", self.water_motion, defaults.water_motion),
            ("ContactFx", self.contact_fx, defaults.contact_fx),
            ("DetailBudget", self.detail_budget, defaults.detail_budget),
            ("CropRows", self.crop_rows, defaults.crop_rows),
            ("DayOffset", self.day_offset, defaults.day_offset),
        ] {
            if value != default {
                let _ = writeln!(s, "{key}={value}");
            }
        }
        for (k, name) in DDS_KEYS.into_iter().zip(self.layers.ordered()) {
            if let Some(name) = name {
                let _ = writeln!(s, "{k}={name}");
            }
        }
        for (i, line) in self.scenery.iter().enumerate() {
            let [x, y] = line.from;
            let [u, v] = line.to;
            let _ = writeln!(s, "Scenery.{i}={:?},{x},{y},{u},{v}", line.kind);
        }
        for (i, tree) in self.trees.iter().enumerate() {
            tree.write(&mut s, i);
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
            s.wind = 70;
            s.forest = 30;
            s.gusts = 98;
            s.season_offset = 1;
            s.current = -75;
            s.day_cycle = 2400;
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
    fn named_plants_can_keep_the_original_terrain() {
        let plain = Surface::default().section().unwrap();
        assert!(!plain.contains("KeepGround"));
        let map = IniFile::from_str(&format!("{plain}KeepGround=yes\nTree.0=GWT08B,96,97,110\n"));
        let s = Surface::parse(&map).unwrap().unwrap();
        assert!(s.keep_ground && s.has_vegetation());
        assert_eq!(s.trees.len(), 1);
        let section = s.section().unwrap();
        assert!(section.contains("KeepGround=yes"));
        assert_eq!(Surface::parse(&IniFile::from_str(&section)).unwrap(), Some(s));
    }

    #[test]
    fn visual_controls_round_trip_without_requiring_a_day_cycle() {
        let mut s = Surface::default();
        s.crop_rows = 79;
        s.day_offset = 25;
        s.day_cycle = 0;
        s.weather = Weather::Sandstorm;
        let text = s.section().unwrap();
        assert!(text.contains("CropRows=79"));
        assert!(text.contains("DayOffset=25"));
        assert_eq!(
            Surface::parse(&IniFile::from_str(&text)).unwrap(),
            Some(s.clone())
        );
        let spec = serde_json::to_value(&s).unwrap();
        assert_eq!(spec["dayOffset"], 25);
        assert_eq!(spec["cropRows"], 79);
        for key in [
            "CropRows",
            "DayOffset",
            "ContactFX",
            "SlopeContrast",
            "DetailBudget",
            "SunShadows",
            "AirDepth",
            "WaterMotion",
        ] {
            let ini = IniFile::from_str(&format!("[OreoTerrain]\nEnabled=yes\n{key}=101\n"));
            assert!(Surface::parse(&ini).is_err(), "{key}");
        }
    }

    #[test]
    fn contact_fx_accepts_acronym_and_emits_one_canonical_key() {
        let ini = IniFile::from_str("[OreoTerrain]\nEnabled=yes\nContactFX=0\n");
        let s = Surface::parse(&ini).unwrap().unwrap();
        assert_eq!(s.contact_fx, 0);
        let section = s.section().unwrap();
        assert!(section.contains("ContactFx=0"));
        assert!(!section.contains("ContactFX="));
    }

    #[test]
    fn detail_defaults_leave_old_recipes_intact_and_zero_is_explicit() {
        let legacy = IniFile::from_str("[OreoTerrain]\nEnabled=yes\n");
        let base = Surface::parse(&legacy).unwrap().unwrap();
        assert_eq!(base, serde_json::from_str::<Surface>("{}").unwrap());
        assert_eq!(
            (
                base.relief,
                base.ecology,
                base.erosion,
                base.craters,
                base.retention,
                base.weathering,
                base.shore_detail
            ),
            (72, 65, 70, 85, 0, 80, 75)
        );
        let keys = [
            "Relief",
            "Ecology",
            "Erosion",
            "Craters",
            "Weathering",
            "ShoreDetail",
        ];
        let old = base.section().unwrap();
        for key in keys.into_iter().chain(["Retention"]) {
            assert!(!old.contains(&format!("{key}=")));
        }
        for retention in [-1, 0, 1, 216000] {
            let style = Surface {
                relief: 0,
                ecology: 0,
                erosion: 0,
                craters: 0,
                retention,
                weathering: 0,
                shore_detail: 0,
                ..Surface::default()
            };
            let ini = style.section().unwrap();
            for key in keys {
                assert!(ini.contains(&format!("{key}=0\n")));
            }
            let read = Surface::parse(&IniFile::from_str(&ini)).unwrap().unwrap();
            assert_eq!(read, style);
            let json = serde_json::to_value(read).unwrap();
            assert_eq!(json["shoreDetail"], 0);
            assert_eq!(json["retention"], retention);
            assert_eq!(serde_json::from_value::<Surface>(json).unwrap(), style);
        }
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
            "Gusts=101",
            "Forest=256",
            "Current=-101",
            "DayCycle=31",
            "SeasonOffset=4",
            "Relief=101",
            "Ecology=101",
            "Erosion=101",
            "Craters=101",
            "Weathering=101",
            "ShoreDetail=101",
            "Retention=-2",
            "Retention=216001",
            "Retention=1.5",
            "Retention=permanent",
            "Wind=-3",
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
