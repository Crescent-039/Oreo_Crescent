//! Native Studio only. The local workbench does not open a port and never
//! waits for file indexing, screenshots, validation or a game on the UI thread.
//! Requests are bound to one project. Switching projects drops both channels.
use super::*;
mod menu;
mod production;
mod research;
use std::sync::mpsc::{self, Receiver, SyncSender, TryRecvError};

pub(crate) struct Desktop {
    tx: SyncSender<Value>,
    rx: Receiver<Value>,
}

impl Desktop {
    pub(crate) fn open(ws: &Workspace, data: Option<PathBuf>) -> Result<Self> {
        let root = ws.root.clone();
        let game = ws.game.clone();
        Self::spawn(move || Workspace::open(&root, game.as_deref(), false), data)
    }

    pub(crate) fn player(ws: Workspace) -> Result<Self> {
        ensure!(ws.package.is_some(), "missing campaign");
        let mut mounted = Some(ws);
        Self::spawn(move || mounted.take().context("campaign was closed"), None)
    }

    fn spawn(
        mut open: impl FnMut() -> Result<Workspace> + Send + 'static,
        data: Option<PathBuf>,
    ) -> Result<Self> {
        let (tx, input) = mpsc::sync_channel::<Value>(2);
        let (output, rx) = mpsc::channel();
        std::thread::Builder::new()
            .name("Oreo workbench".into())
            .spawn(move || {
                let mut service = None;
                let mut menu = menu::Menu::default();
                while let Ok(body) = input.recv() {
                    let answer = (|| -> Result<Value> {
                        if service.is_none() {
                            service = Some(Service::new(open()?, data.clone()));
                        }
                        menu.run(service.as_mut().context("workbench unavailable")?, body)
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
            if matches!(p["section"].as_str(), Some("home" | "research")) {
                research::index(&image, &mut out);
            }
            if p["section"] == "play" && !image.files.contains_key("flow.json") {
                // Keep the quick list small even with thousands of installed maps.
                // The full inventory remains in the searchable F5 picker.
                if let Ok(inventory) = s.ws.map_list() {
                    out["playMaps"] = Value::Array(
                        inventory["maps"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .filter(|id| {
                                id.as_str().is_some_and(|id| {
                                    id.starts_with("project/")
                                        || id.starts_with("sample/")
                                        || inventory["recommendation"]["id"] == id
                                })
                            })
                            .take(128)
                            .cloned()
                            .collect(),
                    );
                    out["recommendation"] = inventory["recommendation"].clone();
                }
            }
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
        if section == "production" {
            match p["tab"].as_str() {
                Some("assets") => collect("materials", "asset.list", json!({})),
                Some("team") => collect("team", "director.list", json!({"limit":64})),
                Some("maps") => collect("control", "quality.plan", json!({})),
                _ => {
                    collect("control", "quality.plan", json!({}));
                    collect("quality", "quality.list", json!({"limit":32}));
                }
            }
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
        if matches!(section, "research" | "home") {
            response["lab"] = research::summary(s, p);
            if let Some(id) = p["repair"].as_str() {
                response["repairDetail"] = s
                    .call("repair.status", &json!({"id":id}))
                    .unwrap_or_else(|e| json!({"error":format!("{e:#}")}));
            }
        }
    }
    if matches!(section, "research" | "home") {
        if let Ok(stamp) = research::stamp(s, p, &response) {
            if !stamp.is_null() {
                response["researchStamp"] = stamp;
            }
        } else {
            response["researchStamp"] = json!("unavailable");
        }
    }
    Ok(response)
}

// Never expose a process launcher through the network or stdio API. The
// native picker's only input is the selected digest. Resolve it locally.
fn campaign_window(s: &mut Service, args: &Value) -> Result<Value> {
    object(args, "id")?;
    let id = field(args, "id")?;
    let p = pack::path(&s.ws, id)?;
    let exe = std::env::current_exe()?.canonicalize()?;
    let game =
        s.ws.game
            .as_deref()
            .context("未找到配套的游戏程序")?
            .canonicalize()?;
    ensure!(
        game.parent() == exe.parent(),
        "请把配套的游戏程序放在工坊旁边"
    );
    let details = s.call("pack.verify", args)?;
    ensure!(details["campaign"].is_object(), "该成品包没有战役");
    let mut child = Command::new(exe)
        .arg("--campaign")
        .arg(p)
        .arg("--game")
        .arg(game)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .context("无法打开战役窗口")?;
    std::thread::Builder::new()
        .name("campaign-player".into())
        .spawn(move || {
            let _ = child.wait();
        })?;
    Ok(json!({"id":id,"started":true}))
}

fn request(s: &mut Service, p: &Value) -> Result<Value> {
    let method = field(p, "method")?;
    let args = &p["params"];
    if s.ws.package.is_some() {
        return match method {
            "flow.start" => flow::run(&s.ws, "start", args),
            "flow.status" | "flow.change" => s.call(method, args),
            _ => bail!("战役菜单不支持编辑器操作"),
        };
    }
    match method {
        "overview" => summary(s, args),
        "research.capture" => research::capture(s, args),
        "repair.status" | "blind.report" | "provenance.assets" => s.call(method, args),
        "production.map" => production::inspect_map(s, args),
        "production.asset" => production::inspect_asset(s, args),
        "production.build" => production::build(s, args),
        "production.landscape" => production::landscape(s, args),
        "production.decorate" => production::decorate(s, args),
        "production.publish" => production::publish(s, args),
        "production.report" => production::report(s, args),
        "asset.diagnose" | "director.context" | "quality.compare" | "quality.check"
        | "quality.seal" => s.call(method, args),
        "project.undo" => production::saved(s, method, args),
        "pack.menu" => campaign_window(s, args),
        "pack.details" => {
            // Only inspect the selected package. Do not unpack every historical
            // build while refreshing the list or mix in the live project's maps.
            let id = field(args, "id")?;
            Ok(match s.call("pack.verify", args) {
                Ok(v) => json!({"id":id,"verified":true,"fileCount":v["fileCount"],
                    "expanded":v["expanded"],"campaign":v["campaign"]}),
                Err(e) => {
                    json!({"id":id,"verified":false,"error":format!("{e:#}").chars().take(650).collect::<String>()})
                }
            })
        }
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
