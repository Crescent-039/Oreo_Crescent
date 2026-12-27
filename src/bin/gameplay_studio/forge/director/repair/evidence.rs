//! The executor can only propose edits, never the checks or test order.
//! Approval is bound to the same pre-fix observations, artifact, executable,
//! candidate bytes and criteria, including under the project writer lock.
use super::*;

fn scoped(
    s: &Service,
    t: &Repair,
    edits: &Value,
    expected: &str,
) -> Result<(Image, Image, Vec<String>)> {
    let entries = edits.as_array().context("expected patch array")?;
    ensure!(
        !entries.is_empty()
            && entries.iter().all(|v| !matches!(
                v["op"].as_str(),
                Some("quality" | "scenario" | "acceptance" | "plugin" | "manifest")
            )),
        "protected acceptance edit"
    );
    let (a, b, report) = transaction::proposal(
        &s.ws,
        s.data.as_deref(),
        &json!({"base":t.base,"edits":edits}),
    )?;
    ensure!(
        report["candidate"] == expected
            && a.acceptance() == t.acceptance
            && b.acceptance() == t.acceptance
            && a.roles == b.roles
            && report["acceptanceChanged"] == false,
        "conflict: acceptance or candidate changed"
    );
    let paths = a.diffs(&b);
    ensure!(
        !paths.is_empty() && paths.is_subset(&t.scope),
        "repair exceeds the permitted file list"
    );
    assets::recheck(&s.ws, &b, edits)?;
    Ok((a, b, paths.into_iter().collect()))
}

pub(super) fn propose(s: &Service, dir: &Path, t: &mut Repair, p: &Value) -> Result<Image> {
    ensure!(p["base"] == t.base, "conflict: wrong repair base");
    let options = p["options"].as_array().context("expected repair options")?;
    ensure!(
        !options.is_empty() && t.options.len() + options.len() <= t.limit,
        "candidate budget exceeded"
    );
    let mut seen = t
        .options
        .iter()
        .map(|o| o.candidate.clone())
        .collect::<BTreeSet<_>>();
    let mut proposals = Vec::with_capacity(options.len());
    for option in options {
        object(option, "hypothesis edits candidate")?;
        let candidate = field(option, "candidate")?;
        ensure!(
            hex(candidate, 64) && seen.insert(candidate.to_owned()),
            "duplicate repair candidate"
        );
        let hypothesis = text(&option["hypothesis"], 512)?;
        let (_, _, paths) = scoped(s, t, &option["edits"], candidate)?;
        proposals.push((hypothesis, candidate, paths, &option["edits"]));
    }
    // Scope checks may take time. Pin runtime and quality after validating
    // the entire batch, before recording any edits or charging an attempt.
    let img = runner::admit(s, t, Phase::Testing)?;
    ensure!(now() < t.deadline, "repair submission deadline passed");
    for (hypothesis, candidate, paths, edits) in proposals {
        t.options.push(Patch {
            hypothesis,
            edits: storage::put_edits(dir, edits)?,
            by: field(p, "agent")?.to_owned(),
            candidate: candidate.to_owned(),
            paths,
        });
    }
    t.index += 1;
    t.phase = Phase::Testing;
    t.reason.clear();
    Ok(img)
}

pub(super) fn candidate(s: &Service, dir: &Path, t: &Repair) -> Result<(Image, Image, Value)> {
    let option = t.patch().context("missing repair option")?;
    let edits = storage::edits(dir, &option.edits)?;
    let (a, b, paths) = scoped(s, t, &edits, &option.candidate)?;
    ensure!(option.paths == paths, "conflict: patch scope changed");
    Ok((a, b, edits))
}

fn receipt(s: &Service, t: &Repair, row: &Receipt, rev: &str) -> Result<Value> {
    let v = jobs::repair_receipt(s, &t.id, &row.id, &row.digest)?;
    ensure!(
        v["digest"] == row.digest
            && v["base"] == t.base
            && v["revision"] == rev
            && v["id"] == row.id
            && v["current"] == true,
        "conflict: repair job identity changed"
    );
    Ok(v)
}

pub(super) fn seal(s: &Service, t: &Repair, img: &Image) -> Result<(String, Value)> {
    ensure!(
        board::runtime(s, img)? == t.runtime,
        "conflict: runtime changed"
    );
    let mut failures = vec![];
    let mut signature = Value::Null;
    for row in t
        .runs
        .iter()
        .filter(|v| v.index == 0 && v.outcome == "content")
    {
        let stat = receipt(s, t, row, &t.base)?;
        let observation = jobs::run(s, "result", &json!({"id":row.id,"step":0}))?;
        let v = &observation["result"];
        ensure!(
            stat["state"] == "failed"
                && observation["ok"] == false
                && observation["method"] == "repair.check"
                && v["revision"] == t.base
                && v["acceptance"] == t.acceptance
                && v["probe"] == t.primary
                && v["signature"].is_string()
                && v["ok"] == false
                && stat["results"][0]["sha256"] == row.detail["observation"]
                && (signature.is_null() || signature == v["signature"]),
            "conflict: original failing observation changed"
        );
        signature = v["signature"].clone();
        if row.stage == Phase::Confirming && t.primary["kind"] == "scenario" {
            let m = jobs::run(s, "result", &json!({"id":row.id,"step":1}))?;
            ensure!(
                m["method"] == "test.minimize"
                    && m["result"]["verified"] == true
                    && m["result"]["failure"] == v["first"],
                "conflict: reduced case mismatch"
            );
        }
        failures.push(json!({"job":row.id,"sha256":stat["results"][0]["sha256"]}));
    }
    ensure!(failures.len() == 2, "missing independent reproduction");
    let rev = img.revision();
    let row = t.runs.last().context("missing repair result")?;
    let stat = receipt(s, t, row, &rev)?;
    let rows = stat["results"]
        .as_array()
        .context("missing repair receipts")?;
    ensure!(
        row.index == t.index
            && row.outcome == "passed"
            && stat["state"] == "passed"
            && stat["ok"] == true
            && stat["total"] == rows.len()
            && stat["finished"] == stat["total"],
        "incomplete verification"
    );
    let probes = std::iter::once(&t.primary)
        .chain(&t.related)
        .collect::<Vec<_>>();
    let mut expected = probes.clone();
    expected.extend(probes.iter().copied().filter(|p| p["kind"] == "binding"));
    let mut count = 0;
    let mut checks = vec![];
    let mut id = String::new();
    let mut verified = false;
    let mut played = false;
    let mut required = verify::steps(img, img.files.contains_key(quality::POLICY))?
        .into_iter()
        .collect::<BTreeSet<_>>();
    for (i, r) in rows.iter().enumerate() {
        let data = jobs::run(s, "result", &json!({"id":row.id,"step":i}))?;
        let v = &data["result"];
        let method = field(&data, "method")?;
        ensure!(
            method == r["method"] && data["ok"] == true && r["ok"] == true && r["index"] == i,
            "unsuccessful repair receipt at {i}"
        );
        match method {
            "repair.check" => {
                let want = expected.get(count).context("unexpected probe")?;
                ensure!(
                    v["ok"] == true
                        && v["revision"] == rev
                        && v["probe"] == **want
                        && v["acceptance"] == t.acceptance
                        && v["first"].is_null(),
                    "wrong probe result"
                );
                if count >= probes.len() {
                    ensure!(
                        verified
                            && v["package"] == id
                            && v["report"]["binding"]["packageMatched"] == true,
                        "package consumer did not resolve the required asset"
                    );
                } else {
                    ensure!(i == count && v["package"].is_null(), "wrong probe order");
                }
                count += 1;
            }
            "test.suite" | "acceptance.suite" => verify::validate_suite(&s.ws, img, method, v)?,
            "pack.build" => {
                ensure!(
                    v["revision"] == rev && id.is_empty(),
                    "wrong package revision"
                );
                id = field(v, "id")?.to_owned();
            }
            "pack.verify" => {
                let archive = pack::decode(&pack::path(&s.ws, &id)?, Some(&id))?;
                ensure!(v == &archive.descriptor, "package changed");
                verified = true;
            }
            "pack.inputs" => {
                let expected = img
                    .files
                    .keys()
                    .filter(|p| p.starts_with("Acceptance/"))
                    .count();
                ensure!(
                    verified
                        && v["ok"] == true
                        && v["id"] == id
                        && v["revision"] == rev
                        && v["acceptance"] == t.acceptance
                        && expected != 0
                        && v["total"] == expected
                        && v["passed"] == expected,
                    "incomplete packaged inputs"
                );
                played = true;
            }
            "pack.play" => {
                ensure!(
                    verified && !acceptance::has_cases(img) && v["id"] == id && v["ok"] == true,
                    "packaged play failed"
                );
                played = true;
            }
            "quality.run" => {
                ensure!(
                    verified && v["id"] == id && v["ok"] == true && v["passed"] == true,
                    "quality gate rejected the candidate"
                );
                let quality = quality::current(s, field(v, "receipt")?, img)?;
                ensure!(
                    v["baseline"] == json!(t.quality_baseline)
                        && quality["baseline"] == v["baseline"]
                        && quality["id"] == id,
                    "quality receipt does not use the authorized package and baseline"
                );
            }
            _ => bail!("unexpected repair result"),
        }
        required.remove(method);
        checks.push(
            json!({"method":method,"sha256":r["sha256"],"passed":r["passed"],"total":r["total"]}),
        );
    }
    ensure!(
        played && verified && required.is_empty() && count == expected.len(),
        "incomplete evidence"
    );
    let data = json!({"id":t.id,"contract":t.request,"base":t.base,"candidate":rev,"runtime":t.runtime,
        "failures":failures,"firstSignature":signature,"checks":checks,"job":row.id,"package":id,"recipe":row.digest});
    Ok((fingerprint(&data)?, data))
}

fn journal(s: &Service, t: &Repair) -> Result<()> {
    let key = t.undo.as_deref().context("missing undo ID")?;
    ensure!(t.project == s.ws.name, "conflict: different project");
    transaction::checked_journal(
        &s.ws,
        key,
        &t.base,
        &t.patch().context("missing option")?.candidate,
    )
}

pub(super) fn recover(s: &Service, t: &mut Repair) -> Result<()> {
    ensure!(
        matches!(t.phase, Phase::Applying | Phase::Reverting),
        "no interrupted transaction"
    );
    let key = t.undo.as_deref().context("missing undo ID")?;
    let patch = t.patch().context("missing option")?;
    ensure!(
        t.project == s.ws.name && patch.paths.iter().all(|k| t.scope.contains(k)),
        "conflict: repair scope changed"
    );
    let revision =
        transaction::reconcile(&s.ws, key, &t.base, &patch.candidate, Some(&patch.paths))?;
    if revision == patch.candidate {
        t.phase = Phase::Applied;
    } else if revision == t.base {
        if t.phase == Phase::Applying {
            t.undo = None;
            t.phase = Phase::Approved;
        } else {
            t.phase = Phase::RolledBack;
        }
    }
    t.reason.clear();
    Ok(())
}

pub(super) fn decide(
    s: &Service,
    dir: &Path,
    root: &Path,
    t: &mut Repair,
    op: &str,
    p: &Value,
) -> Result<()> {
    ensure!(
        p["candidate"] == t.patch().context("missing candidate")?.candidate,
        "conflict: different repair candidate"
    );
    if op == "rollback" {
        let key = field(p, "undo")?;
        ensure!(
            t.phase == Phase::Applied && t.undo.as_deref() == Some(key),
            "wrong rollback identity"
        );
        transaction::undo_with_prepare(&s.ws, field(p, "candidate")?, key, || {
            journal(s, t)?;
            t.phase = Phase::Reverting;
            board::save(root, t)
        })?;
        t.phase = Phase::RolledBack;
        return Ok(());
    }
    ensure!(
        t.evidence.as_deref() == Some(field(p, "evidence")?),
        "wrong repair evidence"
    );
    let (base, img, edits) = candidate(s, dir, t)?;
    let proof = t.clone();
    let recheck = || {
        assets::recheck(&s.ws, &img, &edits)?;
        ensure!(
            seal(s, &proof, &img)?.0 == p["evidence"],
            "conflict: evidence changed"
        );
        Ok(())
    };
    recheck()?;
    if op == "review" {
        ensure!(t.phase == Phase::Review, "not awaiting review");
        let rows = p["checks"].as_array().context("review every criterion")?;
        ensure!(
            rows.len() == t.criteria.len() && rows.iter().all(Value::is_boolean),
            "incomplete review"
        );
        let pass = rows.iter().all(|c| c == true);
        t.review = json!({"agent":t.reviewer,"checks":rows,"approved":pass,"evidence":t.evidence,
            "reason":text(&p["reason"],512)?,"candidate":p["candidate"],"at":now()});
        t.phase = if pass {
            Phase::Approved
        } else {
            Phase::Rejected
        };
        t.reason.clear();
        return Ok(());
    }
    ensure!(
        t.phase == Phase::Approved
            && t.review["approved"] == true
            && t.review["agent"] == t.reviewer
            && t.review["evidence"] == p["evidence"]
            && t.review["candidate"] == p["candidate"],
        "no independent approval"
    );
    transaction::commit_checked(
        &s.ws,
        &base,
        &img,
        |key| {
            t.undo = Some(key.to_owned());
            t.phase = Phase::Applying;
            board::save(root, t)
        },
        recheck,
    )?;
    t.phase = Phase::Applied;
    Ok(())
}
