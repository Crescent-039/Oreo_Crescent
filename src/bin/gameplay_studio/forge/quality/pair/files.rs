//! Reuse the same dedicated roles as tools/lua_sync. The shared lock also
//! excludes the Python runner. Stage all mutable inputs only after checking
//! both roles. Archive generated files; never recursively purge a directory.
use super::*;
use std::fs::OpenOptions;

const MARKER: &str = ".oreo-sync-probe";
const OWNER: &[u8] = b"Oreo Lua sync test v1\n";
const SUPPORT: [&str; 5] = [
    "RenderAssets",
    "RenderFilters",
    "languages",
    "dxcompiler.dll",
    "dxil.dll",
];

pub(super) struct Roles {
    _lock: File,
    pub dirs: [PathBuf; 2],
}

fn exclusive(path: &Path) -> Result<File> {
    if fs::symlink_metadata(path).is_ok() {
        ensure!(plain(path)?.is_file(), "invalid pair lock");
    }
    let f = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)?;
    f.try_lock()
        .context("another test is using the two local clients")?;
    Ok(f)
}

fn keep(key: &str) -> bool {
    key == MARKER || key == "Oreo.exe" || SUPPORT.contains(&key)
}

fn idle(path: &Path) -> Result<()> {
    let mut empty = true;
    for item in fs::read_dir(path)? {
        let item = item?;
        empty = false;
        plain(&item.path())?;
        ensure!(
            item.file_name().to_str().is_some_and(keep),
            "not an idle Oreo test folder: {}",
            pretty(path)
        );
    }
    if empty {
        return Ok(());
    }
    let owner = path.join(MARKER);
    ensure!(
        read_bounded(&owner, 128)? == OWNER,
        "directory is not owned by the local test suite"
    );
    exclusive(&owner)?;
    if path.join("Oreo.exe").try_exists()? {
        // Windows denies an open-for-write on a mapped process image.
        OpenOptions::new()
            .read(true)
            .write(true)
            .open(path.join("Oreo.exe"))
            .context("target client is in use")?;
    }
    Ok(())
}

fn copy(source: &Path, target: &Path, depth: usize, budget: &mut u64) -> Result<()> {
    let meta = plain(source)?;
    ensure!(depth <= 8, "runtime nesting limit");
    if meta.is_dir() {
        if !target.try_exists()? {
            fs::create_dir(target)?;
        }
        ensure!(plain(target)?.is_dir(), "non-directory in pair runtime");
        for file in fs::read_dir(source)? {
            let file = file?;
            copy(
                &file.path(),
                &target.join(file.file_name()),
                depth + 1,
                budget,
            )?;
        }
        return Ok(());
    }
    ensure!(
        meta.is_file() && meta.len() <= 536870912 && meta.len() <= *budget,
        "pair runtime size limit"
    );
    *budget -= meta.len();
    let digest = records::file_hash(source)?;
    if target.try_exists()? {
        if records::file_hash(target)? == digest {
            return Ok(());
        }
    } else {
        ensure!(
            fs::symlink_metadata(target).is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound),
            "invalid pair destination"
        );
    }
    let mut tmp =
        tempfile::NamedTempFile::new_in(target.parent().context("missing pair destination")?)?;
    std::io::copy(&mut File::open(source)?, &mut tmp)?;
    tmp.as_file().sync_all()?;
    ensure!(
        records::file_hash(tmp.path())? == digest,
        "runtime changed during copy"
    );
    tmp.persist(target).map_err(|e| e.error)?;
    Ok(())
}

fn tree(path: &Path, depth: usize) -> Result<BTreeSet<PathBuf>> {
    ensure!(depth <= 8, "pair folder depth exceeded");
    let mut files = BTreeSet::new();
    if plain(path)?.is_dir() {
        for entry in fs::read_dir(path)? {
            let entry = entry?;
            let name = entry.file_name();
            for child in tree(&entry.path(), depth + 1)? {
                // The empty leaf represents the file itself. Joining it
                // adds a trailing separator, which requires a directory on Unix.
                let mut relative = PathBuf::from(&name);
                if !child.as_os_str().is_empty() {
                    relative.push(child);
                }
                files.insert(relative);
            }
            ensure!(files.len() <= 10000, "pair inventory too large");
        }
    } else {
        files.insert(PathBuf::new());
    }
    Ok(files)
}

impl Roles {
    pub(super) fn open(root: &Path, game: &Path, output: &Path) -> Result<Self> {
        ensure!(
            root.is_absolute() && plain(root)?.is_dir(),
            "an existing, dedicated test folder is required"
        );
        let root = root.canonicalize()?;
        let guard = exclusive(&root.join(".oreo-sync-run"))?;
        let dirs = [folder(&root, "Host")?, folder(&root, "Guest")?];
        let src = game.parent().context("missing game folder")?;
        for d in &dirs {
            ensure!(
                !output.starts_with(d) && !game.starts_with(d) && !d.starts_with(src),
                "keep the source game and evidence outside the test installations"
            );
            idle(d)?;
            for name in SUPPORT {
                let source = src.join(name);
                let current = d.join(name);
                if current.try_exists()? {
                    let present = tree(&current, 0)?;
                    ensure!(
                        source.try_exists()? && present.is_subset(&tree(&source, 0)?),
                        "unexpected files under {}, move aside before pair testing",
                        pretty(&current)
                    );
                }
            }
        }
        for d in &dirs {
            if !d.join(MARKER).try_exists()? {
                OpenOptions::new()
                    .create_new(true)
                    .write(true)
                    .open(d.join(MARKER))?
                    .write_all(OWNER)?;
            }
            let mut limit = 2_u64 << 30;
            copy(game, &d.join("Oreo.exe"), 0, &mut limit)?;
            for name in SUPPORT {
                let path = src.join(name);
                if path.try_exists()? {
                    copy(&path, &d.join(name), 0, &mut limit)?;
                }
            }
        }
        Ok(Self { _lock: guard, dirs })
    }

    pub(super) fn archive(&self, evidence: &Path) -> Result<()> {
        let parent = self.dirs[0].parent().context("pair runtime root")?;
        // Move *both* roles out of the reusable directories before exporting.
        // Keep the holding directory on any failure so a full or disconnected
        // evidence volume cannot destroy the original files or block the next run.
        let held = tempfile::Builder::new()
            .prefix(".oreo-evidence-")
            .tempdir_in(parent)?
            .keep();
        collect_evidence(&self.dirs, &held, evidence).with_context(|| {
            format!(
                "pair evidence retained in {} or {}",
                pretty(&held),
                pretty(evidence)
            )
        })
    }
}

fn collect_evidence(dirs: &[PathBuf; 2], held: &Path, evidence: &Path) -> Result<()> {
    for (d, role) in dirs.iter().zip(["Host", "Guest"]) {
        let out = folder(held, role)?;
        for file in fs::read_dir(d)? {
            let file = file?;
            let name = file.file_name();
            if name.to_str().is_some_and(keep) {
                continue;
            }
            let path = file.path();
            plain(&path)?;
            let dst = out.join(name);
            ensure!(!dst.try_exists()?, "archive already contains this file");
            fs::rename(&path, &dst)?;
        }
    }
    for role in ["Host", "Guest"] {
        let src = held.join(role);
        let dst = evidence.join(role);
        ensure!(
            fs::symlink_metadata(&dst).is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound),
            "pair evidence destination already occupied"
        );
        match fs::rename(&src, &dst) {
            Ok(()) => (),
            Err(err) if err.kind() == std::io::ErrorKind::CrossesDevices => {
                copy_evidence(&src, &dst)?;
            }
            Err(err) => return Err(err.into()),
        }
    }
    fs::remove_dir(held)?;
    Ok(())
}

// This path is only for the private holding directory created above. Copy
// first, then verify the entire inventory before retiring any original file.
fn copy_evidence(src: &Path, dst: &Path) -> Result<()> {
    let files = tree(src, 0)?;
    let mut budget = 2_u64 << 30;
    fs::create_dir(dst)?;
    copy(src, dst, 0, &mut budget)?;
    ensure!(
        tree(dst, 0)? == files && tree(src, 0)? == files,
        "pair evidence inventory changed"
    );
    for rel in &files {
        ensure!(
            records::file_hash(&src.join(rel))? == records::file_hash(&dst.join(rel))?,
            "archived pair evidence does not match"
        );
    }
    for rel in files {
        fs::remove_file(src.join(rel))?;
    }
    remove_empty_folders(src, 0)
}

fn remove_empty_folders(dir: &Path, depth: usize) -> Result<()> {
    ensure!(
        depth <= 8 && plain(dir)?.is_dir(),
        "unexpected entry in archived evidence"
    );
    for item in fs::read_dir(dir)? {
        remove_empty_folders(&item?.path(), depth + 1)?;
    }
    fs::remove_dir(dir)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cross_volume_copy_retires_only_verified_evidence() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let source = folder(tmp.path(), "held")?;
        let destination = tmp.path().join("out");
        let logs = folder(&source, "logs")?;
        folder(&source, "empty")?;
        fs::write(logs.join("ra2.log"), b"observations")?;
        fs::write(source.join("spawn.ini"), b"settings")?;
        // Path equality ignores trailing separators. Compare the raw names
        // so Windows also catches the Unix ENOTDIR regression.
        let inventory = tree(&source, 0)?;
        for file in [
            PathBuf::from("spawn.ini"),
            Path::new("logs").join("ra2.log"),
        ] {
            assert!(inventory.iter().any(|p| p.as_os_str() == file.as_os_str()));
        }
        fs::write(&destination, b"occupied")?;
        assert!(copy_evidence(&source, &destination).is_err());
        assert_eq!(fs::read(logs.join("ra2.log"))?, b"observations");
        assert_eq!(fs::read(&destination)?, b"occupied");
        fs::remove_file(&destination)?;
        copy_evidence(&source, &destination)?;
        assert!(!source.try_exists()? && destination.join("empty").is_dir());
        assert_eq!(fs::read(destination.join("logs/ra2.log"))?, b"observations");
        assert_eq!(fs::read(destination.join("spawn.ini"))?, b"settings");
        Ok(())
    }
    #[test]
    fn role_archive_can_live_on_another_volume() -> Result<()> {
        // CI may point this at an empty scratch parent on a second filesystem.
        let src = if let Some(parent) = std::env::var_os("OREO_FORGE_TEST_PAIR_SCRATCH") {
            tempfile::tempdir_in(parent)?
        } else {
            tempfile::tempdir()?
        };
        let dest = tempfile::tempdir()?;
        let roles = Roles {
            _lock: exclusive(&src.path().join(".oreo-sync-run"))?,
            dirs: [folder(src.path(), "Host")?, folder(src.path(), "Guest")?],
        };
        for d in &roles.dirs {
            fs::write(d.join(MARKER), OWNER)?;
            fs::write(d.join("spawn.ini"), b"temporary")?;
            fs::write(folder(d, "logs")?.join("ra2.log"), b"observations")?;
        }
        roles.archive(dest.path())?;
        for (d, role) in roles.dirs.iter().zip(["Host", "Guest"]) {
            idle(d)?;
            let out = dest.path().join(role);
            assert_eq!(fs::read(out.join("spawn.ini"))?, b"temporary");
            assert_eq!(fs::read(out.join("logs/ra2.log"))?, b"observations");
        }
        Ok(())
    }
    #[test]
    fn failed_archive_does_not_leave_a_busy_role() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let dirs = [folder(tmp.path(), "Host")?, folder(tmp.path(), "Guest")?];
        let held = folder(tmp.path(), "held")?;
        let dest = folder(tmp.path(), "out")?;
        for d in &dirs {
            fs::write(d.join(MARKER), OWNER)?;
            fs::write(d.join("spawn.ini"), b"temporary")?;
        }
        fs::write(dest.join("Host"), b"existing")?;
        assert!(collect_evidence(&dirs, &held, &dest).is_err());
        for (d, role) in dirs.iter().zip(["Host", "Guest"]) {
            idle(d)?;
            assert_eq!(fs::read(held.join(role).join("spawn.ini"))?, b"temporary");
        }
        assert_eq!(fs::read(dest.join("Host"))?, b"existing");
        Ok(())
    }
}

pub(super) fn prepare(
    dir: &Path,
    i: usize,
    ports: [u16; 2],
    data: &Path,
    archive: &Package,
    map: &[u8],
    seed: u32,
) -> Result<()> {
    let other = 1 - i;
    let (width, height) = [(1024, 768), (1280, 720)][i];
    let audio = "[Intro]\nPlay=no\n[Audio]\nSoundVolume=0\nVoiceVolume=0\nScoreVolume=0\nMusicVolume=0\nInGameMusic=no\n";
    let settings = format!(
        "[VERA]\nSkipIntro=yes\nFullScreen=no\nGameResolution={width}x{height}\nHighRefreshRateInBattle={}\nVSync={}\n[Video]\nFullScreen=no\nScreenWidth={width}\nScreenHeight={height}\n{audio}",
        ["no", "yes"][i],
        ["yes", "no"][i]
    );
    let spawn = format!(
        "[Settings]\nName=Player{i}\nSide={i}\nColor={}\nPlayerCount=2\nSourceIndex={i}\nSeed={seed}\nGameSpeed=0\nScenario=spawnmap.ini\nSpecialHouseIsAlly=No\nCredits=10000\nAIPlayers=0\nHost={}\nPort={}\nFrameSendRate=3\n[Other1]\nName=Player{other}\nSide={other}\nColor={}\nSourceIndex={other}\nIp=127.0.0.1\nPort={}\n[SpawnLocations]\nMulti1={i}\nMulti2={other}\n{audio}",
        5 - i,
        ["True", "False"][i],
        ports[i],
        4 + i,
        ports[other]
    );
    let config = format!(
        "[paths]\nra2_dir = {}\nsettings_dir = \".\"\n[graphics]\nvxl_breakup = {}\nts_voxel_lighting = {}\n",
        serde_json::to_string(&pretty(data).replace('\\', "/"))?,
        i == 0,
        i == 1
    );
    for (name, body) in [
        ("spawn.ini", &spawn),
        ("config.toml", &config),
        ("VERA.INI", &settings),
        ("RA2MD.ini", &settings),
    ] {
        put_file(dir, Path::new(name), body.as_bytes())?;
    }
    put_file(dir, Path::new("spawnmap.ini"), map)?;
    let dest = folder(dir, "Mods")?.join("SyncProbe");
    pack::materialize(archive, &dest)?;
    Ok(())
}
