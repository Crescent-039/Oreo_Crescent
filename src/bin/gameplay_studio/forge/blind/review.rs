//! Analysis consumes the completed private trace, never the other way around.
//! Content-based record identifiers avoid collecting player names or tokens.
use super::*;
mod branches;
use std::cmp::Reverse;

fn folder(ws: &Workspace) -> Result<PathBuf> {
    transaction::folder(&transaction::home(ws)?, "blind")
}
fn read(ws: &Workspace, id: &str) -> Result<Value> {
    pack::valid_id(id)?;
    let path = folder(ws)?.join(format!("{id}.json"));
    ensure!(plain(&path)?.is_file(), "missing playback");
    let bytes = read_bounded(&path, 2 << 20)?;
    ensure!(sha256_hex(&bytes) == id, "playback changed");
    let data: Value = serde_json::from_slice(&bytes)?;
    ensure!(data["schema"] == 1, "wrong playback format");
    Ok(data)
}

fn digest(rows: &[Value], clock: &Value) -> Result<String> {
    // Compare every displayed screen, click, command receipt and friendly
    // unit position. The choice rationale and wall clock are non-game inputs.
    let samples = rows
        .iter()
        .map(|v| {
            json!([
                v["frame"],
                v["screen"],
                v["choice"],
                v["sent"],
                v["observation"],
                v["passed"]
            ])
        })
        .collect::<Vec<_>>();
    Ok(sha256_hex(&serde_json::to_vec(&(
        samples,
        &clock["firstVisible"],
    ))?))
}

fn stats(spec: &Setup, rows: &[Value], clock: &Value, outcome: &str, frames: u64) -> Value {
    let mut attempts = 0;
    let mut ignored = 0;
    let mut repeated = 0;
    let mut prior: Option<Value> = None;
    let mut first_command = Value::Null;
    let mut reached: BTreeMap<String, u64> = BTreeMap::new();
    for (text, tick) in clock["firstVisible"].as_object().into_iter().flatten() {
        let Some(n) = tick.as_u64() else { continue };
        for marker in &spec.markers {
            if text.contains(marker) {
                let frame = reached.entry(marker.clone()).or_insert(n);
                *frame = (*frame).min(n);
            }
        }
    }
    let mut stalls = BTreeMap::new();
    let mut moving = BTreeSet::new();
    let mut longest = Value::Null;
    let mut duration = 0;
    let mut hidden = BTreeSet::new();
    let mut covered = 0usize;
    for row in rows {
        let at = row["frame"].as_u64().unwrap_or_default();
        let sent = row["sent"]
            .as_array()
            .is_some_and(|a| a.iter().any(|r| r["command"].is_string()));
        if row["choice"].is_number() || matches!(row["op"].as_str(), Some("key" | "click")) {
            attempts += 1;
            if !sent {
                ignored += 1;
                if prior.as_ref() == Some(&row["point"]) {
                    repeated += 1;
                }
                prior = Some(row["point"].clone());
            } else {
                if first_command.is_null() {
                    first_command = json!(at)
                }
                prior = None;
            }
        }
        for item in row["obscured"].as_array().into_iter().flatten() {
            if let Some(name) = item["widget"].as_str() {
                hidden.insert(name.to_owned());
                covered += 1;
            }
        }
        for label in row["screen"]["labels"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
        {
            for m in &spec.markers {
                if label.contains(m) {
                    let first = reached.entry(m.clone()).or_insert(at);
                    *first = (*first).min(at);
                }
            }
        }
        let mut present = BTreeSet::new();
        for unit in row["observation"]["own"].as_array().into_iter().flatten() {
            if unit["mobile"] != true
                || !spec.focus.is_empty()
                    && !spec.focus.iter().any(|f| {
                        unit["type"]
                            .as_str()
                            .is_some_and(|s| s.eq_ignore_ascii_case(f))
                    })
            {
                continue;
            }
            let cell = &unit["cell"];
            if spec.destination.is_some_and(|[x, y, a, b]| {
                cell[0]
                    .as_u64()
                    .is_some_and(|c| (u64::from(x)..=u64::from(a)).contains(&c))
                    && cell[1]
                        .as_u64()
                        .is_some_and(|c| (u64::from(y)..=u64::from(b)).contains(&c))
            }) {
                continue;
            }
            let Some(id) = unit["id"].as_u64() else {
                continue;
            };
            present.insert(id);
            let (last, first) = stalls.entry(id).or_insert((cell.clone(), at));
            if *last != *cell {
                *last = cell.clone();
                *first = at;
                moving.insert(id);
            }
            // In a generic match a parked construction vehicle is not
            // evidence that the player got stuck. With a specific focus
            // include even a convoy that never left its starting cell.
            if spec.focus.is_empty() && !moving.contains(&id) {
                continue;
            }
            let elapsed = at.saturating_sub(*first);
            if elapsed > duration && elapsed >= u64::from(spec.interval) * 2 {
                duration = elapsed;
                longest = json!({"from":first,"through":at,"frames":elapsed,"cell":cell,"actor":id,"type":unit["type"]});
            }
        }
        stalls.retain(|id, _| present.contains(id));
    }
    json!({"firstCommand":first_command,"firstObjective":spec.markers.first().and_then(|s|reached.get(s)),
        "firstMarker":reached.values().min(),"markers":reached, "focus":spec.focus,"destination":spec.destination,
        "wonAt":(outcome=="won").then_some(frames),"attempts":attempts,"unsubmitted":ignored,
        "repeatedUnsubmitted":repeated,"longestStationarySample":longest,"coveredSamples":covered,"hiddenWidgets":hidden,
        "observedThrough":clock["through"],"limited":clock["limited"],
        "scope":"Markers are first visible labels on observed HUD frames. The first marker defines firstObjective. Without focus only previously moving units count. A stop can also be deliberate. A sent command is not proof that the simulation accepted it."})
}

pub(super) fn publish(
    ws: &Workspace,
    spec: &Setup,
    mode: &str,
    plan: &Script,
    run: &Value,
) -> Result<Value> {
    ensure!(
        run["ok"] == true && run["compiled"] == true && run["healthy"] == true,
        "incomplete or unhealthy compiled game: {}",
        run["report"]
    );
    let report = &run["report"];
    let frames = report["frames"]
        .as_u64()
        .context("missing match duration")?;
    let outcome = field(report, "result")?;
    let input = &run["probe"]["player"];
    let rows = input["steps"]
        .as_array()
        .context("missing player evidence")?;
    ensure!(
        !rows.is_empty()
            && rows.len() <= plan.inputs.len()
            && input["size"] == json!(spec.size)
            && rows
                .iter()
                .zip(&plan.inputs)
                .all(|(v, e)| v["passed"] == true
                    && v["frame"] == e.frame
                    && v["observed"] == e.frame),
        "invalid player evidence: {}",
        rows.iter()
            .find(|r| r["passed"] != true)
            .map_or("no observation", |r| r["error"]
                .as_str()
                .unwrap_or("input error"))
    );
    if rows.len() < plan.inputs.len() {
        ensure!(
            run["ended"] == true && u64::from(plan.inputs[rows.len()].frame) + 2 >= frames,
            "missing scheduled observations"
        );
    }
    if mode == "reference" {
        ensure!(
            input["passed"] == true
                && rows.len() == plan.inputs.len()
                && rows
                    .iter()
                    .any(|r| r["sent"].as_array().is_some_and(|a| !a.is_empty())),
            "reference route must actually execute all inputs"
        );
    } else {
        ensure!(
            rows.iter().all(|r| r["screen"]["labels"].is_array()
                && r["screen"]["buttons"].is_array()
                && r["observation"]["frame"] == r["frame"]),
            "missing visible journey"
        );
    }
    let clock = &input["clock"];
    let trace = digest(rows, clock)?;
    let metrics = stats(spec, rows, clock, outcome, frames);
    let outcome = if outcome == "quit" { "limit" } else { outcome };
    let summary = json!({"ok":true,"outcome":outcome,"won":outcome=="won","frames":frames,"mode":mode,
        "package":spec.package,"map":spec.map,"seed":spec.seed,"turns":rows.len(),"metrics":metrics,"traceDigest":trace});
    let payload = json!({"schema":1,"setup":spec,"summary":summary,"trace":rows,"captionClock":clock,
        "reference":if mode=="reference"{json!(plan.inputs)}else{Value::Null}});
    let bytes = serde_json::to_vec(&payload)?;
    ensure!(bytes.len() <= 2 << 20, "oversized recording");
    let id = sha256_hex(&bytes);
    let root = folder(ws)?;
    let dest = root.join(format!("{id}.json"));
    let mut tmp = tempfile::NamedTempFile::new_in(&root)?;
    tmp.write_all(&bytes)?;
    tmp.as_file().sync_all()?;
    if let Err(e) = tmp.persist_noclobber(&dest) {
        ensure!(
            e.error.kind() == std::io::ErrorKind::AlreadyExists && read(ws, &id)? == payload,
            "playback could not be saved"
        );
    }
    let mut reply = summary;
    reply["id"] = json!(id);
    Ok(reply)
}
pub(in super::super) fn report(s: &Service, p: &Value) -> Result<Value> {
    let id = field(p, "id")?;
    let d = read(&s.ws, id)?;
    let mut v = d["summary"].clone();
    v["setup"] = d["setup"].clone();
    v["id"] = json!(id);
    ensure!(
        p.get("trace").is_none_or(Value::is_boolean),
        "expected trace boolean"
    );
    if p["trace"] == true {
        v["trace"] = d["trace"].clone();
        v["captionClock"] = d["captionClock"].clone();
    }
    Ok(v)
}

pub(in super::super) fn list(s: &Service, p: &Value) -> Result<Value> {
    let n = number(p, "limit", 1, 96, 20)? as usize;
    let mut records = vec![];
    for file in fs::read_dir(folder(&s.ws)?)? {
        let file = file?;
        if !file.file_type()?.is_file() {
            continue;
        }
        let name = file.file_name();
        let Some(id) = name
            .to_str()
            .and_then(|s| s.strip_suffix(".json"))
            .filter(|id| pack::valid_id(id).is_ok())
        else {
            continue;
        };
        records.push((Reverse(file.metadata()?.modified()?), id.to_owned()));
    }
    records.sort();
    let total = records.len();
    let mut items = vec![];
    for (_, id) in records.into_iter().take(n) {
        let mut v = match read(&s.ws, &id) {
            Ok(d) => d["summary"].clone(),
            Err(_) => json!({"corrupt":true}),
        };
        v["id"] = json!(id);
        items.push(v);
    }
    Ok(json!({"total":total,"items":items}))
}

pub(in super::super) fn replay(s: &mut Service, p: &Value) -> Result<Value> {
    let id = field(p, "id")?;
    let d = read(&s.ws, id)?;
    let spec: Setup = serde_json::from_value(d["setup"].clone())?;
    let archive = load(&s.ws, &spec.package)?;
    let route = d["trace"].as_array().context("empty journey")?;
    let mode = field(&d["summary"], "mode")?;
    let script = if !d["reference"].is_null() {
        spec.script(&d["reference"])?
    } else {
        let inputs = route
            .iter()
            .map(|r| {
                json!({"frame":r["frame"],"op":"turn",
            "turn":{"policy":"manual","choice":r["choice"]}})
            })
            .collect::<Vec<_>>();
        spec.script(&json!(inputs))?
    };
    let game = spec.execute(s, &archive, &script)?;
    let new = publish(
        &s.ws,
        &spec,
        if mode == "reference" { mode } else { "replay" },
        &script,
        &game,
    )?;
    let matches = ["traceDigest", "frames", "outcome"]
        .iter()
        .all(|k| new[*k] == d["summary"][*k]);
    Ok(
        json!({"ok":matches,"id":id,"replay":new["id"],"outcome":new["outcome"],"traceDigest":new["traceDigest"],
        "sameJourney":new["traceDigest"]==d["summary"]["traceDigest"],"sameDuration":new["frames"]==d["summary"]["frames"]}),
    )
}

fn hint(rows: &[Value], plugin: &str, q: &Value) -> Result<Value> {
    object(q, "widget contains?")?;
    let name = field(q, "widget")?;
    let pattern = if q.get("contains").is_some() {
        field(q, "contains")?
    } else {
        ""
    };
    let mut covered = Value::Null;
    let mut first = Value::Null;
    let mut rendered = false;
    for row in rows {
        if covered.is_null()
            && let Some(blocked) = row["obscured"].as_array().and_then(|xs| {
                xs.iter()
                    .find(|n| n["widget"] == name && n["plugin"] == plugin)
            })
        {
            covered = json!({"frame":row["frame"],"reason":blocked["reason"],"by":blocked["by"]});
        }
        for caption in row["captions"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|v| v["id"] == name && v["plugin"] == plugin)
        {
            rendered = true;
            if first.is_null()
                && caption["text"]
                    .as_str()
                    .is_some_and(|s| s.contains(pattern))
            {
                first = row["frame"].clone();
            }
        }
    }
    let status = if !first.is_null() {
        "visible"
    } else if !covered.is_null() {
        "obscured"
    } else if rendered {
        "missing_text"
    } else {
        "not_observed"
    };
    Ok(json!({"widget":name,"status":status,"firstVisible":first,"blocker":covered}))
}

fn classify(
    won: bool,
    barrier: bool,
    control_wins: usize,
    control_losses: usize,
    blind_wins: usize,
) -> &'static str {
    if won {
        "completed"
    } else if barrier && (control_wins + blind_wins) > 0 {
        "contradictory_evidence"
    } else if barrier && control_losses >= 2 {
        "blocked_under_static_footprints"
    } else if control_wins + blind_wins > 0 {
        "route_exists_not_completed"
    } else {
        "undetermined"
    }
}

// References often omit analysis filters. A later playback may be the first
// to declare the goal, so resolve it across the group before searching the map.
fn include_setup(common: &mut Option<Setup>, setup: &Setup) -> Result<()> {
    let Some(first) = common else {
        *common = Some(setup.clone());
        return Ok(());
    };
    ensure!(
        first.package == setup.package
            && first.map == setup.map
            && first.plugin == setup.plugin
            && first.size == setup.size
            && first.seed == setup.seed
            && first.frames == setup.frames,
        "mismatched package, map, seed, plugin, duration or resolution"
    );
    if let Some(goal) = setup.destination {
        ensure!(
            first.destination.is_none_or(|prior| prior == goal),
            "mismatched playback destinations"
        );
        first.destination = Some(goal);
    }
    Ok(())
}

fn route_request(path: &Value, setup: &Setup) -> Result<Value> {
    let mut request = path.clone();
    if let Some(goal) = setup.destination {
        let fields = request.as_object_mut().context("expected route object")?;
        let goal = json!(goal);
        ensure!(
            fields.get("destination").is_none_or(|d| *d == goal),
            "route.destination must match the playback destination"
        );
        fields.insert("destination".into(), goal);
    }
    Ok(request)
}

pub(in super::super) fn assess(s: &Service, p: &Value) -> Result<Value> {
    let ids = p["ids"].as_array().context("expected playback ids")?;
    ensure!(
        (1..=16).contains(&ids.len()),
        "use 1..16 distinct playbacks"
    );
    let expect = p
        .get("hints")
        .map(|v| v.as_array().context("expected hints"))
        .transpose()?
        .map(Vec::as_slice)
        .unwrap_or_default();
    ensure!(expect.len() <= 24, "too many hints");
    let mut ids_seen = BTreeSet::new();
    let mut common = None;
    let mut results = vec![];
    let mut passing = 0;
    let branches = branches::parse(p)?;
    let mut wins = 0;
    let mut losses = 0;
    let mut proven_wins = BTreeSet::new();
    let mut proven_losses = BTreeSet::new();
    for id in ids {
        let id = id.as_str().context("expected playback identifier")?;
        ensure!(ids_seen.insert(id), "duplicate playback");
        let run = read(&s.ws, id)?;
        let setup: Setup = serde_json::from_value(run["setup"].clone())?;
        include_setup(&mut common, &setup)?;
        let mut item = run["summary"].clone();
        ensure!(
            item["mode"] != "replay",
            "a replay is not a separate player"
        );
        let rows = run["trace"].as_array().context("missing playback")?;
        if item["mode"] == "reference" {
            ensure!(
                rows.iter()
                    .any(|r| r["sent"].as_array().is_some_and(|xs| !xs.is_empty())),
                "empty reference"
            );
            let verified = branches::confirmed(&branches, &setup.plugin, rows);
            item["confirmedRoute"] = json!(verified);
            if item["won"] == true {
                wins += 1;
                proven_wins.extend(verified);
            } else if item["outcome"] == "lost" {
                losses += 1;
                proven_losses.extend(verified);
            }
        } else {
            passing += usize::from(item["won"] == true);
            item["hints"] = json!(
                expect
                    .iter()
                    .map(|q| hint(rows, &setup.plugin, q))
                    .collect::<Result<Vec<_>>>()?
            );
        }
        item["id"] = json!(id);
        results.push(item)
    }
    let blind = results.iter().filter(|v| v["mode"] != "reference").count();
    ensure!(blind > 0, "no blind playbacks");
    let mut route = Value::Null;
    if let Some(path) = p.get("route") {
        let setup = common.context("missing playback setup")?;
        let request = route_request(path, &setup)?;
        let archive = load(&s.ws, &setup.package)?;
        let bytes = pack::map_bytes(&archive.image, &setup.map)?;
        let data = simulation::data_dir(&s.ws, s.data.as_deref())?;
        route = maps::blind_routes(bytes, &data, &request)?;
        route["mapSha256"] = json!(sha256_hex(bytes));
    }
    for row in &mut results {
        if row["mode"] != "reference" {
            row["finding"] = json!(classify(
                row["won"] == true,
                route["footprintBarrier"] == true,
                wins,
                if proven_losses.len() == branches.len() {
                    proven_losses.len()
                } else {
                    0
                },
                passing
            ));
        }
    }
    Ok(
        json!({"ok":true,"players":blind,"wins":passing,"controlWins":wins,"controlLosses":losses,
        "wonRoutes":proven_wins,"lostRoutes":proven_losses,"requiredRoutes":branches.len(),
        "route":route,"runs":results,"automaticChanges":false,
        "limits":"A win proves possibility, not why another player failed. A barrier requires all declared routes (at least two) to lose, with a sent action and a separate visible confirmation per route. Static footprints only, under the stated movement model."}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn crossing(options: Value) -> Result<Setup> {
        settings("pack", "project/pass.map", "convoy".into(), &options)
    }

    #[test]
    fn route_inherits_the_whole_goal_even_when_references_come_first() -> Result<()> {
        let reference = crossing(json!({}))?;
        let player = crossing(json!({"destination":[80,65,88,67],"focus":["TRUCKB"],
            "start":12,"interval":50}))?;
        let point = json!({"from":[51,66],"to":[84,66]});
        let full = json!({"from":[51,66],"to":[84,66],"destination":[80,65,88,67]});
        for group in [
            [&reference, &reference, &player, &player, &player],
            [&player, &player, &player, &reference, &reference],
        ] {
            let mut common = None;
            for setup in group {
                include_setup(&mut common, setup)?;
            }
            let setup = common.unwrap();
            assert_eq!(route_request(&point, &setup)?, full);
            assert_eq!(route_request(&full, &setup)?, full);
        }
        assert_eq!(route_request(&point, &reference)?, point);
        assert_eq!(route_request(&full, &reference)?, full);
        Ok(())
    }

    #[test]
    fn conflicting_playback_or_route_goals_are_rejected() -> Result<()> {
        let player = crossing(json!({"destination":[80,65,88,67]}))?;
        let single = crossing(json!({"destination":[84,66,84,66]}))?;
        for (a, b) in [(&player, &single), (&single, &player)] {
            let mut common = None;
            include_setup(&mut common, a)?;
            include_setup(&mut common, &crossing(json!({}))?)?;
            assert!(include_setup(&mut common, b).is_err());
            let route = json!({"from":[51,66],"to":[84,66],"destination":b.destination});
            assert!(route_request(&route, a).is_err());
        }
        assert!(route_request(&Value::Null, &player).is_err());
        Ok(())
    }

    #[test]
    fn unsuccessful_exploration_does_not_prove_a_barrier() {
        assert_eq!(classify(false, false, 0, 3, 0), "undetermined");
        assert_eq!(classify(false, true, 0, 1, 0), "undetermined");
        assert_eq!(
            classify(false, true, 0, 2, 0),
            "blocked_under_static_footprints"
        );
        assert_eq!(
            classify(false, false, 1, 0, 0),
            "route_exists_not_completed"
        );
        assert_eq!(classify(false, true, 1, 2, 0), "contradictory_evidence");
    }
    #[test]
    fn a_reference_to_text_does_not_count_as_a_visible_hint() -> Result<()> {
        let rows = [
            json!({"frame":30,"captions":[{"id":"hint","plugin":"a","text":"go..."}],
            "obscured":[{"widget":"hint","plugin":"b","by":"modal","reason":"covered"}]}),
        ];
        let q = json!({"widget":"hint","contains":"north"});
        assert_eq!(hint(&rows, "a", &q)?["status"], "missing_text");
        assert_eq!(hint(&rows, "b", &q)?["status"], "obscured");
        assert_eq!(hint(&rows, "c", &q)?["status"], "not_observed");
        Ok(())
    }
}
