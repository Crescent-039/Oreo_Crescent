//! Repair journals are metadata, never mod payloads. The key deduplicates a
//! lost create reply. The version serializes decisions from multiple clients.
use super::*;

pub(super) fn root(dir: &Path) -> Result<PathBuf> {
    transaction::folder(dir, "repairs")
}
pub(super) fn lock(root: &Path, id: &str) -> Result<File> {
    ensure!(hex(id, 32), "invalid repair ID");
    storage::lock(root, id)
}

pub(super) fn read(root: &Path, project: &str, id: &str) -> Result<Repair> {
    ensure!(hex(id, 32), "invalid repair ID");
    let path = root.join(format!("{id}.json"));
    ensure!(plain(&path)?.is_file(), "missing repair");
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Board {
        sha256: String,
        data: Repair,
    }
    let Board { sha256, data: t } = serde_json::from_slice(&read_bounded(&path, MAX_GOAL_BYTES)?)?;
    ensure!(
        sha256 == fingerprint(&t)?
            && t.id == id
            && t.project == project
            && t.version > 0
            && t.index <= t.options.len()
            && t.options.len() <= t.limit
            && t.limit <= 8
            && t.runs.len() <= 20
            && !t.scope.is_empty()
            && hex(&t.base, 64)
            && hex(&t.acceptance, 64),
        "invalid repair journal"
    );
    Ok(t)
}

pub(super) fn save(root: &Path, t: &mut Repair) -> Result<()> {
    t.version = t
        .version
        .checked_add(1)
        .context("repair version overflow")?;
    t.updated = now();
    let bytes = serde_json::to_vec(&json!({"sha256":fingerprint(t)?,"data":&*t}))?;
    ensure!(bytes.len() <= MAX_GOAL_BYTES, "repair journal too large");
    let mut temp = tempfile::NamedTempFile::new_in(root)?;
    temp.write_all(&bytes)?;
    temp.as_file().sync_all()?;
    temp.persist(root.join(format!("{}.json", t.id)))?;
    Ok(())
}

fn contract_list(v: &Value, max: usize, chars: usize) -> Result<Vec<String>> {
    let rows = v.as_array().context("expected a list")?;
    ensure!((1..=max).contains(&rows.len()), "expected 1..{max} items");
    let values = rows
        .iter()
        .map(|v| text(v, chars))
        .collect::<Result<Vec<_>>>()?;
    ensure!(
        values.iter().collect::<BTreeSet<_>>().len() == values.len(),
        "duplicate item"
    );
    Ok(values)
}
pub(super) fn scope(img: &Image, v: &Value) -> Result<BTreeSet<String>> {
    let mut out = BTreeSet::new();
    for path in contract_list(v, 24, 384)? {
        content::safe(&path)?;
        ensure!(
            img.files.contains_key(&path)
                && !matches!(
                    content::role_kind(img, &path),
                    "acceptance" | "editor" | "test"
                )
                && !path.to_ascii_lowercase().ends_with("/plugin.toml"),
            "protected or absent repair path: {path}"
        );
        out.insert(path);
    }
    Ok(out)
}

pub(super) fn runtime(s: &Service, img: &Image) -> Result<String> {
    let mut methods = verify::steps(img, img.files.contains_key(quality::POLICY))?;
    methods.push("pack.play".into());
    verify::runtime_for(s, &methods)
}

pub(super) fn create(s: &Service, dir: &Path, root: &Path, p: &Value) -> Result<Value> {
    let actor = storage::authenticate(dir, p)?;
    let owner = field(p, "agent")?;
    let reviewer = field(p, "reviewer")?;
    ensure!(
        reviewer != owner && storage::identity(dir, reviewer)? != actor,
        "repair reviewer must be independent"
    );
    let key = text(&p["key"], 112)?;
    let id = fingerprint(&("repair/v1", owner, &key))?[..32].to_string();
    let _guard = lock(root, &id)?;
    let mut raw = p.clone();
    raw.as_object_mut().unwrap().remove("secret");
    let request = fingerprint(&raw)?;
    if root.join(format!("{id}.json")).try_exists()? {
        let t = read(root, &s.ws.name, &id)?;
        ensure!(
            request == t.request,
            "conflict: different repair for this key"
        );
        let mut out = view(&t, &Image::read(&s.ws)?.revision(), true);
        out["reused"] = json!(true);
        return Ok(out);
    }
    let base = field(p, "base")?;
    let img = transaction::snapshot(&s.ws, base)?;
    let scope = scope(&img, &p["allow"])?;
    let requested = p
        .get("qualityBaseline")
        .map(|_| field(p, "qualityBaseline"))
        .transpose()?;
    let quality_baseline = if img.files.contains_key(quality::POLICY) {
        quality::goal_baseline(&s.ws, &img, None, requested)?
    } else {
        ensure!(requested.is_none(), "qualityBaseline requires Quality.json");
        None
    };
    let criteria = contract_list(&p["criteria"], 16, 512)?;
    let primary = p["primary"].clone();
    let related = p["related"]
        .as_array()
        .context("expected related probes")?
        .clone();
    ensure!(
        (1..=8).contains(&related.len()),
        "require 1..8 related probes"
    );
    let mut seen = BTreeSet::new();
    let mut bindings = BTreeMap::new();
    for v in std::iter::once(&primary).chain(&related) {
        probe::validate(&img, v)?;
        ensure!(seen.insert(fingerprint(v)?), "duplicate probe");
        if v["kind"] == "binding" {
            ensure!(
                bindings
                    .insert(fingerprint(&v["target"])?, v["file"].clone())
                    .is_none(),
                "conflict: incompatible material expectations for one target"
            );
        }
    }
    let limit = number(p, "attempts", 1, 8, 3)? as usize;
    let seconds = number(p, "seconds", 10, 86400, 3600)?;
    let mut task = Repair {
        id,
        version: 0,
        updated: now(),
        request,
        project: s.ws.name.clone(),
        phase: Phase::Reproducing,
        title: text(&p["title"], 160)?,
        base: base.to_owned(),
        acceptance: img.acceptance(),
        quality_baseline,
        runtime: String::new(),
        owner: owner.to_owned(),
        reviewer: reviewer.to_owned(),
        executor: None,
        scope,
        criteria,
        primary,
        related,
        limit,
        deadline: now() + seconds * 1000,
        minimize: number(p, "minimize", 1, 32, 6)?,
        index: 0,
        options: vec![],
        runs: vec![],
        diagnostic: Value::Null,
        reason: String::new(),
        evidence: None,
        review: Value::Null,
        undo: None,
    };
    if p.get("executor").is_some() {
        task.assign(dir, p)?;
    }
    match runtime(s, &img) {
        Ok(runtime) => task.runtime = runtime,
        Err(e) => task.stop("dependency", &format!("{e:#}")),
    }
    save(root, &mut task)?;
    runner::drive(s, dir, root, &mut task, Some(img))
}

pub(super) fn view(t: &Repair, rev: &str, detail: bool) -> Value {
    let current = if matches!(t.phase, Phase::Applied | Phase::Reverting) {
        t.patch().is_some_and(|v| v.candidate == rev)
    } else {
        rev == t.base
    };
    let expired = now() >= t.deadline && (t.active() || t.phase == Phase::Waiting);
    let next = if expired && t.phase == Phase::Waiting {
        "expired"
    } else if !current && !matches!(t.phase, Phase::Applying | Phase::Reverting) {
        "stale"
    } else {
        t.next()
    };
    let mut out = json!({"id":t.id,"title":t.title,"version":t.version,"updated":t.updated,"phase":t.phase,"current":current,
        "owner":t.owner,"executor":t.executor,"reviewer":t.reviewer,"next":next,"job":t.pending().map(|v|&v.id),
        "attempt":t.index,"attempts":t.limit,"candidate":t.patch().map(|v|&v.candidate),"base":t.base,
        "deadline":t.deadline,"expired":expired,"reason":t.reason,"evidence":t.evidence,"undo":t.undo,
        "saved":t.phase==Phase::Applied});
    if detail {
        out["criteria"] = json!(t.criteria);
        out["allow"] = json!(t.scope);
        out["primary"] = t.primary.clone();
        out["related"] = json!(t.related);
        out["acceptance"] = json!(t.acceptance);
        out["qualityBaseline"] = json!(t.quality_baseline);
        out["diagnostic"] = t.diagnostic.clone();
        out["review"] = t.review.clone();
        out["jobs"] = json!(t.runs);
        out["options"] = json!(
            t.options
                .iter()
                .map(|o| json!({"by":o.by,"hypothesis":o.hypothesis,
            "candidate":o.candidate,"files":o.paths}))
                .collect::<Vec<_>>()
        );
    }
    out
}

pub(super) fn list(s: &Service, root: &Path, p: &Value) -> Result<Value> {
    let limit = number(p, "limit", 1, 128, 24)? as usize;
    let revision = Image::read(&s.ws)?.revision();
    let mut items = Vec::new();
    for entry in fs::read_dir(root)? {
        let entry = entry?;
        let name = entry.file_name();
        let Some(id) = name
            .to_str()
            .and_then(|n| n.strip_suffix(".json"))
            .filter(|id| hex(id, 32))
        else {
            continue;
        };
        items.push(match read(root, &s.ws.name, id) {
            Ok(task) => view(&task, &revision, false),
            Err(err) => json!({"id":id,"phase":"corrupt","reason":short(&format!("{err:#}"))}),
        });
    }
    items.sort_by_key(|v| std::cmp::Reverse(v["updated"].as_u64().unwrap_or_default()));
    let total = items.len();
    items.truncate(limit);
    Ok(json!({"items":items,"total":total}))
}
