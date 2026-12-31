//! Deterministic, addressable mod packages. A build contains no editable
//! project, path to a local machine, build time, tests, log or dependency DLL.
//! Unique content is compressed once. Cache keys are checked against the
//! original plain bytes, even if the cache was supplied by another process.
use super::*;
use content::{Image, SINGLE, TOTAL, digest, published, safe};
use flate2::{Compression, Decompress, FlushDecompress, Status, write::ZlibEncoder};
use serde::Serialize;
use std::{io::Seek, sync::Arc};
use transaction::{folder, home, lock};
use vera20k_core::sim::gameplay_sdk::{
    Project,
    compiled::{self as runtime, GAME, HUD},
};
use vera20k_core::util::mod_package::identity;

mod book;
const MAGIC: &[u8; 8] = b"OREOPAK\x01";
const INDEX: usize = 2 << 20;
const EXTRA: usize = 10 << 20;
type Bytes = Arc<[u8]>;
const MAX: usize = TOTAL + INDEX + EXTRA;

#[derive(Default)]
pub(super) struct Cache {
    sources: String,
    game: Bytes,
    hud: Bytes,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Blob {
    key: String,
    plain: u32,
    stored: u32,
    offset: u64,
    zlib: bool,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Item {
    name: String,
    blob: String,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Catalog {
    version: u32,
    files: Vec<Item>,
    chunks: Vec<Blob>,
}
pub(crate) struct Build {
    pub(in super::super) image: Image,
    pub(in super::super) names: Vec<String>,
    pub(super) descriptor: Value,
    // Set only by the installed player's restricted entry point.
    pub(super) player_home: Option<PathBuf>,
    book: Option<book::Book>,
}

impl Build {
    pub(super) fn verify_unchanged(&self, path: &Path) -> Result<()> {
        let bound = if self.book.is_some() {
            book::MAX_BOOK
        } else {
            MAX
        };
        open_bounded(path, Some(field(&self.descriptor, "id")?), bound)
            .context("conflict: the campaign file changed, reopen it before playing")?;
        Ok(())
    }
}

impl Workspace {
    pub(crate) fn campaign(path: &Path, game: &Path) -> Result<Self> {
        ensure!(
            path.extension()
                .is_some_and(|s| s.eq_ignore_ascii_case("oreopak"))
                && plain(path)?.is_file(),
            "请选择本地战役 .oreopak 文件"
        );
        let root = path.canonicalize()?;
        let game = game.canonicalize()?;
        ensure!(plain(&game)?.is_file(), "请把 Oreo.exe 放在工坊旁边");
        // The workbench stores content-addressed builds. Preserve that check
        // at the new process boundary, even if the file changed on launch.
        let expected = root
            .file_stem()
            .and_then(|s| s.to_str())
            .filter(|s| valid_id(s).is_ok());
        let package = book::open(&root, expected)?;
        ensure!(
            package.descriptor["campaign"].is_object(),
            "此包未定义战役流程"
        );
        Ok(Self {
            root,
            name: "Campaign".into(),
            game: Some(game),
            report_root: None,
            asset_source: None,
            child: None,
            trial: None,
            task: Default::default(),
            package: Some(package),
        })
    }
}
pub(super) fn valid_id(id: &str) -> Result<()> {
    ensure!(
        id.len() == 64
            && id
                .bytes()
                .all(|c| c.is_ascii_digit() || matches!(c, b'a'..=b'f')),
        "expected lower-case SHA-256 ID"
    );
    Ok(())
}
fn allowed(path: &str) -> Result<()> {
    safe(path)?;
    if path == GAME
        || path == HUD
        || path == "flow.json"
        || path.eq_ignore_ascii_case(oreo_fx::MANIFEST)
    {
        return Ok(());
    }
    let ext = path
        .rsplit_once('.')
        .context("missing extension")?
        .1
        .to_ascii_lowercase();
    let mut parts = path.split('/');
    let root = parts.next().unwrap();
    if parts.next().is_some() {
        ensure!(
            root == "Maps" && matches!(ext.as_str(), "mpr" | "map" | "yrm"),
            "only maps may be nested"
        );
    } else {
        ensure!(
            matches!(
                ext.as_str(),
                "shp"
                    | "pal"
                    | "hva"
                    | "vxl"
                    | "mix"
                    | "glb"
                    | "png"
                    | "dds"
                    | "webp"
                    | "wav"
                    | "ogg"
                    | "opus"
                    | "ini"
                    | "pcx"
                    | "csf"
                    | "tmp"
                    | "wsa"
                    | "vqa"
                    | "ts"
                    | "map"
                    | "mpr"
                    | "yrm"
                    | "wgsl"
            ),
            "unsupported package file {path}"
        );
    }
    Ok(())
}
#[cfg(test)]
#[test]
fn battle_fx_package_paths_are_specific() {
    assert!(allowed(oreo_fx::MANIFEST).is_ok());
    assert!(allowed("wind.fx.wgsl").is_ok());
    assert!(allowed("unknown.json").is_err());
    assert!(allowed("Maps/BattleFX.json").is_err());
    let mut image = Image::default();
    let before = match_inputs(&image);
    let art = presentation_inputs(&image);
    for path in [oreo_fx::MANIFEST, "wind.fx.wgsl"] {
        image.put(path.into(), b"demo".to_vec().into()).unwrap();
        assert_eq!(before, match_inputs(&image));
    }
    assert_ne!(art, presentation_inputs(&image));
    image.put("rulesmd.ini".into(), b"[General]".to_vec().into()).unwrap();
    assert_ne!(before, match_inputs(&image));
}
fn inflate(encoded: &[u8], size: usize) -> Result<Vec<u8>> {
    ensure!((1..=SINGLE).contains(&size), "unpacked size");
    let mut out = vec![0; size + 1];
    let mut z = Decompress::new(true);
    let status = z.decompress(encoded, &mut out, FlushDecompress::Finish)?;
    ensure!(
        status == Status::StreamEnd
            && z.total_in() == encoded.len() as u64
            && z.total_out() == size as u64,
        "bad compressed block"
    );
    out.pop();
    Ok(out)
}
fn encode(raw: &[u8]) -> Result<Vec<u8>> {
    let mut z = ZlibEncoder::new(Vec::new(), Compression::fast());
    z.write_all(raw)?;
    let bytes = z.finish()?;
    Ok(if bytes.len() < raw.len() {
        bytes
    } else {
        raw.to_vec()
    })
}
fn plain_bytes(encoded: Vec<u8>, len: usize, zlib: bool) -> Result<Vec<u8>> {
    ensure!(
        len > 0
            && len <= SINGLE
            && !encoded.is_empty()
            && encoded.len() <= len
            && zlib == (encoded.len() < len),
        "bad block size"
    );
    if zlib {
        inflate(&encoded, len)
    } else {
        Ok(encoded)
    }
}
fn cache_chunk(root: &Path, key: &str, raw: &[u8]) -> Result<(PathBuf, usize, bool)> {
    valid_id(key)?;
    let p = root.join(format!("{key}.z1"));
    if fs::symlink_metadata(&p).is_ok() {
        ensure!(plain(&p)?.is_file(), "invalid cache entry");
        if let Ok(entry) = read_bounded(&p, raw.len()) {
            let len = entry.len();
            if plain_bytes(entry, raw.len(), len < raw.len()).is_ok_and(|v| v == raw) {
                return Ok((p, len, true));
            }
        }
    }
    let data = encode(raw)?;
    replace_file(&p, &data)?;
    Ok((p, data.len(), false))
}
pub(super) fn hash_file(file: &mut File) -> Result<String> {
    hash_bounded(file, MAX)
}
fn hash_bounded(file: &mut File, limit: usize) -> Result<String> {
    file.rewind()?;
    let mut sha = Sha256::new();
    let mut temp = vec![0; 65536];
    let mut n = 0usize;
    loop {
        let count = file.read(&mut temp)?;
        if count == 0 {
            break;
        }
        n += count;
        ensure!(n <= limit, "package exceeds limit");
        sha.update(&temp[..count]);
    }
    file.rewind()?;
    Ok(digest_hex(sha.finalize()))
}
fn open_file(path: &Path, expected: Option<&str>) -> Result<(String, File)> {
    open_bounded(path, expected, MAX)
}
fn open_bounded(path: &Path, expected: Option<&str>, limit: usize) -> Result<(String, File)> {
    let metadata = plain(path)?;
    ensure!(
        metadata.is_file() && metadata.len() <= limit as u64,
        "package size"
    );
    let mut f = File::open(path)?;
    let id = hash_bounded(&mut f, limit)?;
    if let Some(key) = expected {
        ensure!(id == key, "package checksum mismatch")
    }
    Ok((id, f))
}

fn local(key: &str) -> bool {
    key.eq_ignore_ascii_case(HUD)
        || key.eq_ignore_ascii_case("desktop.ini")
        || (!key.contains('/') && identity::uncompared(key))
}
fn file_key(path: &str) -> String {
    path.split('/')
        .map(identity::name_key)
        .collect::<Vec<_>>()
        .join("/")
}
fn match_inputs(image: &Image) -> String {
    let mut items: Vec<_> = image
        .files
        .iter()
        .filter(|(name, _)| !local(name))
        .map(|(path, data)| {
            let mut sha = Sha256::new();
            sha.update(data);
            (file_key(path), sha.finalize())
        })
        .collect();
    items.sort_unstable();
    digest_hex(identity::digest_ordered(items.iter().map(|(k, d)| (k.as_str(), d))).0)
}
fn presentation_inputs(image: &Image) -> String {
    image.capture(|name| {
        name == HUD
            || identity::only_shown(&file_key(name))
            || name.eq_ignore_ascii_case(identity::LAYOUT)
            || vera20k_core::util::mod_package::is_mod_strings_file(name)
    })
}
pub(super) fn decode(path: &Path, expected: Option<&str>) -> Result<Build> {
    let (id, mut file) = open_file(path, expected)?;
    let total = file.metadata()?.len();
    let mut magic = [0; 8];
    file.read_exact(&mut magic)?;
    ensure!(magic == *MAGIC, "unknown package version");
    let mut n = [0; 4];
    file.read_exact(&mut n)?;
    let size = u32::from_le_bytes(n) as usize;
    ensure!(size > 0 && size <= INDEX, "invalid catalog size");
    let mut sha = [0; 32];
    file.read_exact(&mut sha)?;
    let mut header = vec![0; size];
    file.read_exact(&mut header)?;
    ensure!(
        digest_hex(sha) == sha256_hex(&header),
        "catalog checksum mismatch"
    );
    let catalog: Catalog = serde_json::from_slice(&header)?;
    ensure!(
        catalog.version == 1
            && catalog.files.len() <= 2050
            && catalog.chunks.len() <= catalog.files.len(),
        "invalid catalog"
    );
    let mut logical = 0usize;
    let mut physical = 0u64;
    let mut chunks: BTreeMap<String, Bytes> = BTreeMap::new();
    for block in &catalog.chunks {
        valid_id(&block.key)?;
        let n = block.plain as usize;
        ensure!(
            n > 0
                && n <= SINGLE
                && block.stored > 0
                && block.stored <= block.plain
                && block.offset == physical,
            "invalid block bounds"
        );
        logical += n;
        ensure!(logical <= TOTAL + EXTRA, "too many unpacked bytes");
        physical += u64::from(block.stored);
        let mut bytes = vec![0; block.stored as usize];
        file.read_exact(&mut bytes)?;
        let raw = plain_bytes(bytes, n, block.zlib)?;
        ensure!(
            sha256_hex(&raw) == block.key && chunks.insert(block.key.clone(), raw.into()).is_none(),
            "invalid or duplicate block"
        );
    }
    ensure!(file.stream_position()? == total, "trailing package data");
    let mut names = BTreeSet::new();
    let mut referenced = BTreeSet::new();
    let mut image = Image::default();
    let mut files = serde_json::Map::new();
    let mut expanded = 0usize;
    for link in &catalog.files {
        let path = &link.name;
        allowed(path)?;
        ensure!(names.insert(path.to_uppercase()), "ambiguous name {path}");
        let data = chunks.get(&link.blob).context("unknown chunk")?;
        expanded += data.len();
        ensure!(expanded <= TOTAL + EXTRA, "expanded files exceed limit");
        referenced.insert(&link.blob);
        files.insert(path.clone(), json!({"sha256":link.blob,"bytes":data.len()}));
        image.files.insert(path.clone(), data.clone());
    }
    ensure!(referenced.len() == chunks.len(), "unreferenced payload");
    let game = runtime::decode_game(image.files.get(GAME).context("no gameplay")?)
        .map_err(anyhow::Error::msg)?;
    runtime::decode_hud(
        image.files.get(HUD).context("no presentation")?,
        &game.plugins,
    )
    .map_err(anyhow::Error::msg)?;
    let names: Vec<_> = game
        .plugins
        .iter()
        .map(|(name, version)| format!("{name}@{version}"))
        .collect();
    let mut descriptor = json!({"id":id,"format":1,"bytes":total,"expanded":expanded,"uniqueBytes":logical,
        "chunks":chunks.len(),"fileCount":files.len(),"files":files,"loadOrder":names,
        "matchInputs":match_inputs(&image),"matchScope":"compiled mod file list only, excluding separately resolved includes and the engine and map handshake","rules":sha256_hex(&game.bytes),
        "presentation":presentation_inputs(&image),"hud":sha256_hex(&image.files[HUD]),"verified":true});
    if image.files.contains_key("flow.json") {
        descriptor["campaign"] = flow::validate_package(&image)?;
    }
    if let Some(receipt) = super::fx::check(&image)? {
        descriptor["fx"] = receipt;
    }
    Ok(Build {
        image,
        names,
        descriptor,
        player_home: None,
        book: None,
    })
}

fn packages(ws: &Workspace) -> Result<PathBuf> {
    folder(&home(ws)?, "packages")
}
pub(super) fn path(ws: &Workspace, id: &str) -> Result<PathBuf> {
    valid_id(id)?;
    Ok(packages(ws)?.join(format!("{id}.oreopak")))
}

fn source_key(source: &Image) -> String {
    digest([
        runtime::compiler_id(false),
        runtime::compiler_id(true),
        source.capture(published),
    ])
}

fn compile(source: &Image, root: &Path) -> Result<runtime::Records> {
    let project = Project::read(root).map_err(anyhow::Error::msg)?;
    let legacy = source.files.get("rules.lua").map(AsRef::as_ref);
    match flow::owner(source)? {
        Some(plugin) => runtime::compile_campaign(&project, legacy, &plugin),
        None => runtime::compile(&project, legacy),
    }
    .map_err(anyhow::Error::msg)
}

/// Compare the exact rules record without rebuilding a package. A cold read
/// needs only the SDK plugin files from this snapshot, never the loose assets.
pub(super) fn same_gameplay(s: &Service, source: &Image, archive: &Image) -> Result<bool> {
    let game = archive.files.get(GAME).context("no gameplay")?;
    if s.packages.sources == source_key(source) {
        return Ok(s.packages.game == *game);
    }
    let tmp = s.ws.validation_dir(&std::env::temp_dir())?;
    for (key, bytes) in &source.files {
        if key.starts_with("Plugins/") && published(key) {
            put_file(tmp.path(), Path::new(key), bytes)?;
        }
    }
    Ok(compile(source, tmp.path())?.game.as_slice() == game.as_ref())
}

fn build(s: &mut Service, p: &Value) -> Result<Value> {
    let ws = &s.ws;
    let _lock = lock(ws)?;
    let source = Image::read(ws)?;
    flow::validate(&source)?;
    super::fx::check(&source)?;
    let base = source.revision();
    ensure!(field(p, "base")? == base, "conflict: project changed");
    let hit_key = source_key(&source);
    let reuse = s.packages.sources == hit_key;
    if !reuse {
        let tmp = ws.validation_dir(&std::env::temp_dir())?;
        let root = tmp.path().join("Input");
        for (key, b) in source.files.iter().filter(|(k, _)| published(k)) {
            put_file(&root, Path::new(key), b)?;
        }
        validate_directory(&root).map_err(anyhow::Error::msg)?;
        let compiled = compile(&source, &root)?;
        s.packages = Cache {
            sources: hit_key,
            game: compiled.game.into(),
            hud: compiled.hud.into(),
        };
    }
    let mut runtime = Image::default();
    runtime.files.insert(GAME.into(), s.packages.game.clone());
    runtime.files.insert(HUD.into(), s.packages.hud.clone());
    for (file, data) in &source.files {
        if !published(file) || file.starts_with("Plugins/") || file == "rules.lua" {
            continue;
        }
        allowed(file)?;
        ensure!(!data.is_empty(), "empty runtime file: {file}");
        ensure!(
            runtime.files.insert(file.clone(), data.clone()).is_none(),
            "reserved name: {file}"
        );
    }
    let mut catalog = Catalog {
        version: 1,
        files: Vec::new(),
        chunks: Vec::new(),
    };
    let mut by_digest = BTreeMap::new();

    for (name, bytes) in &runtime.files {
        let hash = sha256_hex(bytes);
        by_digest.insert(hash.clone(), bytes.clone());

        catalog.files.push(Item {
            name: name.clone(),
            blob: hash,
        });
    }
    let mut reused = 0usize;
    let mut offset = 0u64;
    let mut paths = Vec::new();
    let cache = folder(&home(ws)?, "chunks")?;
    for (key, raw) in &by_digest {
        let (file, stored, hit) = cache_chunk(&cache, key, raw)?;
        reused += usize::from(hit);
        paths.push(file);
        catalog.chunks.push(Blob {
            key: key.clone(),
            plain: raw.len() as u32,
            stored: stored as u32,
            offset,
            zlib: stored < raw.len(),
        });
        offset += stored as u64;
    }
    let table = serde_json::to_vec(&catalog)?;
    ensure!(table.len() <= INDEX, "too many files");
    let mut sha = Sha256::new();
    sha.update(&table);
    let parent = packages(ws)?;
    let mut tmp = tempfile::NamedTempFile::new_in(&parent)?;
    tmp.write_all(MAGIC)?;
    tmp.write_all(&(table.len() as u32).to_le_bytes())?;
    tmp.write_all(&sha.finalize())?;
    tmp.write_all(&table)?;
    for (chunk, name) in catalog.chunks.iter().zip(paths) {
        let bytes = read_bounded(&name, chunk.stored as usize)?;
        ensure!(bytes.len() == chunk.stored as usize, "cache entry changed");
        tmp.write_all(&bytes)?;
    }
    tmp.as_file().sync_all()?;
    let id = hash_file(tmp.as_file_mut())?;
    let dest = path(ws, &id)?;
    let built = decode(tmp.path(), Some(&id))?;
    ensure!(
        built.image.files == runtime.files,
        "failed to round-trip build"
    );
    ensure!(
        Image::read(ws)?.revision() == base,
        "conflict: project changed during build"
    );
    if dest.try_exists()? {
        open_file(&dest, Some(&id))?;
    } else {
        tmp.persist_noclobber(&dest).map_err(|e| e.error)?;
    }
    let mut report = built.descriptor;
    report["path"] = json!(pretty(&dest));
    report["revision"] = json!(base);
    report["cache"] = json!({"exactInput":reuse,"reused":reused,"encoded":catalog.chunks.len()-reused,
        "deduplicated":catalog.files.len()-catalog.chunks.len()});
    report["excludes"] = json!([
        "Scenarios",
        "Acceptance",
        "Assets",
        "Quality.json",
        "editor metadata",
        "loose gameplay source files"
    ]);
    Ok(report)
}
pub(super) fn materialize(build: &Build, to: &Path) -> Result<()> {
    let parent = to.parent().context("missing install parent")?;
    ensure!(plain(parent)?.is_dir(), "missing or linked install parent");
    ensure!(
        fs::symlink_metadata(to).is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound),
        "destination already exists"
    );
    let tmp = tempfile::Builder::new()
        .prefix(".oreo-pack-")
        .tempdir_in(parent)?;
    let source = tmp.path().join("Runtime");
    build.image.stage(&source)?;
    for (name, data) in &build.image.files {
        check_path(&source, Path::new(name), false)?;
        ensure!(
            read_bounded(&source.join(name), SINGLE)? == data.as_ref(),
            "unpack mismatch: {name}"
        );
    }
    runtime::read_game(&source).map_err(anyhow::Error::msg)?;
    runtime::read_hud(&source).map_err(anyhow::Error::msg)?;
    ensure!(
        fs::symlink_metadata(to).is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound),
        "destination exists"
    );
    fs::rename(source, to)?;
    Ok(())
}

pub(crate) fn unpack(file: &Path, dest: &Path) -> Result<Value> {
    let build = decode(file, None)?;
    let name = dest
        .file_name()
        .and_then(|s| s.to_str())
        .context("destination must name a new mod folder")?;
    content::name(name)?;
    let parent = dest.parent().context("missing destination parent")?;
    let parent = if parent.as_os_str().is_empty() {
        std::env::current_dir()?
    } else {
        parent.canonicalize()?
    };
    let target = parent.join(name);
    materialize(&build, &target)?;
    Ok(
        json!({"ok":true,"id":build.descriptor["id"],"files":build.image.files.len(),"path":pretty(&target)}),
    )
}

// Listing inventories the local files only. Do not attribute integrity or a
// playable build to an ID until verify, inputs, or play has opened the file.
fn list(ws: &Workspace, p: &Value) -> Result<Value> {
    let limit = number(p, "limit", 1, 256, 40)? as usize;
    let mut items = Vec::new();
    let root = packages(ws)?;
    for entry in fs::read_dir(&root)?.take(8193) {
        let entry = entry?;
        let Some(file) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        let Some(id) = file.strip_suffix(".oreopak") else {
            continue;
        };
        if valid_id(id).is_err() {
            continue;
        }
        let meta = plain(&entry.path())?;
        if !meta.is_file() {
            continue;
        }
        let time = meta
            .modified()?
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64;
        items.push((time, file, meta.len()));
    }
    ensure!(items.len() <= 8192, "too many packages");
    items.sort_by(|a, b| b.cmp(a));
    let total = items.len();
    let rows = items
        .into_iter()
        .take(limit)
        .map(|(time, name, bytes)| {
            json!({
        "id":&name[..64],"bytes":bytes,"time":time,"path":pretty(&root.join(name.clone()))})
        })
        .collect::<Vec<_>>();
    Ok(json!({"packages":rows,"total":total,"verified":false,"directory":pretty(&root)}))
}

pub(in super::super) fn map_bytes<'a>(image: &'a Image, map: &str) -> Result<&'a [u8]> {
    if map == "sample/breakwater.map" {
        return Ok(preview::SAMPLE);
    }
    let rel = map
        .strip_prefix("project/")
        .context("expected an included project map or sample")?;
    Ok(image
        .files
        .get(&format!("Maps/{rel}"))
        .context("map is not in this package")?
        .as_ref())
}

pub(super) fn run(s: &mut Service, mode: &str, p: &Value) -> Result<Value> {
    if mode == "list" {
        return list(&s.ws, p);
    }
    if mode == "build" {
        return build(s, p);
    }
    let id = field(p, "id")?;
    let archive = decode(&path(&s.ws, id)?, Some(id))?;
    match mode {
        "inputs" => acceptance::published_inputs(&mut s.ws, &archive.image, &archive.names, p),
        "play" => {
            let default;
            let map = if p.get("map").is_some() {
                field(p, "map")?
            } else {
                default = archive
                    .image
                    .files
                    .keys()
                    .find_map(|name| {
                        let rel = name.strip_prefix("Maps/")?;
                        let ext = rel.rsplit_once('.')?.1;
                        matches!(ext.to_ascii_lowercase().as_str(), "map" | "mpr" | "yrm")
                            .then(|| format!("project/{rel}"))
                    })
                    .unwrap_or_else(|| "sample/breakwater.map".into());
                &default
            };
            let frames = number(p, "frames", 1, 3600, 180)? as u32;
            let bytes = map_bytes(&archive.image, map)?;
            let player = p
                .get("player")
                .map(|v| serde_json::from_value(v.clone()))
                .transpose()?;
            // Only a local, one-shot operator may request a sequence. Never
            // promote background jobs or a listening service to a recorder.
            if !s.persistent
                && s.ws.report_root.is_none()
                && std::env::args_os().any(|a| a == "--rpc")
                && let Ok(flag) = std::env::var("OREO_STUDIO_REEL")
            {
                return s
                    .ws
                    .record_package(id, &archive, map, frames, player.as_ref(), &flag);
            }
            let mut result = s.ws.play_compiled(
                map,
                frames,
                bytes,
                &archive.image,
                None,
                player.as_ref(),
                archive.names,
            )?;
            if player.is_some() && result["inputsPassed"] != true {
                result["ok"] = json!(false);
            }
            result["id"] = json!(id);
            Ok(result)
        }
        "diff" => {
            let other = field(p, "other")?;
            let b = decode(&path(&s.ws, other)?, Some(other))?;
            let changed = archive.image.diffs(&b.image);
            Ok(
                json!({"changed":changed,"from":id,"to":other,"sameRules":archive.descriptor["rules"]==b.descriptor["rules"],
             "sameMatchInputs":archive.descriptor["matchInputs"]==b.descriptor["matchInputs"],"samePresentation":archive.descriptor["presentation"]==b.descriptor["presentation"]}),
            )
        }
        "extract" => {
            let _lock = lock(&s.ws)?;
            let project = home(&s.ws)?;
            let root = folder(&folder(&project, "Runtime")?, id)?;
            let mods = folder(&root, "Mods")?;
            let target = mods.join(project.file_name().context("missing project key")?);
            materialize(&archive, &target)?;
            Ok(json!({"ok":true,"id":id,"path":pretty(&target),"files":archive.image.files.len()}))
        }
        _ => Ok(archive.descriptor),
    }
}
