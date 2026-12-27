//! Read the live typed object and the actual process receipts side by side.
//! A text key in a late INI is not sufficient evidence for a winner: a missing
//! type, malformed value, policy or application default may retain a prior read.
use super::*;
use vera20k_core::rules::{native_processing::observation::PassField, ruleset::RuleSet};

fn name<'a>(p: &'a Value, k: &str) -> Result<&'a str> {
    let s = field(p, k)?;
    ensure!(
        !s.is_empty() && s.len() <= 128 && s.trim() == s && !s.chars().any(char::is_control),
        "invalid INI name"
    );
    Ok(s)
}

fn typed(rules: &RuleSet, section: &str) -> (&'static str, Value) {
    if let Some(w) = rules.weapon(section) {
        return (
            "weapon",
            json!({"Damage":w.damage,"ROF":w.rof,"Range":w.range_leptons,
            "Speed":w.speed,"Burst":w.burst,"Projectile":w.projectile,"Warhead":w.warhead,
            "IsLaser":w.is_laser,"IsElectricBolt":w.is_electric_bolt,
            "IsRailgun":w.is_railgun,"LaserDuration":w.laser_duration,"Laser.Tracking":w.laser_tracking,
            "AmbientDamage":w.ambient_damage}),
        );
    }
    if let Some(o) = rules.object(section) {
        return (
            "object",
            json!({"Strength":o.strength,"Cost":o.cost,"Armor":o.armor,"Image":o.image,
            "Primary":o.primary(),"Secondary":o.weapon_at(1),"ElitePrimary":o.elite_weapon_at(0),
            "EliteSecondary":o.elite_weapon_at(1),"Sight":o.sight,"Speed":o.speed,
            "TechLevel":o.tech_level,"DeathWeapon":o.death_weapon}),
        );
    }
    if let Some(w) = rules.warhead(section) {
        return (
            "warhead",
            json!({"Verses":w.verses_f64,"CellSpread":w.cell_spread_f64,
            "PercentAtMax":w.percent_at_max_f64,"AffectsAllies":w.affects_allies,
            "Wood":w.wood,"Wall":w.wall,"InfDeath":w.inf_death,"AnimList":w.anim_list}),
        );
    }
    ("ini", json!({}))
}

fn clip(text: Option<&str>) -> Option<String> {
    text.map(|s| s.chars().take(512).collect())
}

fn explain(history: &[PassField<'_>], effective: Option<&Value>, scalar: bool) -> Value {
    let mut previous = None;
    let mut last_change = None;
    let mut changed_after_prior = false;
    let mut layers = Vec::new();
    for row in history {
        let now = row.weapon_value;
        let changed = previous.zip(now).is_some_and(|(a, b)| a != b);
        let reason = match (scalar, row.text, now) {
            (false, Some(_), _) => "source-key-present",
            (false, None, _) => "source-key-absent",
            (true, _, _) if row.duplicate_weapon_ids => "ambiguous-weapon-id",
            (true, _, None) => "weapon-not-in-registry",
            (true, None, Some(_)) if previous.is_none() => "initial-registry-value",
            (true, None, Some(_)) if changed => "changed-without-key",
            (true, None, Some(_)) => "absent-retained",
            (true, Some(_), Some(_)) if previous.is_none() => "first-registered-value",
            (true, Some(_), Some(_)) if changed => "overridden",
            (true, Some(_), Some(_)) => "same-value-or-reader-fallback",
        };
        if scalar && (changed || now.is_some() && previous.is_none()) {
            last_change = Some(row.layer);
            changed_after_prior |= changed;
        }
        previous = now;
        layers.push(
            json!({"layer":row.layer,"text":clip(row.text),"afterPass":now,
            "textTruncated":row.text.is_some_and(|s|s.chars().count()>512),"reason":reason}),
        );
    }
    let matches = scalar
        && previous.is_some()
        && previous.map(i64::from) == effective.and_then(Value::as_i64);
    let reason = if effective.is_none() {
        "typed-reader-not-instrumented"
    } else if scalar && previous.is_some() && !matches {
        "final-projection-differs"
    } else if history.iter().all(|s| s.text.is_none()) {
        "no-explicit-key-default-or-retained"
    } else if matches {
        "confirmed-registry-and-runtime"
    } else {
        "runtime-confirmed-per-pass-values-unobserved"
    };
    json!({"effective":effective,"typed":effective.is_some(),"passes":layers,"reason":reason,
        "lastChange":if matches {last_change} else {None},
        "changedAfterPriorPass":scalar.then_some(changed_after_prior),
        "matchesLastPass":scalar.then_some(matches)})
}

impl Room {
    pub(in super::super::super) fn provenance_rules(&self, p: &Value) -> Result<Value> {
        ensure!(
            self.record,
            "simulation opened with trace=false, no rule observations recorded"
        );
        ensure!(
            p.get("entity").is_some() ^ p.get("section").is_some(),
            "choose exactly one of entity or section"
        );
        let sim = self.world.sim();
        let rules = &self.world.runtime.resources.rules;
        let section = if p.get("entity").is_some() {
            let id = number(p, "entity", 1, (1 << 46) - 1, 1)?;
            let item = sim
                .entities()
                .get(id)
                .context("entity absent from current frame")?;
            sim.interner().resolve(item.type_ref())
        } else {
            name(p, "section")?
        };
        let requested = section;
        // The runtime registries permit case aliases. INI lookups do not.
        // Read the exact spelling the runtime object was registered under.
        let section = rules
            .weapon(requested)
            .map(|v| v.id.as_str())
            .or_else(|| rules.object(requested).map(|v| v.id.as_str()))
            .or_else(|| rules.warhead(requested).map(|v| v.id.as_str()))
            .unwrap_or(requested);
        let (kind, values) = typed(rules, section);
        let keys = if p.get("key").is_some() {
            vec![name(p, "key")?]
        } else {
            let keys = values
                .as_object()
                .context("expected runtime fields")?
                .keys()
                .map(String::as_str)
                .collect::<Vec<_>>();
            ensure!(
                !keys.is_empty(),
                "unrecognized section, specify key for raw layer evidence"
            );
            keys
        };
        let mut fields = serde_json::Map::new();
        for supplied in keys {
            let key = values
                .as_object()
                .and_then(|entries| entries.keys().find(|k| k.eq_ignore_ascii_case(supplied)))
                .map_or(supplied, String::as_str);
            let history = self.sources.passes.field(section, key);
            let scalar = kind == "weapon" && matches!(key, "Damage" | "Speed" | "Range");
            let mut row = explain(&history, values.get(key), scalar);
            row["processedIni"] = json!(clip(self.sources.processed(section, key)));
            row["artIni"] = json!(clip(self.sources.art(section, key)));
            row["units"] = json!(match (kind, key) {
                ("weapon", "Range") => "leptons",
                ("weapon", "Speed") | ("object", "Speed") => "engine speed",
                ("warhead", "Verses") => "multipliers",
                ("weapon", "ROF" | "LaserDuration") => "frames",
                _ => "runtime",
            });
            row["registryKey"] = json!(key);
            fields.insert(supplied.to_owned(), row);
        }
        Ok(
            json!({"revision":self.recipe.revision,"draft":self.recipe.setup.get("draft").is_some(),
            "section":section,"requestedSection":requested,"kind":kind,"entity":p.get("entity"),"frame":self.frame,
            "iniHash":format!("{:016x}",rules.source_ini_hash()),
            "sources":self.sources.sources,"modeRequested":self.sources.mode,
            "scenario":{"file":self.recipe.map,"sha256":self.recipe.map_digest},
            "modModuleSha256":self.sources.mod_module_sha256,"plugins":self.recipe.slots,
            "fields":fields,"scope":"Typed fields from the loaded RuleSet. Weapon Damage, Range and Speed also retain the live registry after each pass. INI text and include identities alone are not proof of a typed winner."}),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn pass<'a>(layer: &'static str, text: Option<&'a str>, value: Option<i32>) -> PassField<'a> {
        PassField {
            layer,
            text,
            weapon_value: value,
            duplicate_weapon_ids: false,
        }
    }

    #[test]
    fn provenance_overrides_require_actual_registry_changes_and_typed_agreement() {
        let h = [
            pass("rules", Some("80"), Some(80)),
            pass("mode", None, Some(80)),
            pass("scenario", Some("123"), Some(123)),
            pass("map-script", Some("$bad?"), Some(123)),
        ];
        let row = explain(&h, Some(&json!(123)), true);
        assert_eq!(row["lastChange"], "scenario");
        assert_eq!(row["passes"][1]["reason"], "absent-retained");
        assert_eq!(row["changedAfterPriorPass"], true);
        assert!(explain(&h, Some(&json!(120)), true)["lastChange"].is_null());
        assert!(explain(&h, None, false)["lastChange"].is_null());
    }
}
