//! Offline campaign orchestration. Both clients read the same versioned
//! projection, and only the owner of the actual match can settle an attempt.
use super::*;
use definition::Campaign;
use storage::Slot;

mod definition;
mod profile;
mod runner;
mod storage;
#[cfg(test)]
mod tests;

pub(in super::super) fn validate(image: &content::Image) -> Result<()> {
    if let Some(bytes) = image.files.get("flow.json") {
        Campaign::read(bytes)?.check(image)?;
    }
    Ok(())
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
        let image = content::Image::read(ws)?;
        let revision = image.revision();
        let campaign = Campaign::read(
            image
                .files
                .get("flow.json")
                .context("no flow.json in project")?,
        )?;
        campaign.check(&image)?;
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
            let count = number(p, "frames", 1, 3600, 600)? as u32;
            runner::play(ws, p, Some(count))
        }
        // Local Slint entry only. No RPC method maps to this branch.
        "start" => {
            object(p, "version slot?")?;
            runner::start(ws, p)
        }
        _ => bail!("unsupported flow operation"),
    }
}

/// A private Studio process holds the game handle until the real exit,
/// even if the author switches projects or closes the editor.
pub(crate) fn worker(ws: &Workspace) -> Result<Value> {
    let mut body = Vec::new();
    std::io::stdin().take(4097).read_to_end(&mut body)?;
    ensure!(body.len() <= 4096, "flow request exceeds limit");
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Input {
        version: String,
        slot: String,
    }
    let input: Input = serde_json::from_slice(&body)?;
    runner::play(
        ws,
        &json!({"version":input.version,"slot":input.slot}),
        None,
    )
}
