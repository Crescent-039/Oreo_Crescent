//! Commit the active link before making a director goal discoverable. A
//! private board is inert until the coordinator's plan names its exact bytes.
//! The project write lock serializes staging, publication and cancellation.
use super::*;
use tempfile::TempPath;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Intent {
    request: String,
    board: String,
    nonce: String,
    pub(super) base: String,
}

impl Intent {
    pub(super) fn valid(&self) -> bool {
        [&self.request, &self.board, &self.nonce, &self.base]
            .iter()
            .all(|value| hex(value, 64))
    }

    pub(super) fn intact(&self, dir: &Path, plan: &Plan) -> Result<bool> {
        let bytes = read_bounded(&dir.join(filename(plan)), MAX_GOAL_BYTES)?;
        Ok(sha256_hex(&bytes) == self.board)
    }
}

fn fingerprint(p: &Value) -> Result<String> {
    // The coordinator is authenticated separately. The original request and
    // the refreshed handoff differ only in the plan version. Keep presence
    // distinct from null, including inside arbitrary edit payloads.
    let mut args = p.clone();
    let fields = args.as_object_mut().context("invalid start request")?;
    fields.remove("secret");
    fields.remove("version");
    args.sort_all_objects();
    Ok(sha256_hex(&serde_json::to_vec(&args)?))
}

fn filename(plan: &Plan) -> String {
    format!("{}.starting", plan.id)
}

pub(super) fn stage(
    dir: &Path,
    plan: &Plan,
    goal: &mut Goal,
    p: &Value,
) -> Result<(Intent, TempPath)> {
    ensure!(
        goal.coordinator == plan.coordinator
            && goal.coordinator_hash == plan.coordinator_hash
            && goal.reviewer == plan.reviewer
            && goal.reviewer_hash == plan.reviewer_hash
            && !check_path(dir, Path::new(&format!("{}.json", goal.id)), true)?,
        "conflict: collaborator registration changed or goal ID already occupied"
    );
    // Use the director's normal encoding, limits, checksum and sync. Its
    // temporary goal lock and directory can be dropped before the plan save.
    let private = tempfile::tempdir_in(dir)?;
    Record::create(private.path(), goal)?;
    let source = private.path().join(format!("{}.json", goal.id));
    let intent = Intent {
        request: fingerprint(p)?,
        board: sha256_hex(&read_bounded(&source, MAX_GOAL_BYTES)?),
        nonce: sha256_hex(goal.queue_nonce.as_bytes()),
        base: goal.base.clone(),
    };
    // One slot per idle plan. A hard crash before saving the plan can leave
    // an inert file here. A later start may replace it, never a live goal.
    let name = filename(plan);
    let path = dir.join(&name);
    if check_path(dir, Path::new(&name), true)? {
        ensure!(plain(&path)?.is_file(), "invalid staged goal");
    }
    fs::rename(source, &path)?;
    Ok((intent, TempPath::try_from_path(path)?))
}

pub(super) fn pending(dir: &Path, plan: &Plan) -> Result<bool> {
    let Some(batch) = &plan.active else {
        return Ok(false);
    };
    // Never regenerate a missing published board. A retry requires both
    // the durable intent and the unpublished file, even after a restart.
    Ok(batch.launch.is_some()
        && check_path(dir, Path::new(&filename(plan)), true)?
        && !check_path(dir, Path::new(&format!("{}.json", batch.goal)), true)?)
}

pub(super) fn verify_link(plan: &Plan, batch: &Batch, g: &Goal) -> Result<()> {
    ensure!(
        g.id == batch.goal
            && g.coordinator == plan.coordinator
            && g.coordinator_hash == plan.coordinator_hash
            && g.reviewer == plan.reviewer
            && g.reviewer_hash == plan.reviewer_hash
            && g.decisions.first() == Some(&evidence::marker(plan, &batch.group))
            && batch
                .launch
                .as_ref()
                .is_none_or(|intent| g.base == intent.base
                    && sha256_hex(g.queue_nonce.as_bytes()) == intent.nonce),
        "conflict: wrong active director goal"
    );
    Ok(())
}

pub(super) fn publish(dir: &Path, plan: &Plan, mut file: TempPath) -> Result<()> {
    // Once the active link is durable a failed rename must leave the staged
    // board available for recovery. Before that, errors drop the TempPath.
    file.disable_cleanup(true);
    let batch = plan.active.as_ref().context("missing active group")?;
    let intent = batch.launch.as_ref().context("missing start intent")?;
    ensure!(
        *file == dir.join(filename(plan)) && intent.intact(dir, plan)?,
        "conflict: staged director goal changed"
    );
    file.persist_noclobber(dir.join(format!("{}.json", batch.goal)))
        .map_err(|e| e.error)
        .context("conflict: goal publication interrupted, refresh roadmap.next")
}

pub(super) fn resume(dir: &Path, plan: &Plan, p: &Value) -> Result<()> {
    let batch = plan.active.as_ref().context("missing active group")?;
    let intent = batch.launch.as_ref().context("missing start intent")?;
    ensure!(
        intent.request == fingerprint(p)?,
        "conflict: repeat the original roadmap.start or withdraw the pending group"
    );
    publish(
        dir,
        plan,
        TempPath::try_from_path(dir.join(filename(plan)))?,
    )
}

pub(super) fn cancel(dir: &Path, plan: &mut Plan, p: &Value) -> Result<Value> {
    // Recheck under the project lock. Publication may have won after the
    // preliminary read in mutate(), in which case a real goal lock is needed.
    ensure!(
        pending(dir, plan)? && p["withdraw"] == true && p["goalVersion"].as_u64() == Some(0),
        "conflict: refresh roadmap.next before withdrawing a pending start"
    );
    let batch = plan.active.take().context("missing active group")?;
    ensure!(
        field(p, "goal")? == batch.goal,
        "conflict: wrong pending goal"
    );
    Ok(
        json!({"group":batch.group,"goal":batch.goal,"requirements":batch.ids,
        "base":p["base"],"withdrawn":true,"goalVersion":0,"reason":text(&p["reason"],512)?}),
    )
}

pub(super) fn discard(dir: &Path, plan: &Plan) {
    // Cancellation is already committed. A leftover cannot be claimed and
    // will be replaced by the next start for this plan.
    let _ = fs::remove_file(dir.join(filename(plan)));
}
