//! Strict values for well-known fields. The text form remains available
//! through project.index on the file, even for mod-specific syntax.
use super::*;
enum Ty {
    Int(&'static str),
    Number(&'static str),
    Bool,
    Text,
    Ref(&'static str),
}
fn weapon_key(key: &str) -> bool {
    matches!(
        key,
        "Primary"
            | "Secondary"
            | "ElitePrimary"
            | "EliteSecondary"
            | "DeathWeapon"
            | "ShrapnelWeapon"
            | "OccupyWeapon"
            | "EliteOccupyWeapon"
            | "AirburstWeapon"
    ) || key
        .strip_prefix("Elite")
        .unwrap_or(key)
        .strip_prefix("Weapon")
        .is_some_and(|tail| !tail.is_empty() && tail.bytes().all(|b| b.is_ascii_digit()))
}
fn ty(file: &str, key: &str) -> Ty {
    if file == "artmd.ini" {
        return match key {
            "Voxel" | "Remapable" | "UseLineTrail" | "NewTheater" | "Theater" | "Shadow" => {
                Ty::Bool
            }
            "Facings" | "WalkFrames" | "StartWalkFrame" | "LoopCount" | "Frames" => {
                Ty::Int("count")
            }
            "Cameo" | "AltCameo" | "Image" => Ty::Ref("asset"),
            _ => Ty::Text,
        };
    }
    if file != "rulesmd.ini" {
        return Ty::Text;
    }
    match key {
        "Cost" | "Soylent" | "Bounty.Value" => Ty::Int("credits"),
        "Strength" | "Damage" => Ty::Int("hitPoints"),
        "ROF" | "BurstDelay0" | "BurstDelay1" | "BurstDelay2" | "BurstDelay3" => Ty::Int("ticks"),
        "DeployFireWeapon" | "Ammo" | "Burst" | "Passengers" | "WeaponCount" | "TechLevel"
        | "InfDeath" | "Sight" => Ty::Int(if key == "Sight" { "cells" } else { "count" }),
        "Speed" | "Power" | "ROT" => Ty::Int("engineUnits"),
        "Weight" | "Size" => Ty::Number("engineUnits"),
        "Range" | "MinimumRange" | "CellSpread" => Ty::Number("cells"),
        "PercentAtMax" => Ty::Number("ratio"),
        "Occupier" | "Turret" | "Cloakable" | "Trainable" | "Naval" | "Crushable"
        | "Selectable" | "AA" | "AG" | "Arcing" | "Invisible" | "Bright" | "FireOnce"
        | "IsLaser" | "IsElectricBolt" | "IsRailgun" | "Wall" | "Wood" | "Sparky" | "Tiberium"
        | "Conventional" => Ty::Bool,
        "Warhead" => Ty::Ref("warhead"),
        "Projectile" => Ty::Ref("projectile"),
        "Image" => Ty::Ref("art"),
        "DeploysInto" | "UndeploysInto" | "Spawns" | "PowersUpBuilding" => Ty::Ref("unit"),
        "SuperWeapon" | "SuperWeapon2" => Ty::Ref("superweapon"),
        _ if weapon_key(key) => Ty::Ref("weapon"),
        _ => Ty::Text,
    }
}
pub(super) fn reference(file: &str, key: &str) -> Option<&'static str> {
    match ty(file, key) {
        Ty::Ref(s) => Some(s),
        _ => None,
    }
}
pub(in super::super) fn schema(file: &str, key: &str) -> Value {
    match ty(file, key) {
        Ty::Int(unit) => json!({"type":"integer","unit":unit,"min":i32::MIN,"max":i32::MAX}),
        Ty::Number(unit) => json!({"type":"number","unit":unit}),
        Ty::Bool => json!({"type":"boolean","written":["no","yes"]}),
        Ty::Text => json!({"type":"string"}),
        Ty::Ref(target) => json!({"type":"string","reference":target}),
    }
}
pub(super) fn read(file: &str, key: &str, text: &str) -> Value {
    let fallback = || Value::String(text.to_owned());
    match ty(file, key) {
        Ty::Int(_) => text
            .parse::<i32>()
            .map(Value::from)
            .unwrap_or_else(|_| fallback()),
        Ty::Number(_) => text
            .parse::<f64>()
            .ok()
            .filter(|n| n.is_finite())
            .map_or_else(fallback, Value::from),
        Ty::Bool => match text.to_ascii_lowercase().as_str() {
            "true" | "yes" | "1" => Value::Bool(true),
            "false" | "no" | "0" => Value::Bool(false),
            _ => fallback(),
        },
        _ => fallback(),
    }
}
pub(super) fn write(file: &str, key: &str, v: &Value) -> Result<String> {
    let text = match ty(file, key) {
        Ty::Bool => {
            if v.as_bool()
                .with_context(|| format!("{key}: expected a JSON boolean"))?
            {
                "yes".into()
            } else {
                "no".into()
            }
        }
        Ty::Int(_) => v
            .as_i64()
            .and_then(|n| i32::try_from(n).ok())
            .with_context(|| format!("{key}: expected a signed 32-bit integer"))?
            .to_string(),
        Ty::Number(_) => v
            .as_f64()
            .filter(|n| n.is_finite())
            .with_context(|| format!("{key}: expected a finite number"))?
            .to_string(),
        Ty::Text | Ty::Ref(_) => v
            .as_str()
            .with_context(|| format!("{key}: expected a string"))?
            .to_owned(),
    };
    ensure!(
        !text.is_empty()
            && text.trim() == text
            && !text.contains(';')
            && !text.chars().any(char::is_control),
        "{key}: use a nonempty single-line value without outer whitespace or comments"
    );
    Ok(text)
}
