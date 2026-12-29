//! Clients can provide player input, never an outcome or reward.
//! Settlement reads a fresh, private Studio report and verifies its child exit.
use super::*;
use profile::{Outcome, ResultData};
use std::{io::BufRead, thread, time::Duration};

pub(super) fn start(ws: &Workspace, p: &Value) -> Result<Value> {
    ensure!(
        ws.report_root.is_none(),
        "campaign needs the original workspace"
    );
    let game = ws.game.as_deref().context("未配置试玩程序")?;
    let version = field(p, "version")?;
    ensure!(
        version.len() == 64 && version.bytes().all(|b| b.is_ascii_hexdigit()),
        "invalid flow version"
    );
    let input = serde_json::to_vec(&WorkerInput {
        slot: slot_name(p)?.into(),
        version: version.into(),
        mode: p
            .get("mode")
            .cloned()
            .map(serde_json::from_value)
            .transpose()?
            .unwrap_or_default(),
        size: p
            .get("size")
            .cloned()
            .map(serde_json::from_value)
            .transpose()?
            .unwrap_or_default(),
    })?;
    let mut child = Command::new(std::env::current_exe()?)
        .arg(if ws.package.is_some() {
            "--campaign"
        } else {
            "--mod"
        })
        .arg(&ws.root)
        .arg("--game")
        .arg(game)
        .args(["--json", "--flow-worker"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let mut stdin = child.stdin.take().context("no worker input")?;
    let stdout = child.stdout.take().context("no worker output")?;
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    // The initial answer is a startup receipt. The final answer goes to disk.
    // Always reap the coordinator and keep the pipe drained while Studio runs.
    thread::Builder::new()
        .name("campaign-status".into())
        .spawn(move || {
            let mut output = std::io::BufReader::new(stdout);
            let mut first = String::new();
            let result = output
                .by_ref()
                .take(1 << 20)
                .read_line(&mut first)
                .map(|_| first);
            let _ = tx.send(result);
            let _ = std::io::copy(&mut output, &mut std::io::sink());
            let _ = child.wait();
        })?;
    stdin.write_all(&input)?;
    drop(stdin);
    let line = rx
        .recv_timeout(Duration::from_secs(12))
        .context("工坊未及时确认，请先刷新任务进度再决定是否重试")??;
    let reply: Value = serde_json::from_str(&line).context("工坊未返回任务信息")?;
    ensure!(
        reply["running"] == true,
        "{}",
        reply["error"]
            .as_str()
            .or_else(|| reply["last"]["reason"].as_str())
            .unwrap_or("启动任务失败")
    );
    Ok(reply)
}

fn report(input: &Value, map: &str, campaign: Option<&Campaign>) -> Result<ResultData> {
    let match_result = &input["report"];
    ensure!(
        input["running"] == false
            && input["completed"] == true
            && input["healthy"] == true
            && input["ok"] == true
            && input["map"] == map
            && match_result["mode"] == "single"
            && match_result["match_id"].is_null()
            && match_result["source_index"].is_null()
            && match_result["watch"] != true
            && match_result["reason"].is_null(),
        "{}",
        input["script_errors"][0]
            .as_str()
            .or_else(|| match_result["reason"].as_str())
            .unwrap_or("未收到完整的单机战报，本次未发放奖励")
    );
    let frames = match_result["frames"]
        .as_u64()
        .filter(|&n| n > 0)
        .context("no simulation frames")?;
    let (outcome, reason) = match (
        match_result["result"].as_str(),
        match_result["exit_code"].as_i64(),
    ) {
        (Some("won"), Some(10)) => (Outcome::Won, "任务成功"),
        (Some("lost"), Some(11)) => (Outcome::Lost, "任务失败，可重试"),
        (Some("draw"), Some(12)) => (Outcome::Draw, "平局，可重试"),
        (Some("quit"), Some(0)) => (Outcome::Quit, "对局未决，未发放奖励"),
        _ => bail!("战报与进程退出状态不一致"),
    };
    Ok(ResultData {
        outcome,
        frames,
        story: match (outcome, campaign) {
            (Outcome::Won, Some(c)) => {
                c.story.reported(&c.plugin, &match_result["studio_story"])?
            }
            _ => Vec::new(),
        },
        reason: reason.to_owned(),
    })
}

fn battle(
    ws: &Workspace,
    s: &mut Session,
    launch: Launch,
    inputs: Option<&Value>,
    player: &mut Option<Value>,
) -> Result<ResultData> {
    let map = &s.campaign.stage(&s.slot.profile.stage)?.map;
    let plugin = &s.campaign.plugin;
    if let Some(pkg) = &ws.package {
        use vera20k_core::sim::gameplay_sdk::compiled;
        let (image, names) = pkg.stage(&ws.root, &s.slot.profile.stage)?;
        s.image = image;
        let rules = compiled::campaign_match(
            s.image
                .files
                .get(compiled::GAME)
                .context("missing compiled rules")?,
            plugin,
            &s.slot.profile.context(&s.campaign)?,
        )
        .map_err(anyhow::Error::msg)?;
        s.image.files.insert(compiled::GAME.into(), rules.into());
        s.image.files.remove("flow.json");
        let bytes = pack::map_bytes(&s.image, map)?;
        let mut instance = Workspace {
            root: ws.root.clone(),
            name: ws.name.clone(),
            game: ws.game.clone(),
            task: Default::default(),
            child: None,
            trial: None,
            package: None,
            report_root: Some(ws.output()?),
            asset_source: None,
        };
        if let Some(n) = launch.frames() {
            let script = inputs
                .map(|input| -> Result<_> {
                    Ok(preview::controls::Script {
                        plugin: plugin.clone(),
                        size: [1280, 720],
                        inputs: serde_json::from_value(input.clone())?,
                    })
                })
                .transpose()?;
            let result =
                instance.play_compiled(map, n, bytes, &s.image, None, script.as_ref(), names)?;
            *player = Some(result["probe"].clone());
            return report(&result, map, Some(&s.campaign));
        }
        instance.launch_compiled(map, launch, bytes, &s.image, None, None, names)?;
        return wait_for_match(ws, s, &mut instance, map);
    }
    let mut data = s.image.json(plugin, "data")?;
    data["flow"] = s.slot.profile.context(&s.campaign)?;
    let file = s.image.role(plugin, "data")?.to_owned();
    // Patch just the snapshot. Never modify the user's data role, package,
    // network identity, or a gameplay file in a running work directory.
    let raw = serde_json::to_vec(&data)?;
    ensure!(
        raw.len() <= LIMIT,
        "insufficient room for campaign data in {file}"
    );
    s.image.files.insert(file, raw.into());
    s.image.files.remove("flow.json");
    let (_temp, mut instance) = s.image.isolated(ws)?;
    if let Some(n) = launch.frames() {
        let result = if let Some(inputs) = inputs {
            let result = instance.play_inputs(map, n, plugin, inputs)?;
            *player = Some(result["probe"].clone());
            result
        } else {
            instance.play_test(map, n)?
        };
        return report(&result, map, Some(&s.campaign));
    }
    let doc = Document::read(&instance.root)?;
    instance.staged_check(&doc)?;
    instance.launch(&doc, map, launch)?;
    wait_for_match(ws, s, &mut instance, map)
}

fn wait_for_match(
    ws: &Workspace,
    s: &Session,
    instance: &mut Workspace,
    map: &str,
) -> Result<ResultData> {
    // Losing the GUI must not lose the running match or interrupt settlement.
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{}", s.view(ws)?);
    let _ = out.flush();
    drop(out);
    loop {
        let result = instance.status()?;
        if result["running"] == false {
            ensure!(
                ws.package.is_none() || result["compiled"] == true,
                "本局未载入指定成品包（退出码 {}）{}",
                result["report"]["exit_code"],
                result["report"]["reason"].as_str().unwrap_or_default()
            );
            return report(&result, map, Some(&s.campaign));
        }
        thread::sleep(Duration::from_millis(150));
    }
}

/// Another editor might briefly hold the project write lock while our game
/// exits. Give it time to finish, then check the exact launch revision.
fn settlement_lock(ws: &Workspace) -> Result<File> {
    for _ in 0..30 {
        match transaction::lock(ws) {
            Err(e)
                if matches!(
                    e.downcast_ref::<fs::TryLockError>(),
                    Some(fs::TryLockError::WouldBlock)
                ) =>
            {
                thread::sleep(Duration::from_millis(50));
            }
            result => return result,
        }
    }
    transaction::lock(ws)
}

pub(super) fn play(ws: &Workspace, p: &Value, launch: Launch) -> Result<Value> {
    ensure!(
        ws.game.is_some() && ws.report_root.is_none(),
        "flow.play requires an offline project or a mounted campaign"
    );
    let (mut s, ticket) = {
        let _guard = transaction::lock(ws)?;
        let mut s = Session::open(ws, p)?;
        // Reject malformed input before consuming a version or replacing the
        // previous receipt. Preview validates again at the process boundary.
        if let (Some(n), Some(inputs)) = (launch.frames(), p.get("inputs")) {
            preview::controls::Script {
                plugin: s.campaign.plugin.clone(),
                size: [1280, 720],
                inputs: serde_json::from_value(inputs.clone())?,
            }
            .validate(n)?;
        }
        let ticket = s.slot.profile.begin(&s.revision)?;
        s.slot.persist(&s.campaign, &s.name)?;
        (s, ticket)
    };
    let mut player = None;
    let played = battle(ws, &mut s, launch, p.get("inputs"), &mut player);
    let guard = settlement_lock(ws);
    let verified = played.and_then(|report| {
        ensure!(guard.is_ok(), "conflict: project busy during settlement");
        if let Some(pkg) = &ws.package {
            pkg.verify_unchanged(&ws.root)?;
        } else {
            transaction::snapshot(ws, &s.revision)?;
        }
        Ok(report)
    });
    let receipt = verified.unwrap_or_else(|e| ResultData {
        story: Vec::new(),
        outcome: Outcome::Failed,
        frames: 0,
        reason: format!("{e:#}"),
    });
    let settled = matches!(
        receipt.outcome,
        Outcome::Won | Outcome::Lost | Outcome::Draw
    );
    s.slot.profile.finish(&s.campaign, &ticket, receipt)?;
    s.slot.persist(&s.campaign, &s.name)?;
    let mut result = s.view(ws)?;
    result["ok"] = json!(settled);
    result["settled"] = json!(settled);
    if let Some(probe) = player.as_ref() {
        result["dialogue"] = probe["dialogue"].clone();
        result["trace"] = probe["trace"].clone();
    }
    if let Some(inputs) = p.get("inputs").and_then(Value::as_array) {
        let evidence = player.unwrap_or(Value::Null)["player"].clone();
        result["inputsPassed"] = json!(
            evidence["passed"] == true
                && evidence["size"] == json!([1280, 720])
                && evidence["steps"]
                    .as_array()
                    .is_some_and(|rows| rows.len() == inputs.len()
                        || (evidence["adaptive"] == true
                            && inputs.first().is_some_and(|v| v["op"] == "dialogue")))
        );
        result["player"] = evidence;
    }
    Ok(result)
}

#[cfg(test)]
#[test]
fn gameplay_studio_flow_only_trusts_healthy_completed_solo_matches() {
    let mut ok = json!({"ok":true,"healthy":true,"completed":true,"running":false,"map":"project/a.map",
        "report":{"result":"won","mode":"single","exit_code":10,"frames":82}});
    assert!(matches!(
        report(&ok, "project/a.map", None).unwrap().outcome,
        Outcome::Won
    ));
    assert!(report(&ok, "project/b.map", None).is_err());
    for (key, value) in [
        ("exit_code", json!(0)),
        ("frames", json!(0)),
        ("watch", json!(true)),
        ("mode", json!("network")),
        ("source_index", json!(0)),
        ("match_id", json!("relay")),
        ("result", json!("failed")),
        ("reason", json!("failure")),
    ] {
        let mut rejected = ok.clone();
        rejected["report"][key] = value;
        assert!(report(&rejected, "project/a.map", None).is_err(), "{key}");
    }
    ok["healthy"] = json!(false);
    assert!(report(&ok, "project/a.map", None).is_err());
}
