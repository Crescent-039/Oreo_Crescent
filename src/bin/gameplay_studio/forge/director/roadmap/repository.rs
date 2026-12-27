//! Checksummed metadata in the project output. A machine-local trust boundary
//! like director boards, not a signature against the owner of the filesystem.
use super::*;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Saved<T> {
    sha256: String,
    plan: T,
}

fn directory(ws: &Workspace) -> Result<PathBuf> {
    transaction::folder(&transaction::home(ws)?, "roadmaps")
}

fn file(ws: &Workspace, id: &str) -> Result<PathBuf> {
    ensure!(hex(id, 32), "invalid roadmap ID");
    Ok(directory(ws)?.join(format!("{id}.json")))
}

fn encode(plan: &Plan) -> Result<Vec<u8>> {
    let sha256 = sha256_hex(&serde_json::to_vec(plan)?);
    Ok(serde_json::to_vec(&Saved { sha256, plan })?)
}

fn decode(bytes: &[u8], project: &str, id: &str) -> Result<Plan> {
    let saved: Saved<Plan> = serde_json::from_slice(bytes).context("invalid roadmap record")?;
    let mut plan = saved.plan;
    ensure!(
        sha256_hex(&serde_json::to_vec(&plan)?) == saved.sha256,
        "roadmap checksum changed"
    );
    ensure!(
        plan.project == project
            && plan.id == id
            && plan.version > 0
            && plan.events.last().and_then(|e| e["version"].as_u64()) == Some(plan.version),
        "wrong roadmap identity or version"
    );
    plan.validate()?;
    plan.original = Some(sha256_hex(bytes));
    Ok(plan)
}

pub(super) fn load(ws: &Workspace, id: &str) -> Result<Plan> {
    let path = file(ws, id)?;
    ensure!(plain(&path)?.is_file(), "unknown roadmap");
    decode(&read_bounded(&path, MAX_PLAN)?, &ws.name, id)
}

pub(super) fn ids(ws: &Workspace) -> Result<Vec<String>> {
    let mut entries = vec![];
    for entry in fs::read_dir(directory(ws)?)? {
        let name = entry?.file_name();
        if let Some(id) = name
            .to_str()
            .and_then(|s| s.strip_suffix(".json"))
            .filter(|v| hex(v, 32))
        {
            ensure!(entries.len() < 512, "roadmap inventory exceeds 512 records");
            entries.push(id.to_owned());
        }
    }
    entries.sort();
    Ok(entries)
}

// Called under transaction::lock, with an additional compare of the entire
// previous record to detect file replacement outside the cooperating writers.
pub(super) fn save(ws: &Workspace, plan: &mut Plan, op: &str, mut event: Value) -> Result<()> {
    let path = file(ws, &plan.id)?;
    plan.version = plan
        .version
        .checked_add(1)
        .context("roadmap version exhausted")?;
    plan.updated = now();
    event["op"] = json!(op);
    event["version"] = json!(plan.version);
    event["at"] = json!(plan.updated);
    plan.events.push(event);
    while plan.events.len() > MAX_EVENTS || serde_json::to_vec(&plan.events)?.len() > (512 << 10) {
        ensure!(plan.events.len() > 1, "oversized roadmap event");
        plan.events.remove(0);
    }
    let bytes = encode(plan)?;
    ensure!(bytes.len() <= MAX_PLAN, "roadmap exceeds 4 MiB");
    decode(&bytes, &ws.name, &plan.id)?;
    if let Some(expected) = &plan.original {
        journal::replace_checked(&path, &bytes, || {
            ensure!(
                sha256_hex(&read_bounded(&path, MAX_PLAN)?) == *expected,
                "conflict: roadmap changed outside Studio"
            );
            Ok(())
        })?;
    } else {
        storage::publish(&path, &bytes)?;
    }
    plan.original = Some(sha256_hex(&bytes));
    Ok(())
}
