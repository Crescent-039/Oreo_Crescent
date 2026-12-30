//! Offline campaign orchestration. Both clients read the same versioned
//! projection, and only the owner of the actual match can settle an attempt.
use super::*;
use definition::Campaign;
use preview::Launch;
use storage::Slot;

mod definition;
mod menu;
// The shared project tree is also linked into the authoring-only executable.
#[allow(dead_code)]
pub(crate) mod player;
pub(super) use menu::{entries as menu_entries, remember as remember_slot, saved as saved_slot};
mod profile;
mod runner;
mod storage;
mod story;
#[cfg(test)]
mod tests;

pub(super) fn opening_map(ws: &Workspace) -> Option<String> {
    menu::definition(ws)
        .ok()
        .flatten()?
        .stages
        .into_iter()
        .next()
        .map(|s| s.map)
}

pub(in super::super) fn validate(image: &content::Image) -> Result<()> {
    if let Some(bytes) = image.files.get("flow.json") {
        Campaign::read(bytes)?.check(image)?;
    }
    Ok(())
}

pub(super) fn owner(image: &content::Image) -> Result<Option<String>> {
    image
        .files
        .get("flow.json")
        .map(|raw| Ok(Campaign::read(raw)?.plugin))
        .transpose()
}

pub(super) fn book_info(bytes: &[u8]) -> Result<(Value, BTreeMap<String, String>)> {
    let c = Campaign::read(bytes)?;
    let maps = c
        .stages
        .iter()
        .map(|s| (s.id.clone(), s.map.clone()))
        .collect();
    Ok((
        json!({"id":c.id,"title":c.title,"season":c.season,"stages":c.stages.len(),
        "difficulties":c.difficulties.len()}),
        maps,
    ))
}
pub(crate) fn check_parts(ws: &Workspace) -> Result<Value> {
    ws.package
        .as_ref()
        .context("no campaign")?
        .check_parts(&ws.root)
}
pub(super) fn validate_package(image: &content::Image) -> Result<Value> {
    validate_part(image, None)
}
pub(super) fn validate_part(image: &content::Image, stage: Option<&str>) -> Result<Value> {
    use vera20k_core::sim::gameplay_sdk::compiled;
    let mut campaign = Campaign::read(image.files.get("flow.json").context("此包未定义战役流程")?)?;
    if let Some(id) = stage {
        campaign.stages.retain(|s| s.id == id);
        ensure!(campaign.stages.len() == 1, "stage missing from book");
    }
    campaign.check_maps(image)?;
    compiled::campaign_match(
        image.files.get(compiled::GAME).context("没有规则文件")?,
        &campaign.plugin,
        &json!({}),
    )
    .map_err(anyhow::Error::msg)?;
    Ok(
        json!({"id":campaign.id, "title":campaign.title, "season":campaign.season,
        "stages":campaign.stages.len(), "difficulties":campaign.difficulties.len()}),
    )
}

fn slot_name(p: &Value) -> Result<&str> {
    let name = if p.get("slot").is_some() {
        field(p, "slot")?
    } else {
        "default"
    };
    definition::identifier(name)?;
    Ok(name)
}

struct Session {
    slot: Slot,
    name: String,
    campaign: Campaign,
    revision: String,
    image: content::Image,
}

impl Session {
    fn open(ws: &Workspace, p: &Value) -> Result<Self> {
        ensure!(
            ws.report_root.is_none(),
            "campaign edits require the original workspace"
        );
        let name = slot_name(p)?.to_owned();
        let (image, revision) = if let Some(pkg) = &ws.package {
            pkg.verify_unchanged(&ws.root)?;
            (pkg.image.clone(), field(&pkg.descriptor, "id")?.to_owned())
        } else {
            let image = content::Image::read(ws)?;
            let rev = image.revision();
            (image, rev)
        };
        let campaign = Campaign::read(
            image
                .files
                .get("flow.json")
                .context("no flow.json in project")?,
        )?;
        if ws.package.is_none() {
            campaign.check(&image)?;
        }
        let slot = Slot::open(ws, &campaign, &name)?;
        ensure!(
            slot.profile.version(&revision)? == field(p, "version")?,
            "conflict: campaign or project changed, read flow.status"
        );
        Ok(Self {
            slot,
            name,
            campaign,
            revision,
            image,
        })
    }

    fn view(&self, ws: &Workspace) -> Result<Value> {
        self.slot
            .profile
            .response(&self.campaign, &self.revision, ws.game.is_some())
    }
}

fn status(ws: &Workspace, p: &Value) -> Result<Value> {
    let name = slot_name(p)?;
    if let Some(pkg) = &ws.package {
        let c = Campaign::read(pkg.image.files.get("flow.json").context("没有战役定义")?)?;
        let profile = Slot::query(ws, &c, name)?;
        return profile.response(&c, field(&pkg.descriptor, "id")?, true);
    }
    if !check_path(&ws.root, Path::new("flow.json"), true)? {
        return Ok(json!({"available":false,"slot":name,"running":false,"canPlay":false}));
    }
    let raw = read_bounded(&ws.root.join("flow.json"), LIMIT)?;
    let c = Campaign::read(&raw)?;
    let profile = Slot::query(ws, &c, name)?;
    // Queue/status polling while a game runs never re-reads large assets.
    let revision = if let Some(revision) = profile.playing_revision() {
        revision.to_owned()
    } else {
        let image = content::Image::read(ws)?;
        ensure!(
            image.files.get("flow.json").map(AsRef::as_ref) == Some(raw.as_slice()),
            "conflict: flow definition changed during status"
        );
        c.check(&image)?;
        image.revision()
    };
    profile.response(&c, &revision, ws.game.is_some() && ws.report_root.is_none())
}

pub(crate) fn run(ws: &Workspace, op: &str, p: &Value) -> Result<Value> {
    match op {
        "describe" => {
            object(p, "")?;
            Ok(definition::describe())
        }
        "slots" => {
            object(p, "")?;
            menu::entries(ws)
        }
        "status" => {
            object(p, "slot?")?;
            status(ws, p)
        }
        "change" => {
            object(p, "version action slot? id?")?;
            let _guard = transaction::lock(ws)?;
            let mut s = Session::open(ws, p)?;
            s.slot.profile.change(&s.campaign, p)?;
            s.slot.persist(&s.campaign, &s.name)?;
            s.view(ws)
        }
        "play" => {
            object(p, "version slot? frames? inputs?")?;
            let count = number(p, "frames", 1, 18000, 600)? as u32;
            runner::play(ws, p, Launch::Test(count))
        }
        // Local Slint entry only. No RPC method maps to this branch.
        "start" => {
            object(p, "version slot? size? mode?")?;
            runner::start(ws, p)
        }
        _ => bail!("unsupported flow operation"),
    }
}

#[derive(Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
struct WorkerInput {
    version: String,
    slot: String,
    #[serde(default)]
    size: LaunchSize,
    #[serde(default, skip_serializing_if = "LaunchMode::windowed")]
    mode: LaunchMode,
}

/// A private Studio process holds the game handle until the real exit,
/// even if the author switches projects or closes the editor.
pub(crate) fn worker(ws: &Workspace) -> Result<Value> {
    let mut body = Vec::new();
    std::io::stdin().take(4097).read_to_end(&mut body)?;
    ensure!(body.len() <= 4096, "flow request exceeds limit");
    let input: WorkerInput = serde_json::from_slice(&body)?;
    runner::play(
        ws,
        &json!({"version":input.version,"slot":input.slot}),
        Launch::Campaign(input.size, input.mode),
    )
}
