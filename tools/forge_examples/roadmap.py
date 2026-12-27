"""Run the Crossing roadmap from a previous draft, on a new private project.

python -m tools.forge_examples.roadmap --studio ... --game ... --data ... --work NEW_DIRECTORY

This is a scripted integration test with distinct local director identities,
not a blind playtest. It keeps the receipts and sanitized project handoffs.
"""
from __future__ import annotations

import argparse
import contextlib
import json
from pathlib import Path
import time

from .director import author, manage, register, submit, wait
from .workflow import ROOT, connect, hashes, plan, prepare, require

BLUEPRINT = ROOT / "examples/forge/ProjectPlan/roadmap.json"
GAME = ROOT / "examples/gameplay/Crossing"
MISSION = "pass.convoy/mission"
FAILED = "0" * 64


def read(path):
    return json.loads(path.read_text(encoding="utf-8-sig"))


def save(path, value):
    path.write_text(json.dumps(value, ensure_ascii=False, indent=2) + "\n", encoding="utf8")


def update(call, method, status, owner, *, reject=False, **fields):
    args = dict(owner, id=status["id"], version=status["version"], base=status["revision"], **fields)
    return call("roadmap." + method, args, reject=reject)


def dispatch(call, state, owner, **kwargs):
    return update(call, "start", state, owner, group=state["next"]["group"], **kwargs)


def quota_case(bridge, title, frame=3):
    """A small independent observation. Existing scenarios stay immutable."""
    binding = next(row for row in bridge["assertions"] if row.get("name") == "required")
    actor = binding["actor"]
    require(binding["value"] == 2, "This demonstration expects the original two-truck objective")
    return dict(version=1, title=title, plugin=bridge["plugin"], map=bridge["map"],
                seed=bridge["seed"], frames=frame + 1, actors={actor: bridge["actors"][actor]},
                assertions=[dict(binding, frame=frame)])


def prior_draft(project, blueprint):
    """Only edit this test copy before Studio ever opens it. Restore actual authored values via director."""
    cfg = project / "Plugins/Convoy/game.json"
    ui = project / "Plugins/Convoy/ui.json"
    flow = project / "flow.json"
    data, layout, campaign = read(cfg), read(ui), read(flow)
    bridge = read(project / "Scenarios/bridge.json")
    require((project / "Acceptance/dispatch.json").is_file(), "Crossing player acceptance file required")
    profile = read(project / "Quality.json")
    require(not profile.get("requireNetwork"), "Offline test only")
    require({"won", "lost"} <= {row["outcome"] for row in profile["journeys"]},
            "This demonstration requires both successful and unsuccessful journeys")
    stage = next(s for s in campaign["stages"] if s["id"] == "pass")
    widgets = {row["id"]: row for row in layout}
    require(data["mission"]["required"] == 2 and widgets["objective"]["bind"] == "global.required",
            "Crossing has a different objective")
    require(widgets["clock"]["bind"] == "global.remaining", "Missing countdown binding")
    draft = dict(objective="护送目标 {value} 辆", lightHint="注意夜间视距", routeHint="桥梁中断，选择路线",
                 repair="就地抢修", detour="改道", lamp="切换照明", service="维修受损车辆",
                 header="河谷护送", clock="剩余 {value} 秒")
    if widgets["routeHint"].get("bind") == "global.workSeconds":
        draft["routeHint"] = "可在约 {value} 秒后通过桥梁"
    templates = {}
    for r in blueprint["requirements"]:
        ident, target = r["id"], r["target"]
        if ident == "R-MAP":
            continue
        if ident == "R-TEST":
            case = quota_case(bridge, "门槛回归 · 实际最低抵达数")
            templates[ident] = dict(edits=[dict(op="scenario", name="quota", scenario=case)])
            continue
        if ident == "R-WIN":
            obj, field, before = data["mission"], "required", 1
        elif ident == "R-PROGRESS":
            obj, field, before = stage, "objective", "将车队送到东岸。"
        else:
            widget = target.split("/")[-1]
            obj, before = widgets[widget], draft[widget]
            field = "tooltip" if obj["kind"] == "button" else "text"
        value = obj[field]
        require(value != before, f"Expected a real change for {ident}")
        templates[ident] = dict(edits=[dict(op="set", target=target, path="/" + field,
                                            expected=before, value=value)])
        obj[field] = before
    save(cfg, data)
    save(ui, layout)
    save(flow, campaign)
    return templates


def review(critic, board, actor, specs, templates, map_digest):
    """Re-read edits, observed cases and rendered input results via a separate Studio process."""
    verified = critic("director.context", dict(id=board["id"]))
    require(verified["state"] == "review" and verified["evidence"] == board["evidence"],
            f"Missing candidate evidence: {verified['diagnostic']}")
    receipt = verified["receipt"]
    results = {}
    for step in receipt["steps"]:
        entry = critic("job.result", dict(id=board["job"], step=step["step"]))
        require(entry["ok"] and entry["method"] == step["method"] and
                entry["result"]["revision"] == board["candidate"], "Job step from a different candidate")
        results[entry["method"]] = entry["result"]
    logic = results["test.suite"]
    players = results["acceptance.suite"]
    require(logic["passed"] == logic["total"] > 0 and players["passed"] == players["total"] > 0,
            "Not every test or acceptance case passed")
    observations = logic["scenarios"]
    rendered = {item["file"]: item for item in players["cases"]}
    result = results["quality.run"]
    proof = critic("quality.report", dict(receipt=result["receipt"]))
    require(proof["passed"] and proof["complete"] and proof["revision"] == board["candidate"] and
            proof["id"] == results["pack.build"]["id"], "No full quality proof on this build")
    outcomes = {step["case"]: step["result"]["report"]["result"] for step in proof["checks"]
                if step["kind"] == "outcome" and step["state"] == "passed"}
    require(outcomes.get("repair") == outcomes.get("detour") == "won" and
            outcomes.get("shortfall") == "lost", f"Unexpected route outcomes: {outcomes}")
    checks = []
    for task, req in zip(verified["tasks"], specs, strict=True):
        ident = req["id"]
        patch = critic("director.plan", dict(id=board["id"], task=task["id"]))["edits"]
        scenario = observations[req["scenario"]]
        case = rendered["Acceptance/" + req["acceptance"]]
        checks.append(bool(
            task["target"] == req["target"] and task["owner"] not in (None, actor["agent"]) and
            patch == templates[ident]["edits"] and scenario["ok"] and scenario["mapDigest"] == map_digest and
            any(a["assertion"].get("name") == "required" and a["observed"] and
                a["actual"] == 2 and a["passed"] for a in scenario["assertions"]) and
            case["ok"] and case["status"] == "passed" and case["mapDigest"] == map_digest and
            case["runs"] and all(run["ok"] and run["steps"] and not run.get("firstFailure") for run in case["runs"])
        ))
    require(all(checks) and len(checks) == len(board["criteria"]), f"Review blocked: {checks}")
    args = dict(job=board["job"], candidate=board["candidate"], evidence=board["evidence"],
                checks=checks, reason="已逐项核对草案恢复值、目标对象、地图摘要、两辆门槛实测值和玩家输入回执。")
    return manage(critic, "review", verified, actor, **args)


def implement(clients, state, identities, templates, map_digest, log):
    lead, editor, critic = clients
    owner, writer, reviewer = identities
    ids = state["next"]["requirements"]
    chosen = {ident: templates[ident] for ident in ids}
    opened = dispatch(lead, state, owner, templates=chosen)
    dispatch(editor, state, owner, templates=chosen, reject=True)
    goal = opened["next"]["goal"]
    tasks = editor("director.context", dict(id=goal))
    require(len(tasks["tasks"]) == len(ids) <= 6, "Bad group size")
    for original in tasks["tasks"]:
        tid = original["id"]
        claimed = author(editor, "claim", tasks, tid, writer)
        tasks = submit(editor, claimed, tid, writer, claimed["lease"])
    combined = manage(lead, "combine", tasks, owner)
    require(combined["state"] == "combined", str(combined["diagnostic"]))
    started = manage(lead, "test", combined, owner, candidate=combined["candidate"])
    print("Testing", state["next"]["group"], started["job"], flush=True)
    tested, _ = wait(lead, started, timeout=1200)
    if tested["state"] != "review":
        blocked = lead("roadmap.status", dict(id=state["id"]))
        save(log / "rejected.json", dict(status=blocked, diagnostic=tested["diagnostic"],
                                         history=lead("project.history")))
        require(not blocked["complete"] and blocked["revision"] == state["revision"],
                "A failed batch changed the published revision")
        raise RuntimeError(f"Not ready for review: {tested['diagnostic']}")
    update(lead, "record", opened, owner, goal=goal, evidence=tested["evidence"], reject=True)
    manage(lead, "apply", tested, owner, candidate=tested["candidate"], evidence=tested["evidence"], reject=True)
    specs = {r["id"]: r for r in state["requirements"]}
    approved = review(critic, tested, reviewer, [specs[i] for i in ids], templates, map_digest)
    applied = manage(lead, "apply", approved, owner, candidate=approved["candidate"], evidence=approved["evidence"])
    require(applied["state"] == "applied" and applied["saved"], "Approved candidate was not published")
    return dict(group=state["next"]["group"], requirements=ids, goal=goal, revision=applied["revision"],
                evidence=applied["evidence"], job=applied["job"], undo=applied["undo"],
                receipt=applied["receipt"], review=applied["review"])


def play_once(call, project, log):
    """Settle one real private campaign match before the map handoff."""
    slot = "handoff"
    start = call("flow.status", dict(slot=slot))
    require(start["last"] is None and start["credits"] == 0, "Expected an empty private campaign slot")
    ready = call("flow.change", dict(slot=slot, action="continue", version=start["version"]))
    inputs = [step for step in read(project / "Acceptance/dispatch.json")["inputs"]
              if step["op"] in ("click", "key")]
    result = call("flow.play", dict(slot=slot, version=ready["version"], frames=1050, inputs=inputs))
    save(log / "first-clear.json", result)
    require(result["ok"] and result["settled"] and result["inputsPassed"] and
            result["last"]["firstClear"] and result["last"]["outcome"] == "won" and
            result["credits"] == result["last"]["reward"] > 0, "No first-clear receipt")
    return dict(credits=result["credits"], last=result["last"])


def confirm_no_replay(call, receipt):
    status = call("flow.status", dict(slot="handoff"))
    require(not status["running"] and status["credits"] == receipt["credits"] and
            status["last"] == receipt["last"], "Handoff replayed or lost a campaign award")


def resume(call, state, batch, owner, folder):
    """A new service, with no inherited task leases or in-memory board."""
    before = call("project.history")
    resumed = call("roadmap.status", dict(id=state["id"]))
    require(resumed["next"]["method"] == "roadmap.record" and resumed["next"]["goal"] == batch["goal"] and
            resumed["revision"] == batch["revision"] == before["revision"] and
            before["journals"][0]["undo"] == batch["undo"], "Could not resume the published group")
    save(folder / f"{batch['group']}-resume.json", resumed)
    update(call, "record", resumed, owner, goal=batch["goal"], evidence=FAILED, reject=True)
    command = dict(goal=batch["goal"], evidence=batch["evidence"])
    recorded = update(call, "record", resumed, owner, **command)
    update(call, "record", resumed, owner, reject=True, **command)
    require(before == call("project.history"), "Resuming the roadmap replayed the edit")
    require(recorded["summary"]["passed"] == state["summary"]["passed"] + len(batch["requirements"]),
            f"Unexpected coverage: {recorded['summary']} {recorded['verificationIssue']}")
    save(folder / f"{batch['group']}-recorded.json", recorded)
    print("PASS", batch["group"], recorded["summary"], flush=True)
    return recorded


def stale_evidence(call, state, batch, private, project):
    """Tamper only with private historical evidence and immediately restore each file."""
    home = private / "StudioOutput/Forge" / project.name
    quality = next(step for step in batch["receipt"]["steps"] if step["method"] == "quality.run")
    for key, path in (("step", home / "jobs" / batch["job"] / "step-0.json"),
                      ("receipt", home / "quality" / (quality["receipt"] + ".json"))):
        raw = path.read_bytes()
        try:
            path.write_bytes(raw + b" ")
            damaged = call("roadmap.status", dict(id=state["id"]))
            require(not damaged["complete"] and damaged["summary"]["stale"] > 0,
                    "Altered implementation proof was accepted")
            save(private / "reports" / f"damaged-{key}.json", damaged)
        finally:
            path.write_bytes(raw)
        require(call("roadmap.status", dict(id=state["id"]))["complete"], "Proof restore failed")


def revalidate(call, critic, state, owner, reviewer, project, log):
    # A new test changes the revision but none of the approved content objects.
    bridge = read(project / "Scenarios/bridge.json")
    before = call("project.history")
    extra = project / "Scenarios/resume.json"
    require(not extra.exists(), "Fresh case name is already taken")
    save(extra, quota_case(bridge, "重开后的门槛采样", frame=6))
    retained = call("roadmap.status", dict(id=state["id"]))
    require(retained["summary"]["retained"] == state["summary"]["total"] and
            retained["next"]["method"] == "roadmap.retest", "Retained implementation was lost")
    save(log / "retained.json", retained)
    # The stage and the quota scenario both reference this plugin's
    # manifest, which includes the layout. Unrelated individual widgets
    # keep their implementation proof. No content gets re-applied here.
    layout = project / "Plugins/Convoy/ui.json"
    rows = read(layout)
    accent = next(row for row in rows if row["id"] == "accent")
    accent["background"] = "#FFB85F" if accent["background"] != "#FFB85F" else "#FFBD5B"
    save(layout, rows)
    changed = call("roadmap.status", dict(id=state["id"]))
    save(log / "changed-input.json", changed)
    indirect = {"R-PROGRESS": "flow.json/pass", "R-TEST": "Scenarios/quota.json"}
    layout_ref = call("project.index", dict(target="pass.convoy/@layout/accent"))
    save(log / "layout-dependencies.json", layout_ref)
    require(set(indirect.values()) <= set(layout_ref["impact"]["affected"]) and
            {item["id"] for item in changed["requirements"] if item["state"] == "stale"} == set(indirect)
            and changed["summary"]["retained"] == len(changed["requirements"]) - len(indirect)
            and changed["next"]["method"] == "roadmap.retest", "Layout change invalidated the wrong objects")
    require(call("project.history")["total"] == before["total"], "A read created a transaction")
    before = call("project.history")
    pending = update(call, "retest", changed, owner)
    job = pending["next"]["job"]
    print("Retesting without re-applying work", job, flush=True)
    deadline = time.monotonic() + 1200
    while call("job.status", dict(id=job))["state"] in ("queued", "waiting", "working", "cancelling"):
        if time.monotonic() > deadline:
            raise TimeoutError(job)
        time.sleep(0.25)
    observed = update(call, "collect", pending, owner, job=job)
    fresh = observed
    tests = critic("job.result", dict(id=job, step=0))["result"]
    require(tests["ok"] and all(tests["scenarios"][key]["assertions"][0]["actual"] == 2
                                for key in ("resume.json", "quota.json")), "The live threshold has changed")
    while indirect:
        next_step = fresh["next"]
        require(next_step["method"] == "roadmap.reaffirm" and next_step["requirement"] in indirect,
                f"Missing review for unchanged implementation: {fresh['history'][-1]}")
        key = next_step["requirement"]
        item = next(row for row in fresh["requirements"] if row["id"] == key)
        require(indirect.pop(key) == item["target"], "Wrong requirement target")
        evidence = item["evidence"]
        original = critic("director.plan", dict(id=evidence["goal"], task=evidence["task"]))["edits"]
        now = critic("project.index", dict(target=item["target"]))
        if key == "R-PROGRESS":
            goal = now["value"]
            require(original[0]["value"] == goal["objective"] and goal["map"] == "project/pass.map",
                    "The campaign stage or its map changed")
            reason = "核对关卡目标、地图和新场景中的抵达门槛。布局配色变化无需改写关卡。"
        else:
            require(original[0]["scenario"] == now["scenario"] and
                    now["scenario"]["assertions"][0]["value"] == 2,
                    "The threshold case differs from the approved version")
            reason = "已核对原门槛断言和两个实测观测值。界面配色变化无需改写门槛用例。"
        approval = dict(goal=evidence["goal"], requirement=key, job=job,
                        evidence=next_step["evidence"], reason=reason)
        update(call, "reaffirm", fresh, owner, reject=True, **approval)
        update(critic, "reaffirm", fresh, reviewer, reject=True, **dict(approval, evidence=FAILED))
        renewed = update(critic, "reaffirm", fresh, reviewer, **approval)
        update(critic, "reaffirm", fresh, reviewer, reject=True, **approval)
        save(log / f"reaffirm-{key}.json", renewed)
        fresh = renewed
    require(fresh["complete"] and fresh["verified"]["job"] == job and call("project.history") == before,
            f"Reaffirmation did not restore coverage: {fresh['history'][-1]}")
    save(log / "retested.json", fresh)
    return fresh


def compare_settlements(call, candidate, project, log):
    """Resolve the same one-loss convoy twice. Only the delivery threshold changes."""
    manifest = read(project / "Scenarios/manifest.json")
    damage = next(a for a in manifest["actions"] if a["op"] == "damage" and a["target"] == "middle")
    # An early loss on quota 3 correctly closes the dispatch panel. Use a
    # separate boundary case after dispatch so both routes are fully ordered.
    scenario = {key: manifest[key] for key in ("version", "plugin", "map", "seed", "actors")}
    scenario.update(frames=1050, actions=[dict(damage, target="rear", frame=500)], assertions=[
        dict(actor="rear", frame=499, metric="alive", value=1),
        dict(actor="rear", frame=505, metric="alive", value=0)])
    inputs = [(step["frame"], step["command"]) for step in read(project / "Acceptance/dispatch.json")["inputs"]
              if step["op"] in ("key", "click")]
    results = []
    for quota, outcome in ((2, "win"), (3, "loss")):
        params = dict(scenario=scenario, trace=True)
        if quota == 2:
            status = call("sim.open", params)
        else:
            opened = call("project.probe", dict(candidate, method="sim.open", params=params))
            require(not opened["saved"], "The alternate quota was published")
            status = opened["result"]
        expected = candidate["base"] if quota == 2 else candidate["candidate"]
        try:
            require(status["revision"] == expected, "Wrong project in quota trial")
            for frame, command in inputs:
                pause = frame - status["frame"] - 1
                if pause:
                    call("sim.step", dict(frames=pause))
                order = dict(op="command", name=command, plugin=scenario["plugin"], arg=0)
                status = call("sim.step", dict(orders=[order]))
                require(status["frame"] == frame and status["firstReceipts"][0]["applied"],
                        f"Missing {command} at {frame}")
            final = call("sim.step", dict(frames=scenario["frames"] - status["frame"]))
            events = call("sim.events", dict(limit=500))
            checks = call("sim.verdict")["assertions"]
            require(len(checks) == 2 and all(check["passed"] for check in checks), "Missing last-truck casualty")
            require(final["ended"] and not events["limited"] and not events["omitted"], "Incomplete quota trace")
            rows = [e["record"].split() for e in events["events"] if e["kind"] == "sdk"]
            resolved = [(int(row[0]), row[2], int(row[3])) for row in rows if len(row) == 4
                        and row[1] == scenario["plugin"] and row[2] in ("lost", "arrived", "win", "loss")]
            require(len(resolved) == 4 and [row[1] for row in resolved[:3]] == ["arrived", "arrived", "lost"]
                    and resolved[-1][1] == outcome and (500, "lost") in [row[:2] for row in resolved]
                    and len({row[2] for row in resolved[:3]}) == 3 and resolved[-1][2] == 2,
                    f"Unexpected convoy settlement for {quota} trucks: {resolved}")
            results.append(dict(quota=quota, revision=expected, deliveries=resolved[:3],
                                decision=resolved[-1], endedAt=final["frame"], eventHash=final["eventHash"],
                                casualty=checks))
        finally:
            call("sim.close")
    require(results[0]["deliveries"] == results[1]["deliveries"], "Threshold also changed the journey")
    save(log / "quota-settlements.json", dict(inputs=inputs, actions=scenario["actions"], results=results))


def revision(call, state, owner, project, log):
    before = call("project.history")
    changes = [dict(id="R-WIN", success="三辆补给车全部抵达东岸", failure="只有两辆抵达也不能胜利")]
    edits = [dict(op="set", target=MISSION, path="/required", expected=2, value=3)]
    preview = call("roadmap.impact", dict(id=state["id"], base=state["revision"], changes=changes, edits=edits))
    affected = {"R-WIN", "R-TEACH", "R-PROGRESS", "R-TEST"}
    require({row["id"] for row in preview["affected"]} == affected and
            {"Scenarios/bridge.json", "Scenarios/quota.json", "Acceptance/dispatch.json"} <= set(preview["tests"]),
            f"Unexpected impact: {preview['affected']}")
    save(log / "impact.json", preview)
    args = dict(changes=changes, reason="试验全员撤离，仅在隔离候选上验证新门槛。")
    revised = update(call, "revise", state, owner, **args)
    update(call, "revise", state, owner, reject=True, **args)
    require({r["id"] for r in revised["requirements"] if r["state"] == "stale"} == affected,
            "A superseded requirement was retained or an unrelated one invalidated")
    candidate = plan(call, state["revision"], edits)
    require(preview["candidate"] == candidate["candidate"], "Impact and simulation candidates disagree")
    probe = call("project.probe", dict(candidate, method="sim.test", params=dict(scenario="quota.json")))
    require(not probe["saved"] and not probe["ok"] and any(
        check.get("actual") == 3 and check["assertion"].get("value") == 2 and not check["passed"]
        for check in probe["result"]["assertions"]), "The old threshold test must fail on the new candidate")
    save(log / "threshold-3-failure.json", probe)
    compare_settlements(call, candidate, project, log)
    late = dict(id="R-LATE", group="release", target="pass.convoy/@layout/received1",
                title="首次交接提示", success="只显示一次交接", failure="重复交接失败", boundary="交接后重读不发第二次奖励")
    remaining = update(call, "revise", revised, owner, changes=[late], reason="另有一项尚未配套验收。")
    require(remaining["summary"]["uncovered"] == 1 and not remaining["complete"],
            "A requirement without evidence passed")
    require(before == call("project.history"), "The revision or probe edited the live project")
    save(log / "revised.json", remaining)
    return remaining, sorted(affected)


def exercise(studio, game, data, source, work):
    work.mkdir(parents=True, exist_ok=False)
    log = work / "reports"
    log.mkdir()
    before = hashes(source)
    studio, project = prepare(studio, data, work, source, game)
    game = work / "Oreo.exe"
    blueprint = read(BLUEPRINT)
    templates = prior_draft(project, blueprint)

    def session():
        return connect(studio, data, project, game=game)

    with session() as call:
        owner, writer, reviewer = (register(call, name) for name in ("lead", "editor", "reviewer"))
        index = call("project.index")
        terrain = call("map.decorate", dict(base=index["revision"], map="project/pass.map",
                       style="scatter", region=[39, 83, 8, 8], count=3, seed=412))
        require(terrain["ok"], str(terrain["report"].get("issues")))
        templates["R-MAP"] = dict(edits=[terrain["edit"]])
        state = call("roadmap.create", dict(owner, base=index["revision"],
                                            reviewer=reviewer["agent"], **blueprint))
        update(call, "start", state, owner, group="release", reject=True)
        save(log / "created.json", state)
    batches = []
    receipt = None
    for expected in ("convoy", "controls", "release"):
        require(state["next"]["group"] == expected, f"Expected {expected}, got {state['next']}")
        with contextlib.ExitStack() as stack:
            clients = [stack.enter_context(session()) for _ in range(3)]
            batch = implement(clients, state, (owner, writer, reviewer), templates, terrain["sha256"], log)
            save(log / f"{expected}-review.json", batch)
            batches.append(batch)
            if receipt is None:
                receipt = play_once(clients[0], project, log)
            confirm_no_replay(clients[0], receipt)
        with session() as new:
            confirm_no_replay(new, receipt)
            state = resume(new, state, batch, owner, log)
            confirm_no_replay(new, receipt)
            require(new("project.history")["total"] == len(batches), "Duplicate transaction")
    require(state["complete"] and state["summary"]["passed"] >= 12, "Unverified implementation")
    with session() as client, session() as critic:
        listed = client("roadmap.list")
        require(listed["total"] == 1 and listed["items"][0]["complete"], "Missing complete plan")
        stale_evidence(client, state, batches[0], work, project)
        fresh = revalidate(client, critic, state, owner, reviewer, project, log)
        revised, affected = revision(client, fresh, owner, project, log)
        confirm_no_replay(client, receipt)
        require(not client("job.list")["active"], "A job is still running")
    require(before == hashes(source), "Source project changed")
    report = dict(ok=True, id=state["id"], status=state["summary"], groups=batches,
                  retest=fresh["verified"], thresholdCandidate=3, changed=affected,
                  revised=revised["summary"], publishedThreshold=2, sourceUntouched=True,
                  campaign=receipt, verifiedRestarts=len(batches))
    save(log / "result.json", report)
    print("PASS", state["summary"], "after revision", revised["summary"], log, flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for option in ("studio", "game", "data", "work"):
        parser.add_argument("--" + option, type=Path, required=True)
    parser.add_argument("--source", type=Path, default=GAME)
    exercise(**{key: value.resolve() for key, value in vars(parser.parse_args()).items()})


if __name__ == "__main__":
    main()
