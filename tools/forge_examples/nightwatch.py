"""Regenerate Nightwatch, prove both endings, then play the sealed build across a restart."""
from __future__ import annotations

import argparse
import base64
import hashlib
import json
from pathlib import Path
import shutil
import zipfile

from .workflow import ROOT, connect, prepare, require


def save(path, obj):
    path.write_text(json.dumps(obj, ensure_ascii=False, indent=2) + "\n", encoding="utf8")


def digest(data):
    return hashlib.sha256(data).hexdigest()


def blueprint(call, project, log):
    source = json.loads((ROOT / "examples/forge/maps/watch.json").read_text(encoding="utf8"))
    generated = call("map.generate", dict(spec=source))
    require(generated["report"]["ok"] and len(generated["report"]["paths"]) == 2,
            "Both spawn corridors must have a path")
    params = dict(spec=source, name="Rebuild", region=[33, 34, 39, 34], count=56,
                  seed=282, style="scatter", includeBase64=True)
    plan = call("map.decorate", params)
    require(plan["ok"] and not plan["saved"] and plan["report"]["changes"]["outsideRegion"] == 0,
            "Out-of-scope terrain write")
    require(plan["sourceSha256"] == digest(base64.b64decode(generated["base64"], validate=True)),
            "Inconsistent blueprint identity")
    raw = base64.b64decode(plan["base64"], validate=True)
    require(raw == (project / "Maps/watch.map").read_bytes(), "Map is out of date")
    require(digest(raw) == plan["sha256"] and plan["report"]["decoration"]["placed"] == 56,
            "Map digest or tree count changed")
    (log / "overview.png").write_bytes(base64.b64decode(plan["report"]["preview"]["pngBase64"]))
    save(log / "map.json", plan["report"])
    return digest(raw)


def verify(call, log):
    policy = call("quality.plan")
    base = policy["revision"]
    require(policy["declared"] and policy["engineAvailable"], "No game or missing Quality.json")
    build = call("pack.build", dict(base=base))
    result = call("quality.run", dict(base=base, id=build["id"]))
    query = dict(receipt=result["receipt"])
    report = call("quality.report", query)
    save(log / "quality.json", report)
    checks = report["checks"]
    for row in checks:
        print(row["kind"], row["case"], row["state"], flush=True)
    require(report["complete"] and report["grade"] == "playthrough",
            "Evidence failed, see quality.json")
    actual = {}
    for row in checks:
        data = row["result"]
        if row["kind"] == "outcome":
            actual[row["case"]] = [data["report"]["result"], data["report"]["frames"]]
        if row["kind"] == "visual":
            capture = Path(data["screenshot"]).read_bytes()
            require(digest(capture) == data["sha256"], "Capture changed")
            (log / (row["case"] + ".png")).write_bytes(capture)
        if row["kind"] == "players":
            for mode in ("source", "compiled"):
                runs = data[mode]["cases"][0]["runs"]
                require(sorted(r["size"] for r in runs) == [[1280, 720], [1600, 900]]
                        and all(r["ok"] for r in runs), "Input coverage is incomplete")
    # Defeat presentation and the end-of-match queue can outlive the rule.
    # Never infer a win from reaching the frame limit or demand a fixed exit frame.
    require(set(actual) == {"dawn", "blackout"}
            and actual["dawn"][0] == "won" and 750 <= actual["dawn"][1] <= 780
            and actual["blackout"][0] == "lost" and 455 <= actual["blackout"][1] <= 475,
            str(actual))
    call("quality.check", query)
    seal = call("quality.seal", dict(query, base=base))
    require(not seal["published"], "This test only produces a local proof")
    shutil.copyfile(seal["path"], log / "Validated.zip")
    with zipfile.ZipFile(log / "Validated.zip") as z:
        names = z.namelist()
        require(len(names) == 2 and "Verification.json" in names, "Unexpected public files")
        data = z.read(next(n for n in names if n.endswith(".oreopak")))
        require(digest(data) == build["id"], "Wrong package in public archive")
    (log / "Nightwatch.oreopak").write_bytes(data)
    return dict(package=build["id"], receipt=result["receipt"], endings=actual)


def play(studio, data, game, log):
    # The second runtime has no development projects, editor state or test data.
    home = log / "Player"
    home.mkdir()
    exe, package = prepare(studio, data, home, log / "Nightwatch.oreopak", game)
    args = dict(slot="test")
    with connect(exe, data, package) as call:
        start = call("flow.status", args)
        lost = call("flow.play", dict(args, version=start["version"], frames=560))
        require(lost["last"]["outcome"] == "lost" and lost["canRetry"] and not lost["finished"],
                "A loss granted progress")
    controls = json.loads((ROOT / "examples/gameplay/Nightwatch/Acceptance/orders.json")
                          .read_text(encoding="utf8"))["inputs"]
    with connect(exe, data, package) as call:
        resume = call("flow.status", args)
        require(resume["version"] == lost["version"], "Loss did not persist")
        won = call("flow.play", dict(args, version=resume["version"], frames=900, inputs=controls))
        require(won["inputsPassed"] and won["last"]["outcome"] == "won" and won["finished"],
                "Player did not finish the campaign")
    with connect(exe, data, package) as call:
        final = call("flow.status", args)
        require(final["version"] == won["version"] and final["cleared"] == 1,
                "Won stage disappeared after restart")
    save(log / "campaign.json", {"loss": lost["last"], "victory": won["last"], "state": final})
    return [lost["last"]["outcome"], won["last"]["outcome"]]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for k in ("studio", "game", "data", "artifacts"):
        parser.add_argument("--" + k, type=Path, required=True)
    args = parser.parse_args()
    studio, game, data, log = (p.resolve() for p in (args.studio, args.game, args.data, args.artifacts))
    log.mkdir(parents=True)
    home = log / "Lab"
    home.mkdir()
    exe, project = prepare(studio, data, home, ROOT / "examples/gameplay/Nightwatch", game)
    with connect(exe, data, project) as call:
        terrain = blueprint(call, project, log)
        result = verify(call, log)
    result["map"] = terrain
    result["campaign"] = play(studio, data, game, log)
    save(log / "summary.json", result)
    print(json.dumps(result, indent=2))


if __name__ == "__main__":
    main()
