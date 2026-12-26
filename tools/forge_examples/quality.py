"""Reproducible offline test of asset, map, review and release gates.

Pass --studio, --game and --data. --artifacts must name a NEW directory.
All trials use a disposable muted local game. This is a role simulation for
the orchestration protocol. It never sends data to an AI or online service.
"""
from __future__ import annotations

import argparse
import contextlib
import hashlib
import json
from pathlib import Path
import shutil
import tempfile
from zipfile import ZipFile

from . import assets
from .director import author, manage, register, review_inputs, submit, wait
from .workflow import ROOT, connect, hashes, plan, prepare, require


def save(path, obj):
    path.write_text(json.dumps(obj, ensure_ascii=False, indent=2) + "\n", encoding="utf8")


def inspect_proof(report, accepted=True):
    checks = {row["kind"]: row["result"] for row in report["checks"]}
    if accepted:
        failures = [(c["kind"], c["result"]) for c in report["checks"] if c["state"] == "failed"]
        require(report["complete"] and not failures, str(failures)[:2000])
        require(checks["assets"]["declared"] and checks["assets"]["current"], "Not built from the recipes")
        require(checks["outcome"]["report"]["result"] == "won", "No real match finish")
        require(checks["outcome"]["report"]["frames"] == 210, "Unexpected win frame")
        require(checks["players"]["compiled"]["total"] == 2, "Missing compiled input trials")
        require(all(m["ok"] for m in checks["visual"]["regions"]), "Missing pixels")
    return checks


def verify_export(call, report, log):
    key = report["receipt"]
    sealed = call("quality.seal", dict(base=report["revision"], receipt=key))
    require(not sealed["published"] and sealed["verified"], "Unexpected publishing behavior")
    with ZipFile(sealed["path"]) as archive:
        name = report["id"] + ".oreopak"
        require(sorted(archive.namelist()) == sorted([name, "Verification.json"]), "Unexpected archive members")
        require(hashlib.sha256(archive.read(name)).hexdigest() == report["id"], "Pack was changed")
        proof = json.loads(archive.read("Verification.json"))
        require(proof["receipt"] == key and proof["id"] == report["id"], "Wrong proof")
        require(not any(t in json.dumps(proof) for t in ["StudioOutput", "recipes.json", "config.toml"]),
                "Found a private environment path")
    shutil.copyfile(sealed["path"], log / "Validated.zip")
    return sealed["sha256"]


def changed_file(path):
    """Restore even on a failing assertion. Only called on files in the lab."""
    @contextlib.contextmanager
    def changed():
        before = path.read_bytes()
        try:
            path.write_bytes(before + b"invalid")
            yield
        finally:
            path.write_bytes(before)
    return changed()


def evidence_test(call, report, project, root):
    checks = inspect_proof(report)
    key = report["receipt"]
    shot = Path(checks["visual"]["screenshot"])
    require(shot.resolve().is_relative_to(root.resolve()), "Untrusted capture path")
    require(shot.name == "frame-0026.png", "Unexpected shot")
    saved = dict(receipt=key)
    call("quality.check", saved)
    invalid = {}
    for name, path in [
            ("capture", shot), ("depth", shot.with_name("frame-0026-depth.png")),
            ("engineConfig", root / "config.toml"), ("assetSource", project / "Assets/src/badge.png")]:
        with changed_file(path):
            err = call("quality.check", saved, reject=True)
            invalid[name] = err["code"]
            call("quality.seal", dict(saved, base=report["revision"]), reject=True)
    call("quality.check", saved)
    return invalid


def prepare_source(project, vram):
    src, manifest = assets.setup(project)
    recipes = json.loads(manifest.read_text(encoding="utf8"))
    for recipe in recipes["recipes"]:
        recipe["plugin"] = "signal.run"
    save(manifest, recipes)
    require((src / "badge.png").is_file(), "Missing example artwork")
    if vram:
        path = project / "Quality.json"
        profile = json.loads(path.read_text(encoding="utf8"))
        profile["benchmarks"][0]["budgets"]["maxGpuLocalMiB"] = 4096
        save(path, profile)


def candidate(a, b):
    base = a("project.index")["revision"]
    lead, author_a, author_b, critic = [register(call, name) for call, name in
                                        ((a, "producer"), (a, "art"), (b, "missions"), (b, "reviewer"))]
    terrain = b("map.decorate", dict(base=base, map="project/polar.map", style="scatter",
                                      count=6, region=[48, 48, 32, 32], seed=321))
    require(terrain["ok"], str(terrain["report"].get("issues")))
    art = a("asset.build", dict(base=base))
    require(art["ok"] and len(art["items"]) == 8, str(art["diagnostics"]))
    ui = dict(op="set", target="signal.run/@layout/sector", path="/text", value="余波行动    /    中继站 0{value}")
    board = a("director.create", dict(lead, base=base, goal="为余波行动交付极地分区、界面与素材更新",
              reviewer=critic["agent"], decisions=["保留原胜负条件、按键与战役存档格式"],
              criteria=["八项素材按配方随包部署", "极地景物与中继站提示按计划更新", "在成品包通过两组输入并于第 210 帧胜利"],
              requirements=[dict(title="同步模型、动画与贴图", changes=art["edits"]),
                            dict(title="布置极地地图，修正站点提示", changes=[terrain["edit"], ui])]))
    require(board["quality"] and board["total"] == 3, "Missing release gate or task")
    print("Tasks", [(t["id"], t["target"], t["after"]) for t in board["tasks"]], flush=True)
    for t, (call, identity) in zip(board["tasks"], [(a, author_a), (b, author_b), (b, author_b)]):
        claimed = author(call, "claim", board, t["id"], identity)
        board = submit(call, claimed, t["id"], identity, claimed["lease"])
    combined = manage(a, "combine", board, lead)
    require(combined["state"] == "combined", f"Conflict: {combined['diagnostic']}")
    print("Real graphics acceptance on isolated candidate", combined["candidate"], flush=True)
    started = manage(a, "test", combined, lead, candidate=combined["candidate"])
    return started, lead, critic, terrain["sha256"]


def regression(call, report, log):
    """Run a deliberately broken workload on the same build and compare it."""
    base = report["revision"]
    profile = call("quality.plan")
    spec = profile["policy"]
    shot = spec["shots"][0]
    shot["regions"][0]["maxChangedPermille"] = 10
    shot["regions"].append({"layer": "objects", "owner": "MISSING", "metric": "covered", "max": 0})
    bench = spec["benchmarks"][0]
    bench["budgets"]["maxWorkingSetMiB"] = 1
    spec["journeys"][0]["outcome"] = "lost"
    edit = dict(op="quality", expected=profile["policySha256"], spec=spec)
    change = plan(call, base, [edit])
    applied = call("project.apply", change)
    require(applied["saved"], "Policy edit did not save")
    revision = applied["candidate"]
    try:
        build = call("pack.build", {"base": revision})
        require(build["id"] == report["id"], "Quality-only change affected the shipped bytes")
        result = call("quality.run", dict(base=revision, id=report["id"], baseline=report["receipt"]))
        bad = call("quality.report", dict(receipt=result["receipt"]))
        save(log / "negative.json", bad)
        failed = sorted(r["kind"] for r in bad["checks"] if r["state"] == "failed")
        require(failed == ["outcome", "performance", "visual"], f"Unexpected failures: {failed}")
        require(not bad["passed"] and not bad["complete"], "Invalid delivery passed")
        kinds = {"outcome": "outcome", "performance": "budget", "visual": "missingBody"}
        for i, row in enumerate(bad["checks"]):
            if row["state"] != "failed":
                continue
            finding = row["failure"]
            require(finding["code"] == kinds[row["kind"]]
                    and result["checks"][i]["failure"] == finding, "Diagnostic lost in job summary")
            node = bad
            for part in finding["pointer"].split("/")[1:]:
                node = node[int(part)] if isinstance(node, list) else node[part]
            require(isinstance(node, dict), "Diagnostic does not point to the failed observation")
        checks = inspect_proof(bad, False)
        require(checks["visual"]["regions"][-1]["ok"] is False, "Missing body was accepted")
        require(checks["visual"]["regions"][0]["delta"]["withinBudget"], "Visual instability")
        require(not checks["performance"]["runs"][0]["ok"], "RSS limit ignored")
        call("quality.seal", dict(base=revision, receipt=result["receipt"]), reject=True)
        call("quality.check", dict(receipt=report["receipt"]), reject=True)
        delta = call("quality.compare", dict(before=report["receipt"], after=result["receipt"]))
        save(log / "compare.json", delta)
        require(sorted(c["kind"] for c in delta["changes"] if c.get("regression")) == failed,
                "Regression not attributed")
        require(not delta["changedFiles"] and not delta["samePolicy"] and delta["sameRules"],
                "Policy-only change incorrectly attributed to game")
    finally:
        call("project.undo", dict(base=revision, undo=applied["transaction"]["undo"]))
    return failed


def relative_goal(call, report, lead, critic, log):
    """A policy-only follow-up, with a quality receipt separate from test.accept."""
    profile = call("quality.plan")
    spec = profile["policy"]
    spec["requireSameLogic"] = True
    spec["shots"][0]["regions"][0]["maxChangedPermille"] = 10
    edit = dict(op="quality", expected=profile["policySha256"], spec=spec)
    worker = register(call, "gates")
    request = dict(lead, base=report["revision"], reviewer=critic["agent"],
                   goal="用已验收的成品复核逻辑与画面", criteria=["逻辑一致并保持原来的界面"],
                   requirements=[dict(title="启用相对验收", changes=[edit])])
    call("director.create", request, reject=True)
    call("director.create", dict(request, qualityBaseline="0" * 64), reject=True)
    baseline = report["receipt"]
    board = call("director.create", dict(request, qualityBaseline=baseline))
    require(board["qualityBaseline"] == baseline and len(board["tasks"]) == 1, "Missing reference")
    task = board["tasks"][0]["id"]
    claimed = author(call, "claim", board, task, worker)
    board = submit(call, claimed, task, worker, claimed["lease"])
    combined = manage(call, "combine", board, lead)
    started = manage(call, "test", combined, lead, candidate=combined["candidate"])
    ready, _ = wait(call, started, timeout=900)
    require(ready["state"] == "review", str(ready.get("diagnostic"))[:1200])
    evidence = next(s for s in ready["receipt"]["steps"] if s.get("receipt"))
    tested = call("quality.report", dict(receipt=evidence["receipt"]))
    require(evidence["qualityBaseline"] == tested["baseline"] == baseline, "Lost quality baseline")
    logic = inspect_proof(tested)["logic"]
    require(logic["requireSameLogic"] and logic["changedSinceBaseline"] == [], "Logic not compared")
    approved = manage(call, "review", ready, critic, **review_inputs(ready))
    applied = manage(call, "apply", approved, lead, candidate=ready["candidate"], evidence=ready["evidence"])
    call("quality.check", dict(receipt=evidence["receipt"]))
    manage(call, "rollback", applied, lead, candidate=applied["candidate"], undo=applied["undo"])
    require(call("project.index")["revision"] == report["revision"], "Policy rollback failed")
    save(log / "relative.json", tested)
    return evidence["receipt"]


def produce(studio, game, data, root, log, vram, negative, relative=False):
    exe, project = prepare(studio, data, root, ROOT / "examples/gameplay/SignalRun", game)
    prepare_source(project, vram)
    external = None
    if relative:
        external = root / "Maps" / "ridge-external.map"
        external.parent.mkdir(exist_ok=True)
        shutil.copyfile(project / "Maps" / "ridge.map", external)
        path, = (project / "Scenarios").glob("*.json")
        case = json.loads(path.read_text(encoding="utf8"))
        case["map"] = "game/" + external.name
        save(path, case)
    initial = hashes(project)
    runtime = root / "Oreo.exe"
    with connect(exe, data, project, game=runtime) as a, connect(exe, data, project, game=runtime) as b:
        started, lead, critic, terrain_hash = candidate(a, b)
    # A real process handoff. The original clients no longer exist.
    with connect(exe, data, project, game=runtime) as call:
        ready, jobs = wait(call, started, timeout=900)
        save(log / "review.json", ready)
        require(ready["state"] == "review", str(ready.get("diagnostic"))[:1200])
        require(initial == hashes(project), "Staged review modified the project")
        proof = next(s for s in ready["receipt"]["steps"] if s.get("receipt"))
        receipt = proof["receipt"]
        report = call("quality.report", {"receipt": receipt})
        save(log / "quality.json", report)
        require(report["revision"] == ready["candidate"], "Unbound receipt")
        checks = inspect_proof(report)
        require(checks["visual"]["regions"][3]["eligibleBodies"] > 0, "No eligible object")
        require(report["files"]["Maps/polar.map"]["sha256"] == terrain_hash, "Wrong map bytes")
        preview = Path(checks["visual"]["screenshot"])
        require(preview.resolve().is_relative_to(root.resolve()), "Unexpected preview path")
        shutil.copyfile(preview, log / "capture.png")
        call("quality.check", dict(receipt=receipt), reject=True)
        review = review_inputs(ready)
        manage(call, "review", ready, lead, reject=True, **review)
        approved = manage(call, "review", ready, critic, **review)
        saved = manage(call, "apply", approved, lead, candidate=approved["candidate"], evidence=approved["evidence"])
        require(call("asset.audit")["current"], "Recipe drift")
        require("中继站" in (project / "Plugins/Signal/ui.json").read_text(encoding="utf8"), "No title")
        print("Testing substitutions and sealed artifact", receipt, flush=True)
        invalid = evidence_test(call, report, project, root)
        digest = verify_export(call, report, log)
        relative_receipt = None
        if external is not None:
            with changed_file(external):
                for method in ("quality.check", "quality.seal"):
                    params = dict(receipt=receipt)
                    if method == "quality.seal":
                        params["base"] = report["revision"]
                    err = call(method, params, reject=True)
                    require(err["code"] == -32009 and external.name in err["message"],
                            f"Map substitution was not attributed: {err}")
            call("quality.check", dict(receipt=receipt))
            print("Testing a pinned quality baseline and scenario map", flush=True)
            relative_receipt = relative_goal(call, report, lead, critic, log)
        failed = regression(call, report, log) if negative else []
        manage(call, "rollback", saved, lead, candidate=saved["candidate"], undo=saved["undo"])
        require(initial == hashes(project), "Rollback did not restore original files")
        call("quality.check", dict(receipt=receipt), reject=True)
        return dict(project="SignalRun", job=jobs, goal=saved["id"], package=report["id"], receipt=receipt,
                    checks=[dict(kind=c["kind"], state=c["state"]) for c in report["checks"]],
                    tamperingRejected=invalid, negative=failed, sealed=digest, restored=True,
                    relativeReceipt=relative_receipt, externalMapChecked=external is not None)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for arg in ("studio", "game", "data", "artifacts"):
        parser.add_argument("--" + arg, type=Path, required=True)
    parser.add_argument("--check-vram", action="store_true", help="Also require a Windows DXGI sample")
    parser.add_argument("--negative", action="store_true", help="Also run three failing gates and compare")
    parser.add_argument("--relative", action="store_true", help="Test a second goal with a locked quality reference and a game map")
    parser.add_argument("--keep-lab", action="store_true", help="Preserve test binaries, output and local state")
    opt = parser.parse_args()
    log = opt.artifacts.resolve()
    log.mkdir(parents=True)
    with contextlib.ExitStack() as stack:
        if opt.keep_lab:
            root = log / "Lab"
            root.mkdir()
        else:
            root = Path(stack.enter_context(tempfile.TemporaryDirectory(prefix="oreoqc-")))
        result = produce(opt.studio.resolve(), opt.game.resolve(), opt.data.resolve(), root, log,
                         opt.check_vram, opt.negative, opt.relative)
        save(log / "summary.json", result)
        print(json.dumps(result, ensure_ascii=False, indent=2), flush=True)


if __name__ == "__main__":
    main()
