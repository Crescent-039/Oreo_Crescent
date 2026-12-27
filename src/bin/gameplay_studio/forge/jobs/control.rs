//! The owner of a repair controls its lifetime. The local queue still allows
//! ordinary jobs to be cancelled by their public job ID.
use super::*;

fn request(dir: &Path, status: &Value) -> Result<Value> {
    let path = dir.join("request.json");
    ensure!(plain(&path)?.is_file(), "missing job recipe");
    let bytes = read_bounded(&path, MAX_RESULT)?;
    ensure!(sha256_hex(&bytes) == status["digest"], "recipe changed");
    Ok(serde_json::from_slice(&bytes)?)
}

/// Re-open the submitted bytes, not only their copy in the status file.
/// A missing recipe must invalidate re-sealing just like a missing result.
pub(in super::super) fn repair_receipt(
    s: &Service,
    repair: &str,
    job: &str,
    digest: &str,
) -> Result<Value> {
    let dir = location(&s.ws, job)?;
    let status = public(&dir)?;
    let recipe = request(&dir, &status)?;
    let next = &recipe["continuation"];
    ensure!(
        status["digest"] == digest && next["kind"] == "repair" && next["id"] == repair,
        "conflict: different repair job"
    );
    Ok(status)
}

pub(in super::super) fn repair_in_flight(s: &Service, job: &str) -> Result<bool> {
    ensure!(job_id(job), "invalid repair job ID");
    if !directory(&s.ws)?.join(job).try_exists()? {
        return Ok(false);
    }
    Ok(occupied(&inspect(&location(&s.ws, job)?)))
}

pub(super) fn retry(dir: &Path, status: &Value) -> Result<Value> {
    ensure!(!active(status), "conflict: original job is still active");
    let mut next = request(dir, status)?;
    ensure!(
        next.get("continuation").is_none(),
        "use the owning coordinator to resume this job"
    );
    next.as_object_mut()
        .context("invalid recipe")?
        .remove("key");
    Ok(next)
}

pub(super) fn cancel(dir: &Path, status: &Value, owner: Option<(&str, &str)>) -> Result<Value> {
    let recipe = request(dir, status)?;
    let next = &recipe["continuation"];
    match owner {
        Some((id, digest)) => ensure!(
            status["digest"] == digest && next["kind"] == "repair" && next["id"] == id,
            "conflict: different repair job"
        ),
        None => ensure!(
            next["kind"] != "repair",
            "only the repair coordinator may cancel this job via repair.cancel"
        ),
    }
    if active(status) {
        match File::create_new(dir.join("cancel")) {
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e.into()),
        }
    }
    public(dir)
}

pub(in super::super) fn cancel_repair(
    s: &Service,
    id: &str,
    job: &str,
    digest: &str,
) -> Result<()> {
    // The repair journal records its intent first. If the queue was full
    // or the previous process stopped there, no worker exists to stop.
    ensure!(job_id(job), "invalid repair job ID");
    if !directory(&s.ws)?.join(job).try_exists()? {
        return Ok(());
    }
    let dir = location(&s.ws, job)?;
    cancel(&dir, &public(&dir)?, Some((id, digest)))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_matching_repair_may_stop_its_job() -> Result<()> {
        let queue = tempfile::tempdir()?;
        let dir = queue.path().join("b".repeat(32));
        fs::create_dir(&dir)?;
        let id = "a".repeat(32);
        let recipe = json!({"continuation":{"kind":"repair","id":id,"deadline":5000}});
        atomic(&dir, "request.json", &recipe)?;
        let digest = sha256_hex(&serde_json::to_vec(&recipe)?);
        let mut state = json!({"id":"b".repeat(32),"state":"working","created":now(),"results":[],"digest":digest});
        atomic(&dir, "status.json", &state)?;
        let marker = dir.join("cancel");
        assert!(cancel(&dir, &state, None).is_err());
        assert!(cancel(&dir, &state, Some((&id, "other"))).is_err());
        assert!(cancel(&dir, &state, Some(("other", &digest))).is_err());
        assert!(!marker.exists());
        assert_eq!(
            cancel(&dir, &state, Some((&id, &digest)))?["state"],
            "cancelling"
        );
        assert!(marker.exists());
        state["state"] = json!("cancelled");
        assert!(retry(&dir, &state).is_err());
        Ok(())
    }

    #[test]
    fn ordinary_job_control_still_works_and_checks_the_recipe() -> Result<()> {
        let queue = tempfile::tempdir()?;
        let dir = queue.path().join("c".repeat(32));
        fs::create_dir(&dir)?;
        let recipe = json!({"key":"first","steps":[]});
        let digest = sha256_hex(&serde_json::to_vec(&recipe)?);
        let mut state = json!({"id":"c".repeat(32),"state":"queued","created":now(),"results":[],"digest":digest});
        atomic(&dir, "status.json", &state)?;
        atomic(&dir, "request.json", &json!({}))?;
        assert!(cancel(&dir, &state, None).is_err());
        assert!(!dir.join("cancel").exists());
        atomic(&dir, "request.json", &recipe)?;
        assert!(cancel(&dir, &state, Some(("other", &digest))).is_err());
        assert_eq!(cancel(&dir, &state, None)?["state"], "cancelling");
        state["state"] = json!("cancelled");
        assert_eq!(retry(&dir, &state)?, json!({"steps":[]}));
        Ok(())
    }
}
