//! Bind a check to the top-level installation used by the game as well as
//! the compiled mod. Never copy retail assets or their filenames to a build.
//! Memory usage is constant per file. Do not cache by mtime or size.
use super::*;

fn relevant(name: &str) -> bool {
    if matches!(
        name,
        "spawn.ini" | "spawnmap.ini" | "ra2.ini" | "ra2md.ini" | "vera.ini" | "ddraw.ini"
    ) {
        return false;
    }
    matches!(
        name.rsplit_once('.').map(|(_, ext)| ext),
        Some(
            "mix"
                | "mmx"
                | "yro"
                | "csf"
                | "ini"
                | "shp"
                | "vxl"
                | "hva"
                | "pal"
                | "vpl"
                | "dds"
                | "glb"
                | "png"
                | "webp"
                | "pcx"
                | "tem"
                | "sno"
                | "des"
                | "urb"
                | "ubn"
                | "lun"
                | "wav"
                | "bag"
                | "idx"
        )
    )
}

pub(super) fn digest(path: &Path) -> Result<Value> {
    let mut hashes = BTreeMap::new();
    let mut bytes = 0u64;
    let mut buffer = vec![0; 256 << 10];
    for entry in fs::read_dir(path)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
        if !relevant(&name) || entry.file_type()?.is_dir() {
            continue;
        }
        let file = entry.path();
        let info = plain(&file)?;
        ensure!(
            info.is_file() && hashes.len() < 65536,
            "invalid data file inventory"
        );
        let mut input = File::open(&file)?;
        let mut consumed = 0u64;
        let mut sha = Sha256::new();
        loop {
            let n = input.read(&mut buffer)?;
            if n == 0 {
                break;
            }
            sha.update(&buffer[..n]);
            consumed += n as u64;
            ensure!(
                consumed <= info.len(),
                "game data changed during verification"
            );
        }
        ensure!(
            consumed == info.len() && input.metadata()?.len() == consumed,
            "game data changed during verification"
        );
        bytes = bytes.checked_add(consumed).context("installation size")?;
        ensure!(
            hashes.insert(name, digest_hex(sha.finalize())).is_none(),
            "ambiguous game data filename"
        );
    }
    Ok(
        json!({"scope":"installation-root-files-v1","files":hashes.len(),"bytes":bytes,
        "sha256":sha256_hex(&serde_json::to_vec(&hashes)?)}),
    )
}

#[test]
fn detects_retail_overrides_of_the_same_size_ignores_spawn_state() -> Result<()> {
    let d = tempfile::tempdir()?;
    let dir = d.path();
    fs::write(dir.join("ExpandMD95.MIX"), b"ABC")?;
    let initial = digest(dir)?;
    assert_eq!(initial["files"], 1);
    fs::write(dir.join("spawn.INI"), b"temp")?;
    assert_eq!(digest(dir)?, initial);
    fs::write(dir.join("ExpandMD95.MIX"), b"ABD")?;
    let changed = digest(dir)?;
    assert_ne!(changed, initial);
    fs::write(dir.join("RULESMD.ini"), b"override")?;
    let rules = digest(dir)?;
    assert_ne!(rules, changed);
    let webp = dir.join("BOOM.WeBP");
    fs::write(&webp, b"frame1")?;
    let first = digest(dir)?;
    assert_ne!(first, rules);
    fs::write(webp, b"frame2")?;
    assert_ne!(digest(dir)?, first);
    Ok(())
}
