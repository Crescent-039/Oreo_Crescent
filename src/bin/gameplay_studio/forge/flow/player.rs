//! Installed campaigns use their stable ID + season for progress. Revisions
//! still guard every mutation, installation check and completed match.
use super::*;

const PROTOCOL: u16 = 1;

fn op(p: &Value) -> Result<&str> {
    let op = field(p, "op")?;
    object(
        p,
        match op {
            "inspect" | "verify" => "op",
            "cover" => "op package",
            "open" => "op package slot?",
            "change" => "op package slot version action id?",
            "start" | "archive" | "restore" => "op package slot version",
            _ => bail!("unknown player operation"),
        },
    )?;
    if let Some(slot) = p.get("slot") {
        ensure!(
            matches!(slot.as_str(), Some("default" | "second" | "third")),
            "invalid slot"
        );
    }
    Ok(op)
}

fn mount(game: &Path, name: &str) -> Result<Workspace> {
    content::name(name)?;
    let library = game.join("Campaigns");
    ensure!(plain(&library)?.is_dir(), "战役目录不存在");
    let exe = game.join("Oreo.exe");
    ensure!(plain(&exe)?.is_file(), "找不到游戏程序");
    let ws = Workspace::campaign(&library.join(name), &exe)?;
    ensure!(
        ws.root.parent() == Some(library.canonicalize()?.as_path()),
        "invalid campaign path"
    );
    Ok(ws)
}

fn metadata(c: &Campaign, revision: &str) -> Value {
    json!({"protocol":PROTOCOL, "package":revision, "id":c.id, "season":c.season,
        "title":c.title,"subtitle":c.subtitle,"stages":c.stages.len(),
        "publication":c.publication, "mode":"solo"})
}

fn snapshot(ws: &Workspace, name: &str) -> Result<Value> {
    let mut result = menu::entries(ws)?;
    result["slot"] = json!(name);
    let entries = result["slots"].as_array().context("missing slots")?;
    let entry = entries
        .iter()
        .find(|e| e["slot"] == name)
        .context("invalid slot")?;
    if entry.get("error").is_none() {
        result["state"] = status(ws, &json!({"slot":name}))?;
        let c = menu::definition(ws)?.context("no campaign")?;
        result["hasArchive"] = json!(Slot::has_archive(ws, &c, name).unwrap_or(false));
    }
    Ok(result)
}

fn match_lock(dir: &Path) -> Result<File> {
    let path = dir.join("playing.lock");
    if check_path(dir, Path::new("playing.lock"), true)? {
        ensure!(plain(&path)?.is_file(), "invalid match lock");
    }
    let file = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)?;
    file.try_lock().context("另一场战役仍在运行")?;
    Ok(file)
}

pub(crate) fn request(game: &Path, name: &str, p: &Value) -> Result<Value> {
    let action = op(p)?;
    let mut ws = mount(game, name)?;
    let c = menu::definition(&ws)?.context("没有战役定义")?;
    ensure!(
        c.publication.min_player <= PROTOCOL,
        "需要更新 OreoPlayer，最低协议 {}",
        c.publication.min_player
    );
    let pkg = ws.package.as_ref().context("missing package")?;
    let revision = field(&pkg.descriptor, "id")?.to_owned();
    if action == "inspect" {
        return Ok(metadata(&c, &revision));
    }
    if action == "verify" {
        check_parts(&ws)?;
        if !c.publication.cover.is_empty() {
            pkg.cover_png(&ws.root, &c.stages[0].id, &c.publication.cover)?
                .context("战役首章未包含指定的封面")?;
        }
        // Check an installed edition for compatibility before replacing any
        // package. An incompatible slot must not strand all of the others.
        let mut dir = game.to_owned();
        for part in [
            "UserData",
            "Campaigns",
            &format!("flow-{}-v{}", c.id, c.season),
        ] {
            if !check_path(&dir, Path::new(part), true)? {
                return Ok(metadata(&c, &revision));
            }
            dir.push(part);
            ensure!(plain(&dir)?.is_dir(), "invalid progress directory");
        }
        ws.package.as_mut().unwrap().player_home = Some(dir);
        for name in ["default", "second", "third"] {
            ensure!(
                !Slot::query(&ws, &c, name)?.running(),
                "战役进行中，暂时不能更新"
            );
            Slot::has_archive(&ws, &c, name)
                .with_context(|| format!("新版无法恢复档位 {name} 的备份，未替换战役"))?;
        }
        return Ok(metadata(&c, &revision));
    }
    ensure!(
        field(p, "package")? == revision,
        "战役包已变更，请刷新战役库"
    );
    if action == "cover" {
        use base64::Engine;
        let cover = match c.publication.cover.as_str() {
            "" if c.id == "polar-echo-chronicle" => "signal-lu.png",
            "" => "cover.png",
            name => name,
        };
        let png = pkg.cover_png(&ws.root, &c.stages[0].id, cover)?;
        return Ok(
            json!({"png":png.map(|data|base64::engine::general_purpose::STANDARD.encode(data))}),
        );
    }
    let base = transaction::folder(&transaction::folder(game, "UserData")?, "Campaigns")?;
    let home = transaction::folder(&base, &format!("flow-{}-v{}", c.id, c.season))?;
    ws.package.as_mut().unwrap().player_home = Some(home);
    let mut params = p.clone();
    let params_map = params.as_object_mut().unwrap();
    params_map.remove("op");
    params_map.remove("package");
    let selected = p["slot"]
        .as_str()
        .map(String::from)
        .or_else(|| menu::saved(&ws))
        .unwrap_or_else(|| "default".into());
    match action {
        "open" => {
            let _guard = transaction::lock(&ws)?;
            for slot in ["default", "second", "third"] {
                Slot::import_legacy(&ws, &c, slot, &revision)?;
            }
        }
        "change" => {
            run(&ws, "change", &params)?;
        }
        "archive" | "restore" => {
            let _guard = transaction::lock(&ws)?;
            let mut session = Session::open(&ws, &params)?;
            session.slot.archive(&c, &selected, action == "restore")?;
        }
        "start" => {
            let _playing = match_lock(&base)?;
            return runner::play(&ws, &params, Launch::Player);
        }
        _ => unreachable!(),
    }
    let value = snapshot(&ws, &selected)?;
    if value.get("state").is_some() && menu::saved(&ws).as_deref() != Some(&selected) {
        menu::remember(&ws, &selected)?;
    }
    Ok(value)
}

#[cfg(test)]
#[test]
fn gameplay_studio_player_is_not_a_test_or_settlement_interface() {
    assert!(op(&json!({"op":"start","slot":"third","package":"p","version":"v"})).is_ok());
    for extra in [
        "frames", "game", "mod", "reward", "inputs", "outcome", "result", "path", "mode",
    ] {
        let mut p = json!({"op":"start","slot":"default","package":"p","version":"v"});
        p[extra] = json!(1);
        assert!(op(&p).is_err());
    }
    for op_name in [
        "play",
        "flow.play",
        "worker",
        "project.edit",
        "settle",
        "archive",
    ] {
        assert!(op(&json!({"op":op_name})).is_err());
    }
    assert!(op(&json!({"op":"open","package":"p","slot":"../../x"})).is_err());
}
