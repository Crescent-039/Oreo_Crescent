//! Player startup choices. Read the same INI snapshot for lobby and campaign
//! matches. Never rewrite the developer preset or change simulation settings.
use super::{Path, Tuning};
use crate::rules::ini_parser::IniFile;

#[derive(Debug, Default, PartialEq, Eq, Clone, Copy)]
enum Voxels {
    #[default]
    Preset,
    Native,
    Surface,
    Mesh,
}

#[derive(Debug, Default, PartialEq, Eq, Clone, Copy)]
enum Level {
    #[default]
    Preset,
    Off,
    Balanced,
    Full,
}

#[derive(Default, Debug, Clone, Copy)]
pub(super) struct Quality {
    voxels: Voxels,
    water: Level,
    lights: Level,
    weather: Level,
    capture: bool,
}

impl Quality {
    fn parse(bytes: &[u8]) -> Option<Self> {
        let ini = IniFile::from_bytes(bytes).ok()?;
        let vera = ini.section("VERA")?;
        let value = |key| {
            vera.read_name(key, 20)
                .unwrap_or_default()
                .to_ascii_lowercase()
        };
        let level = |key| match value(key).as_str() {
            "off" => Level::Off,
            "balanced" => Level::Balanced,
            "full" => Level::Full,
            _ => Level::Preset,
        };
        Some(Self {
            voxels: match value("OreoVxl").as_str() {
                "native" => Voxels::Native,
                "surface" => Voxels::Surface,
                "mesh" => Voxels::Mesh,
                _ => Voxels::Preset,
            },
            water: level("OreoWater"),
            lights: level("OreoLighting"),
            weather: level("OreoEffects"),
            capture: vera.read_bool("OreoDx12Capture", false),
        })
    }

    pub(super) fn read(dir: Option<&Path>) -> Self {
        let Some(path) = dir.map(|d| d.join("VERA.INI")) else {
            return Self::default();
        };
        std::fs::read(path)
            .ok()
            .and_then(|b| Self::parse(&b))
            .unwrap_or_default()
    }

    pub(super) fn needs_pipeline(self) -> bool {
        matches!(self.water, Level::Balanced | Level::Full)
            || matches!(self.lights, Level::Balanced | Level::Full)
            || matches!(self.voxels, Voxels::Surface | Voxels::Mesh)
    }

    pub(super) fn detailed_water(self) -> bool {
        matches!(self.water, Level::Full | Level::Preset)
    }

    pub(super) fn sun(self) -> bool {
        self.lights == Level::Full
    }

    pub(super) fn allow_filter(self, live_light: bool) -> bool {
        if live_light {
            matches!(self.lights, Level::Preset | Level::Full)
        } else {
            matches!(self.weather, Level::Preset | Level::Full)
        }
    }

    pub(super) fn snow(self, amount: f32) -> f32 {
        match self.weather {
            Level::Off => 0.,
            Level::Balanced => amount * 0.5,
            _ => amount,
        }
    }

    pub(super) fn apply(self, t: &mut Tuning) {
        if self.voxels != Voxels::Preset {
            t.vxl_surface = self.voxels == Voxels::Surface;
            t.vxl_mesh = self.voxels == Voxels::Mesh;
        }
        match self.water {
            Level::Off => t.water = 0.,
            Level::Balanced | Level::Full if t.water <= 0. => t.water = 1.,
            _ => {}
        }
        match self.lights {
            Level::Off => t.bloom = 0.,
            Level::Balanced | Level::Full if t.bloom <= 0. => t.bloom = 1.,
            _ => {}
        }
        if !self.allow_filter(false) {
            t.cloud = 0.;
        }
        log::info!(
            "Oreo player graphics {self:?} · water={} bloom={} surface={} mesh={} capture={}",
            t.water,
            t.bloom,
            t.vxl_surface,
            t.vxl_mesh,
            self.capture
        );
    }
}

#[cfg(windows)]
pub(in crate::render) fn capture_option() -> Option<String> {
    std::env::var("OREO_DX12_WINDOW_CAPTURE").ok().or_else(|| {
        Quality::read(std::env::current_dir().ok().as_deref())
            .capture
            .then(|| "1".into())
    })
}

#[cfg(test)]
#[test]
fn oreo_player_graphics_uses_opt_in_limits_and_separate_weather_and_light() {
    let normal = Quality::default();
    assert!(!normal.needs_pipeline() && normal.detailed_water() && normal.allow_filter(true));
    assert_eq!(normal.snow(0.75), 0.75);
    let q=Quality::parse(b"[VERA]\nOreoVxl=mesh\nOreoWater=balanced\nOreoLighting=full\nOreoEffects=balanced\nOreoDx12Capture=yes\n").unwrap();
    assert!(q.needs_pipeline() && !q.detailed_water() && q.sun() && q.capture);
    assert!(!q.allow_filter(false) && q.allow_filter(true));
    assert_eq!(q.snow(1.), 0.5);
    let low =
        Quality::parse(b"[VERA]\nOreoLighting=off\nOreoEffects=off\nOreoWater=off\n").unwrap();
    assert!(!low.needs_pipeline() && !low.allow_filter(true) && !low.allow_filter(false));
    assert_eq!(low.snow(1.), 0.);
}
