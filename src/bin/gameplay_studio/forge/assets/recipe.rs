//! The only input namespace is the local Assets directory. References are
//! recipe IDs; neither the transport nor a recipe can supply an executable.
use super::*;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    version: u32,
    recipes: Vec<Recipe>,
}

#[derive(Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Recipe {
    pub id: String,
    pub plugin: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
    pub output: String,
    #[serde(default)]
    pub depends: Vec<String>,
    #[serde(default = "empty")]
    pub meta: Value,
    #[serde(skip)]
    pub index: usize,
    #[serde(skip)]
    pub deps: BTreeSet<String>,
    #[serde(skip)]
    pub hva: Option<String>,
}

fn empty() -> Value {
    json!({})
}

pub(super) fn ext(path: &str) -> String {
    path.rsplit_once('.')
        .map_or(String::new(), |(_, s)| s.to_ascii_lowercase())
}

pub(super) fn root(ws: &Workspace) -> &Path {
    ws.asset_source.as_deref().unwrap_or(&ws.root)
}

pub(super) fn read(root: &Path, path: &str, limit: usize) -> Result<Vec<u8>> {
    content::safe(path)?;
    ensure!(plain(root)?.is_dir(), "expected project directory");
    let rel = Path::new("Assets").join(path);
    check_path(root, &rel, false)?;
    read_bounded(&root.join(rel), limit)
}

pub(super) fn present(root: &Path) -> Result<bool> {
    ensure!(plain(root)?.is_dir(), "expected project directory");
    if !check_path(root, Path::new("Assets"), true)? {
        return Ok(false);
    }
    ensure!(
        plain(&root.join("Assets"))?.is_dir(),
        "invalid Assets directory"
    );
    check_path(root, Path::new("Assets/recipes.json"), true)
}

impl Recipe {
    pub fn site(&self) -> String {
        format!("Assets/recipes.json#/recipes/{} ({})", self.index, self.id)
    }

    fn collect(&mut self) -> Result<()> {
        content::ident(&self.id)?;
        content::ident(&self.plugin)?;
        content::name(&self.output)?;
        ensure!(
            FORMATS.contains(&ext(&self.output).as_str()),
            "unsupported output {}",
            self.output
        );
        ensure!(
            self.source.is_some() != self.from.is_some(),
            "choose source or from"
        );
        if let Some(source) = &self.source {
            content::safe(source)?;
            ensure!(
                FORMATS.contains(&ext(source).as_str()),
                "unsupported source {source}"
            );
        }
        if let Some(hash) = &self.sha256 {
            ensure!(
                hash.len() == 64
                    && hash
                        .bytes()
                        .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c)),
                "sha256 requires 64 lowercase hex characters"
            );
        }
        object(
            &self.meta,
            "scale? anchor? muzzles? teamColor? palette? events? fps? frames? size? modelSize? pictureSize?",
        )?;
        self.deps.extend(self.depends.iter().cloned());
        ensure!(
            self.deps.len() == self.depends.len(),
            "duplicate depends entry"
        );
        if let Some(upstream) = &self.from {
            self.deps.insert(upstream.clone());
        }
        if self.meta.get("teamColor").is_some() {
            let mode = field(&self.meta, "teamColor")?;
            if !matches!(mode, "none" | "indexed") {
                self.deps.insert(mode.into());
            }
        }
        if self.meta.get("palette").is_some() {
            self.deps.insert(field(&self.meta, "palette")?.into());
        }
        if let Some(events) = self.meta.get("events") {
            let events = events.as_array().context("meta.events must be an array")?;
            ensure!(events.len() <= 128, "at most 128 events");
            for (i, event) in events.iter().enumerate() {
                object(event, "name frame clip? muzzle? asset?")
                    .with_context(|| format!("meta.events/{i}"))?;
                if event.get("asset").is_some() {
                    self.deps.insert(field(event, "asset")?.into());
                }
            }
        }
        ensure!(self.deps.len() <= 32, "at most 32 dependencies");
        for dep in &self.deps {
            content::ident(dep)?;
        }
        Ok(())
    }
}

pub(super) struct Book {
    pub items: BTreeMap<String, Recipe>,
    // Requesting only an HVA also checks its VXL. The forward dependency
    // (VXL -> HVA) puts transforms before the model in topological order.
    paired: BTreeMap<String, String>,
}

impl Book {
    pub fn load(root: &Path) -> Result<Self> {
        let data = read(root, "recipes.json", LIMIT).context("read Assets/recipes.json")?;
        Self::parse(&normalized(&data)?)
    }
    pub fn parse(text: &str) -> Result<Self> {
        let manifest: Manifest = serde_json::from_str(text).context("parse Assets/recipes.json")?;
        ensure!(
            manifest.version == 1,
            "expected Assets/recipes.json version 1"
        );
        ensure!(
            (1..=MAX_RECIPES).contains(&manifest.recipes.len()),
            "expected 1..={MAX_RECIPES} recipes"
        );
        let mut items = BTreeMap::new();
        let mut outputs = BTreeMap::new();
        let mut names = BTreeSet::new();
        for (index, mut r) in manifest.recipes.into_iter().enumerate() {
            r.index = index;
            r.collect().with_context(|| r.site())?;
            ensure!(
                names.insert(r.id.to_ascii_lowercase()),
                "{}: duplicate recipe ID",
                r.site()
            );
            ensure!(
                outputs
                    .insert(r.output.to_lowercase(), r.id.clone())
                    .is_none(),
                "{}: output collision {}",
                r.site(),
                r.output
            );
            items.insert(r.id.clone(), r);
        }
        let mut paired = BTreeMap::new();
        for r in items.values_mut() {
            if let Some((stem, suffix)) = r.output.to_lowercase().rsplit_once('.') {
                if suffix == "hva" {
                    let model = outputs
                        .get(&format!("{stem}.vxl"))
                        .with_context(|| format!("{}: HVA requires {stem}.vxl", r.site()))?;
                    paired.insert(r.id.clone(), model.clone());
                }
                if suffix == "vxl" {
                    r.hva = outputs.get(&format!("{stem}.hva")).cloned();
                    if let Some(hva) = &r.hva {
                        r.deps.insert(hva.clone());
                    }
                }
            }
        }
        let book = Self { items, paired };
        // Validate the entire graph once. Source reads stay scoped to the request.
        book.order(&book.items.keys().cloned().collect())?;
        Ok(book)
    }

    pub fn targets(&self, p: &Value) -> Result<BTreeSet<String>> {
        if p.get("id").is_some() {
            return Ok(BTreeSet::from([content::ident(field(p, "id")?)?.into()]));
        }
        let Some(list) = p.get("targets") else {
            return Ok(self.items.keys().cloned().collect());
        };
        let list = list.as_array().context("targets must be an array")?;
        ensure!(
            (1..=MAX_RECIPES).contains(&list.len()),
            "expected 1..={MAX_RECIPES} targets"
        );
        let mut targets = BTreeSet::new();
        for v in list {
            ensure!(
                targets
                    .insert(content::ident(v.as_str().context("expected target ID")?)?.to_string()),
                "duplicate target"
            );
        }
        Ok(targets)
    }

    pub fn order(&self, targets: &BTreeSet<String>) -> Result<Vec<String>> {
        fn visit(
            book: &Book,
            id: &str,
            stack: &mut Vec<String>,
            done: &mut BTreeSet<String>,
            out: &mut Vec<String>,
        ) -> Result<()> {
            if done.contains(id) {
                return Ok(());
            }
            let r = book.items.get(id).with_context(|| {
                format!(
                    "unknown recipe {id} referenced by {}",
                    stack.last().map_or("targets", String::as_str)
                )
            })?;
            ensure!(
                !stack.iter().any(|key| key == id),
                "{}: dependency cycle {} -> {id}",
                r.site(),
                stack.join(" -> ")
            );
            stack.push(id.to_string());
            for dep in &r.deps {
                visit(book, dep, stack, done, out)?;
            }
            stack.pop();
            done.insert(id.to_string());
            out.push(id.to_string());
            Ok(())
        }
        let mut out = vec![];
        let mut done = BTreeSet::new();
        for id in targets {
            visit(self, id, &mut vec![], &mut done, &mut out)?;
        }
        let mut i = 0;
        while i < out.len() {
            if let Some(pair) = self.paired.get(&out[i]) {
                visit(self, pair, &mut vec![], &mut done, &mut out)?;
            }
            i += 1;
        }
        Ok(out)
    }
}
