"""Run isolated Crossing fault injection, unattended repair and rollback.

python -m tools.forge_examples.repair --studio PATH --game PATH --data DIR --work NEW_DIR
No installation changes. By default use distinct local QA identities for testing
the review protocol. These scripted checks do not constitute human approval.
"""
from __future__ import annotations

import argparse
import json
from pathlib import Path
import time

from .workflow import ROOT, connect, hashes, plan, prepare, require

GAME = ROOT / "examples/gameplay/Crossing"
PROJECT = "pass.convoy"
UI = "Plugins/Convoy/ui.json"
LOGIC = "Plugins/Convoy/logic.lua"
DRIVE = {"kind": "scenario", "case": "bridge.json"}
DISPATCH = {"kind": "acceptance", "case": "dispatch.json"}


def save(file, data):
    file.write_text(json.dumps(data, indent=2, ensure_ascii=False) + "\n", encoding="utf8")


def exercise(studio, game, data, folder, sample, fault, check_baseline=False):
    folder.mkdir(exist_ok=False)
    exe, project = prepare(studio, data, folder, sample, game)
    launch = lambda: connect(exe, data, project, game=folder / "Oreo.exe")
    report = folder / "evidence"
    report.mkdir()
    for ini in ("VERA.INI", "RA2MD.ini"):
        require(all(key in (folder / ini).read_text() for key in
                    ["SoundVolume=0", "VoiceVolume=0", "ScoreVolume=0",
                     "MusicVolume=0", "InGameMusic=no"]), "sound enabled")

    baseline = None
    if fault == "binding" and check_baseline:
        # Seal the known-good project before the fault exists. Only this
        # disposable copy is required to use its external comparison.
        with launch() as call:
            base = call("project.index")["revision"]
            pack = call("pack.build", dict(base=base))
            measured = call("quality.run", dict(base=base, id=pack["id"]))
            require(measured["passed"] and measured["ok"], "failed to establish a baseline")
            save(report / "00-baseline.json", measured)
            baseline = measured["receipt"]
        profile = project / "Quality.json"
        policy = json.loads(profile.read_text(encoding="utf-8-sig"))
        policy["requireSameLogic"] = True
        save(profile, policy)
        print("binding established external QA baseline", flush=True)

    # Never change the authoring project. The injected mistake becomes an
    # ordinary, valid, failing base in a separate copy.
    if fault == "stuck":
        path = project / LOGIC
        good = path.read_text(encoding="utf-8-sig")
        marker = "path={{59-3*i,66}}"
        require(good.count(marker) == 1, "the starting waypoint changed")
        path.write_text(good.replace(marker, "path={{54-3*i,66}}"), encoding="utf8")
        primary, related, allowed = DRIVE, DISPATCH, [LOGIC]
        titles = ["首车驶离起点并在断桥前停车", "车辆状态及两路按钮验收保持有效"]
        options = [
            ("车距不足，先尝试将目标向前挪一格",
             [dict(op="source", plugin=PROJECT, role="simulation",
                   text=good.replace(marker, "path={{55-3*i,66}}"))]),
            ("起点被写成了目标，恢复近岸等候格",
             [dict(op="source", plugin=PROJECT, role="simulation", text=good)]),
        ]
    else:
        path = project / UI
        controls = json.loads(path.read_text(encoding="utf-8-sig"))
        target = next(v for v in controls if v["id"] == ("repair" if fault == "button" else "lamp"))
        allowed = [UI]
        related = DRIVE
        if fault == "button":
            require(target["command"] == "repair", "unexpected initial repair binding")
            target["command"] = "detour"
            primary = DISPATCH
            titles = ["抢修按钮只发送抢修指令", "按键与绕行未受损"]
            options = [("命令错接到绕行，恢复抢修按钮的目标", [
                dict(op="set", target=PROJECT + "/@layout/repair",
                     path="/command", expected="detour", value="repair")])]
        else:
            filename = target.pop("image")
            primary = dict(kind="binding", file=filename,
                           target=dict(kind="ui", plugin=PROJECT, widget="lamp"))
            titles = ["探照灯按钮引用已登记的图片", "发布后的绑定与工程一致"]
            options = []
        save(path, controls)
    broken = hashes(project)
    with launch() as call:
        owner, agent, critic = [call("director.register", {"agent": key})
                                for key in ("operator", "mechanic", "inspector")]
        base = call("project.index")["revision"]
        request = dict(owner, key="convoy-" + fault, title="断桥撤离 · " + fault,
                       base=base, reviewer=critic["agent"], allow=allowed,
                       primary=primary, related=[related], criteria=titles, attempts=3, seconds=1800)
        if baseline is not None:
            call("repair.create", request, reject=True)
            request["qualityBaseline"] = baseline
        call("repair.create", dict(request, key="weaken", allow=["Acceptance/dispatch.json"]), reject=True)
        call("repair.create", dict(request, key="self", reviewer=owner["agent"]), reject=True)
        t = call("repair.create", request)
        ident = {"id": t["id"]}
        require(call("repair.create", request)["reused"], "lost response created an extra task")
        save(report / "01-open.json", t)
        print(f"{fault} {t['id']} submitted, closing the service", flush=True)

    # This process is not a poller. The service exits completely. Waiting on
    # the last published journal is purely observational. A missing worker
    # cannot be rescued by a status read, and will therefore fail the test.
    def unattended(destinations):
        file = folder / "StudioOutput/Forge" / project.name / "director/repairs" / (t["id"] + ".json")
        until = time.monotonic() + 1000
        while time.monotonic() < until:
            if file.is_file():
                try:
                    state = json.loads(file.read_bytes())["data"]
                    if state["phase"] in destinations or state["phase"] == "stopped":
                        return
                except PermissionError:
                    pass
            time.sleep(.5)
        raise TimeoutError(f"missing unattended transition {file}")

    unattended({"waiting"})
    with launch() as call:
        t = call("repair.status", ident)
        save(report / "02-before.json", t)
        require(t["phase"] == "waiting" and t["next"] == "repair.assign", t["reason"])
        require(len(t["jobs"]) == 2 and t["jobs"][1]["outcome"] == "content", "unconfirmed failure")
        if fault == "stuck":
            minimum = t["diagnostic"]["minimal"]
            require(minimum["verified"], "insufficient reduction evidence")
            save(report / "reduced.json", call("job.result", dict(id=minimum["job"], step=minimum["step"])))
        if fault == "binding":
            params = dict(base=base, file=primary["file"], target=primary["target"])
            options = [("素材已登记，恢复绘制节点的绑定", call("provenance.bind", params)["edits"])]
        assigned = dict(owner, **ident, version=t["version"], executor=agent["agent"])
        call("repair.assign", dict(assigned, executor=critic["agent"]), reject=True)
        t = call("repair.assign", assigned)
        candidates = []
        for hypothesis, edits in options:
            candidate = plan(call, base, edits)["candidate"]
            candidates.append(dict(hypothesis=hypothesis, edits=edits, candidate=candidate))
        args = dict(agent, **ident, version=t["version"], base=base, options=candidates)
        other = dict(op="set", target=PROJECT + "/mission", path="/required", expected=2, value=1)
        weakened = dict(plan(call, base, [other]), hypothesis="change the requirement")
        weakened.pop("base")
        call("repair.propose", dict(args, options=[weakened]), reject=True)
        call("repair.propose", dict(args, options=[candidates[0]] * 2), reject=True)
        if baseline is not None:
            # Only touch the disposable baseline produced by this run. Reuse
            # the exact proposal and version after restoring the original.
            record = folder / "StudioOutput/Forge" / project.name / "quality" / (baseline + ".json")
            snapshot = record.read_bytes()
            saved = report / "held-baseline.json"
            rejections = []
            for fault_kind in ("missing", "damaged"):
                if fault_kind == "missing":
                    record.rename(saved)
                else:
                    record.write_bytes(snapshot + b"\n")
                try:
                    error = call("repair.propose", args, reject=True)
                    reason = f"quality receipt {fault_kind}"
                    require(reason in str(error), f"unexpected baseline error: {error}")
                    still = call("repair.status", ident)
                    require(still["phase"] == "waiting" and still["version"] == t["version"]
                            and not still["options"] and still["attempt"] == 0,
                            "failed baseline check consumed a candidate")
                    rejections.append(dict(reason=fault_kind, rejected=True, used=still["attempt"],
                                           diagnostic=reason))
                finally:
                    if fault_kind == "missing":
                        saved.rename(record)
                    else:
                        record.write_bytes(snapshot)
            require(record.read_bytes() == snapshot, "baseline restoration failed")
            save(report / "02-baseline-guards.json", rejections)
        t = call("repair.propose", args)
        save(report / "03-candidates.json", t)
        call("repair.propose", args, reject=True)
        print(f"{fault} submitted {len(options)} proposal(s), closing again", flush=True)
    unattended({"review", "waiting"})
    with launch() as call:
        t = call("repair.status", ident)
        save(report / "04-tested.json", t)
        require(t["phase"] == "review", t)
        if baseline is not None:
            require(t["qualityBaseline"] == baseline, "authorised comparison changed")
            job = t["jobs"][-1]["id"]
            steps = call("job.status", dict(id=job))["results"]
            i = next(i for i, row in enumerate(steps) if row["method"] == "quality.run")
            proof = call("job.result", dict(id=job, step=i))["result"]
            require(proof["passed"] and proof["baseline"] == baseline,
                    "repair lost its external comparison")
            save(report / "04-quality.json", proof)
        require(hashes(project) == broken, "worker published without approval")
        require(t["attempt"] == len(options), "candidate progression failed")
        require(call("repair.plan", dict(**ident, candidate=t["candidate"]))["edits"] == options[-1][1],
                "review plan differs from submission")
        proof = dict(**ident, candidate=t["candidate"], evidence=t["evidence"])
        call("repair.apply", dict(owner, **proof, version=t["version"]), reject=True)
        decision = dict(**proof, version=t["version"], checks=[True, True],
                        reason="隔离自动验收，复核原故障、相邻用例、完整回归和发布包")
        call("repair.review", dict(agent, **decision), reject=True)
        call("repair.review", dict(critic, **dict(decision, checks=[True])), reject=True)
        call("repair.review", dict(critic, **dict(decision, evidence="0"*64)), reject=True)
        t = call("repair.review", dict(critic, **decision))
        apply = dict(owner, **proof, version=t["version"])
        # On this disposable copy, damage one recipe at a time, even after
        # review. Neither the signed-off task nor the project may advance.
        rejected = []
        for row in [r for r in t["jobs"] if r["outcome"] == "content" and r["index"] == 0] + [t["jobs"][-1]]:
            job = row["id"]
            require(len(job) == 32 and all(c in "0123456789abcdef" for c in job), "invalid job")
            recipe = folder / "StudioOutput/Forge" / project.name / "jobs" / job / "request.json"
            original = recipe.read_bytes()
            try:
                recipe.write_bytes(original + b"\n")
                error = call("repair.apply", apply, reject=True)
                require("recipe changed" in str(error), "recipe mismatch went unchecked")
            finally:
                recipe.write_bytes(original)
            status = call("repair.status", ident)
            require(status["phase"] == "approved" and status["version"] == t["version"]
                    and hashes(project) == broken, "damaged evidence caused a write")
            rejected.append(dict(id=job, stage=row["stage"], rejected=True))
        require(len(rejected) == 3, "expected two original checks and final regression")
        save(report / "04-tamper.json", rejected)
        t = call("repair.apply", apply)
        save(report / "05-applied.json", t)
        call("repair.apply", apply, reject=True)
        require(t["phase"] == "applied", "no applied job")
        require(call("repair.check", dict(probe=primary))["ok"], "live fix did not hold")
        require(call("repair.check", dict(probe=related))["ok"], "secondary check after apply failed")
        undo = dict(owner, **ident, version=t["version"], candidate=t["candidate"], undo=t["undo"])
        call("repair.rollback", dict(undo, undo="0"*64), reject=True)
        t = call("repair.rollback", undo)
        call("repair.rollback", undo, reject=True)
        require(t["phase"] == "rolled_back" and hashes(project) == broken, "inexact rollback")
        require(not call("repair.check", dict(probe=primary))["ok"], "rollback did not restore failure")
        save(report / "06-rollback.json", t)
        print(f"PASS {fault} reproduced, isolated, verified, approved and rolled back", flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for opt in ("studio", "game", "data", "work"):
        parser.add_argument("--" + opt, required=True, type=Path)
    parser.add_argument("--project", type=Path, default=GAME)
    parser.add_argument("--fault", action="append", choices=("stuck", "button", "binding"))
    parser.add_argument("--check-baseline", action="store_true",
                        help="also require the original logic receipt when repairing the image binding")
    args = parser.parse_args()
    args.work.mkdir(parents=True, exist_ok=False)
    for fault in args.fault or ("stuck", "button", "binding"):
        exercise(args.studio.resolve(), args.game.resolve(), args.data.resolve(),
                 args.work.resolve() / fault, args.project.resolve(), fault, args.check_baseline)


if __name__ == "__main__":
    main()
