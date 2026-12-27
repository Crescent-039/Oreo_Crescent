//! A structured requirement is a change to a known object, a set-field
//! template or a Forge edit batch. Free text is never executed or interpreted.
use super::*;

fn strings(value: &Value, limit: usize) -> Result<Vec<String>> {
    let values = value
        .as_array()
        .context("expected a list of text entries")?;
    ensure!(
        !values.is_empty() && values.len() <= limit,
        "expected 1..{limit} entries"
    );
    values.iter().map(|s| text(s, 512)).collect()
}

fn destination(e: &Value) -> Result<String> {
    let op = field(e, "op")?;
    let target = match op {
        "set" | "create" | "append" | "remove" | "add_component" | "bind_effect" => {
            catalog::canonical(field(e, "target")?)
        }
        "map" => format!("Maps/{}.map", field(e, "name")?),
        "asset" | "ini" => field(e, "name")?.into(),
        "assetBuild" => {
            object(e, "op targets fingerprint")?;
            let ids = e["targets"]
                .as_array()
                .context("assetBuild needs the targets returned by asset.build")?;
            ensure!(
                !ids.is_empty() && hex(field(e, "fingerprint")?, 64),
                "invalid asset build fingerprint"
            );
            if let [id] = ids.as_slice() {
                format!(
                    "assetBuild/{}",
                    content::ident(id.as_str().context("expected asset ID")?)?
                )
            } else {
                format!("assetBuild/{}", sha256_hex(&serde_json::to_vec(ids)?))
            }
        }
        "quality" => quality::POLICY.into(),
        "flow" => "flow.json".into(),
        "source" => format!("{}/@{}", field(e, "plugin")?, field(e, "role")?),
        "plugin" => format!("{}/@manifest", field(e, "id")?),
        "scenario" => format!("Scenarios/{}.json", field(e, "name")?),
        "acceptance" => format!("Acceptance/{}.json", field(e, "name")?),
        _ => bail!("unsupported template operation"),
    };
    ensure!(
        !target.is_empty() && target.len() <= 512,
        "invalid edit target"
    );
    Ok(target)
}

// Keep the operation and destination fixed while allowing a worker to repair
// a value. Serialize tuples so two distinct paths cannot collide on delimiters.
fn scope(edits: &Value) -> Result<Vec<String>> {
    let list = edits.as_array().context("expected an edit list")?;
    ensure!((1..=160).contains(&list.len()), "expected 1..160 edits");
    let mut fields = Vec::new();
    for e in list {
        let mut path = serde_json::to_string(&json!([
            e["op"],
            destination(e)?,
            e["path"],
            e["plugin"],
            e["component"],
            e["folder"],
            e["before"],
            e["after"],
            e.get("expected")
                .map(|v| serde_json::to_vec(v).map(|raw| sha256_hex(&raw)))
                .transpose()?
        ]))?;
        // A worker may repair implementation fields. Redefining tests, a
        // policy or a source fingerprint requires a newly agreed design.
        if matches!(
            e["op"].as_str(),
            Some("quality" | "scenario" | "acceptance" | "assetBuild")
        ) {
            path.push('#');
            path.push_str(&sha256_hex(&serde_json::to_vec(e)?));
        }
        ensure!(path.len() <= 2048, "edit identity is too long");
        fields.push(path);
    }
    Ok(fields)
}

fn template(req: &Value, target: Option<&str>) -> Result<Option<Value>> {
    if let Some(v) = req.get("field") {
        object(v, "path value expected?")?;
        ensure!(req.get("edits").is_none(), "choose field or edits");
        let mut edit = v.clone();
        edit["op"] = json!("set");
        edit["target"] = json!(target.context("field requires a target")?);
        return Ok(Some(json!([edit])));
    }
    Ok(req.get("edits").cloned())
}

fn impact(v: &Value) -> Value {
    let mut summary = json!({"requireFullSuite":true});
    for key in [
        "changed",
        "affected",
        "scenarios",
        "acceptance",
        "widgets",
        "stages",
        "dynamicLua",
    ] {
        if let Some(items) = v[key].as_array() {
            summary[key] = json!(
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .take(12)
                    .map(|s| s.chars().take(192).collect::<String>())
                    .collect::<Vec<_>>()
            );
            summary[format!("{key}Count")] = json!(items.len());
        }
    }
    summary
}

// changes is the decomposable template. Split by logical destination, sort
// providers before users using the base graph, and preserve author order for
// ties. Atomic new objects that require each other belong in a single edits
// batch, since every task must also validate on the original base.
pub(super) fn expand(graph: &index::Graph, requirements: &[Value]) -> Result<Vec<Value>> {
    let mut output = vec![];
    for req in requirements {
        if let Some(changes) = req.get("changes") {
            object(req, "title changes after?")?;
            let title = text(&req["title"], 144)?;
            let list = changes.as_array().context("expected a list of changes")?;
            ensure!((1..=160).contains(&list.len()), "expected 1..160 changes");
            let mut groups: Vec<(String, Vec<Value>, BTreeSet<String>)> = vec![];
            for change in list {
                let key = destination(change)?;
                if let Some((_, items, _)) = groups.iter_mut().find(|(name, _, _)| *name == key) {
                    items.push(change.clone());
                    continue;
                }
                ensure!(
                    groups.len() + output.len() < MAX_TASKS,
                    "changes create more than six tasks"
                );
                let mut users = BTreeSet::new();
                if let Some(direct) = graph.users.get(&key) {
                    let mut stack = direct.iter().cloned().collect::<Vec<_>>();
                    while let Some(user) = stack.pop() {
                        if users.insert(user.clone())
                            && let Some(next) = graph.users.get(&user)
                        {
                            stack.extend(next.iter().cloned());
                        }
                    }
                }
                groups.push((key, vec![change.clone()], users));
            }
            while !groups.is_empty() {
                // Mutual references form a tie. Both tasks still get their own
                // proposal and the final order-independence check.
                let ready = groups
                    .iter()
                    .position(|(key, _, users)| {
                        !groups.iter().any(|(other, _, prior)| {
                            other != key && prior.contains(key) && !users.contains(other)
                        })
                    })
                    .unwrap_or(0);
                let (key, items, _) = groups.remove(ready);
                let mut single = json!({"title":format!("{title} · {}",key.chars().take(42).collect::<String>()),
                    "edits":items});
                if let Some(after) = req.get("after") {
                    single["after"] = after.clone();
                }
                output.push(single);
            }
        } else {
            output.push(req.clone());
        }
        ensure!(
            output.len() <= MAX_TASKS,
            "up to six tasks after decomposition"
        );
    }
    Ok(output)
}

fn tasks(s: &Service, dir: &Path, p: &Value, base: &Image) -> Result<Vec<Task>> {
    let requirements = p["requirements"]
        .as_array()
        .context("expected structured requirements")?;
    ensure!(
        (1..=MAX_TASKS).contains(&requirements.len()),
        "expected 1..6 requirements"
    );
    let graph = index::Graph::new(base)?;
    let requirements = expand(&graph, requirements)?;
    let mut tasks: Vec<Task> = vec![];
    let mut impacts: Vec<Value> = vec![];
    let mut total = 0;
    for (i, req) in requirements.iter().enumerate() {
        object(req, "title target? field? edits? after?")?;
        let title = text(&req["title"], 192)?;
        let mut target = req
            .get("target")
            .map(|v| text(v, 512).map(|s| catalog::canonical(&s)))
            .transpose()?;
        let mut after = BTreeSet::new();
        if let Some(list) = req.get("after") {
            for dep in list
                .as_array()
                .context("after must list earlier task IDs")?
            {
                let id = dep.as_str().context("invalid task dependency")?;
                ensure!(
                    tasks.iter().any(|t| t.id == id) && after.insert(id.to_owned()),
                    "dependencies must be distinct earlier tasks (t1, t2, ...)"
                );
            }
        }
        let mut draft = None;
        let mut fields = Vec::new();
        let info = if let Some(edits) = template(req, target.as_deref())? {
            fields = scope(&edits)?;
            let list = edits.as_array().context("invalid template")?;
            total += list.len();
            ensure!(total <= 160, "combined edit limit is 160");
            let destinations = list
                .iter()
                .map(destination)
                .collect::<Result<BTreeSet<_>>>()?;
            if let Some(t) = &target {
                ensure!(
                    destinations.len() == 1 && destinations.contains(t),
                    "edits outside the specified target"
                );
            } else if destinations.len() == 1 {
                target = destinations.into_iter().next();
            }
            let (_, _, report) = transaction::proposal(
                &s.ws,
                s.data.as_deref(),
                &json!({
                "base":p["base"],"edits":edits}),
            )
            .with_context(|| format!("requirement t{}", i + 1))?;
            draft = Some(storage::put_edits(dir, &edits)?);
            report["impact"].clone()
        } else {
            let t = target
                .as_ref()
                .context("each requirement needs a known target or edits")?;
            ensure!(
                t != quality::POLICY
                    && !t.starts_with("Scenarios/")
                    && !t.starts_with("Acceptance/"),
                "use a complete acceptance or quality specification in edits"
            );
            graph.inspect(&json!({"target":t}))?["impact"].clone()
        };
        let mut inferred = vec![];
        if let Some(t) = &target {
            for (earlier, prior) in tasks.iter().zip(&impacts) {
                if earlier.target.as_ref() != Some(t)
                    && prior["affected"]
                        .as_array()
                        .is_some_and(|a| a.iter().any(|k| k == t))
                    && after.insert(earlier.id.clone())
                {
                    inferred.push(earlier.id.clone());
                }
            }
        }
        tasks.push(Task {
            id: format!("t{}", i + 1),
            title,
            target,
            after: after.into_iter().collect(),
            inferred,
            scope: fields,
            impact: impact(&info),
            serial: 1,
            draft,
            draft_candidate: None,
            checkpoint: None,
            candidate: None,
            owner: None,
            lease_hash: None,
            reserved: None,
            expires: 0,
            next: None,
        });
        impacts.push(info);
    }
    Ok(tasks)
}

// Test requirements are visible at creation. Derive them again from the
// actual combined image before any worker can run or evidence can be used.
fn coverage(img: &Image, p: &Value) -> Result<(bool, Vec<Value>)> {
    let mut logic = img
        .files
        .keys()
        .filter(|k| k.starts_with("Scenarios/"))
        .count();
    let mut players = img
        .files
        .keys()
        .filter(|k| k.starts_with("Acceptance/"))
        .count();
    let policy = img.files.contains_key(quality::POLICY);
    let (mut changing_policy, mut build_assets) = (false, false);
    for req in p["requirements"]
        .as_array()
        .context("expected requirements")?
    {
        for key in ["changes", "edits"] {
            for edit in req[key].as_array().into_iter().flatten() {
                match edit["op"].as_str() {
                    Some("quality") => changing_policy = true,
                    Some("assetBuild") => build_assets = true,
                    Some("scenario") => logic += 1,
                    Some("acceptance") => players += 1,
                    _ => {}
                }
            }
        }
    }
    let explicit = p
        .get("quality")
        .map(|v| v.as_bool().context("quality must be boolean"))
        .transpose()?;
    ensure!(
        !(policy || changing_policy || p.get("qualityBaseline").is_some())
            || explicit != Some(false),
        "cannot disable Quality.json verification"
    );
    let quality =
        policy || changing_policy || explicit == Some(true) || p.get("qualityBaseline").is_some();
    let mut plan = vec![];
    if logic != 0 {
        plan.push(json!({"method":"test.suite","count":logic,"reason":"工程和需求中包含逻辑场景"}));
    }
    if players != 0 {
        plan.push(json!({"method":"acceptance.suite","count":players,"reason":"工程和需求中包含玩家验收"}));
    }
    if logic + players == 0 {
        plan.push(json!({"blocked":true,"reason":"缺少逻辑场景和玩家验收，无法合并"}));
    }
    if p.get("baseline").is_some() {
        ensure!(
            logic
                == img
                    .files
                    .keys()
                    .filter(|k| k.starts_with("Scenarios/"))
                    .count()
                && players
                    == img
                        .files
                        .keys()
                        .filter(|k| k.starts_with("Acceptance/"))
                        .count()
                && !changing_policy,
            "a sealed baseline cannot be combined with changed acceptance requirements"
        );
        plan.push(json!({"kind":"baseline","reason":"目标要求与已封存模拟基线一致"}));
    }
    if build_assets {
        plan.push(
            json!({"kind":"assetBuild","reason":"需求包含资产配方，必须复核输入指纹与输出内容"}),
        );
    }
    if quality {
        let reason = match (policy, changing_policy) {
            (true, true) => "工程已有 Quality.json，目标要求更新验收规格",
            (true, false) => "工程已声明 Quality.json",
            (false, true) => "目标包含新的 Quality.json",
            (false, false) => "协调者额外要求发布质量验证",
        };
        plan.push(json!({"method":"pack.build","reason":"质量验证必须使用同一候选的构建结果"}));
        plan.push(json!({"method":"quality.run","reason":reason}));
    }
    Ok((quality, plan))
}

pub(super) fn create(s: &Service, dir: &Path, p: &Value) -> Result<Value> {
    let mut goal = prepare(s, dir, p)?;
    Record::create(dir, &mut goal)?;
    board::context(&s.ws, &goal)
}

// Roadmaps must commit the owning batch before this goal becomes claimable.
// Both entry points still validate the same inputs and immutable edit blobs.
pub(super) fn prepare(s: &Service, dir: &Path, p: &Value) -> Result<Goal> {
    let coordinator_hash = storage::authenticate(dir, p)?;
    let reviewer = field(p, "reviewer")?;
    let reviewer_hash = storage::identity(dir, reviewer)?;
    ensure!(
        coordinator_hash != reviewer_hash && reviewer != field(p, "agent")?,
        "reviewer must be independent from the coordinator"
    );
    let base = field(p, "base")?;
    let image = transaction::snapshot(&s.ws, base)?;
    let baseline = p
        .get("baseline")
        .map(|_| field(p, "baseline").map(str::to_owned))
        .transpose()?;
    if let Some(key) = baseline.as_deref() {
        verify::baseline(&s.ws, key, &image)?;
    }
    let criteria = strings(&p["criteria"], 16)?;
    ensure!(
        criteria.iter().collect::<BTreeSet<_>>().len() == criteria.len(),
        "duplicate acceptance criterion"
    );
    let (quality, mut test_plan) = coverage(&image, p)?;
    let quality_baseline = if quality {
        let requested = p
            .get("qualityBaseline")
            .map(|_| field(p, "qualityBaseline"))
            .transpose()?;
        let spec = p["requirements"]
            .as_array()
            .context("expected requirements")?
            .iter()
            .flat_map(|req| {
                ["edits", "changes"]
                    .into_iter()
                    .filter_map(move |k| req[k].as_array())
                    .flatten()
            })
            .find(|e| e["op"] == "quality")
            .map(|edit| &edit["spec"]);
        let reference = quality::goal_baseline(&s.ws, &image, spec, requested)?;
        if let Some(id) = &reference {
            for step in test_plan
                .iter_mut()
                .filter(|step| step["method"] == "quality.run")
            {
                step["baseline"] = json!(id);
            }
        }
        reference
    } else {
        None
    };
    let goal = Goal {
        schema: 1,
        id: sessions::id()?,
        project: s.ws.name.clone(),
        version: 0,
        updated: 0,
        phase: Phase::Work,
        coordinator: field(p, "agent")?.to_owned(),
        reviewer: reviewer.to_owned(),
        coordinator_hash,
        reviewer_hash,
        queue_nonce: sessions::id()?,
        goal: text(&p["goal"], 512)?,
        criteria,
        decisions: p
            .get("decisions")
            .filter(|v| !v.as_array().is_some_and(Vec::is_empty))
            .map(|v| strings(v, 64))
            .transpose()?
            .unwrap_or_default(),
        base: base.to_owned(),
        baseline,
        quality_baseline,
        retries: number(p, "retries", 0, 2, 0)?,
        autonomous: p
            .get("autonomous")
            .map(|v| v.as_bool().context("autonomous must be boolean"))
            .transpose()?
            .unwrap_or(true),
        quality,
        test_plan,
        tasks: tasks(s, dir, p, &image)?,
        combined: None,
        candidate: None,
        impact: Value::Null,
        steps: vec![],
        run: None,
        evidence: None,
        receipt: Value::Null,
        review: Value::Null,
        diagnostic: Value::Null,
        undo: None,
        history: vec![],
    };
    transaction::snapshot(&s.ws, base)?;
    Ok(goal)
}

fn deadline(p: &Value) -> Result<u64> {
    now()
        .checked_add(1000 * number(p, "seconds", 1, 3600, 900)?)
        .context("lease overflow")
}

fn owns(t: &Task, agent: &str, p: &Value) -> Result<()> {
    let lease = field(p, "lease")?;
    ensure!(
        t.owner.as_deref() == Some(agent)
            && t.expires > now()
            && hex(lease, 32)
            && t.lease_hash.as_deref() == Some(sha256_hex(lease.as_bytes()).as_str()),
        "conflict: wrong owner, invalid lease or lease expired"
    );
    Ok(())
}

fn proposal(s: &Service, dir: &Path, t: &mut Task, agent: &str, p: &Value) -> Result<()> {
    let edits = match p.get("edits") {
        Some(v) => v.clone(),
        None => storage::edits(
            dir,
            t.draft.as_deref().context("supply edits for this task")?,
        )?,
    };
    let fields = scope(&edits)?;
    if t.scope.is_empty() {
        let target = t.target.as_deref().context("missing edit scope")?;
        for e in edits.as_array().context("invalid edits")? {
            ensure!(
                e.get("target").is_some() && destination(e)? == target,
                "edit outside assigned object"
            );
        }
    } else {
        ensure!(
            fields == t.scope,
            "edit operations or field scope differ from the requirement"
        );
    }
    let (_, _, report) = transaction::proposal(
        &s.ws,
        s.data.as_deref(),
        &json!({"edits":edits,"base":p["base"]}),
    )?;
    ensure!(
        report["candidate"] == p["candidate"],
        "conflict: wrong task candidate"
    );
    let key = storage::put_edits(dir, &edits)?;
    transaction::snapshot(&s.ws, field(p, "base")?)?;
    owns(t, agent, p)?;
    let candidate = field(p, "candidate")?.to_owned();
    if t.draft.as_ref() != Some(&key) || t.draft_candidate.as_ref() != Some(&candidate) {
        t.checkpoint = None;
    }
    t.draft = Some(key);
    t.draft_candidate = Some(candidate);
    t.impact = impact(&report["impact"]);
    Ok(())
}

fn checkpoint(ws: &Workspace, p: &Value) -> Result<String> {
    let id = field(p, "checkpoint")?;
    ensure!(hex(id, 64), "invalid session checkpoint");
    let dir = transaction::folder(&transaction::home(ws)?, "sessions")?;
    let raw = read_bounded(&dir.join(format!("{id}.json")), 32 << 20)?;
    ensure!(sha256_hex(&raw) == id, "session checkpoint changed");
    let record: Value = serde_json::from_slice(&raw)?;
    let plan = &record["plan"];
    ensure!(
        plan["base"] == p["base"]
            && plan["edits"] == p["edits"]
            && plan["candidate"] == p["candidate"],
        "conflict: checkpoint belongs to another draft"
    );
    Ok(id.to_owned())
}

pub(super) fn edit_task(
    s: &Service,
    dir: &Path,
    g: &mut Goal,
    op: &str,
    p: &Value,
) -> Result<Option<String>> {
    ensure!(
        g.phase == Phase::Work,
        "conflict: goal is not accepting task changes"
    );
    let agent = field(p, "agent")?;
    ensure!(
        agent != g.reviewer && storage::authenticate(dir, p)? != g.reviewer_hash,
        "reviewer cannot author changes"
    );
    let i = g.task_index(p)?;
    ensure!(
        g.ready(&g.tasks[i]),
        "conflict: task dependencies not submitted"
    );
    transaction::snapshot(&s.ws, &g.base)?;
    let t = &mut g.tasks[i];
    ensure!(
        p["serial"].as_u64() == Some(t.serial) && t.candidate.is_none(),
        "conflict: task changed, refresh director.context"
    );
    let mut issued = None;
    if op == "claim" {
        ensure!(
            t.expires <= now() || (t.lease_hash.is_none() && t.reserved.as_deref() == Some(agent)),
            "conflict: task leased or reserved for another collaborator"
        );
        let key = sessions::id()?;
        t.expires = deadline(p)?;
        t.owner = Some(agent.to_owned());
        t.reserved = None;
        t.lease_hash = Some(sha256_hex(key.as_bytes()));
        issued = Some(key);
    } else {
        owns(t, agent, p)?;
        match op {
            "renew" => t.expires = deadline(p)?,
            "release" => {
                if ["base", "edits", "candidate", "checkpoint"]
                    .iter()
                    .any(|k| p.get(*k).is_some())
                {
                    ensure!(
                        p["base"] == g.base
                            && p.get("edits").is_some()
                            && p["candidate"].is_string(),
                        "handoff a complete base, edits and candidate"
                    );
                    proposal(s, dir, t, agent, p)?;
                    if p.get("checkpoint").is_some() {
                        t.checkpoint = Some(checkpoint(&s.ws, p)?);
                    }
                    owns(t, agent, p)?;
                }
                t.next = Some(text(&p["next"], 512)?);
                t.expires = if p.get("to").is_some() {
                    let to = field(p, "to")?;
                    ensure!(
                        to != agent
                            && to != g.reviewer
                            && storage::identity(dir, to)? != g.reviewer_hash,
                        "choose another registered author"
                    );
                    t.reserved = Some(to.to_owned());
                    deadline(p)?
                } else {
                    ensure!(
                        p.get("seconds").is_none(),
                        "seconds requires a handoff recipient"
                    );
                    0
                };
                t.owner = None;
                t.lease_hash = None;
            }
            "submit" => {
                ensure!(p["base"] == g.base, "conflict: wrong task base");
                proposal(s, dir, t, agent, p)?;
                t.candidate = t.draft_candidate.take();
                t.expires = 0;
                t.lease_hash = None;
                t.next = None;
            }
            _ => bail!("unknown task operation"),
        }
    }
    t.serial += 1;
    Ok(issued)
}

pub(super) fn reopen(s: &Service, g: &mut Goal, p: &Value) -> Result<()> {
    ensure!(
        matches!(
            g.phase,
            Phase::Work
                | Phase::Conflict
                | Phase::Combined
                | Phase::Failed
                | Phase::Rejected
                | Phase::Review
                | Phase::Approved
        ) || (g.phase == Phase::Testing && verify::finished(s, g)?),
        "conflict: cannot reopen while a job is active or after a write"
    );
    let reason = text(&p["reason"], 512)?;
    transaction::snapshot(&s.ws, &g.base)?;
    let i = g.task_index(p)?;
    let mut reset = BTreeSet::from([g.tasks[i].id.clone()]);
    // Edges always point to an earlier task. Reset downstream leases even
    // when somebody already has a local draft based on the previous design.
    for task in &mut g.tasks[i..] {
        if reset.contains(&task.id) || task.after.iter().any(|id| reset.contains(id)) {
            reset.insert(task.id.clone());
            task.serial += 1;
            task.owner = None;
            task.lease_hash = None;
            task.reserved = None;
            task.expires = 0;
            task.next = Some(reason.clone());
            task.checkpoint = None;
            task.draft_candidate = None;
            task.candidate = None;
        }
    }
    g.diagnostic =
        json!({"reason":reason,"reset":reset,"previousJob":g.run.as_ref().map(|r| &r.id)});
    g.phase = Phase::Work;
    g.combined = None;
    g.candidate = None;
    g.impact = Value::Null;
    g.steps.clear();
    g.run = None;
    g.evidence = None;
    g.receipt = Value::Null;
    g.review = Value::Null;
    Ok(())
}

fn merged(s: &Service, dir: &Path, g: &Goal) -> Result<Value> {
    let mut plans = vec![];
    let mut count = 0;
    let mut bytes = 0;
    for t in &g.tasks {
        let candidate = t.candidate.as_deref().context("missing task candidate")?;
        let edits = storage::edits(dir, t.draft.as_deref().context("missing task edits")?)?;
        count += edits.as_array().context("invalid edits")?.len();
        bytes += serde_json::to_vec(&edits)?.len();
        ensure!(
            count <= 160 && bytes <= MAX_EDITS_BYTES,
            "combined edits exceed the 160 edit or 14 MiB limit"
        );
        plans.push(json!({"base":g.base,"edits":edits,"candidate":candidate}));
    }
    if plans.len() == 1 {
        let (_, _, mut report) = transaction::proposal(&s.ws, s.data.as_deref(), &plans[0])?;
        ensure!(
            report["candidate"] == plans[0]["candidate"],
            "conflict: task revision changed"
        );
        report["edits"] = plans[0]["edits"].take();
        report["ok"] = json!(true);
        return Ok(report);
    }
    sessions::combine(s, &json!({"base":g.base,"plans":plans}))
}

pub(super) fn combine(s: &Service, dir: &Path, g: &mut Goal) -> Result<()> {
    ensure!(
        g.phase == Phase::Work && g.tasks.iter().all(|t| t.candidate.is_some() && g.ready(t)),
        "conflict: submit every task before combining"
    );
    transaction::snapshot(&s.ws, &g.base)?;
    let report = match merged(s, dir, g) {
        Ok(v) if v["ok"] == true => v,
        Ok(v) => {
            let conflicts = v["conflicts"]
                .as_array()
                .context("missing merge diagnostics")?
                .iter()
                .map(|c| {
                    json!({"left":c["left"],"right":c["right"],
                    "reason":short(c["reason"].as_str().unwrap_or("incompatible edits"))})
                })
                .collect::<Vec<_>>();
            g.diagnostic = json!({"kind":"combine","conflicts":conflicts});
            g.phase = Phase::Conflict;
            return Ok(());
        }
        Err(e) => {
            transaction::snapshot(&s.ws, &g.base)?;
            g.diagnostic = json!({"kind":"combine","reason":short(&format!("{e:#}"))});
            g.phase = Phase::Conflict;
            return Ok(());
        }
    };
    let image = sessions::snapshot(&s.ws, s.data.as_deref(), &report)?;
    let steps = verify::steps(&image, g.quality)?;
    if g.quality {
        ensure!(
            quality::goal_baseline(&s.ws, &image, None, g.quality_baseline.as_deref())?
                == g.quality_baseline,
            "conflict: the candidate requires a different quality baseline"
        );
    }
    assets::recheck(&s.ws, &image, &report["edits"])?;
    if !g.test_plan.is_empty() {
        let expected = g
            .test_plan
            .iter()
            .filter_map(|entry| entry["method"].as_str())
            .collect::<Vec<_>>();
        ensure!(
            steps == expected,
            "conflict: candidate differs from the planned test coverage"
        );
    }
    if let Some(id) = &g.baseline {
        ensure!(
            image.acceptance() == transaction::snapshot(&s.ws, &g.base)?.acceptance(),
            "baseline requires the same acceptance set"
        );
        ensure!(
            steps.iter().any(|m| m == "test.suite") && hex(id, 64),
            "invalid simulation baseline"
        );
    }
    transaction::snapshot(&s.ws, &g.base)?;
    g.phase = Phase::Combined;
    g.candidate = Some(image.revision());
    g.combined = Some(storage::put_edits(dir, &report["edits"])?);
    g.impact = impact(&report["impact"]);
    g.steps = steps;
    g.diagnostic = Value::Null;
    Ok(())
}
