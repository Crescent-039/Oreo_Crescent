//! Both directions publish an intent before the first project byte changes.
//! A restart can identify our own journal without guessing from timestamps.
//! A partially written or externally edited tree is never rolled forward here.
use super::*;

pub(super) fn journal(ws: &Workspace, g: &Goal) -> Result<()> {
    let key = g.undo.as_deref().context("missing director undo ID")?;
    ensure!(hex(key, 64), "invalid journal identity");
    let root = transaction::home(ws)?;
    let path = Path::new("history").join(key).join("journal.json");
    check_path(&root, &path, false)?;
    let raw = read_bounded(&root.join(path), 1 << 20)?;
    ensure!(sha256_hex(&raw) == key, "transaction journal was altered");
    let value: Value = serde_json::from_slice(&raw)?;
    ensure!(
        value["project"] == g.project
            && value["base"] == g.base
            && value["next"] == g.candidate()?,
        "conflict: unexpected transaction journal"
    );
    Ok(())
}

pub(super) fn recover(ws: &Workspace, g: &mut Goal) -> Result<()> {
    ensure!(
        matches!(g.phase, Phase::Applying | Phase::Reverting),
        "no interrupted transaction"
    );
    let _guard = transaction::lock(ws)?;
    journal(ws, g)?;
    let rev = Image::read(ws)?.revision();
    if rev == g.candidate()? {
        g.phase = Phase::Applied;
    } else if rev == g.base {
        if g.phase == Phase::Applying {
            g.phase = Phase::Approved;
            g.undo = None;
        } else {
            g.phase = Phase::RolledBack;
        }
    } else {
        bail!(
            "conflict: project matches neither side of this journal, inspect project.history. No recovery write performed"
        )
    }
    Ok(())
}

pub(super) fn execute(
    s: &Service,
    dir: &Path,
    record: &mut Record,
    g: &mut Goal,
    op: &str,
    p: &Value,
) -> Result<()> {
    match op {
        "apply" => {
            verify::approved(g)?;
            let (base, next) = verify::recheck(s, dir, g, p)?;
            let result = transaction::commit_with_journal(&s.ws, &base, &next, |key| {
                // Recipe sources are outside the managed revision. Re-read
                // their fingerprint under the project lock immediately before
                // handing the transaction its publication intent.
                let edits = storage::edits(dir, g.combined.as_deref().context("missing edits")?)?;
                assets::recheck(&s.ws, &next, &edits)?;
                g.phase = Phase::Applying;
                g.undo = Some(key.into());
                record.save(
                    g,
                    "prepare_apply",
                    json!({"undo":key,"candidate":p["candidate"]}),
                )
            });
            let report = match result {
                Ok(report) => report,
                Err(e) => {
                    if g.phase == Phase::Applying {
                        g.diagnostic = json!({"kind":"apply","error":short(&format!("{e:#}"))});
                        let recovered = recover(&s.ws, g).is_ok();
                        record.save(g, "apply_failed", json!({"reconciled":recovered}))?;
                    }
                    return Err(e);
                }
            };
            ensure!(
                report["revision"] == p["candidate"]
                    && report["undo"]
                        == g.undo.as_deref().context("missing transaction journal")?,
                "conflict: inspect the pending transaction with director.recover"
            );
            g.phase = Phase::Applied;
        }
        "rollback" => {
            ensure!(
                g.phase == Phase::Applied,
                "conflict: only an applied goal can be rolled back"
            );
            g.match_candidate(p)?;
            ensure!(
                g.undo.as_deref() == Some(field(p, "undo")?),
                "conflict: unrelated undo ID"
            );
            journal(&s.ws, g)?;
            transaction::snapshot(&s.ws, g.candidate()?)?;
            g.phase = Phase::Reverting;
            record.save(g, "prepare_rollback", json!({"undo":p["undo"]}))?;
            match transaction::undo(&s.ws, &json!({"base":g.candidate,"undo":g.undo})) {
                Ok(report) => {
                    ensure!(report["revision"] == g.base, "unexpected undo revision");
                    g.phase = Phase::RolledBack;
                }
                Err(e) => {
                    g.diagnostic = json!({"kind":"rollback","error":short(&format!("{e:#}"))});
                    let recovered = recover(&s.ws, g).is_ok();
                    record.save(g, "rollback_failed", json!({"reconciled":recovered}))?;
                    return Err(e);
                }
            }
        }
        "recover" => recover(&s.ws, g)?,
        _ => bail!("unsupported director write"),
    }
    g.diagnostic = Value::Null;
    let event = json!({"agent":g.coordinator,"state":g.phase,"base":g.base,
        "candidate":g.candidate,"undo":g.undo,"evidence":g.evidence});
    record.save(g, op, event)
}
