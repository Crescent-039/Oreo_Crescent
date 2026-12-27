//! Resolve three independent dependency layers. Scheduling dependencies gate
//! a batch; only semantic inputs invalidate accepted work in another batch.
use super::*;

type Edges = BTreeMap<String, Ids>;

fn insert(edges: &mut Edges, id: &str, after: &[String]) -> Result<()> {
    content::ident(id)?;
    let deps = after.iter().cloned().collect::<Ids>();
    ensure!(
        after.len() == deps.len() && !deps.contains(id),
        "invalid or duplicate dependency for {id}"
    );
    ensure!(
        edges.insert(id.to_owned(), deps).is_none(),
        "duplicate identifier {id}"
    );
    Ok(())
}

// Keep author order for ties. Resolve foreign references before any indexing.
fn order(names: Vec<&str>, edges: &Edges) -> Result<Vec<String>> {
    for (id, deps) in edges {
        for dep in deps {
            ensure!(edges.contains_key(dep), "{id} depends on missing {dep}");
        }
    }
    let mut pending = names;
    let mut done = Ids::new();
    let mut out = vec![];
    while !pending.is_empty() {
        let Some(pos) = pending.iter().position(|id| edges[*id].is_subset(&done)) else {
            bail!("dependency cycle involving {}", pending[0])
        };
        let key = pending.remove(pos);
        done.insert(key.to_owned());
        out.push(key.to_owned());
    }
    Ok(out)
}

fn check_text(s: &str, max: usize) -> Result<()> {
    ensure!(text(&json!(s), max)? == s, "trim outer whitespace");
    Ok(())
}

impl Requirement {
    pub(super) fn files(&self) -> Vec<String> {
        let mut result = vec![];
        if let Some(name) = &self.scenario {
            result.push(format!("Scenarios/{name}"));
        }
        if let Some(name) = &self.acceptance {
            result.push(format!("Acceptance/{name}"));
        }
        if self.quality {
            result.push(quality::POLICY.to_owned());
        }
        result
    }

    pub(super) fn criterion(&self) -> String {
        format!(
            "{} · 成功 {} · 失败 {} · 边界 {}",
            self.id, self.success, self.failure, self.boundary
        )
    }

    pub(super) fn digest(&self) -> Result<String> {
        Ok(sha256_hex(&serde_json::to_vec(self)?))
    }

    pub(super) fn validate(&self) -> Result<()> {
        check_text(&self.title, 144)?;
        for s in [&self.success, &self.failure, &self.boundary] {
            check_text(s, 144)?;
        }
        check_text(&self.criterion(), 512)?;
        ensure!(self.watch.len() <= 16, "at most 16 additional inputs");
        let mut targets = Ids::new();
        for s in std::iter::once(&self.target).chain(&self.watch) {
            check_text(s, 512)?;
            ensure!(
                catalog::canonical(s) == *s && targets.insert(s.clone()),
                "use unique canonical object IDs in {} (e.g. @layout)",
                self.id
            );
        }
        for s in [&self.scenario, &self.acceptance].into_iter().flatten() {
            content::name(s)?;
            ensure!(
                s.len() <= 128 && s.len() > 5 && s.ends_with(".json"),
                "supply a .json case name without a directory"
            );
        }
        Ok(())
    }
}

impl Plan {
    pub(super) fn ordered_ids(&self) -> Result<Vec<String>> {
        let mut reqs = Edges::new();
        for req in &self.requirements {
            insert(&mut reqs, &req.id, &req.after)?;
        }
        order(
            self.requirements.iter().map(|r| r.id.as_str()).collect(),
            &reqs,
        )
    }

    pub(super) fn schedule(&self) -> Result<Vec<(String, Ids)>> {
        let mut milestones = Edges::new();
        for item in &self.milestones {
            insert(&mut milestones, &item.id, &item.after)?;
        }
        order(
            self.milestones.iter().map(|m| m.id.as_str()).collect(),
            &milestones,
        )?;
        let mut groups = Edges::new();
        for g in &self.groups {
            insert(&mut groups, &g.id, &g.after)?;
            let deps = milestones.get(&g.milestone).context("unknown milestone")?;
            groups.get_mut(&g.id).unwrap().extend(
                self.groups
                    .iter()
                    .filter(|prior| deps.contains(&prior.milestone))
                    .map(|prior| prior.id.clone()),
            );
        }
        self.ordered_ids()?;
        for req in &self.requirements {
            let edges = groups.get_mut(&req.group).context("unknown work group")?;
            for dep in &req.after {
                let parent = &self.get(dep)?.group;
                if *parent != req.group {
                    edges.insert(parent.clone());
                }
            }
        }
        let keys = order(self.groups.iter().map(|g| g.id.as_str()).collect(), &groups)?;
        Ok(keys
            .into_iter()
            .map(|id| {
                let deps = groups.remove(&id).unwrap();
                (id, deps)
            })
            .collect())
    }

    pub(super) fn validate(&self) -> Result<()> {
        ensure!(
            self.schema == 1
                && hex(&self.id, 32)
                && hex(&self.initial, 64)
                && self.version < u64::MAX
                && self.events.len() <= MAX_EVENTS
                && storage::agent(&self.coordinator)? != storage::agent(&self.reviewer)?
                && self.reviewer_hash != self.coordinator_hash
                && hex(&self.reviewer_hash, 64)
                && hex(&self.coordinator_hash, 64),
            "invalid project plan or non-independent reviewer"
        );
        check_text(&self.title, 120)?;
        check_text(&self.goal, 512)?;
        ensure!(
            (1..=MAX_GROUPS).contains(&self.milestones.len())
                && (1..=MAX_GROUPS).contains(&self.groups.len())
                && (1..=MAX_REQUIREMENTS).contains(&self.requirements.len()),
            "expect 1..{MAX_GROUPS} milestones/groups and 1..{MAX_REQUIREMENTS} requirements"
        );
        for m in &self.milestones {
            check_text(&m.title, 120)?;
            ensure!(
                self.groups.iter().any(|g| g.milestone == m.id),
                "empty milestone {}",
                m.id
            );
        }
        for g in &self.groups {
            check_text(&g.title, 120)?;
            let n = self.requirements.iter().filter(|r| r.group == g.id).count();
            ensure!(
                (1..=MAX_TASKS).contains(&n),
                "group {} needs 1..6 requirements",
                g.id
            );
        }
        for r in &self.requirements {
            r.validate()?;
        }
        self.schedule()?;
        for id in self.proofs.keys().chain(self.invalid.keys()) {
            self.get(id)?;
        }
        if let Some(b) = &self.active {
            ensure!(
                self.pending.is_none()
                    && hex(&b.goal, 32)
                    && b.launch.as_ref().is_none_or(launch::Intent::valid)
                    && (1..=MAX_TASKS).contains(&b.ids.len())
                    && b.ids.iter().collect::<BTreeSet<_>>().len() == b.ids.len(),
                "invalid active batch"
            );
            for id in &b.ids {
                ensure!(self.get(id)?.group == b.group, "inconsistent work group");
            }
        }
        Ok(())
    }
}

pub(super) struct Inputs {
    pub graph: index::Graph,
    providers: Edges,
    hashes: Stamps,
}

impl Inputs {
    pub(super) fn new(img: &Image) -> Result<Self> {
        Self::from_graph(index::Graph::new(img)?)
    }

    pub(super) fn from_graph(graph: index::Graph) -> Result<Self> {
        let mut providers = Edges::new();
        for (name, users) in &graph.users {
            for user in users {
                providers
                    .entry(user.clone())
                    .or_default()
                    .insert(name.clone());
            }
        }
        let mut hashes = Stamps::new();
        for (name, value) in &graph.definitions {
            hashes.insert(name.clone(), sha256_hex(&serde_json::to_vec(value)?));
        }
        Ok(Self {
            graph,
            providers,
            hashes,
        })
    }

    // Object-level fingerprints avoid invalidating every HUD requirement when
    // one widget changes. Include the entire indexed provider closure, with
    // missing references represented explicitly, including cyclic references.
    fn fingerprint(&self, target: &str) -> String {
        let mut inputs = BTreeMap::new();
        let mut pending = vec![target];
        while let Some(name) = pending.pop() {
            if inputs.contains_key(name) {
                continue;
            }
            inputs.insert(
                name,
                self.hashes
                    .get(name)
                    .map(String::as_str)
                    .unwrap_or("missing"),
            );
            if let Some(deps) = self.providers.get(name) {
                pending.extend(deps.iter().map(String::as_str));
            }
        }
        content::digest(inputs.into_iter().flat_map(|(name, key)| [name, key]))
    }

    // A dependency-only renewal may reuse the original implementation if
    // the object itself and every named test still have identical contents.
    pub(super) fn implementation(&self, req: &Requirement) -> Option<String> {
        let mut entries = vec![req.target.clone(), self.hashes.get(&req.target)?.clone()];
        for key in req.files() {
            entries.push(self.hashes.get(&key)?.clone());
            entries.push(key);
        }
        Some(content::digest(entries))
    }

    pub(super) fn stamps(&self, req: &Requirement) -> Stamps {
        let mut entries = Stamps::new();
        for name in std::iter::once(&req.target).chain(&req.watch) {
            entries.insert(name.clone(), self.fingerprint(name));
        }
        // The applied tests verify their own observations, not every object
        // they exercise. Pin the test files; separate per-object stamps above.
        for file in req.files() {
            entries.entry(file.clone()).or_insert_with(|| {
                self.hashes
                    .get(&file)
                    .cloned()
                    .unwrap_or_else(|| "missing".into())
            });
        }
        entries
    }

    pub(super) fn missing(&self, r: &Requirement) -> Option<String> {
        if r.scenario.is_none() && r.acceptance.is_none() {
            return Some("未绑定逻辑场景或玩家验收".into());
        }
        for k in r.files().iter().chain(&r.watch) {
            if !self.hashes.contains_key(k) {
                return Some(format!("缺少 {k}"));
            }
        }
        None
    }

    fn consumers(&self, mut stack: Vec<String>) -> Ids {
        let mut names = Ids::new();
        while let Some(id) = stack.pop() {
            if names.insert(id.clone())
                && let Some(more) = self.graph.users.get(&id)
            {
                stack.extend(more.iter().cloned());
            }
        }
        names
    }
}

pub(super) fn propagate(reqs: &[Requirement], dirty: &mut Stamps) {
    // A scheduling edge alone never invalidates a consumer. The explicit
    // requirement edges represent semantic dependencies, even through Lua.
    loop {
        let count = dirty.len();
        for r in reqs {
            if !dirty.contains_key(&r.id)
                && let Some(dep) = r.after.iter().find(|id| dirty.contains_key(*id))
            {
                dirty.insert(r.id.clone(), format!("上游要求 {dep} 需要复核"));
            }
        }
        if dirty.len() == count {
            return;
        }
    }
}

fn proposed(plan: &Plan, changes: &Value) -> Result<(Vec<Requirement>, Ids)> {
    let list = changes.as_array().context("changes must be an array")?;
    ensure!(
        (1..=MAX_REQUIREMENTS).contains(&list.len()),
        "expected nonempty requirement changes"
    );
    let mut next = plan.requirements.clone();
    let mut changed = Ids::new();
    for change in list {
        let id = field(change, "id")?;
        ensure!(changed.insert(id.into()), "duplicate change for {id}");
        if let Some(old) = next.iter_mut().find(|r| r.id == id) {
            let mut patch = serde_json::to_value(&*old)?;
            let fields = change.as_object().context("expected requirement patch")?;
            for (k, v) in fields {
                patch[k] = v.clone();
            }
            let updated: Requirement = serde_json::from_value(patch)?;
            ensure!(
                old.group == updated.group && old != &updated,
                "existing requirement {id} must change and stay in its original group"
            );
            *old = updated;
        } else {
            next.push(serde_json::from_value(change.clone())?);
        }
    }
    Ok((next, changed))
}

fn affected(
    index: &Inputs,
    old: &[Requirement],
    new: &[Requirement],
    changed: &Ids,
    impact: &Value,
) -> Stamps {
    let contract_targets = old
        .iter()
        .chain(new.iter())
        .filter(|r| changed.contains(&r.id))
        .map(|r| r.target.clone())
        .collect();
    let mut names = index.consumers(contract_targets);
    names.extend(
        impact["affected"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|k| k.as_str().map(str::to_owned)),
    );
    // Being exercised by a case is not a semantic dependency on every
    // other requirement exercised by that same case.
    let edited_files = impact["changed"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect::<BTreeSet<_>>();
    let mut dirty = Stamps::new();
    for r in old.iter().chain(new) {
        if changed.contains(&r.id) {
            dirty.insert(r.id.clone(), "验收条件或任务定义已修订".into());
        } else if let Some(k) = std::iter::once(&r.target)
            .chain(&r.watch)
            .find(|k| names.contains(*k))
        {
            dirty.insert(r.id.clone(), format!("关联对象 {k} 受影响"));
        } else if let Some(k) = r.files().iter().find(|k| edited_files.contains(k.as_str())) {
            dirty.insert(r.id.clone(), format!("验收文件 {k} 受影响"));
        }
    }
    propagate(new, &mut dirty);
    dirty
}

pub(super) fn impact(
    s: &Service,
    plan: &Plan,
    img: &Image,
    index: &Inputs,
    p: &Value,
) -> Result<Value> {
    ensure!(
        img.revision() == field(p, "base")?,
        "conflict: project changed"
    );
    ensure!(
        p.get("changes").is_some() || p.get("edits").is_some(),
        "provide changes or edits"
    );
    let (next, changed) = if let Some(changes) = p.get("changes") {
        let (next, changed) = proposed(plan, changes)?;
        let mut copy: Plan = serde_json::from_value(serde_json::to_value(plan)?)?;
        copy.requirements = next;
        copy.validate()?;
        (copy.requirements, changed)
    } else {
        (plan.requirements.clone(), Ids::new())
    };
    let preview = if p.get("edits").is_some() {
        transaction::proposal(&s.ws, s.data.as_deref(), p)?.2
    } else {
        Value::Null
    };
    let dirty = affected(
        index,
        &plan.requirements,
        &next,
        &changed,
        &preview["impact"],
    );
    let files = next
        .iter()
        .filter(|r| dirty.contains_key(&r.id))
        .flat_map(Requirement::files)
        .collect::<Ids>();
    let rows=next.iter().filter(|r|dirty.contains_key(&r.id)).map(|r|
        json!({"id":r.id,"title":r.title,"group":r.group,"target":r.target,"reason":dirty[&r.id],
            "scenario":r.scenario,"acceptance":r.acceptance})).collect::<Vec<_>>();
    Ok(
        json!({"id":plan.id,"version":plan.version,"base":img.revision(),"saved":false,
        "changed":changed,"affected":rows,"tests":files,"candidate":preview["candidate"],
        "impact":preview["impact"],"requireFullSuite":true}),
    )
}

pub(super) fn revise(plan: &mut Plan, index: &Inputs, p: &Value) -> Result<Value> {
    plan.idle()?;
    let reason = text(&p["reason"], 512)?;
    let (next, changed) = proposed(plan, &p["changes"])?;
    let dirty = affected(index, &plan.requirements, &next, &changed, &Value::Null);
    plan.requirements = next;
    plan.validate()?;
    let ids = dirty.keys().cloned().collect::<Vec<_>>();
    plan.invalid.extend(dirty);
    Ok(json!({"base":p["base"],"reason":reason,"changed":changed,"affected":ids}))
}
