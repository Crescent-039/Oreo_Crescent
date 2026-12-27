//! Explicitly opted-in local two-client validation. Neither destinations,
//! ports, executable selection nor environment are RPC parameters.
use super::*;
use std::net::UdpSocket;
use std::time::{Duration, Instant};
mod files;
mod trace;

fn pair_root() -> Option<PathBuf> {
    std::env::var_os("OREO_STUDIO_PAIR_ROOT")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}
pub(super) fn configured() -> bool {
    pair_root().is_some()
}

struct Clients(Vec<Child>);
impl Drop for Clients {
    fn drop(&mut self) {
        for child in &mut self.0 {
            if child.try_wait().ok().flatten().is_none() {
                let _ = child.kill();
                let _ = child.wait();
            }
        }
    }
}

fn launch(ws: &Workspace, dirs: &[PathBuf; 2], frames: u32) -> Result<Vec<Value>> {
    let mut owned = Clients(vec![]);
    for (i, d) in dirs.iter().enumerate() {
        let exe = d.join("Oreo.exe");
        let mut cmd = Command::new(&exe);
        cmd.current_dir(d)
            .args(["--mod", "SyncProbe", "-SPAWN", "-WIN"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .env_remove("RA2_DIR")
            .env_remove("RA2_QUICKPLAY")
            .env_remove("VERA20K_REQUIRE_RETAIL_ASSETS")
            .env_remove("OREO_STUDIO_PREVIEW")
            .env_remove("OREO_STUDIO_PROBE")
            .env_remove("OREO_STUDIO_CAMPAIGN")
            .env_remove("VERA20K_SPAWN_FRAME_COST")
            .env("OREO_LUA_SYNC_PROBE", "1")
            .env("OREO_LUA_SYNC_LOG", d.join("sync.jsonl"))
            .env("VERA20K_SPAWN_LEAVE_AT_FRAME", frames.to_string())
            .env("VERA20K_SPAWN_HIDDEN_WINDOW", "1")
            .env("RAYON_NUM_THREADS", ["1", "4"][i])
            .env("RUST_LOG", "info");
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000);
        }
        owned.0.push(
            cmd.spawn()
                .with_context(|| format!("start {}", pretty(&exe)))?,
        );
    }
    let start = Instant::now();
    loop {
        ws.task.check_cancel()?;
        let mut finished = true;
        for c in &mut owned.0 {
            finished &= c.try_wait()?.is_some();
        }
        if finished {
            break;
        }
        ensure!(
            start.elapsed() < Duration::from_secs(180 + u64::from(frames) / 6),
            "loopback match timed out"
        );
        std::thread::sleep(Duration::from_millis(150));
    }
    owned
        .0
        .iter_mut()
        .map(|child| Ok(json!({"pid":child.id(),"exit":child.wait()?.code()})))
        .collect()
}

fn artifacts(dir: &Path) -> Result<Value> {
    let mut files = serde_json::Map::new();
    for client in ["Host", "Guest"] {
        for name in [
            "spawn.ini",
            "spawnmap.ini",
            "spawn_result.json",
            "sync.jsonl",
            "logs/ra2.log",
            "Mods/SyncProbe/Gameplay.ogc",
            "Mods/SyncProbe/Interface.ogc",
        ] {
            let key = format!("{client}/{name}");
            check_path(dir, Path::new(&key), false)?;
            files.insert(key.clone(), json!(records::file_hash(&dir.join(key))?));
        }
    }
    Ok(Value::Object(files))
}

pub(super) fn verify(ws: &Workspace, report: &Value) -> Result<()> {
    let tag = field(report, "run")?;
    pack::valid_id(tag)?;
    let path = folder(&records::root(ws)?, "pairs")?.join(tag);
    ensure!(
        plain(&path)?.is_dir() && artifacts(&path)? == report["artifacts"],
        "pair evidence changed"
    );
    Ok(())
}

fn play(
    ws: &Workspace,
    data: &Path,
    archive: &Package,
    roles: &files::Roles,
    map: &[u8],
    seed: u32,
    frames: u32,
) -> Result<Value> {
    let a = UdpSocket::bind(("127.0.0.1", 0))?;
    let b = UdpSocket::bind(("127.0.0.1", 0))?;
    let ports = [a.local_addr()?.port(), b.local_addr()?.port()];
    for (i, d) in roles.dirs.iter().enumerate() {
        files::prepare(d, i, ports, data, archive, map, seed)?;
    }
    drop((a, b));
    let processes = launch(ws, &roles.dirs, frames)?;
    let mut report = trace::check(&roles.dirs, field(&archive.descriptor, "rules")?, frames)
        .unwrap_or_else(|e| checks::failure(&e));
    let mut errors = Vec::new();
    for (role, dir) in ["Host", "Guest"].iter().zip(&roles.dirs) {
        if let Ok(raw) = read_bounded(&dir.join("logs/ra2.log"), 32 << 20) {
            for line in String::from_utf8_lossy(&raw)
                .lines()
                .filter(|s| preview::script_failure(s))
                .take(4)
            {
                errors.push(
                    json!({"role":role,"message":line.chars().take(768).collect::<String>()}),
                );
            }
        }
    }
    if !errors.is_empty() {
        report["ok"] = json!(false);
        report["scriptErrors"] = json!(errors);
    }
    report["processes"] = json!(processes);
    if report["ok"] != true {
        return Ok(report);
    }
    let mut results = vec![];
    for (i, d) in roles.dirs.iter().enumerate() {
        let r: Value = serde_json::from_str(&normalized(&read_bounded(
            &d.join("spawn_result.json"),
            1 << 20,
        )?)?)?;
        let log = read_bounded(&d.join("logs/ra2.log"), 32 << 20)?;
        let text = String::from_utf8_lossy(&log);
        ensure!(
            text.contains("Oreo compiled gameplay loaded")
                && text.contains("Gameplay HUD installed"),
            "compiled rules or HUD not loaded on client {i}"
        );
        ensure!(
            processes[i]["exit"] == 0
                && r["exit_code"] == 0
                && r["mode"] == "direct"
                && r["source_index"] == i
                && r["frames"] == report["last"]
                && r["frames"].as_u64() >= Some(frames as u64),
            "incomplete pair on client {i}: {r}"
        );
        results.push(r);
    }
    report["results"] = json!(results);
    Ok(report)
}

pub(super) fn run(
    ws: &Workspace,
    data: Option<&Path>,
    archive: &Package,
    profile: &Profile,
) -> Result<Value> {
    let root=pair_root().context("enable the dedicated local clients by setting OREO_STUDIO_PAIR_ROOT before starting Studio")?;
    let data = simulation::data_dir(ws, data)?;
    let game = ws.game.as_deref().context("pair requires the engine")?;
    let conf = profile.network.as_ref();
    let fallback = &profile.benchmarks[0];
    let name = conf.map_or(fallback.map.as_str(), |v| &v.map);
    let map = pack::map_bytes(&archive.image, name)?;
    let seed = conf.map_or(fallback.seed, |v| v.seed);
    let frames = conf.map_or(300, |v| v.frames);
    let key = sha256_hex(format!("{}-{}", archive.descriptor["id"], time_id()).as_bytes());
    let runs = folder(&records::root(ws)?, "pairs")?;
    let dest = runs.join(&key);
    fs::create_dir(&dest)?;
    let roles = files::Roles::open(&root, game, &dest)?;
    ws.task.progress("network", 0, 1)?;
    let test = play(ws, &data, archive, &roles, map, seed, frames);
    roles.archive(&dest)?;
    let mut report = test.unwrap_or_else(|e| checks::failure(&e));
    report["run"] = json!(key);
    report["map"] = json!(name);
    report["mapDigest"] = json!(sha256_hex(map));
    report["seed"] = json!(seed);
    report["requested"] = json!(frames);
    report["directory"] = json!(pretty(&dest));
    if report["ok"] == true {
        report["artifacts"] = artifacts(&dest)?;
    }
    put_file(
        &dest,
        Path::new("pair.json"),
        &serde_json::to_vec_pretty(&report)?,
    )?;
    Ok(report)
}
