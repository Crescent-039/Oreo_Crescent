//! A flow selects a plugin and a project map. It cannot read a profile,
//! provide an executable or submit an outcome.
use super::*;
use serde::Serialize;
use vera20k_core::map::map_file::MapFile;

pub(super) type Stats = BTreeMap<String, i32>;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Campaign {
    pub schema: u8,
    pub id: String,
    #[serde(default = "first_season")]
    pub season: u16,
    pub plugin: String,
    pub title: String,
    #[serde(default)]
    pub publication: Publication,
    #[serde(default)]
    pub subtitle: String,
    #[serde(default)]
    pub menu: Menu,
    #[serde(default)]
    pub story: story::Spec,
    pub stages: Vec<Stage>,
    pub difficulties: Vec<Difficulty>,
    #[serde(default)]
    pub items: Vec<Item>,
}

#[derive(Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub(super) struct Publication {
    pub author: String,
    pub version: String,
    pub min_player: u16,
    pub requirements: String,
    pub cover: String,
}

#[derive(Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(super) struct Menu {
    pub start: String,
    pub tutorial: String,
    pub replay: String,
    pub retry: String,
}

impl Default for Menu {
    fn default() -> Self {
        Self {
            start: "启动任务".into(),
            tutorial: "开始教学".into(),
            replay: "再玩一次".into(),
            retry: "重试任务".into(),
        }
    }
}

fn first_season() -> u16 {
    1
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Stage {
    pub id: String,
    pub title: String,
    pub map: String,
    pub objective: String,
    #[serde(default)]
    pub briefing: String,
    #[serde(default)]
    pub tutorial: bool,
    #[serde(default)]
    pub reward: u32,
    /// Omission means a linear campaign. An empty array starts a branch.
    pub requires: Option<Vec<String>>,
    #[serde(default)]
    pub when: Vec<story::Condition>,
    #[serde(default)]
    pub hidden: bool,
    #[serde(default)]
    pub finale: bool,
    #[serde(default)]
    pub volume: String,
    #[serde(default)]
    pub stats: Stats,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Difficulty {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub stats: Stats,
}

#[derive(Copy, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Kind {
    Upgrade,
    Gear,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Item {
    pub id: String,
    pub title: String,
    pub kind: Kind,
    pub cost: u32,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub requires: Vec<String>,
    #[serde(default)]
    pub needs: Vec<String>,
    #[serde(default)]
    pub stats: Stats,
}

pub(super) fn identifier(v: &str) -> Result<()> {
    ensure!(
        v.len() <= 48
            && v.starts_with(|c: char| c.is_ascii_lowercase())
            && v.bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"_-".contains(&b)),
        "flow identifier must match [a-z][a-z0-9_-]{{0,47}}: {v:?}"
    );
    Ok(())
}

pub(super) fn text(v: &str, max: usize, required: bool) -> Result<()> {
    ensure!(
        (!required || !v.trim().is_empty())
            && v.chars().count() <= max
            && !v.chars().any(char::is_control),
        "invalid flow text, limit {max} characters"
    );
    Ok(())
}

fn stats(values: &Stats, all: &mut BTreeSet<String>) -> Result<()> {
    ensure!(values.len() <= 32, "too many stats");
    for (key, value) in values {
        identifier(key)?;
        ensure!(
            (-1_000_000..=1_000_000).contains(value),
            "stat out of range: {key}"
        );
        all.insert(key.clone());
    }
    ensure!(all.len() <= 64, "too many distinct stats");
    Ok(())
}

fn depends(ids: &[String], declared: &BTreeSet<String>) -> Result<()> {
    let mut seen = BTreeSet::new();
    for id in ids {
        ensure!(
            declared.contains(id) && seen.insert(id),
            "missing, forward or duplicate prerequisite: {id}"
        );
    }
    Ok(())
}

impl Campaign {
    pub fn read(raw: &[u8]) -> Result<Self> {
        ensure!(raw.len() <= LIMIT, "flow.json exceeds 256 KiB");
        let mut flow: Self = serde_json::from_str(&normalized(raw)?).context("flow.json")?;
        ensure!(
            flow.schema == 1 && flow.season > 0,
            "flow.json expects schema 1 and positive season"
        );
        identifier(&flow.id)?;
        text(&flow.title, 80, true)?;
        text(&flow.subtitle, 256, false)?;
        text(&flow.publication.author, 80, false)?;
        text(&flow.publication.version, 32, false)?;
        text(&flow.publication.requirements, 160, false)?;
        let cover = &flow.publication.cover;
        if !cover.is_empty() {
            content::name(cover)?;
            ensure!(
                cover.to_ascii_lowercase().ends_with(".png"),
                "publication.cover expects a PNG basename"
            );
        }
        for label in [
            &flow.menu.start,
            &flow.menu.tutorial,
            &flow.menu.replay,
            &flow.menu.retry,
        ] {
            text(label, 12, true)?;
        }
        ensure!(
            (1..=128).contains(&flow.stages.len())
                && (1..=16).contains(&flow.difficulties.len())
                && flow.items.len() <= 64,
            "expected 1..128 stages, 1..16 difficulties and up to 64 items"
        );
        flow.story.check()?;
        let mut declared = BTreeSet::new();
        let mut vars = BTreeSet::new();
        let mut previous: Option<String> = None;
        for stage in &mut flow.stages {
            identifier(&stage.id)?;
            text(&stage.title, 80, true)?;
            text(&stage.volume, 48, false)?;
            flow.story
                .conditions(&stage.when)
                .with_context(|| format!("stage {}", stage.id))?;
            ensure!(
                !declared.is_empty() || story::matches(&stage.when, &flow.story.defaults()),
                "first stage {} is locked by initial story values",
                stage.id
            );
            text(&stage.objective, 160, true)?;
            text(&stage.briefing, 1024, false)?;
            content::safe(&stage.map)?;
            ensure!(
                stage.map == "sample/breakwater.map"
                    || (stage.map.starts_with("project/")
                        && stage.map.rsplit_once('.').is_some_and(|(_, ext)| matches!(
                            ext.to_ascii_lowercase().as_str(),
                            "map" | "mpr" | "yrm"
                        ))),
                "stage {} requires an embedded map",
                stage.id
            );
            ensure!(
                stage.reward <= 1_000_000,
                "stage {} reward too large",
                stage.id
            );
            stats(&stage.stats, &mut vars)?;
            let req = stage
                .requires
                .get_or_insert_with(|| previous.take().into_iter().collect());
            depends(req, &declared).with_context(|| format!("stage {}", stage.id))?;
            ensure!(
                declared.insert(stage.id.clone()),
                "duplicate stage {}",
                stage.id
            );
            previous = Some(stage.id.clone());
        }
        let mut ids = BTreeSet::new();
        for difficulty in &flow.difficulties {
            identifier(&difficulty.id)?;
            ensure!(
                ids.insert(&difficulty.id),
                "duplicate difficulty {}",
                difficulty.id
            );
            text(&difficulty.title, 64, true)?;
            text(&difficulty.description, 256, false)?;
            stats(&difficulty.stats, &mut vars)?;
        }
        let mut owned = BTreeSet::new();
        for item in &flow.items {
            identifier(&item.id)?;
            text(&item.title, 80, true)?;
            text(&item.description, 256, false)?;
            ensure!(item.cost <= 128_000_000, "item {} cost too large", item.id);
            stats(&item.stats, &mut vars)?;
            depends(&item.requires, &declared)
                .with_context(|| format!("item {} stages", item.id))?;
            depends(&item.needs, &owned)
                .with_context(|| format!("item {} prerequisites", item.id))?;
            ensure!(owned.insert(item.id.clone()), "duplicate item {}", item.id);
        }
        Ok(flow)
    }

    pub fn check(&self, image: &content::Image) -> Result<()> {
        image.role(&self.plugin, "simulation")?;
        let data = image.json(&self.plugin, "data")?;
        ensure!(
            data.is_object() && data.get("flow").is_none(),
            "plugin {} must have an object data role. The flow key is reserved for private matches",
            self.plugin
        );
        self.check_maps(image)
    }
    pub(super) fn check_maps(&self, image: &content::Image) -> Result<()> {
        let mut maps = BTreeSet::new();
        for stage in &self.stages {
            if !maps.insert(&stage.map) {
                continue;
            }
            let bytes = if let Some(path) = stage.map.strip_prefix("project/") {
                image
                    .files
                    .get(&format!("Maps/{path}"))
                    .with_context(|| format!("stage {} cannot find map {}", stage.id, stage.map))?
                    .as_ref()
            } else {
                preview::SAMPLE
            };
            ensure!(bytes.len() <= 16 << 20, "flow map exceeds 16 MiB");
            let map = MapFile::from_bytes(bytes)
                .with_context(|| format!("invalid flow map {}", stage.map))?;
            ensure!(
                map.waypoints.contains_key(&0) && map.waypoints.contains_key(&1),
                "flow map {} requires waypoints 0 and 1",
                stage.map
            );
        }
        Ok(())
    }
    pub fn stage(&self, id: &str) -> Result<&Stage> {
        self.stages
            .iter()
            .find(|s| s.id == id)
            .with_context(|| format!("unknown stage {id}"))
    }
    pub fn difficulty(&self, id: &str) -> Result<&Difficulty> {
        self.difficulties
            .iter()
            .find(|d| d.id == id)
            .with_context(|| format!("unknown difficulty {id}"))
    }
    pub fn item(&self, id: &str) -> Result<&Item> {
        self.items
            .iter()
            .find(|i| i.id == id)
            .with_context(|| format!("unknown item {id}"))
    }
}

pub(super) fn describe() -> Value {
    json!({
        "schema":1,"file":"flow.json","edit":{"op":"flow","spec":{
            "schema":1,"id":"relay","title":"Relay","plugin":"breakwater.relay",
            "menu":{"start":"Play","tutorial":"Learn","retry":"Retry","replay":"Replay"},
            "difficulties":[{"id":"normal","title":"Normal","stats":{"pressure":1}}],
            "stages":[{"id":"learn","title":"Tutorial","tutorial":true,"objective":"Defend the relay",
                "map":"sample/breakwater.map","reward":10}],
            "items":[{"id":"shield","title":"Shield","cost":10,"kind":"gear","stats":{"armor":2}}]
        }},
        "story":{"variables":64,"endings":32,"commit":"first verified win only","conditions":"when[] requires all comparisons. Last ending is unconditional. finale closes the route."},
        "limits":{"stages":128,"items":64,"difficulties":16,"frames":[1,18000],"bytes":LIMIT,
            "identifier":"[a-z][a-z0-9_-]{0,47}","statsPerEntry":32,"statsDistinct":64,"stat":[-1000000,1000000]},
        "profile":"Project, flow.id, season (defaults to 1), slot (defaults to default). Choose a separate slot for tests.",
        "selection":"Stages require the preceding stage by default. requires names earlier stages. [] starts a branch. Items may also need earlier items via needs.",
        "actions":{"select":"stage ID","difficulty":"difficulty ID","buy":"item ID","equip":"owned gear ID",
            "unequip":null,"next":null,"continue":null,"retry":null,"menu":null},
        "progression":"The first verified single-player win grants a stage reward once across all difficulties. Upgrades are passive. One gear slot. Stats add.",
        "context":"In the selected simulation plugin, Plugin.data('flow') returns {campaign, season, stage, difficulty, tutorial, level, credits, completed, owned, equipped?, stats}. IDs for completed stages and owned items are boolean table keys.",
        "slots":"flow.slots lists default, second and third with credits, difficulty, stage and any per-slot errors. flow.status defaults to default, independent of the native menu preference.",
        "play":"Pass flow.status.version to flow.change or flow.play. The latter launches one muted, hidden single-player match for up to frames. Optional inputs are validated player steps at 1280x720. Inspect player.passed separately. No client result or file input. Read status after a timeout.",
        "publication":"Optional flow.json publication = {author, version, minPlayer, requirements, cover}. The cover is a PNG basename in the first stage. OreoPlayer protocol 1. Preserve id and season for progress-compatible releases.",
        "example":"examples/gameplay/SignalRun"
    })
}
