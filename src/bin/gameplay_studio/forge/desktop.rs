//! Native Studio only. The local workbench does not open a port and never
//! waits for file indexing, screenshots, validation or a game on the UI thread.
//! Requests are bound to one project. Switching projects drops both channels.
use super::*;
use std::sync::mpsc::{self, Receiver, SyncSender, TryRecvError};

pub(crate) struct Desktop {
    tx: SyncSender<Value>,
    rx: Receiver<Value>,
}

impl Desktop {
    pub(crate) fn open(ws: &Workspace, data: Option<PathBuf>) -> Result<Self> {
        let root = ws.root.clone();
        let game = ws.game.clone();
        let (tx, input) = mpsc::sync_channel::<Value>(2);
        let (output, rx) = mpsc::channel();
        std::thread::Builder::new()
            .name("Oreo workbench".into())
            .spawn(move || {
                let mut service = None;
                while let Ok(body) = input.recv() {
                    let answer = (|| -> Result<Value> {
                        if service.is_none() {
                            service = Some(Service::new(
                                Workspace::open(&root, game.as_deref(), false)?,
                                data.clone(),
                            ));
                        }
                        request(service.as_mut().context("workbench unavailable")?, &body)
                    })();
                    let result = match answer {
                        Ok(v) => json!({"done":true,"value":v}),
                        Err(e) => json!({"done":true,"error":format!("{e:#}")}),
                    };
                    if output.send(result).is_err() {
                        break;
                    }
                }
            })?;
        Ok(Self { tx, rx })
    }
    pub(crate) fn dispatch(&self, body: Value) -> Result<Value> {
        if body.is_null() {
            return match self.rx.try_recv() {
                Ok(value) => Ok(value),
                Err(TryRecvError::Empty) => Ok(Value::Null),
                Err(TryRecvError::Disconnected) => bail!("工作台读取线程已结束，请重新打开项目"),
            };
        }
        self.tx
            .try_send(body)
            .map_err(|_| anyhow!("请稍候，正在读取项目"))?;
        Ok(json!({"queued":true}))
    }
}

// A thumbnail can only originate in the current local report directory. Job
// receipts are files, so even the path inside a valid JSON receipt is untrusted.
fn pictures(ws: &Workspace, val: &Value, files: &mut Vec<Value>) -> Result<()> {
    if files.len() >= 24 {
        return Ok(());
    }
    if let Some(pics) = val["captures"].as_array() {
        for pic in pics {
            if files.len() >= 24 {
                break;
            }
            let Some(path) = pic["file"].as_str().map(Path::new) else {
                continue;
            };
            let Some(frame) = pic["frame"].as_u64().filter(|n| *n <= 3600) else {
                continue;
            };
            if path.file_name() != Some(std::ffi::OsStr::new(&format!("frame-{frame:04}.png"))) {
                continue;
            }
            let Some(dir) = path.parent() else { continue };
            let Some(local) = dir
                .file_name()
                .and_then(|p| p.to_str())
                .filter(|p| p.starts_with("Trial-") && safe_component(p))
            else {
                continue;
            };
            let root = ws.output()?;
            let folder = root.join(local);
            let file = folder.join(format!("frame-{frame:04}.png"));
            if !plain(&folder).is_ok_and(|m| m.is_dir())
                || !plain(&file).is_ok_and(|m| m.is_file() && m.len() <= 16 << 20)
            {
                continue;
            }
            let bytes = read_bounded(&file, 16 << 20)?;
            if bytes.get(..8) != Some(b"\x89PNG\r\n\x1a\n") || bytes.len() < 24 {
                continue;
            }
            let size =
                |i: usize| u32::from_be_bytes(bytes[i..i + 4].try_into().expect("PNG header"));
            if size(16) == 0 || size(20) == 0 || size(16) > 4096 || size(20) > 4096 {
                continue;
            }
            files.push(
                json!({"file":pretty(&file),"frame":frame,"width":size(16),"height":size(20)}),
            );
        }
    }
    for k in ["cases", "runs", "trials"] {
        if let Some(rows) = val[k].as_array() {
            for row in rows {
                if files.len() >= 24 {
                    break;
                }
                pictures(ws, row, files)?;
            }
        }
    }
    Ok(())
}

fn summary(s: &mut Service, p: &Value) -> Result<Value> {
    let mut response = json!({"project":s.ws.name,"playable":s.ws.game.is_some()});
    // Do not turn an invalid project file into an empty, passing project.
    // Other pages (notably previous jobs and packages) should still work.
    if p["live"] != true {
        let index = (|| -> Result<Value> {
            let image = content::Image::read(&s.ws)?;
            let mut out = acceptance::list(&image)?;
            let scenarios = image
                .files
                .keys()
                .filter(|name| name.starts_with("Scenarios/"))
                .collect::<Vec<_>>();
            let maps = image
                .files
                .keys()
                .filter_map(|name| name.strip_prefix("Maps/"))
                .collect::<Vec<_>>();
            out["scenarios"] = json!(scenarios);
            out["maps"] = json!(maps);
            out["files"] = json!(image.files.len());
            out["document"] = json!(Document::read(&s.ws.root)?.revision);
            Ok(out)
        })();
        match index {
            Ok(data) => response["index"] = data,
            Err(e) => response["indexError"] = json!(format!("{e:#}")),
        }
    }
    let section = p["section"].as_str().unwrap_or("home");
    let mut collect = |name: &str, method: &str, params: Value| {
        response[name] = s
            .call(method, &params)
            .unwrap_or_else(|e| json!({"error":format!("{e:#}")}));
    };
    collect("jobs", "job.list", json!({"limit":96}));
    if section == "jobs" && p["job"].is_string() {
        collect("detail", "job.status", json!({"id":p["job"]}));
    }
    let mut flow_args = json!({});
    if p.get("slot").is_some() {
        flow_args["slot"] = p["slot"].clone()
    }
    collect("flow", "flow.status", flow_args);
    if p["live"] != true {
        if matches!(section, "home" | "handoff" | "jobs") {
            collect("notes", "handoff.list", json!({"limit":40}));
        }
        if matches!(section, "home" | "builds" | "diff") {
            collect("packs", "pack.list", json!({"limit":128}));
        }
        if section == "diff" {
            collect("history", "project.history", json!({"limit":48}));
        }
        if section == "catalog" {
            let mut args = json!({"limit":98});
            for key in ["search", "after", "kind"] {
                if p.get(key).is_some() {
                    args[key] = p[key].clone();
                }
            }
            collect("content", "catalog.query", args)
        }
    }
    Ok(response)
}

fn request(s: &mut Service, p: &Value) -> Result<Value> {
    let method = field(p, "method")?;
    let args = &p["params"];
    match method {
        "overview" => summary(s, args),
        "flow.start" => flow::run(&s.ws, "start", args),
        "job.result" => {
            let mut receipt = s.call(method, args)?;
            let mut files = vec![];
            pictures(&s.ws, &receipt["result"], &mut files)?;
            receipt["pictures"] = json!(files);
            Ok(receipt)
        }
        "job.status" | "job.submit" | "job.cancel" | "job.retry" | "catalog.query"
        | "flow.change" | "handoff.add" | "pack.diff" | "pack.extract" => s.call(method, args),
        _ => bail!("不支持的工作台操作"),
    }
}
