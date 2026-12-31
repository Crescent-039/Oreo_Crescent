use super::ini_parser::{IniFile, IniSection};
use std::collections::BTreeMap;

// ExtraPhobos WarheadTypeExt::ApplyDirectional. Keep global and per-type
// overrides in the rules snapshot; only real projectile contacts consult it.
#[derive(Clone, Debug, Hash)]
struct Armor {
    enabled: bool,
    factor: [u64; 3],
    front: i32,
    back: i32,
}
#[derive(Clone, Debug, Hash)]
pub(crate) struct Directional {
    default: Armor,
    units: BTreeMap<String, Armor>,
    warhead: (bool, u64),
    overrides: BTreeMap<String, (bool, u64)>,
}
fn ratio(s: &IniSection, key: &str, default: u64) -> u64 {
    let x = s.read_double(key, f64::from_bits(default));
    if x.is_finite() && x >= 0.0 {
        x.to_bits()
    } else {
        default
    }
}
impl Armor {
    fn read(s: &IniSection, base: &Self) -> Self {
        let field = |key: &str, fallback: i32| {
            (s.read_double(key, f64::from(fallback) / 16384.0)
                .clamp(0.0, 1.0)
                * 16384.0) as i32
        };
        Self {
            enabled: s.read_bool("DirectionalArmor", base.enabled),
            factor: [
                ratio(s, "DirectionalArmor.FrontMultiplier", base.factor[0]),
                ratio(s, "DirectionalArmor.SideMultiplier", base.factor[1]),
                ratio(s, "DirectionalArmor.BackMultiplier", base.factor[2]),
            ],
            front: field("DirectionalArmor.FrontField", base.front),
            back: field("DirectionalArmor.BackField", base.back),
        }
    }
}
// YRpp DirStruct::SetRadian<65536> truncates BEFORE adding the
// quarter turn. The retail facing helper uses a 65534-unit circle.
pub(crate) fn shot_heading(dx: i32, dy: i32) -> u16 {
    use crate::util::direction_tables::native_atan2_f32;
    use crate::util::native_x87::{NativeF32Bits, X87Chop53};
    match (dx, dy) {
        (0, y) => {
            if y > 0 {
                32768
            } else {
                0
            }
        }
        (x, 0) => {
            if x > 0 {
                16384
            } else {
                49152
            }
        }
        _ => {
            let bits = |v: i32| NativeF32Bits::from_bits((v as f32).to_bits());
            let a = native_atan2_f32(bits(dy.wrapping_neg()), bits(dx));
            let rad = f64::from_bits(X87Chop53::store_f64(a).expect("finite direction").bits());
            (16384 - (rad / (std::f64::consts::TAU / 65536.0)) as i32) as u16
        }
    }
}
impl Directional {
    pub(crate) fn read(ini: &IniFile) -> Self {
        super::phobos_switch::phobos_read(|| {
            let g = ini.section_or_empty("CombatDamage");
            let default = Armor::read(
                g,
                &Armor {
                    enabled: false,
                    factor: [1.0f64.to_bits(); 3],
                    front: 0,
                    back: 0,
                },
            );
            let warhead = (
                g.read_bool("DirectionalWarhead", false),
                ratio(g, "Directional.Multiplier", 1.0f64.to_bits()),
            );
            let mut units = BTreeMap::new();
            let mut overrides = BTreeMap::new();
            for name in ini.section_names() {
                if name.eq_ignore_ascii_case("CombatDamage") {
                    continue;
                }
                let s = ini.section_or_empty(name);
                if s.is_present("DirectionalArmor")
                    || s.is_present("DirectionalArmor.FrontMultiplier")
                    || s.is_present("DirectionalArmor.SideMultiplier")
                    || s.is_present("DirectionalArmor.BackMultiplier")
                    || s.is_present("DirectionalArmor.FrontField")
                    || s.is_present("DirectionalArmor.BackField")
                {
                    units.insert(name.to_ascii_uppercase(), Armor::read(s, &default));
                }
                if s.is_present("Directional") || s.is_present("Directional.Multiplier") {
                    overrides.insert(
                        name.to_ascii_uppercase(),
                        (
                            s.read_bool("Directional", warhead.0),
                            ratio(s, "Directional.Multiplier", warhead.1),
                        ),
                    );
                }
            }
            Self {
                default,
                warhead,
                units,
                overrides,
            }
        })
    }
    pub(crate) fn enabled(&self) -> bool {
        (self.default.enabled || !self.units.is_empty())
            && (self.warhead.0 || !self.overrides.is_empty())
    }
    pub(crate) fn adjust(&self, name: &str, wh: &str, heading: u16, body: u16, damage: i32) -> i32 {
        let a = self
            .units
            .get(&name.to_ascii_uppercase())
            .unwrap_or(&self.default);
        let (active, scale) = if self.overrides.is_empty() {
            self.warhead
        } else {
            self.overrides
                .get(&wh.to_ascii_uppercase())
                .copied()
                .unwrap_or(self.warhead)
        };
        if !a.enabled || !active || damage <= 0 {
            return damage;
        }
        let delta = i32::from((heading.wrapping_sub(body) as i16).unsigned_abs());
        let index = if (delta - 32768).abs() <= a.front {
            0
        } else if delta < a.back {
            2
        } else {
            1
        };
        (f64::from(damage) * (f64::from_bits(a.factor[index]) * f64::from_bits(scale))) as i32
    }
}
#[cfg(all(test, tests_rules_a_n))]
mod tests {
    use super::*;
    #[test]
    fn directional_fields_survive_overrides_and_wrap_symmetrically() {
        let r = Directional::read(&IniFile::from_str(
            "[CombatDamage]\nDirectionalArmor=yes\nDirectionalWarhead=yes\nDirectionalArmor.BackField=0.25\nDirectionalArmor.BackMultiplier=2\n[T]\nDirectionalArmor.FrontMultiplier=0.75\n",
        ));
        for h in [1, u16::MAX] {
            assert_eq!(r.adjust("T", "AP", h, 0, 40), 80);
        }
        for h in [6000, 59536] {
            assert_eq!(r.adjust("T", "AP", h, 0, 40), 40);
        }
    }

    #[test]
    fn flight_directional_overrides_and_zero_width_rear() {
        let r = Directional::read(&IniFile::from_str(
            "[CombatDamage]\nDirectionalArmor=yes\nDirectionalWarhead=yes\nDirectionalArmor.FrontMultiplier=0.85\nDirectionalArmor.BackMultiplier=1.25\n[PLATE]\nDirectionalArmor.BackField=0.5\nDirectionalArmor.FrontMultiplier=0.65\n[OTHER]\nDirectional=no\n",
        ));
        assert_eq!(shot_heading(543, 0), 16384);
        assert_eq!(shot_heading(-543, 0), 49152);
        assert_eq!(r.adjust("tank", "ap", shot_heading(543, 0), 49152, 65), 55);
        assert_eq!(r.adjust("tank", "ap", 0, 32768, 65), 55);
        assert_eq!(r.adjust("tank", "ap", 0, 0, 65), 65);
        assert_eq!(r.adjust("plate", "ap", 0, 0, 65), 81);
        assert_eq!(r.adjust("plate", "ap", 0, 32768, 65), 42);
        assert_eq!(r.adjust("plate", "other", 0, 32768, 65), 65);
        assert!(!Directional::read(&IniFile::empty()).enabled());
    }
}
