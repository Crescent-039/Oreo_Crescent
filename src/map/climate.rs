//! Optional presentation timeline. Never sampled by world logic, pathfinding or RNG.
//! One parser serves loose maps, campaigns and the saved map metadata envelope.
use crate::rules::ini_parser::IniFile;
use serde::{Deserialize, Serialize};

pub const MAX_ZONES: usize = 8;
pub const MAX_STEPS: usize = 16;
pub const SECTION: &str = "OreoWeather";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    #[default]
    Clear,
    Rain,
    Snow,
    Fog,
    Sand,
    Storm,
    Blizzard,
    Cycle,
}
impl Kind {
    fn read(value: &str) -> Result<Self, &'static str> {
        Ok(match value.trim().to_ascii_lowercase().as_str() {
            "clear" => Self::Clear,
            "rain" => Self::Rain,
            "snow" => Self::Snow,
            "fog" => Self::Fog,
            "sand" | "sandstorm" => Self::Sand,
            "storm" | "thunderstorm" => Self::Storm,
            "blizzard" => Self::Blizzard,
            "cycle" => Self::Cycle,
            _ => return Err("unknown Mode"),
        })
    }
    pub fn temperature(self) -> i16 {
        match self {
            Self::Snow | Self::Blizzard => -8,
            Self::Sand => 34,
            _ => 14,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Profile {
    pub kind: Kind,
    pub strength: u8,
    pub temperature: i16,
    pub wind: i16,
    pub speed: u16,
}
impl Profile {
    pub fn new(kind: Kind) -> Self {
        Self {
            kind,
            strength: 85,
            temperature: kind.temperature(),
            wind: 20,
            speed: 55,
        }
    }
    fn valid(self) -> bool {
        self.strength <= 100
            && (-60..=60).contains(&self.temperature)
            && (-180..=180).contains(&self.wind)
            && self.speed <= 200
    }
    fn parse(v: &[&str]) -> Result<Self, &'static str> {
        if v.len() != 5 {
            return Err("expected Mode, Strength, Temperature, Wind, Speed");
        }
        Ok(Self {
            kind: Kind::read(v[0])?,
            strength: num(v[1])?,
            temperature: num(v[2])?,
            wind: num(v[3])?,
            speed: num(v[4])?,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Zone {
    pub name: String,
    pub center: [u16; 2],
    pub radius: u16,
    pub feather: u16,
    pub climate: Profile,
    /// Start, exclusive end, fade at both ends. None is permanently present.
    pub window: Option<[u32; 3]>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Plan {
    pub enabled: bool,
    pub base: Profile,
    pub seed: u32,
    pub period: u32,
    pub repeat: bool,
    pub transition: u32,
    pub steps: Vec<(u32, Profile)>,
    pub zones: Vec<Zone>,
}

fn num<T: std::str::FromStr>(s: &str) -> Result<T, &'static str> {
    s.trim().parse().map_err(|_| "invalid numeric field")
}

impl Plan {
    pub fn new(kind: Kind) -> Self {
        Self {
            enabled: true,
            base: Profile::new(kind),
            seed: 47,
            period: 2400,
            transition: 90,
            repeat: true,
            steps: Vec::new(),
            zones: Vec::new(),
        }
    }
    pub fn validate(&self) -> Result<(), &'static str> {
        if !self.base.valid()
            || !(60..=864000).contains(&self.period)
            || self.transition > self.period
            || self.steps.len() > MAX_STEPS
            || self.zones.len() > MAX_ZONES
        {
            return Err("invalid weather parameters or timeline limits");
        }
        let mut previous = 0;
        for &(at, p) in &self.steps {
            if !p.valid()
                || at <= previous
                || at >= self.period
                || p.kind == Kind::Cycle
                || self.base.kind == Kind::Cycle
            {
                return Err("steps must increase within Period and cannot nest Cycle");
            }
            previous = at;
        }
        for (i, z) in self.zones.iter().enumerate() {
            if z.name.is_empty()
                || z.name.len() > 48
                || z.name.chars().any(char::is_control)
                || self.zones[..i]
                    .iter()
                    .any(|a| a.name.eq_ignore_ascii_case(&z.name))
                || z.center.iter().any(|&i| i >= 1024)
                || !(1..=1024).contains(&z.radius)
                || z.feather > z.radius
                || !z.climate.valid()
                || z.climate.kind == Kind::Cycle
                || z.window.is_some_and(|[start, end, fade]| {
                    start >= end || end > self.period || fade > (end - start) / 2
                })
            {
                return Err("invalid zone name, bounds, timing or profile");
            }
        }
        Ok(())
    }
    pub fn parse(ini: &IniFile) -> Result<Option<Self>, &'static str> {
        let Some(s) = ini.section(SECTION) else {
            return Ok(None);
        };
        let mut p = Self::new(Kind::Clear);
        if !s.read_bool("Enabled", true) {
            p.enabled = false;
            return Ok(Some(p));
        }
        let read = |key: &str| s.read_name(key, 512).map(str::trim);
        if let Some(t) = read("Mode") {
            p.base = Profile::new(Kind::read(t)?);
        }
        if let Some(t) = read("Strength") {
            p.base.strength = num(t)?;
        }
        if let Some(t) = read("Temperature") {
            p.base.temperature = num(t)?;
        }
        if let Some(t) = read("Wind") {
            p.base.wind = num(t)?;
        }
        if let Some(t) = read("Speed") {
            p.base.speed = num(t)?;
        }
        if let Some(t) = read("Period") {
            p.period = num(t)?;
        }
        if let Some(t) = read("Seed") {
            p.seed = num(t)?;
        }
        if let Some(t) = read("Transition") {
            p.transition = num(t)?;
        } else {
            p.transition = p.transition.min(p.period / 3);
        }
        p.repeat = s.read_bool("Loop", true);
        for key in s.keys() {
            let k = key.to_ascii_lowercase();
            for (prefix, limit) in [("step", MAX_STEPS), ("zone", MAX_ZONES)] {
                if let Some(index) = k.strip_prefix(prefix)
                    && !index
                        .parse::<usize>()
                        .is_ok_and(|n| (1..=limit).contains(&n) && n.to_string() == index)
                {
                    return Err("expected Step1..16 or Zone1..8");
                }
            }
        }
        for i in 1..=MAX_STEPS {
            if let Some(row) = read(&format!("Step{i}")) {
                let (at, profile) = row.split_once(',').ok_or("missing step profile")?;
                p.steps.push((
                    num(at)?,
                    Profile::parse(&profile.split(',').collect::<Vec<_>>())?,
                ));
            }
        }
        for i in 1..=MAX_ZONES {
            if let Some(row) = read(&format!("Zone{i}")) {
                let v = row.split(',').map(str::trim).collect::<Vec<_>>();
                if !matches!(v.len(), 10 | 13) {
                    return Err("zone needs 10 or 13 fields");
                }
                p.zones.push(Zone {
                    name: v[0].to_string(),
                    center: [num(v[1])?, num(v[2])?],
                    radius: num(v[3])?,
                    feather: num(v[4])?,
                    climate: Profile::parse(&v[5..10])?,
                    window: if v.len() == 13 {
                        Some([num(v[10])?, num(v[11])?, num(v[12])?])
                    } else {
                        None
                    },
                });
            }
        }
        p.validate()?;
        Ok(Some(p))
    }

    pub fn load(ini: &IniFile) -> Option<Self> {
        Self::parse(ini).unwrap_or_else(|why| {
            log::warn!("Ignoring [{SECTION}]: {why}");
            Some(Self {
                enabled: false,
                ..Self::new(Kind::Clear)
            })
        })
    }
}

#[cfg(all(test, tests_map))]
mod tests {
    use super::*;
    const SAMPLE: &str = "[OreoWeather]\nMode=Rain\nPeriod=480\nStep1=90,Snow,70,-12,15,70\nZone1=Harbor,55,76,13,3,Storm,80,6,25,120,0,420,32\n";
    #[test]
    fn weather_plan_map_save_roundtrip_and_bounds() {
        let plan = Plan::parse(&IniFile::from_str(SAMPLE)).unwrap().unwrap();
        assert_eq!(plan.steps[0].1.temperature, -12);
        assert_eq!(plan.zones[0].window, Some([0, 420, 32]));
        let bytes = serde_json::to_vec(&plan).unwrap();
        assert_eq!(plan, serde_json::from_slice(&bytes).unwrap());
        for bad in [
            "Wind=900",
            "Strength=-1",
            "Step2=30,Clear,90,20,4,30",
            "Zone9=bad",
            "Zone3=Harbor,9,9,1,1,Fog,10,14,30,20",
            "Zone2=A,0,0,1,1,Snow,55,-1,0,0,60,42,0",
        ] {
            assert!(
                Plan::parse(&IniFile::from_str(&format!("{SAMPLE}{bad}\n"))).is_err(),
                "{bad}"
            );
        }
        assert!(
            Plan::parse(&IniFile::from_str("[Basic]\nName=Dry"))
                .unwrap()
                .is_none()
        );
    }
}
