//! Project-local asset production. Recipes are authoring inputs outside
//! the player image. Only Image::import can install an output, through the
//! normal candidate, journal and undo path. No processes are started here.
use super::*;
use content::Image;
use recipe::{Book, Recipe, ext};

mod cache;
mod formats;
mod recipe;
pub(super) mod sheets;
#[cfg(test)]
mod tests;
mod verify;

/// Keep live metadata scoped to a single workspace service. Independent
/// commit/verification paths deliberately decode again with fresh state.
#[derive(Default)]
pub(super) struct Verified(BTreeMap<String, (String, Value)>);

const FORMATS: &[&str] = &[
    "png", "webp", "dds", "pcx", "shp", "pal", "glb", "vxl", "hva", "wav",
];
const FORMAT_VERSION: &str = "forge-assets-1";
const MAX_RECIPES: usize = 128;
// Leave room for the 128-byte DDS header and mip chain of a 4K RGBA image.
const SINGLE: usize = 96 << 20;
const TOTAL: usize = 256 << 20;

/// Binding and production share the same constrained format readers.
pub(super) fn inspect_binding(file: &str, bytes: &[u8]) -> Result<Value> {
    let format = ext(file);
    let details = formats::inspect(&format, bytes)?;
    if matches!(format.as_str(), "png" | "webp" | "dds") {
        let size: [u32; 2] = serde_json::from_value(details["size"].clone())?;
        ensure!(
            size.iter().all(|n| (1..=4096).contains(n)) && details["visiblePixels"] != 0,
            "HUD image exceeds the 4096 px side limit or is fully transparent"
        );
    }
    Ok(details)
}

pub(super) fn describe() -> Value {
    json!({
        "version":1,"manifest":"Assets/recipes.json","formats":FORMATS,
        "source":"One source path relative to Assets or from a recipe ID. Optional sha256 pins the source bytes. Output is a single declared project filename.",
        "conversions":["copy with identical extension","still PNG, WebP, PCX or DDS to PNG or uncompressed RGBA DDS"],
        "dependencies":"depends, from, mask ID, palette ID and event asset IDs are transitive. Matching VXL/HVA outputs are paired by stem.",
        "metadata":{
            "scale":"positive authoring multiplier up to 1024",
            "anchor":"[x,y] pixels from top left, or model-space [x,y,z]",
            "muzzles":"named points in anchor coordinates; inspect returns scaled offsets",
            "events":"[{name,frame,clip?,muzzle?,asset?}] zero based, clip selects a GLB timeline",
            "teamColor":"none, indexed (16..31), or a recipe ID producing <stem>.mask.png, .webp or .dds",
            "palette":"PAL recipe ID for SHP or VXL",
            "modelSize":"GLB body length in leptons (1..1536)",
            "pictureSize":"in-game [width,height]. Both sides 1..4096 and the same integer scale from decoded pixels",
            "size":"required decoded [width,height] if supplied",
            "frames":"required decoded frame count if supplied",
            "fps":"authoring timebase, 1..300"
        },
        "limits":{"recipes":MAX_RECIPES,"manifestBytes":LIMIT,"singleBytes":SINGLE,"inputBytes":TOTAL,"outputBytes":TOTAL},
        "example":{"version":1,"recipes":[{"id":"badge","plugin":"lab.arc","source":"src/badge.png","output":"badge.dds","meta":{"scale":1,"anchor":[0,0]}}]},
        "workflow":["asset.list","asset.inspect {id}","asset.plan {targets?}","asset.build {base,targets?,fingerprint?}","project.plan / project.verify {base,edits}","project.apply {base,edits,candidate,verify:true}","asset.audit"],
        "recovery":"asset.diagnose {targets?} checks local files independently of the managed image. Restore missing managed files before applying edits.",
        "result":"ok means all recipes passed. current means every output is installed. Skip project.plan for empty edits. Only build populates the cache. Metadata never writes INI or Lua."
    })
}

struct Item {
    output: String,
    bytes: Vec<u8>,
    key: String,
    hash: String,
    input: String,
    details: Value,
    copy: bool,
    hit: bool,
    reused_decode: bool,
    warnings: Vec<&'static str>,
}

struct Scan {
    order: Vec<String>,
    items: BTreeMap<String, Item>,
    report: Value,
}

fn diagnostic(r: &Recipe, severity: &str, message: &str) -> Value {
    json!({"severity":severity,"id":r.id,"source":r.source,"output":r.output,
        "path":format!("Assets/recipes.json#/recipes/{}",r.index),"message":message})
}

fn destination(image: &Image, ws: &Workspace, r: &Recipe) -> Result<Option<String>> {
    let data = image.json(&r.plugin, "data")?;
    let name = &r.output;
    if let Some(old) = image.files.get(name) {
        ensure!(
            content::role_kind(image, name) == "resource"
                && data["files"]
                    .as_array()
                    .is_some_and(|files| files.iter().any(|v| v == name.as_str())),
            "{} is not a declared resource of {}",
            name,
            r.plugin
        );
        Ok(Some(sha256_hex(old)))
    } else {
        ensure!(
            !image
                .files
                .keys()
                .any(|k| k.to_lowercase() == name.to_lowercase()),
            "output conflicts with an existing file {name}"
        );
        ensure!(
            !check_path(&ws.root, Path::new(name), true)?,
            "untracked destination {name}"
        );
        Ok(None)
    }
}

fn disk_output(ws: &Workspace, r: &Recipe, remaining: &mut usize) -> Result<Option<String>> {
    if !check_path(&ws.root, Path::new(&r.output), true)? {
        return Ok(None);
    }
    let data = read_bounded(&ws.root.join(&r.output), (*remaining).min(content::SINGLE))?;
    *remaining -= data.len();
    Ok(Some(sha256_hex(&data)))
}

fn produce(
    root: &Path,
    r: &Recipe,
    prior: &BTreeMap<String, Item>,
    cache: Option<&cache::Cache>,
    verified: &mut Verified,
    budget: &mut usize,
) -> Result<Item> {
    for id in &r.deps {
        ensure!(prior.contains_key(id), "dependency {id} failed");
    }
    let (bytes, src) = if let Some(id) = &r.from {
        (prior[id].bytes.clone(), ext(&prior[id].output))
    } else {
        let path = r.source.as_deref().context("missing source")?;
        let body = recipe::read(root, path, (*budget).min(SINGLE))
            .with_context(|| format!("read Assets/{path}"))?;
        *budget -= body.len();
        (body, ext(path))
    };
    ensure!(!bytes.is_empty(), "empty input");
    let input = sha256_hex(&bytes);
    if let Some(pin) = &r.sha256 {
        ensure!(
            *pin == input,
            "source sha256 differs: expected {pin}, got {input}"
        );
    }
    let deps = r
        .deps
        .iter()
        .map(|id| (id, &prior[id].key, &prior[id].hash))
        .collect::<Vec<_>>();
    let key = sha256_hex(&serde_json::to_vec(&(FORMAT_VERSION, r, &input, deps))?);
    let dst = ext(&r.output);
    let copy = src == dst;
    let cached = match cache {
        Some(cache) => cache.load(&r.id, &key, copy.then_some(input.as_str()))?,
        None => None,
    };
    let known = cached
        .as_ref()
        .and_then(|(hash, _)| verified.recall(&key, hash));
    let reused_decode = known.is_some();
    let (bytes, hash, mut details, hit) = if let Some(details) = known {
        let (hash, payload) = cached.context("missing verified payload")?;
        (if copy { bytes } else { payload }, hash, details, true)
    } else if copy {
        let details = formats::inspect(&dst, &bytes)?;
        (bytes, input.clone(), details, cached.is_some())
    } else {
        ensure!(
            matches!(dst.as_str(), "dds" | "png"),
            "unsupported conversion {src} to {dst}"
        );
        let raster = formats::Raster::read(&src, &bytes)?;
        let (converted, hit) = raster.checked_output(&dst, cached.map(|(_, data)| data))?;
        ensure!(
            converted.len() <= SINGLE,
            "converted file exceeds size limit"
        );
        let info = formats::inspect(&dst, &converted)?;
        ensure!(raster.matches(&info), "conversion changed RGBA pixels");
        let hash = sha256_hex(&converted);
        (converted, hash, info, hit)
    };
    if cache.is_some() && !reused_decode {
        verified.remember(&key, &hash, &details);
    }
    let warnings = verify::check(r, &mut details, prior)?;
    Ok(Item {
        output: r.output.clone(),
        bytes,
        key,
        hash,
        input,
        details,
        copy,
        hit,
        reused_decode,
        warnings,
    })
}

fn scan(
    ws: &Workspace,
    image: Option<&Image>,
    book: &Book,
    targets: &BTreeSet<String>,
    inspect: bool,
    verified: &mut Verified,
) -> Result<Scan> {
    let order = book.order(targets)?;
    let cache = image.map(|_| cache::Cache::open(ws)).transpose()?;
    let mut disk_budget = content::TOTAL;
    let mut items = BTreeMap::new();
    let mut inputs = TOTAL;
    let mut outputs = TOTAL;
    let mut rows = vec![];
    let mut diagnostics = vec![];
    let mut missing = vec![];
    let mut stale = vec![];
    let mut changed = vec![];
    let mut rebuild = vec![];
    let mut reused = vec![];
    for id in &order {
        let r = &book.items[id];
        let installed = match image {
            Some(img) => destination(img, ws, r),
            None => disk_output(ws, r, &mut disk_budget),
        };
        if matches!(&installed, Ok(None)) {
            missing.push(&r.output);
        }
        let check = || -> Result<_> {
            let installed = installed?;
            let item = produce(
                recipe::root(ws),
                r,
                &items,
                cache.as_ref(),
                verified,
                &mut inputs,
            )?;
            outputs = outputs
                .checked_sub(item.bytes.len())
                .context("output budget exceeded")?;
            Ok((installed, item))
        };
        let (installed, item) = match check() {
            Ok(result) => result,
            Err(e) => {
                diagnostics.push(diagnostic(r, "error", &format!("{e:#}")));
                rows.push(json!({"id":id,"output":r.output,"ok":false}));
                continue;
            }
        };
        for message in &item.warnings {
            diagnostics.push(diagnostic(r, "warning", message));
        }
        let status = if installed.as_ref() == Some(&item.hash) {
            "current"
        } else {
            changed.push(&r.output);
            if installed.is_some() {
                stale.push(&r.output);
                "stale"
            } else {
                "missing"
            }
        };
        if item.hit {
            reused.push(id)
        } else {
            rebuild.push(id)
        }
        let mut row = json!({"id":id,"output":r.output,"plugin":r.plugin,"ok":true,"status":status,
            "depends":r.deps,"format":ext(&r.output),"bytes":item.bytes.len(),"sha256":item.hash,"installedSha256":installed,
            "sourceSha256":item.input,"fingerprint":item.key,"cached":item.hit,"reusedDecode":item.reused_decode,
            "operation":if item.copy{"copy"}else{"convert"}});
        if inspect && targets.contains(id) {
            row["recipe"] = json!(r);
            row["details"] = item.details.clone();
        }
        rows.push(row);
        items.insert(id.clone(), item);
    }
    let ok = items.len() == order.len();
    let keys = items
        .iter()
        .map(|(id, v)| (id, &v.key, &v.hash))
        .collect::<Vec<_>>();
    let fingerprint = ok
        .then(|| serde_json::to_vec(&(targets, keys)))
        .transpose()?
        .map(|bytes| sha256_hex(&bytes));
    let report = json!({"declared":true,"ok":ok,"targets":targets,"fingerprint":fingerprint,
        "current":ok&&changed.is_empty(),"missing":missing,"stale":stale,"changed":changed,
        "rebuild":rebuild,"reused":reused,"items":rows,"diagnostics":diagnostics,
        "sourceBytes":TOTAL-inputs,"outputBytes":TOTAL-outputs});
    Ok(Scan {
        order,
        items,
        report,
    })
}

pub(super) fn run(service: &mut Service, op: &str, p: &Value) -> Result<Value> {
    let ws = &service.ws;
    if op == "audit" {
        return gate_with(ws, &Image::read(ws)?, &mut service.verified_assets);
    }
    let image = if op == "build" {
        transaction::snapshot(ws, field(p, "base")?)?
    } else {
        Image::read(ws)?
    };
    let base = image.revision();
    if op == "list" && !recipe::present(recipe::root(ws))? {
        return Ok(
            json!({"base":base,"manifest":"Assets/recipes.json","declared":false,"items":[]}),
        );
    }
    let book = Book::load(recipe::root(ws))?;
    if op == "list" {
        let rows=book.items.values().map(|r|{
            let users=book.items.values().filter(|u|u.deps.contains(&r.id)).map(|u|&u.id).collect::<Vec<_>>();
            json!({"id":r.id,"plugin":r.plugin,"source":r.source,"from":r.from,"output":r.output,"depends":r.deps,
                "usedBy":users,"installedSha256":image.files.get(&r.output).map(|v|sha256_hex(v))})
        }).collect::<Vec<_>>();
        return Ok(
            json!({"base":base,"manifest":"Assets/recipes.json","declared":true,"items":rows}),
        );
    }
    let targets = book.targets(p)?;
    let mut result = scan(
        ws,
        Some(&image),
        &book,
        &targets,
        op == "inspect",
        &mut service.verified_assets,
    )?;
    let reply = &mut result.report;
    reply["base"] = json!(base);
    if op == "inspect" {
        let id = field(p, "id")?;
        reply["id"] = json!(id);
        reply["recipe"] = json!(book.items[id]);
        if let Some(item) = result.items.get(id) {
            reply["details"] = item.details.clone();
        }
    }
    if op == "build" {
        reply["edits"] = json!([]);
        if reply["ok"] == true {
            if p.get("fingerprint").is_some() {
                ensure!(
                    reply["fingerprint"] == field(p, "fingerprint")?,
                    "conflict: asset inputs changed, run asset.plan"
                );
            }
            cache::Cache::open(ws)?.store(ws, &result.items)?;
            if reply["current"] != true {
                reply["edits"] = json!([{"op":"assetBuild","targets":targets,"fingerprint":reply["fingerprint"]}]);
            }
        }
    }
    Ok(result.report)
}

pub(super) fn apply(ws: &Workspace, image: &mut Image, edit: &Value) -> Result<()> {
    object(edit, "op targets fingerprint")?;
    let book = Book::load(recipe::root(ws))?;
    let targets = book.targets(edit)?;
    let mut result = scan(
        ws,
        Some(image),
        &book,
        &targets,
        false,
        &mut Verified::default(),
    )?;
    ensure!(
        result.report["ok"] == true,
        "asset validation failed: {}",
        result.report["diagnostics"]
    );
    ensure!(
        result.report["fingerprint"] == field(edit, "fingerprint")?,
        "conflict: asset inputs or outputs changed, rebuild"
    );
    for id in result.order {
        let r = &book.items[&id];
        let item = result.items.remove(&id).context("missing build result")?;
        let previous = image.files.get(&r.output).map(|v| sha256_hex(v));
        if previous.as_ref() != Some(&item.hash) {
            image
                .import(&r.plugin, &r.output, item.bytes, previous.as_deref())
                .with_context(|| r.site())?;
        }
    }
    Ok(())
}

/// Quality checks use the candidate's managed bytes and the author's source
/// root. An isolated project never needs to copy or publish Assets.
pub(super) fn gate(ws: &Workspace, image: &Image) -> Result<Value> {
    gate_with(ws, image, &mut Verified::default())
}

fn gate_with(ws: &Workspace, image: &Image, verified: &mut Verified) -> Result<Value> {
    let root = recipe::root(ws);
    if !recipe::present(root)? {
        return Ok(json!({"declared":false,"ok":true,"missing":[],"stale":[],"diagnostics":[]}));
    }
    let book = Book::load(root)?;
    let mut report = scan(
        ws,
        Some(image),
        &book,
        &book.targets(&json!({}))?,
        false,
        verified,
    )?
    .report;
    report["ok"] = report["current"].clone();
    Ok(report)
}

/// Read-only recovery when a missing file already prevents Image::read.
/// Check actual bytes in the project, bypassing all build caches.
pub(super) fn diagnose(ws: &Workspace, p: &Value) -> Result<Value> {
    let root = recipe::root(ws);
    if !recipe::present(root)? {
        return Ok(
            json!({"declared":false,"ok":true,"missing":[],"sourceMissing":[],"stale":[],"diagnostics":[]}),
        );
    }
    let book = Book::load(root)?;
    let result = scan(
        ws,
        None,
        &book,
        &book.targets(p)?,
        false,
        &mut Verified::default(),
    )?;
    let mut sources = BTreeSet::new();
    for id in &result.order {
        if let Some(path) = book.items[id].source.as_deref() {
            let mut rel = PathBuf::from("Assets");
            for component in path.split('/') {
                rel.push(component);
                match check_path(root, &rel, true) {
                    Ok(true) => {}
                    Ok(false) => {
                        sources.insert(path);
                        break;
                    }
                    // Preserve the read error as a diagnostic, not as an absence.
                    Err(_) => break,
                }
            }
        }
    }
    let mut report = result.report;
    report["ok"] = report["current"].clone();
    report["sourceMissing"] = json!(sources);
    report["scope"] = json!("Declared disk files only. No plugin validation or cache access.");
    Ok(report)
}

/// Authoring files are deliberately not part of a shipped candidate's
/// revision. Re-check the plan after long suites, just before journalling.
pub(super) fn recheck(ws: &Workspace, image: &Image, edits: &Value) -> Result<()> {
    let mut requests = edits
        .as_array()
        .context("expected edits")?
        .iter()
        .filter(|e| e["op"] == "assetBuild")
        .peekable();
    if requests.peek().is_none() {
        return Ok(());
    }
    let book = Book::load(recipe::root(ws))?;
    let mut seen = BTreeSet::new();
    for edit in requests {
        let expected = field(edit, "fingerprint")?;
        if !seen.insert(expected) {
            continue;
        }
        let targets = book.targets(edit)?;
        let report = scan(
            ws,
            Some(image),
            &book,
            &targets,
            false,
            &mut Verified::default(),
        )?
        .report;
        ensure!(
            report["current"] == true && report["fingerprint"] == expected,
            "conflict: asset source or installed candidate changed, run asset.plan again"
        );
    }
    Ok(())
}
