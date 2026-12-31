//! Optional surface appearance carried by the installed warhead.
//! These values are never an input to damage, the cell grid, or RNG.
use super::ini_parser::IniSection;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum ImpactKind {
    #[default]
    Auto,
    Bullet,
    Explosive,
    Artillery,
    Bomb,
    Fire,
    Laser,
    Nuclear,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TerrainImpact {
    pub enabled: Option<bool>,
    pub kind: ImpactKind,
    pub radius: Option<f32>,
    pub depth: Option<f32>,
    pub rim_height: Option<f32>,
    pub scorch: Option<f32>,
    pub debris: Option<f32>,
    pub vegetation_damage: Option<f32>,
    /// Visual wave reach in cells, independent of the terrain scar and weapon damage.
    pub vegetation_radius: Option<f32>,
    /// Keep heat-felled trees as scorched trunks until this ground is cleared.
    /// Presentation only. This never authorizes a fall by itself.
    pub charred_timber: bool,
    /// Ticks from blast centre to the outer vegetation impulse. Zero is immediate.
    pub wave_frames: u16,
    /// -1 lasts for this match, 0 takes the impact preset, otherwise committed frames.
    pub lifetime: Option<i32>,
}

impl TerrainImpact {
    pub(super) fn read(s: &IniSection) -> Self {
        let number = |key: &str, min: f32, max: f32| {
            s.raw_value(key)?
                .trim()
                .parse::<f32>()
                .ok()
                .filter(|x| x.is_finite() && (min..=max).contains(x))
        };
        let toggle = |key: &str| {
            s.raw_value(key)
                .and_then(|v| match v.trim().to_ascii_lowercase().as_str() {
                    "yes" | "true" | "1" | "on" => Some(true),
                    "no" | "false" | "0" | "off" => Some(false),
                    _ => None,
                })
        };
        let kind = match s
            .raw_value("TerrainImpact.Type")
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase()
            .as_str()
        {
            "bullet" => ImpactKind::Bullet,
            "explosive" => ImpactKind::Explosive,
            "artillery" => ImpactKind::Artillery,
            "bomb" => ImpactKind::Bomb,
            "fire" => ImpactKind::Fire,
            "laser" => ImpactKind::Laser,
            "nuclear" => ImpactKind::Nuclear,
            _ => ImpactKind::Auto,
        };
        Self {
            enabled: toggle("TerrainImpact"),
            charred_timber: toggle("TerrainImpact.CharredTimber").unwrap_or(false),
            kind,
            radius: number("TerrainImpact.Radius", 0.05, 8.0),
            depth: number("TerrainImpact.Depth", 0., 1.),
            rim_height: number("TerrainImpact.RimHeight", 0., 1.),
            scorch: number("TerrainImpact.Scorch", 0., 1.),
            debris: number("TerrainImpact.Debris", 0., 1.),
            vegetation_damage: number("TerrainImpact.VegetationDamage", 0., 1.),
            vegetation_radius: number("TerrainImpact.VegetationRadius", 0.05, 24.),
            wave_frames: s
                .raw_value("TerrainImpact.WaveFrames")
                .and_then(|v| v.trim().parse::<u16>().ok())
                .filter(|n| *n <= 600)
                .unwrap_or(0),
            lifetime: s
                .raw_value("TerrainImpact.Lifetime")
                .and_then(|v| v.trim().parse().ok())
                .filter(|n| (-1..=216_000).contains(n)),
        }
    }
}

#[cfg(all(test, tests_rules_o_z))]
mod tests {
    use super::*;
    use crate::rules::ini_parser::IniFile;
    #[test]
    fn explicit_zero_disabled_and_malformed_impacts_are_distinct() {
        let ini = IniFile::from_str(
            "[X]\nTerrainImpact=yes\nTerrainImpact.Type=lAsEr\nTerrainImpact.Radius=0.18\nTerrainImpact.Depth=0\nTerrainImpact.Scorch=0.3\nTerrainImpact.Debris=0.65\nTerrainImpact.RimHeight=0.03\nTerrainImpact.Lifetime=-1\nTerrainImpact.VegetationDamage=0.4\nTerrainImpact.WaveFrames=24\nTerrainImpact.CharredTimber=YeS\nTerrainImpact.VegetationRadius=16.8\n[Y]\nTerrainImpact.VegetationRadius=24.1\nTerrainImpact.CharredTimber=bad\nTerrainImpact=no\nTerrainImpact.Radius=nan\nTerrainImpact.Depth=-0.1\nTerrainImpact.Type=fake\nTerrainImpact.Lifetime=-2\nTerrainImpact.WaveFrames=601\n",
        );
        let x = super::super::warhead_type::WarheadType::from_ini_section(
            "X",
            ini.section("X").unwrap(),
        )
        .terrain_impact;
        assert_eq!(
            x,
            TerrainImpact {
                enabled: Some(true),
                kind: ImpactKind::Laser,
                radius: Some(0.18),
                depth: Some(0.),
                rim_height: Some(0.03),
                scorch: Some(0.3),
                debris: Some(0.65),
                vegetation_damage: Some(0.4),
                vegetation_radius: Some(16.8),
                wave_frames: 24,
                charred_timber: true,
                lifetime: Some(-1)
            }
        );
        assert_eq!(
            TerrainImpact::read(ini.section("Y").unwrap()),
            TerrainImpact {
                enabled: Some(false),
                ..Default::default()
            }
        );
    }
}
