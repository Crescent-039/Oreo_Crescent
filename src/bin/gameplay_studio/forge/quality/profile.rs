//! Only typed local data is accepted. A project cannot name an executable,
//! pass environment variables or choose an output directory.
use super::*;
use serde::Serialize;

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(super) struct Profile {
    pub version: u32,
    #[serde(default)]
    pub navigation: Vec<Value>,
    pub shots: Vec<Shot>,
    pub benchmarks: Vec<Bench>,
    #[serde(default)]
    pub journeys: Vec<Journey>,
    /// Optional non-gating observation settings for the workbench. The
    /// archived blind trace carries its own settings for repeatability.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub blind_surveys: BTreeMap<String, Value>,
    #[serde(default)]
    pub require_network: bool,
    #[serde(default)]
    pub require_same_logic: bool,
    pub network: Option<Network>,
    pub baseline: Option<String>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(super) struct Network {
    pub map: String,
    #[serde(default = "seed")]
    pub seed: u32,
    pub frames: u32,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(super) struct Shot {
    pub id: String,
    pub map: String,
    pub frame: u32,
    #[serde(default = "seed")]
    pub seed: u32,
    pub player: Option<Script>,
    pub regions: Vec<Region>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(super) struct Region {
    pub layer: String,
    pub rect: Option<[u32; 4]>,
    pub metric: String,
    pub owner: Option<String>,
    pub min: Option<u32>,
    pub max: Option<u32>,
    #[serde(default)]
    pub tolerance: u8,
    pub max_changed_permille: Option<u32>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(super) struct Bench {
    pub id: String,
    pub map: String,
    #[serde(default = "seed")]
    pub seed: u32,
    pub frames: u32,
    pub warmup: u32,
    #[serde(default = "once")]
    pub repeats: u32,
    #[serde(default)]
    pub budgets: BTreeMap<String, f64>,
    #[serde(default)]
    pub max_increase_percent: BTreeMap<String, f64>,
    pub player: Option<Script>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(super) struct Journey {
    pub id: String,
    pub map: String,
    #[serde(default = "seed")]
    pub seed: u32,
    pub frames: u32,
    pub outcome: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_end_frame: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_end_frame: Option<u32>,
    pub player: Option<Script>,
}

fn seed() -> u32 {
    1592590337
}
fn once() -> u32 {
    1
}

pub(super) const COST: &[(&str, &str)] = &[
    ("maxPresentP99Ms", "/present_p99_ms"),
    ("maxPresentP95Ms", "/present_p95_ms"),
    ("maxDrawP99Ms", "/draw_wall_p99_ms"),
    ("maxTickP99Ms", "/tick_p99_ms"),
    ("maxWorkingSetMiB", "/resources/peak_working_set_mib"),
    ("maxGpuLocalMiB", "/resources/peak_gpu_local_mib"),
    ("maxGpuNonlocalMiB", "/resources/peak_gpu_nonlocal_mib"),
    ("minMobile", "/fewest_mobile"),
    ("minPictures", "/pictures"),
    ("minTicks", "/ticks"),
];

pub(super) fn example(map: &str) -> Value {
    json!({"version":1,
        "shots":[{"id":"scene","map":map,"frame":12,"regions":[
            {"layer":"world","metric":"contrast","min":12},
            {"layer":"depth","metric":"occupied","min":1}]}],
        "benchmarks":[{"id":"opening","map":map,"frames":90,"warmup":12,
            "budgets":{"minPictures":3,"minTicks":10}}]})
}

fn valid_map(s: &str) -> Result<()> {
    if s == "sample/breakwater.map" {
        return Ok(());
    }
    let key = s
        .strip_prefix("project/")
        .context("quality expects an included project map or sample")?;
    content::safe(key)?;
    ensure!(
        key.rsplit_once('.')
            .is_some_and(|(_, x)| matches!(x.to_ascii_lowercase().as_str(), "map" | "mpr" | "yrm")),
        "expected a map"
    );
    Ok(())
}

impl Profile {
    pub(super) fn parse(spec: Value) -> Result<Self> {
        let profile: Self = serde_json::from_value(spec).context("invalid Quality.json")?;
        ensure!(
            profile.version == 1
                && (1..=8).contains(&profile.shots.len())
                && (1..=6).contains(&profile.benchmarks.len())
                && profile.journeys.len() <= 12
                && profile.navigation.len() <= 8,
            "quality requires v1, 1..8 shots, 1..6 benchmarks, up to 12 journeys and 8 navigation suites"
        );
        ensure!(profile.blind_surveys.len() <= 12, "too many blind surveys");
        let mut seen = BTreeSet::new();
        for (map, options) in &profile.blind_surveys {
            valid_map(map)?;
            ensure!(
                seen.insert(map.to_ascii_lowercase()),
                "duplicate survey map"
            );
            blind::validate_survey(map, options)?;
        }
        if let Some(k) = &profile.baseline {
            pack::valid_id(k)?;
        }
        let mut keys = BTreeSet::new();
        let mut scope =
            |id: &str, map: &str, seed: u32, frames: u32, player: &Option<Script>| -> Result<()> {
                content::ident(id)?;
                ensure!(
                    keys.insert(id.to_ascii_lowercase()),
                    "repeated quality case {id}"
                );
                valid_map(map)?;
                ensure!(
                    (1..=i32::MAX as u32).contains(&seed) && (2..=3600).contains(&frames),
                    "invalid seed or frame range in {id}"
                );
                if let Some(p) = player {
                    p.validate(frames)?;
                }
                Ok(())
            };
        for s in &profile.shots {
            ensure!(
                (1..=3598).contains(&s.frame) && (1..=12).contains(&s.regions.len()),
                "invalid shot frame or region count"
            );
            scope(&s.id, &s.map, s.seed, s.frame + 1, &s.player)?;
            for region in &s.regions {
                region.validate()?;
            }
        }
        for b in &profile.benchmarks {
            scope(&b.id, &b.map, b.seed, b.frames, &b.player)?;
            ensure!(
                b.warmup <= b.frames.saturating_sub(10)
                    && b.frames >= 10
                    && (1..=5).contains(&b.repeats),
                "expected >=10 measured frames and 1..5 repetitions"
            );
            for (k, v) in &b.max_increase_percent {
                ensure!(
                    b.repeats >= 3
                        && k.starts_with("max")
                        && COST.iter().any(|(name, _)| k == name)
                        && v.is_finite()
                        && (0.0..=10000.0).contains(v),
                    "relative budgets require 3..5 repeats, a max metric, and a nonnegative percentage up to 10000 ({k})"
                );
            }
            for (k, v) in &b.budgets {
                ensure!(
                    COST.iter().any(|(name, _)| k == name)
                        && v.is_finite()
                        && (0.0..=1e9).contains(v),
                    "unknown or out-of-range performance budget {k}"
                );
            }
        }
        for r in &profile.journeys {
            scope(&r.id, &r.map, r.seed, r.frames, &r.player)?;
            ensure!(
                matches!(r.outcome.as_str(), "won" | "lost" | "draw"),
                "expected an actual game outcome"
            );
            let (min, max) = (
                r.min_end_frame.unwrap_or(1),
                r.max_end_frame.unwrap_or(r.frames),
            );
            ensure!(
                min > 0 && min <= max && max <= r.frames,
                "invalid end-frame window for {}",
                r.id
            );
        }
        if let Some(pair) = &profile.network {
            valid_map(&pair.map)?;
            ensure!(
                profile.require_network
                    && (1..=i32::MAX as u32).contains(&pair.seed)
                    && (30..=7200).contains(&pair.frames),
                "network requires requireNetwork=true, a valid seed and 30..7200 frames"
            );
        }
        let mut suites = BTreeSet::new();
        for n in &profile.navigation {
            ensure!(
                suites.insert(field(n, "map")?.to_ascii_lowercase()),
                "put all checks for the same map into a single navigation suite"
            );
            object(n, "map checks seed? verifyReplay?")?;
            valid_map(field(n, "map")?)?;
            ensure!(
                n["checks"]
                    .as_array()
                    .is_some_and(|a| !a.is_empty() && a.len() <= 16),
                "missing navigation cases"
            );
        }
        Ok(profile)
    }

    pub(super) fn read(ws: &Workspace, img: &Image) -> Result<Self> {
        if img.files.contains_key(POLICY) {
            return Self::parse(serde_json::from_str(&img.text(POLICY)?)?);
        }
        let mut maps: Vec<_> = img
            .files
            .keys()
            .filter_map(|f| f.strip_prefix("Maps/").map(|m| format!("project/{m}")))
            .collect();
        maps.push("sample/breakwater.map".to_owned());
        map_choice::prefer(ws, &mut maps);
        Self::parse(example(&maps[0]))
    }

    pub(super) fn needs_baseline(&self) -> bool {
        self.require_same_logic
            || self
                .shots
                .iter()
                .any(|x| x.regions.iter().any(|r| r.max_changed_permille.is_some()))
            || self
                .benchmarks
                .iter()
                .any(|x| !x.max_increase_percent.is_empty())
    }
    pub(super) fn checks(&self) -> usize {
        6 + self.navigation.len() + self.shots.len() + self.benchmarks.len() + self.journeys.len()
    }
}

impl Region {
    fn validate(&self) -> Result<()> {
        if let Some([x, y, w, h]) = self.rect {
            ensure!(
                w > 0 && h > 0 && x.saturating_add(w) <= 4096 && y.saturating_add(h) <= 4096,
                "invalid quality crop"
            );
        }
        let ok = match self.metric.as_str() {
            "occupied" => matches!(
                self.layer.as_str(),
                "objects" | "bodies" | "shadows" | "depth" | "surface" | "receiver"
            ),
            "covered" => self.layer == "objects",
            "meanLuma" | "contrast" | "lit" => matches!(
                self.layer.as_str(),
                "world"
                    | "lit"
                    | "base"
                    | "ground"
                    | "final"
                    | "emission"
                    | "beam"
                    | "glow"
                    | "spill"
                    | "uiDelta"
                    | "lightDelta"
                    | "water"
                    | "uiBounds"
            ),
            _ => false,
        };
        ensure!(
            ok && (self.min.is_some() || self.max.is_some())
                && self.min.unwrap_or_default() <= self.max.unwrap_or(u32::MAX),
            "invalid region metric, layer or bounds"
        );
        if matches!(self.metric.as_str(), "meanLuma" | "contrast") {
            ensure!(
                self.min.unwrap_or(0) <= 255 && self.max.unwrap_or(255) <= 255,
                "luminance bounds must be in 0..255"
            );
        }
        if let Some(name) = &self.owner {
            ensure!(
                matches!(self.layer.as_str(), "objects" | "bodies" | "shadows")
                    && !name.is_empty()
                    && name.len() <= 180
                    && !name.chars().any(char::is_control),
                "invalid owner filter"
            );
        }
        ensure!(
            self.max_changed_permille.is_none_or(|v| v <= 1000),
            "change budget is per thousand"
        );
        Ok(())
    }
}
