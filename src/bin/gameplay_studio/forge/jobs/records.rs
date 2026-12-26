//! Project-local handoffs never travel with a game or change a replay hash.
use super::*;
pub(super) fn note(ws: &Workspace, p: &Value, write: bool) -> Result<Value> {
    let root = transaction::folder(&transaction::home(ws)?, "handoffs")?;
    if write {
        let base = field(p, "base")?;
        let _hold = transaction::lock(ws)?;
        transaction::snapshot(ws, base)?;
        let mut row = p.clone();
        for key in ["goal", "decision", "blocked", "next", "author"] {
            if let Some(value) = row.get(key) {
                let value = value.as_str().context("handoff fields must be strings")?;
                ensure!(
                    !value.trim().is_empty()
                        && value.chars().count() <= 2048
                        && !value.contains('\0'),
                    "invalid note {key}"
                );
            }
        }
        if let Some(id) = p.get("job") {
            let source = location(ws, id.as_str().context("invalid job ID")?)?;
            let job = public(&source)?;
            row["evidenceRevision"] = job["revision"].clone();
        }
        let id = sessions::id()?;
        row["created"] = json!(now());
        row["id"] = json!(id);
        atomic(&root, &format!("{id}.json"), &row)?;
        return Ok(row);
    }
    let limit = number(p, "limit", 1, 128, 20)? as usize;
    let mut rows = Vec::new();
    for file in fs::read_dir(&root)? {
        let file = file?;
        let name = file.file_name();
        let Some(id) = name
            .to_str()
            .and_then(|s| s.strip_suffix(".json"))
            .filter(|k| job_id(k))
        else {
            continue;
        };
        let record = read_json(&file.path(), 64 << 10)?;
        ensure!(record["id"] == id, "inconsistent note");
        rows.push(record);
    }
    rows.sort_by_key(|v| std::cmp::Reverse(v["created"].as_u64().unwrap_or_default()));
    rows.truncate(limit);
    Ok(json!({"notes":rows}))
}
