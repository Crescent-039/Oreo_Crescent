//! Probes only refer to protected cases or an explicit asset consumer. Never
//! accept inline Lua, free-form commands or an edited predicate from a worker.
use super::*;

pub(super) fn validate(img: &Image, v: &Value) -> Result<()> {
    match field(v, "kind")? {
        "scenario" | "acceptance" => {
            object(v, "kind case")?;
            let dir = if v["kind"] == "scenario" {
                "Scenarios"
            } else {
                "Acceptance"
            };
            let name = content::name(field(v, "case")?)?;
            ensure!(
                img.files.contains_key(&format!("{dir}/{name}")),
                "missing protected {dir}/{name}"
            );
        }
        "binding" => {
            object(v, "kind file target")?;
            content::name(field(v, "file")?)?;
            ensure!(v["target"].is_object(), "missing binding target");
        }
        _ => bail!("unknown repair probe"),
    }
    Ok(())
}

fn input_result(r: &Value) -> Result<Value> {
    let runs = r["runs"].as_array().context("missing input runs")?;
    ensure!(!runs.is_empty(), "empty input result");
    for run in runs {
        if run["status"] == "inconclusive" {
            bail!(
                "inconclusive input run: {}",
                short(run["error"].as_str().unwrap_or("no report"))
            );
        }
    }
    if let Some(run) = runs.iter().find(|v| v["ok"] != true) {
        let first = &run["firstFailure"];
        ensure!(first.is_object(), "incomplete input observation");
        Ok(json!({"first":first,"size":run["size"]}))
    } else {
        ensure!(r["ok"] == true, "inconsistent input outcome");
        Ok(Value::Null)
    }
}

pub(in super::super::super) fn run(s: &mut Service, p: &Value) -> Result<Value> {
    let img = Image::read(&s.ws)?;
    let check = &p["probe"];
    validate(&img, check)?;
    ensure!(
        p.get("package").is_none() || check["kind"] == "binding",
        "unexpected package"
    );
    let (first, report) = match field(check, "kind")? {
        "scenario" => {
            let data = simulation::data_dir(&s.ws, s.data.as_deref())?;
            let v = regression::load_case(&img, &check["case"])?;
            let r = regression::evaluate(&s.ws, &data, &v, None)?;
            let first = if r["ok"] == true {
                Value::Null
            } else {
                regression::first_failure(&r).context("incomplete simulation observation")?
            };
            (
                first,
                json!({"frame":r["observedFrame"],"map":v["map"],"mapDigest":r["state"]["mapDigest"],
                "hash":r["state"]["hash"],"actions":r["actions"],"assertions":r["assertions"],
                "events":r["observedEvents"]}),
            )
        }
        "acceptance" => {
            let result = acceptance::run(&s.ws, &json!({"case":check["case"]}), true)?;
            (input_result(&result)?, result)
        }
        "binding" => {
            let mut params = json!({"file":check["file"],"target":check["target"]});
            if let Some(id) = p.get("package") {
                params["package"] = id.clone();
            }
            let mut assets = s.call("provenance.assets", &params)?;
            let binding = assets["binding"].take();
            let bound = binding["matched"]
                .as_bool()
                .context("unobserved asset binding")?;
            let in_package = if p.get("package").is_some() {
                binding["packageMatched"]
                    .as_bool()
                    .context("unverified package binding")?
            } else {
                true
            };
            let failure = if bound && in_package {
                Value::Null
            } else {
                json!({"status":binding["status"],"actual":binding["actual"],"expected":check["file"],
                    "target":check["target"],"packageMatched":binding["packageMatched"]})
            };
            (failure, json!({"binding":binding,"files":assets["files"]}))
        }
        _ => unreachable!(),
    };
    let rev = img.revision();
    transaction::snapshot(&s.ws, &rev)?;
    let signature = (!first.is_null())
        .then(|| fingerprint(&json!([check, &first])))
        .transpose()?;
    Ok(
        json!({"ok":first.is_null(),"revision":rev,"acceptance":img.acceptance(),
        "probe":check,"first":first,"signature":signature,"report":report,"package":p["package"]}),
    )
}

/// Only infrastructure faults with positive evidence can spend a retry.
/// Malformed contracts or missing resources require human or agent input.
pub(in super::super) fn classify(status: &str, error: &str) -> &'static str {
    let err = error.to_ascii_lowercase();
    let has = |words: &[&str]| words.iter().any(|word| err.contains(word));
    if status == "cancelled" {
        "cancelled"
    } else if has(&["deadline", "time budget"]) {
        "timeout"
    } else if has(&[
        "conflict:",
        "changed",
        "unrelated test",
        "does not match",
        "invalid contract",
        "wrong revision",
    ]) {
        "conflict"
    } else if has(&[
        "not found",
        "missing ",
        "no such file",
        "requires --",
        "game data",
        "no data",
        "cannot find",
        "os error 2)",
        "os error 3)",
        "找不到",
        "缺少",
    ]) {
        "dependency"
    } else if status == "interrupted"
        || has(&[
            "queue full",
            "timed out",
            "timeout",
            "sharing violation",
            "os error 32)",
            "lane unavailable",
            "temporarily unavailable",
        ])
    {
        "transient"
    } else {
        "inconclusive"
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn infrastructure_is_not_a_game_failure() {
        assert_eq!(classify("failed", "missing game data"), "dependency");
        assert_eq!(classify("failed", "conflict: revision changed"), "conflict");
        assert_eq!(classify("interrupted", "worker stopped"), "transient");
        assert_eq!(classify("failed", "unreadable"), "inconclusive");
        assert_eq!(classify("failed", "time budget exhausted"), "timeout");
        assert!(
            input_result(&json!({"runs":[{"status":"inconclusive","error":"no report"}]})).is_err()
        );
        assert!(input_result(&json!({"ok":true,"runs":[]})).is_err());
        assert_eq!(
            input_result(
                &json!({"ok":false,"runs":[{"status":"failed","firstFailure":{"stage":"input"}}]})
            )
            .unwrap()["first"]["stage"],
            "input"
        );
    }
}
