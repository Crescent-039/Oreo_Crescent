"""Two independent local Studio processes, durable work, review and rollback.

Run python -m tools.forge_examples.director --studio PATH --data PATH.
All fault injection is confined to a newly copied, headless EngineLab project.
"""
from __future__ import annotations

import argparse
import concurrent.futures
import contextlib
import json
from pathlib import Path
import secrets
import shutil
import tempfile
import threading
import time

from .workflow import ROOT, connect, hashes, plan, prepare, require


TITLE = "lab.arc/@layout/title"
GUIDE = "lab.arc/@layout/guide"
HINT = "lab.arc/@layout/step1"
ARC = "lab.arc/abilities/Arc"
FALSE_DIGEST = "0" * 64


def register(call, name):
    credentials = dict(agent=name, secret=secrets.token_hex(16))
    require(call("director.register", credentials) == credentials, "Identity was not bound")
    return credentials


def task(board, task_id):
    return next(t for t in board["tasks"] if t["id"] == task_id)


def context(call, board):
    return call("director.context", {"id": board["id"]})


def manage(call, op, board, identity, *, reject=False, **kwargs):
    params = dict(identity, id=board["id"], version=board["version"], **kwargs)
    return call("director." + op, params, reject=reject)


def author(call, op, board, task_id, identity, *, reject=False, **kwargs):
    params = dict(identity, id=board["id"], task=task_id, serial=task(board, task_id)["serial"], **kwargs)
    return call("director." + op, params, reject=reject)


def submit(call, board, key, identity, lease, edits=None):
    if edits is None:
        draft = call("director.plan", dict(id=board["id"], task=key))
        recipe = plan(call, board["base"], draft["edits"])
        recipe.pop("edits")
    else:
        recipe = plan(call, board["base"], edits)
    return author(call, "submit", board, key, identity, lease=lease, **recipe)


def race(clients, board):
    # Never share a stream across threads. Each client talks to a different OS
    # process. Both observed the same serial before either claim was issued.
    barrier = threading.Barrier(2, timeout=15)

    def claim(client):
        call, identity = client
        barrier.wait()
        try:
            return author(call, "claim", board, "t1", identity)
        except RuntimeError as error:
            require("-32009" in str(error), "Unexpected claim failure")
            return None

    with concurrent.futures.ThreadPoolExecutor(max_workers=2) as pool:
        results = list(pool.map(claim, clients))
    require(sum(v is not None for v in results) == 1, "Two claimants won, or neither did")
    winner = 0 if results[0] else 1
    return clients[winner], clients[1 - winner], results[winner]


def wait(call, board, timeout=300):
    deadline = time.monotonic() + timeout
    jobs = []
    while board["state"] == "testing":
        if time.monotonic() > deadline:
            raise TimeoutError(f"Job did not finish: {board['job']}")
        if board["job"] not in jobs:
            jobs.append(board["job"])
        board = call("director.poll", dict(id=board["id"], job=board["job"]))
        if board["state"] == "testing":
            time.sleep(0.15)
    return board, jobs


def review_inputs(board):
    return dict(candidate=board["candidate"], job=board["job"], evidence=board["evidence"],
                checks=[True] * len(board["criteria"]), reason="已核对逐项标准、原始编辑和完整场景回执。")


def field(title, target, path, value, **kwargs):
    return dict(title=title, target=target, field=dict(path=path, value=value), **kwargs)


def fault_scenarios(call, project, initial, owner, worker, reviewer, base, baseline):
    request = dict(owner, reviewer=reviewer["agent"], base=base, baseline=baseline,
                   goal="定位资源消耗异常", criteria=["第 20 帧应保留 70 点电量"],
                   autonomous=False, retries=1, requirements=[dict(title="检查电弧扣费", target=ARC)])
    for invalid in (
        dict(reviewer=owner["agent"]), dict(retries=3), dict(criteria=[]),
        dict(baseline=FALSE_DIGEST), dict(requirements=[dict(title="循环", target=ARC, after=["t1"])]),
        dict(requirements=[dict(title="任意命令", command="unused")]),
        dict(requirements=[dict(title="缺少目标")]), dict(base=FALSE_DIGEST),
    ):
        call("director.create", {**request, **invalid}, reject=True)
    # The requirement lists a widget before the rule it references. The
    # provider must be planned first and the consumer must remain blocked.
    inference = call("director.create", dict(request, goal="联动技能与按钮",
                     requirements=[dict(title="技能消耗", changes=[
                         dict(op="set", target="lab.arc/@layout/arc", path="/text", value="电弧 37"),
                         dict(op="set", target=ARC, path="/cost/attributes/charge", value=37)])]))
    require(task(inference, "t1")["target"] == ARC and task(inference, "t2")["inferred"] == ["t1"]
            and task(inference, "t2")["state"] == "blocked", "Provider dependency was not inferred")
    broken = call("director.create", request)
    require("Scenarios/arc.json" in task(broken, "t1")["impact"]["scenarios"],
            "Missing impact analysis")
    claimed = author(call, "claim", broken, "t1", worker)
    change = dict(op="set", target=ARC, path="/cost/attributes/charge", expected=30, value=37)
    proposed = submit(call, claimed, "t1", worker, claimed["lease"], [change])
    combined = manage(call, "combine", proposed, owner)
    require(combined["state"] == "combined", "Single-task composition failed")
    started = manage(call, "test", combined, owner, candidate=combined["candidate"])
    failed, attempts = wait(call, started)
    require(failed["state"] == "failed" and len(attempts) == 2 and failed["attempt"] == 1,
            f"Retry policy was not enforced: {failed['diagnostic']}")
    require(not failed["evidence"] and failed["diagnostic"].get("scenario") == "arc.json" and
            failed["diagnostic"].get("frame") == 20, f"No failure location: {failed['diagnostic']}")
    call("director.poll", dict(id=failed["id"], job=attempts[0]), reject=True)
    manage(call, "test", failed, owner, candidate=failed["candidate"], reject=True)
    manage(call, "review", failed, reviewer, reject=True, **review_inputs(failed))
    reduced = call("director.diagnose", dict(id=failed["id"], candidate=failed["candidate"], attempts=5))
    require(reduced["result"]["verified"] and reduced["result"]["after"]["frames"] == 20,
            "The isolated reducer lost the failure")
    require(hashes(project) == initial, "A failed test wrote to the source tree")
    print("PASS  regression at frame 20, isolated reduction and one bounded retry", flush=True)

    # A positive damage check alone cannot tell whether the amount changed.
    # Preserve the whole simulation as a stronger, explicit acceptance gate.
    drift = call("director.create", dict(request, goal="检查基线偏移",
                 criteria=["电弧伤害应保持一致"],
                 requirements=[field("伤害", "lab.arc/effects/Shock", "/value", 48)]))
    claimed = author(call, "claim", drift, "t1", worker)
    proposed = submit(call, claimed, "t1", worker, claimed["lease"])
    combined = manage(call, "combine", proposed, owner)
    tested = manage(call, "test", combined, owner, candidate=combined["candidate"])
    blocked, jobs = wait(call, tested)
    raw = call("job.status", dict(id=tested["job"]))
    require(raw["state"] == "passed" and jobs == [tested["job"]] and blocked["state"] == "failed"
            and blocked["diagnostic"]["kind"] == "baseline" and not blocked["evidence"],
            "A passing suite incorrectly bypassed the sealed baseline")
    first = blocked["diagnostic"]["first"]
    require(first["scenario"] == "arc.json" and first["frame"] == 26 and
            first["expected"]["actual"] != first["observed"]["actual"], "Missing simulation drift")
    require(blocked["issues"][0]["frame"] == 26 and "第 26 帧" in blocked["brief"],
            "Lost the first differing observation during handoff")
    manage(call, "review", blocked, reviewer, reject=True, **review_inputs(blocked))
    print("PASS  passing assertions do not hide baseline drift at frame 26", flush=True)

    collision = call("director.create", dict(request, goal="检查同字段冲突",
                     requirements=[field("标题甲", TITLE, "/text", "甲"),
                                   field("标题乙", TITLE, "/text", "乙")]))
    for key in ("t1", "t2"):
        claimed = author(call, "claim", collision, key, worker)
        collision = submit(call, claimed, key, worker, claimed["lease"])
    conflict = manage(call, "combine", collision, owner)
    require(conflict["state"] == "conflict" and conflict["diagnostic"]["conflicts"] and
            not conflict["candidate"] and hashes(project) == initial, "Conflicting writes were composed")
    print("PASS  conflicting patches are isolated and attributed", flush=True)
    return dict(failed=failed["id"], jobs=attempts, frame=failed["diagnostic"]["frame"],
                conflict=conflict["id"], reduced=reduced["result"]["after"],
                drift=dict(job=blocked["job"], frame=first["frame"], scenario=first["scenario"],
                           expected=first["expected"]["actual"], observed=first["observed"]["actual"]))


def work(clients, board, owner, reviewer):
    a, b = clients[0][0], clients[1][0]
    author(a, "claim", board, "t1", reviewer, reject=True)
    author(b, "claim", board, "t3", clients[1][1], reject=True)
    author(a, "claim", board, "t1", clients[0][1], seconds=3601, reject=True)
    (first, actor), (second, other), won = race(clients, board)
    secret = won["lease"]
    read = context(second, won)
    brief = read["brief"]
    require(len(brief) <= 2400 and board["id"] in brief and board["base"] in brief and
            actor["agent"] in brief and reviewer["agent"] in brief and read["next"] in brief and
            read["decisions"][-1] in brief, "Incomplete handoff")
    public = json.dumps(read)
    require(all(x not in public for x in [secret, actor["secret"], reviewer["secret"],
                                          owner["secret"], "lease_hash", "coordinator_hash", "queue_nonce"]),
            "Context exposed a credential")
    stale = dict(lease=secret, seconds=30)
    author(second, "renew", read, "t1", other, reject=True, **stale)
    renewed = author(first, "renew", read, "t1", actor, **stale)
    author(first, "renew", read, "t1", actor, reject=True, **stale)
    edits = [dict(op="set", target=TITLE, path="/text", value="电弧训练场")]
    draft = plan(first, board["base"], edits)
    wrong_lab = first("session.open", dict(base=board["base"]))
    wrong = first("session.save", dict(id=wrong_lab["id"]))["checkpoint"]
    first("session.close", dict(id=wrong_lab["id"]))
    author(first, "release", renewed, "t1", actor, lease=secret, next="错配断点",
           checkpoint=wrong, reject=True, **draft)
    lab = first("session.open", draft)
    first("session.call", dict(id=lab["id"], serial=0, method="sim.open", params=dict(scenario="arc.json")))
    old = first("session.call", dict(id=lab["id"], serial=1, method="sim.step", params=dict(frames=12)))
    checkpoint = first("session.save", dict(id=lab["id"], serial=2))["checkpoint"]
    first("session.close", dict(id=lab["id"]))
    released = author(first, "release", renewed, "t1", actor, lease=secret, next="核对标题长度",
                      to=other["agent"], seconds=30, checkpoint=checkpoint, **draft)
    transferred = task(context(second, released), "t1")
    require(transferred["checkpoint"] == checkpoint and transferred["draftCandidate"] == draft["candidate"]
            and not transferred["candidate"], "Transfer confused a draft with a completed task")
    restored = second("session.resume", dict(checkpoint=transferred["checkpoint"]))
    latest = second("session.call", dict(id=restored["id"], method="sim.status"))
    require(latest["result"]["hash"] == old["result"]["hash"] and latest["revision"] == draft["candidate"],
            "Transferred simulation changed during replay")
    second("session.close", dict(id=restored["id"]))
    author(first, "claim", released, "t1", actor, reject=True)
    reserved = author(second, "claim", released, "t1", other)
    lease = reserved["lease"]
    # Independent leases are keyed to task serials, not the board version.
    short = author(first, "claim", released, "t2", actor, seconds=1)
    deadline = time.monotonic() + 12
    while task(context(second, short), "t2")["state"] != "expired":
        require(time.monotonic() < deadline, "Lease did not expire")
        time.sleep(0.08)
    author(first, "renew", short, "t2", actor, reject=True, lease=short["lease"])
    reclaimed = author(first, "claim", short, "t2", actor)
    author(first, "renew", reclaimed, "t2", actor, reject=True, lease=short["lease"])
    competing = [dict(op="set", target=GUIDE, path="/text", value="越界")]
    author(second, "submit", reserved, "t1", other, reject=True,
           lease=lease, **plan(second, board["base"], competing))
    author(second, "submit", reserved, "t1", other, reject=True, lease=lease,
           base=board["base"], candidate=FALSE_DIGEST)
    manage(second, "combine", reclaimed, owner, reject=True)
    submitted = submit(second, reserved, "t1", other, lease)
    require(task(submitted, "t3")["state"] == "ready", "Dependency did not unlock")
    submit(first, reclaimed, "t2", actor, reclaimed["lease"])
    hint = author(second, "claim", submitted, "t3", other)
    complete = submit(second, hint, "t3", other, hint["lease"])
    manage(first, "combine", submitted, owner, reject=True)
    combined = manage(first, "combine", complete, owner)
    require(combined["state"] == "combined" and combined["done"] == 3, "Missing bounded merge")
    require(combined["gates"][1]["steps"] == ["test.suite"], "Unexpected suite coverage")
    manage(first, "apply", combined, owner, candidate=combined["candidate"], evidence=FALSE_DIGEST, reject=True)
    print("PASS  competing processes, expiry, handoff, serial checks, scope and dependencies", flush=True)
    return combined


def production_guards(studio, data, root):
    """Use the real map and local asset producers without launching a game."""
    project = root / "Mods" / "GuardLab"
    shutil.copytree(ROOT / "examples/gameplay/EngineLab", project)
    assets = project / "Assets"
    assets.mkdir()
    source = assets / "base.pal"
    raw = bytes(i % 64 for i in range(768))
    changed = bytes((i + 1) % 64 for i in range(768))
    source.write_bytes(raw)
    manifest = dict(version=1, recipes=[dict(id="colors", plugin="lab.arc",
                                            source="base.pal", output="trainer.pal")])
    (assets / "recipes.json").write_text(json.dumps(manifest), encoding="utf8")
    initial = hashes(project)
    with connect(studio, data, project) as call:
        owner, worker, reviewer = [register(call, name) for name in ("lead", "editor", "critic")]
        base = call("project.index")["revision"]
        request = dict(owner, reviewer=reviewer["agent"], base=base,
                       goal="核验策略", criteria=["验收要求保持不变"])
        profile = call("quality.describe")["sample"]
        quality = [dict(op="quality", spec=profile)]
        qspec = dict(request, requirements=[dict(title="新增质量规格", edits=quality)])
        call("director.create", dict(qspec, quality=False), reject=True)
        qboard = call("director.create", qspec)
        require(qboard["quality"] and qboard["testPlan"][-1]["method"] == "quality.run",
                "Quality policy was optional")
        active = author(call, "claim", qboard, "t1", worker)
        weaker = json.loads(json.dumps(quality))
        weaker[0]["spec"]["shots"][0]["regions"][0]["min"] = 1
        author(call, "submit", active, "t1", worker, lease=active["lease"],
               reject=True, **plan(call, base, weaker))
        selected = submit(call, active, "t1", worker, active["lease"])
        policy = manage(call, "combine", selected, owner)
        require(policy["gates"][1]["steps"][-2:] == ["pack.build", "quality.run"],
                "Policy-backed verification omitted its build")
        # The test environment deliberately has no graphical client. A
        # required graphical gate must refuse to run in that environment.
        manage(call, "test", policy, owner, candidate=policy["candidate"], reject=True)
        tx = call("project.apply", plan(call, base, quality))["transaction"]
        stored = dict(request, base=tx["revision"], requirements=[field("标题", TITLE, "/text", "训练")])
        call("director.create", dict(stored, quality=False), reject=True)
        mandatory = call("director.create", stored)
        require(mandatory["quality"] and "Quality.json" in mandatory["testPlan"][-1]["reason"],
                "Existing project policy was ignored")
        call("project.undo", dict(base=tx["revision"], undo=tx["undo"]))
        require(hashes(project) == initial, "Policy guard fixture was not restored")

        edits = call("asset.build", dict(base=base))["edits"]
        require(len(edits) == 1 and edits[0]["op"] == "assetBuild", "Missing local source fingerprint")
        terrain = dict(op="map", name="trainer", spec=call("map.describe")["examples"]["range"])
        start = call("director.create", dict(request, goal="加入训练地图和配色",
                     criteria=["使用已确认的色板和训练地图"],
                     requirements=[dict(title="训练素材", changes=edits + [terrain])]))
        require(start["total"] == 2 and any(r.get("kind") == "assetBuild" for r in start["testPlan"]),
                "Map and asset changes were not decomposed")
        claimed = author(call, "claim", start, "t1", worker)
        source.write_bytes(changed)
        try:
            other = call("asset.build", dict(base=base))["edits"]
            author(call, "submit", claimed, "t1", worker, lease=claimed["lease"],
                   reject=True, **plan(call, base, other))
        finally:
            source.write_bytes(raw)
        assets_done = submit(call, claimed, "t1", worker, claimed["lease"])
        maps = author(call, "claim", assets_done, "t2", worker)
        proposed = submit(call, maps, "t2", worker, maps["lease"])
        combined = manage(call, "combine", proposed, owner)
        require(combined["state"] == "combined", f"Map/asset conflict: {combined['diagnostic']}")
        lab = call("director.session", dict(id=combined["id"], candidate=combined["candidate"]))
        analysis = call("session.call", dict(id=lab["id"], method="map.analyze",
                                              params=dict(map="project/trainer.map")))
        require(analysis["result"]["ok"], "Generated candidate map failed analysis")
        call("session.close", dict(id=lab["id"]))
        # Simulate a coordinator returning after a Studio upgrade. A finished,
        # uncollected job may be discarded, but never reused as the new proof.
        prior = manage(call, "test", combined, owner, candidate=combined["candidate"])
        limit = time.monotonic() + 300
        while True:
            status = call("job.status", dict(id=prior["job"]))
            if status["state"] not in ("queued", "waiting", "working", "cancelling"):
                break
            if time.monotonic() >= limit:
                raise TimeoutError(f"Job did not finish: {prior['job']}")
            time.sleep(0.15)
        require(status["state"] == "passed", "Job did not finish before reopening")
        restart = dict(task="t2", reason="升级工坊后废弃未接收的结果，按原要求重新验证。")
        manage(call, "reopen", prior, worker, reject=True, **restart)
        reopened = manage(call, "reopen", prior, owner, **restart)
        require(reopened["job"] is None and reopened["evidence"] is None
                and reopened["issues"][0]["job"] == prior["job"], "Lost discarded verification history")
        call("director.poll", dict(id=prior["id"], job=prior["job"]), reject=True)
        maps = author(call, "claim", reopened, "t2", worker)
        proposed = submit(call, maps, "t2", worker, maps["lease"])
        combined = manage(call, "combine", proposed, owner)
        tested = manage(call, "test", combined, owner, candidate=combined["candidate"])
        require(tested["job"] != prior["job"] and tested["candidate"] == prior["candidate"],
                "An uncollected job was reused")
        accepted, _ = wait(call, tested)
        require(accepted["state"] == "review", f"Producer verification failed: {accepted['diagnostic']}")
        inputs = review_inputs(accepted)
        source.write_bytes(changed)
        try:
            manage(call, "review", accepted, reviewer, reject=True, **inputs)
        finally:
            source.write_bytes(raw)
        approved = manage(call, "review", accepted, reviewer, **inputs)
        write = dict(candidate=approved["candidate"], evidence=approved["evidence"])
        source.write_bytes(changed)
        try:
            before = hashes(project)
            manage(call, "apply", approved, owner, reject=True, **write)
            require(before == hashes(project), "Source drift was overwritten")
        finally:
            source.write_bytes(raw)
        saved = manage(call, "apply", approved, owner, **write)
        require(call("asset.audit")["ok"] and (project / "trainer.pal").read_bytes() == raw
                and (project / "Maps" / "trainer.map").is_file(), "Published content differs from plan")
        manage(call, "rollback", saved, owner, candidate=saved["candidate"], undo=saved["undo"])
        require(hashes(project) == initial, "Producer outputs were not fully rolled back")
        print("PASS  required quality policy, pinned map/asset production and external source drift", flush=True)
        return dict(goal=saved["id"], candidate=saved["candidate"], job=saved["job"],
                    evidence=saved["evidence"], discardedJob=prior["job"], restored=True,
                    policyEnforced=True, graphicsRun=False)


def disconnected(studio, data, root, project, initial):
    with connect(studio, data, project) as a, connect(studio, data, project) as b:
        require(a("system.status")["pid"] != b("system.status")["pid"], "Services were not independent")
        owner = register(a, "producer")
        alpha = register(a, "writer-a")
        beta = register(b, "writer-b")
        reviewer = register(b, "critic")
        a("director.register", dict(owner, secret=secrets.token_hex(16)), reject=True)
        a("director.register", dict(agent="../writer"), reject=True)
        base = a("project.index")["revision"]
        baseline = a("test.accept", dict(base=base))["baseline"]
        diagnostics = fault_scenarios(a, project, initial, owner, alpha, reviewer, base, baseline)
        created = a("director.create", dict(
            owner, reviewer=reviewer["agent"], base=base, baseline=baseline,
            goal="统一电弧试验场的教学文案，保留战斗规则",
            criteria=["标题和帮助入口能指明练习主题", "操作提示与电弧目标一致，逻辑回归无差异"],
            decisions=["只改教学文字，保留技能指令与热键"],
            requirements=[
                dict(title="统一标题和说明入口", changes=[
                    dict(op="set", target=TITLE, path="/text", value="电弧教学"),
                    dict(op="set", target=GUIDE, path="/text", value="教学")]),
                field("统一首行提示", HINT, "/text", "选择天启坦克，施放连锁电弧。", after=["t1"])
            ]))
        board = manage(a, "note", created, owner, decision="三项合并后复跑全部原始场景")
        require(board["decisions"][-1].startswith("三项") and board["next"] == "director.claim",
                "Decision was not preserved")
        combined = work(((a, alpha), (b, beta)), board, owner, reviewer)
        selected = dict(id=combined["id"], candidate=combined["candidate"])
        lab = b("director.session", selected)
        require(lab["revision"] == combined["candidate"], "Wrong session revision")
        checkpoint = b("session.save", dict(id=lab["id"], serial=0))["checkpoint"]
        tested = manage(a, "test", combined, owner, candidate=combined["candidate"])
        # Both coordinators disconnect with verification in flight.
    require(hashes(project) == initial, "An isolated operation wrote project files")
    with connect(studio, data, project) as call, connect(studio, data, project) as critic:
        restart = context(call, tested)
        require(restart["job"] == tested["job"] and restart["state"] == "testing",
                "Lost the pending verification after disconnect")
        lab = call("session.resume", dict(checkpoint=checkpoint))
        require(lab["revision"] == combined["candidate"], "Lost session base on restart")
        call("session.close", dict(id=lab["id"]))
        assessed, _ = wait(call, restart)
        require(assessed["state"] == "review" and assessed["receipt"]["steps"][0]["sameSimulation"],
                f"Baseline did not pass: {assessed['diagnostic']}")
        inputs = review_inputs(assessed)
        for invalid in (dict(job="a" * 32), dict(evidence=FALSE_DIGEST), dict(candidate=FALSE_DIGEST),
                        dict(checks=[True]), dict(checks=[True, 1])):
            manage(critic, "review", assessed, reviewer, reject=True, **{**inputs, **invalid})
        manage(call, "review", assessed, alpha, reject=True, **inputs)
        manage(call, "review", assessed, dict(reviewer, secret=alpha["secret"]), reject=True, **inputs)
        rejected = manage(critic, "review", assessed, reviewer,
                          **dict(inputs, checks=[True, False], reason="提示应明确要选择靶车。"))
        require(rejected["state"] == "rejected" and any(
            issue["op"] == "review" and "靶车" in issue["message"] for issue in rejected["issues"]
        ), "Negative criterion or the handoff reason was lost")
        manage(call, "apply", rejected, owner, reject=True, candidate=rejected["candidate"],
               evidence=rejected["evidence"])
        reopened = manage(call, "reopen", rejected, owner, task="t1", reason="改进标题与下游提示")
        require(task(reopened, "t3")["state"] == "blocked" and
                task(reopened, "t2")["state"] == "submitted" and
                not reopened["candidate"] and not reopened["evidence"] and not reopened["review"],
                "Old approvals, leases or dependent submissions survived repair")
        title = author(call, "claim", reopened, "t1", alpha)
        done = submit(call, title, "t1", alpha, title["lease"])
        hint = author(call, "claim", done, "t3", beta)
        fixed = submit(call, hint, "t3", beta, hint["lease"],
                       [dict(op="set", target=HINT, path="/text", value="选择天启坦克，点击连锁电弧，再选择靶车。")])
        combined = manage(call, "combine", fixed, owner)
        rerun = manage(call, "test", combined, owner, candidate=combined["candidate"])
        final, _ = wait(call, rerun)
        require(final["state"] == "review" and final["evidence"] != assessed["evidence"] and
                final["candidate"] != assessed["candidate"], f"Repair did not verify: {final['diagnostic']}")
        manage(critic, "review", final, reviewer, reject=True, **inputs)
        inputs = review_inputs(final)
        step = critic("job.result", dict(id=final["job"], step=0))
        require(step["result"]["passed"] == 4 and step["result"]["revision"] == final["candidate"],
                "Incomplete final regression results")
        edits = critic("director.plan", dict(id=final["id"]))["edits"]
        require(len(edits) == 3 and "靶车" in edits[-1]["value"], "Review did not inspect the final changes")
        path = root / "StudioOutput" / "Forge" / project.name / "jobs" / final["job"]
        proof = path / "step-0.json"
        original = proof.read_bytes()
        try:
            proof.write_bytes(original + b" ")
            manage(critic, "review", final, reviewer, reject=True, **inputs)
        finally:
            proof.write_bytes(original)
        approved = manage(critic, "review", final, reviewer, **inputs)
        require(approved["state"] == "approved", "Review not recorded")
        print("PASS  disconnect, exact baseline, criterion rejection, repair and tamper detection", flush=True)
        outcome = commit_and_restore(call, project, initial, approved, owner, reviewer, path)
        damaged = path.parents[1] / "director" / f"{diagnostics['conflict']}.json"
        original = damaged.read_bytes()
        try:
            record = json.loads(original)
            record["data"]["goal"] = "模拟损坏"
            damaged.write_text(json.dumps(record), encoding="utf8")
            rows = call("director.list")["goals"]
            require(any(g["id"] == diagnostics["conflict"] and g["state"] == "corrupt" for g in rows),
                    "Changed board was not isolated")
            call("director.context", dict(id=diagnostics["conflict"]), reject=True)
        finally:
            damaged.write_bytes(original)
        require(not call("job.list")["active"], "A test worker is still running")
        require(any(g["id"] == final["id"] and g["state"] == "rolled_back"
                    for g in call("director.list")["goals"]), "Missing final project context")
        return dict(ok=True, goal=final["id"], base=base, candidate=final["candidate"],
                    job=final["job"], evidence=final["evidence"], checkpoint=checkpoint,
                    receipt=final["receipt"], diagnostics=diagnostics, **outcome)


def commit_and_restore(call, project, initial, board, owner, reviewer, job_path):
    args = dict(candidate=board["candidate"], evidence=board["evidence"])
    manage(call, "apply", board, reviewer, reject=True, **args)
    manage(call, "apply", board, owner, reject=True, **dict(args, evidence=FALSE_DIGEST))
    recipe = job_path / "request.json"
    original = recipe.read_bytes()
    try:
        recipe.write_bytes(original + b" ")
        manage(call, "apply", board, owner, reject=True, **args)
    finally:
        recipe.write_bytes(original)

    def external_edit(base):
        change = plan(call, base, [dict(op="set", target=TITLE, path="/w", expected=148, value=149)])
        return call("project.apply", change)["transaction"]

    def undo_external(tx):
        call("project.undo", dict(base=tx["revision"], undo=tx["undo"]))

    before = external_edit(board["base"])
    external = hashes(project)
    require(context(call, board)["stale"], "External edit was not detected")
    manage(call, "apply", board, owner, reject=True, **args)
    require(hashes(project) == external, "Stale approval overwrote another editor")
    undo_external(before)
    require(hashes(project) == initial, "External editor rollback failed")
    saved = manage(call, "apply", board, owner, **args)
    revision = call("project.index")["revision"]
    require(saved["state"] == "applied" and revision == board["candidate"] and saved["undo"],
            "Reviewed candidate was not committed")
    require(call("project.index", dict(target=TITLE))["value"]["text"] == "电弧训练场",
            "Committed project did not include the approved title")
    rollback = dict(candidate=revision, undo=saved["undo"])
    manage(call, "rollback", saved, owner, reject=True, **dict(rollback, undo=before["undo"]))
    after = external_edit(revision)
    changed = hashes(project)
    manage(call, "rollback", saved, owner, reject=True, **rollback)
    require(hashes(project) == changed, "Rollback erased an external edit")
    undo_external(after)
    restored = manage(call, "rollback", saved, owner, **rollback)
    require(restored["state"] == "rolled_back" and hashes(project) == initial
            and call("project.index")["revision"] == board["base"], "Original bytes were not restored")
    manage(call, "rollback", restored, owner, reject=True, **rollback)
    print("PASS  guarded commit, stale external edits preserved, byte-for-byte restoration", flush=True)
    return dict(restored=True, undo=saved["undo"], passed=4)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--studio", required=True, type=Path)
    parser.add_argument("--data", required=True, type=Path)
    parser.add_argument("--artifacts", type=Path, help="Keep the isolated project under a new directory")
    args = parser.parse_args()
    with contextlib.ExitStack() as stack:
        if args.artifacts:
            root = args.artifacts.resolve()
            root.mkdir(parents=True)
        else:
            root = Path(stack.enter_context(tempfile.TemporaryDirectory(prefix="OreoDirector-")))
        data = args.data.resolve(strict=True)
        studio, project = prepare(args.studio.resolve(strict=True), data, root,
                                  ROOT / "examples/gameplay/EngineLab")
        result = disconnected(studio, data, root, project, hashes(project))
        result["production"] = production_guards(studio, data, root)
        report = json.dumps(result, ensure_ascii=False, indent=2)
        (root / "summary.json").write_text(report + "\n", encoding="utf8")
        print(report)


if __name__ == "__main__":
    main()
