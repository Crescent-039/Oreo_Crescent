//! Short-lived job process. The owner file lock is released by the OS on
//! either success or a hard exit. A retry never trusts partially saved state.
use super::*;
/// A running step is owned by its workspace and any snapshots it created.
/// There is no ambient state shared by unrelated rooms or by a reused thread.
#[derive(Default, Clone)]
pub(crate) struct Task(Option<std::sync::Arc<Step>>);

struct Step {
    path: PathBuf,
    status: Value,
}
impl Task {
    pub(crate) fn check_cancel(&self) -> Result<()> {
        if let Some(ctx) = &self.0 {
            ensure!(!ctx.path.join("cancel").try_exists()?, "job cancelled");
            check_deadline(&ctx.status)?;
        }
        Ok(())
    }
    pub(crate) fn progress(&self, what: &str, done: usize, total: usize) -> Result<()> {
        self.check_cancel()?;
        if let Some(ctx) = &self.0 {
            let mut status = ctx.status.clone();
            status["progress"] = json!({"detail":what,"done":done,"total":total});
            status["updated"] = json!(now());
            atomic(&ctx.path, "status.json", &status)?;
        }
        Ok(())
    }
}

fn execute_step(
    s: &mut Service,
    path: &Path,
    status: &Value,
    method: &str,
    params: &Value,
) -> Result<Value> {
    s.ws.task = Task(Some(std::sync::Arc::new(Step {
        path: path.to_owned(),
        status: status.clone(),
    })));
    // sim.open and sim.step can be different recipe steps in the same room.
    // Its cancellation path stays the same but its progress receipt must not.
    if let Some(room) = &mut s.world {
        room.task = s.ws.task.clone();
    }
    let answer = s.call(method, params);
    s.ws.task = Task::default();
    answer
}
fn check_deadline(status: &Value) -> Result<()> {
    if let Some(limit) = status["deadline"].as_u64() {
        ensure!(now() < limit, "repair deadline exceeded");
    }
    Ok(())
}

fn enter(ws: &Workspace, dir: &Path, rendered: bool, status: &Value) -> Result<File> {
    let pool = transaction::folder(&ws.output()?, "ForgeLanes")?;
    let slots: &[&str] = if rendered {
        &["graphics.lock"]
    } else {
        &["sim0.lock", "sim1.lock"]
    };
    let start = Instant::now();
    loop {
        check_deadline(status)?;
        ensure!(!dir.join("cancel").try_exists()?, "job cancelled");
        for name in slots {
            if let Some(guard) = acquire(&pool, name)? {
                return Ok(guard);
            }
        }
        ensure!(
            start.elapsed() < Duration::from_secs(3600),
            "worker lane unavailable after one hour"
        );
        std::thread::sleep(Duration::from_millis(120));
    }
}

fn execute(
    ws: &Workspace,
    data: Option<PathBuf>,
    path: &Path,
    request: &Value,
    status: &mut Value,
) -> Result<bool> {
    let rendered = validate(request)?;
    if let Some(deadline) = request["continuation"].get("deadline") {
        status["deadline"] = deadline.clone();
    }
    let _guard = enter(ws, path, rendered, status)?;
    status["state"] = json!("working");
    status["started"] = json!(now());
    status["method"] = json!("project.index");
    atomic(path, "status.json", status)?;
    let img = sessions::snapshot(ws, data.as_deref(), request)?;
    let rev = img.revision();
    ensure!(
        rev == status["revision"],
        "conflict: job did not resolve to requested revision"
    );
    let (_dir, isolated) = img.isolated(ws)?;
    transaction::snapshot(ws, field(request, "base")?)?;
    drop(img);
    let mut service = Service::new(isolated, data);
    let mut previous_package = None;
    let mut ok = true;
    let mut bytes_used = 0usize;
    for (i, step) in request["steps"]
        .as_array()
        .context("missing steps")?
        .iter()
        .enumerate()
    {
        check_deadline(status)?;
        ensure!(!path.join("cancel").try_exists()?, "job cancelled");
        let method = field(step, "method")?;
        let mut params = step.get("params").cloned().unwrap_or_else(|| json!({}));
        if method == "pack.build" {
            previous_package = None;
            if params.get("base").is_none() {
                params["base"] = json!(rev);
            }
        }
        if matches!(
            method,
            "pack.verify"
                | "pack.play"
                | "pack.diff"
                | "pack.inputs"
                | "quality.run"
                | "blind.run"
                | "blind.control"
        ) && params["id"] == "$build"
        {
            params["id"] = previous_package
                .clone()
                .context("no successful earlier pack.build")?;
        }
        if matches!(method, "repair.check" | "provenance.capture") && params["package"] == "$build"
        {
            params["package"] = previous_package
                .clone()
                .context("no previous repair build")?;
        }
        status["progress"] = Value::Null;
        status["index"] = json!(i);
        status["method"] = json!(method);
        status["updated"] = json!(now());
        atomic(path, "status.json", status)?;
        let start = Instant::now();
        let (pass, answer) = match execute_step(&mut service, path, status, method, &params) {
            Ok(v) => {
                let passed = v["ok"] != false && v["verified"] != false && v["passed"] != false;
                if passed && method == "pack.build" {
                    previous_package = Some(v["id"].clone())
                }
                // A read-only plan is not a verified write. It may still be
                // a successful step, without promoting a verification grade.
                let done = if method == "project.plan" {
                    v["ok"] != false
                } else {
                    passed
                };
                (done, json!({"ok":done,"method":method,"result":v}))
            }
            Err(e) => (
                false,
                json!({"ok":false,"method":method,"error":format!("{e:#}"),"data":catalog::failure(&e)}),
            ),
        };
        check_deadline(status)?;
        let raw = serde_json::to_vec(&answer)?;
        bytes_used = bytes_used
            .checked_add(raw.len())
            .context("step output overflow")?;
        ensure!(
            raw.len() <= MAX_RESULT && bytes_used <= 64 << 20,
            "job result budget exhausted"
        );
        let leaf = format!("step-{i}.json");
        atomic(path, &leaf, &answer)?;
        let result = &answer["result"];
        let failure = answer["error"]
            .as_str()
            .or_else(|| result["error"].as_str())
            .or_else(|| result["preview"]["report"]["reason"].as_str())
            .map(|s| s.chars().take(320).collect::<String>());
        let full = match method {
            "test.suite" | "acceptance.suite" => params.get("draft").is_none(),
            "pack.inputs" => {
                params.get("case").is_none()
                    && previous_package
                        .as_ref()
                        .is_some_and(|id| id == &params["id"])
            }
            _ => false,
        };
        let package = match method {
            "pack.build" => result["id"].as_str(),
            "blind.run" | "blind.control" => params["id"].as_str(),
            "provenance.capture" => params["package"].as_str(),
            "pack.inputs" | "pack.play" | "pack.verify" => params["id"].as_str(),
            _ => None,
        };
        let receipt = json!({"index":i,"method":method,"ok":pass,"error":failure,
            "sha256":sha256_hex(&raw),"bytes":raw.len(),"ms":start.elapsed().as_millis() as u64,
            "passed":result["passed"].as_u64(),"total":result["total"].as_u64(),
            "package":package,"full":full,"case":params["case"].as_str()});
        status["results"]
            .as_array_mut()
            .context("expected results")?
            .push(receipt);
        status["finished"] = json!(i + 1);
        status["progress"] = Value::Null;
        status["updated"] = json!(now());
        atomic(path, "status.json", status)?;
        ok &= pass;
        if !pass && request["keepGoing"] != true {
            break;
        }
    }
    Ok(ok)
}

pub(crate) fn work(ws: Workspace, data: Option<PathBuf>) -> Result<Value> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Ticket {
        id: String,
        digest: String,
    }
    let mut raw = vec![];
    std::io::stdin().take(1025).read_to_end(&mut raw)?;
    ensure!(raw.len() <= 1024, "invalid worker input");
    let ticket: Ticket = serde_json::from_slice(&raw)?;
    let path = location(&ws, &ticket.id)?;
    let _owner = acquire(&path, "owner.lock")?.context("job already owned")?;
    let mut status = read_json(&path.join("status.json"), 1 << 20)?;
    ensure!(
        status["id"] == ticket.id
            && status["state"] == "queued"
            && status["digest"] == ticket.digest,
        "job already claimed or wrong ticket"
    );
    status["state"] = json!("waiting");
    status["worker"] = json!(std::process::id());
    atomic(&path, "status.json", &status)?;
    let mut next = Value::Null;
    let answer = (|| {
        let body = read_bounded(&path.join("request.json"), MAX_RESULT)?;
        ensure!(sha256_hex(&body) == ticket.digest, "job recipe changed");
        let request: Value = serde_json::from_slice(&body)?;
        next = request["continuation"].clone();
        execute(&ws, data.clone(), &path, &request, &mut status)
    })();
    let state = if path.join("cancel").try_exists()? {
        "cancelled"
    } else {
        match answer {
            Ok(true) => "passed",
            Ok(false) => "failed",
            Err(e) => {
                status["error"] = json!(format!("{e:#}").chars().take(1400).collect::<String>());
                "failed"
            }
        }
    };
    status["state"] = json!(state);
    status["ok"] = json!(state == "passed");
    status["ended"] = json!(now());
    status["current"] = json!(
        content::Image::read(&ws)
            .ok()
            .is_some_and(|img| img.revision() == status["base"])
    );
    atomic(&path, "status.json", &status)?;
    // All owner, game and worker-lane locks are released before the next
    // recipe can be enqueued. Preserve the durable terminal receipt even if
    // the coordinator was interrupted; resume replays exactly this receipt.
    drop(_owner);
    if !next.is_null() {
        let mut service = Service::new(ws, data);
        let result = match next["kind"].as_str() {
            Some("repair") => director::repair::finish(&service, &next, &ticket.id),
            Some("director") => director::run(
                &mut service,
                "poll",
                &json!({"id":next["id"],"job":ticket.id}),
            )
            .map(|_| ()),
            _ => bail!("unknown continuation"),
        };
        if let Err(err) = result {
            atomic(
                &path,
                "continuation-error.json",
                &json!({"error":format!("{err:#}").chars().take(512).collect::<String>()}),
            )?;
        }
    }
    Ok(status)
}
