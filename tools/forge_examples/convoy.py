"""Measure real vehicle travel in a muted local build, with a stationary control."""
from __future__ import annotations

import argparse
import base64
import contextlib
import hashlib
import json
from pathlib import Path
import tempfile

from .workflow import ROOT, connect, prepare, require


def write(path, data):
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(data, ensure_ascii=False, indent=2) + "\n", encoding="utf8")


def configure(project, count, repeats, gpu):
    scenario = dict(map="project/column.map", seed=98654)
    trial = dict(scenario, version=1, title=f"{count} 辆卡车逐车核对进度和终点",
                 plugin="column", frames=837, actors=dict(pilot=dict(type="APOC", owner="human")),
                 assertions=[dict(frame=frame, actor="pilot", metric="attribute", name=key, value=count)
                             for frame, key in [(110, "orders"), (516, "advanced"), (836, "arrived")]])
    write(project / "Scenarios/drive.json", trial)
    budgets = dict(minMobile=count, minPictures=60, minTicks=350,
                   maxTickP99Ms=100, maxWorkingSetMiB=4096)
    if gpu:
        budgets["maxGpuLocalMiB"] = 5120
    quality = dict(version=1, shots=[dict(
        scenario, id="rolling", frame=350, regions=[
            dict(layer="bodies", metric="occupied", owner="TRUCKA", min=100),
            dict(layer="depth", metric="occupied", min=100)])],
        benchmarks=[dict(scenario, id="drive", frames=512, warmup=110,
                         repeats=repeats, budgets=budgets)],
        journeys=[dict(scenario, id="arrive", frames=1040, minEndFrame=840,
                       maxEndFrame=1039, outcome="won")])
    write(project / "Quality.json", quality)


def measure(call, log, n, stationary, digest):
    label = "stationary" if stationary else "driving"
    suite = call("test.suite")
    write(log / (label + ".json"), suite)
    result = suite["scenarios"]["drive.json"]
    require(result.get("traceComplete") and result["mapDigest"] == digest, str(result.get("error")))
    rows = result["assertions"]
    require(len(rows) == 3 and all(r["observed"] for r in rows), "Missing motion readings")
    counts = {r["assertion"]["name"]: r["actual"] for r in rows}
    expected = 0 if stationary else n
    require(counts == dict(orders=expected, advanced=expected, arrived=expected)
            and all(r["passed"] != stationary for r in rows)
            and suite["ok"] != stationary, f"Invalid {label} control: {counts}")
    print(n, label, counts, flush=True)
    return counts


def benchmark(call, log, summary, repeats):
    base = call("project.index")["revision"]
    package = call("pack.build", dict(base=base))
    run = call("quality.run", dict(base=base, id=package["id"]))
    query = dict(receipt=run["receipt"])
    report = call("quality.report", query)
    write(log / "quality.json", report)
    require(report["passed"] and report["complete"] and report["id"] == package["id"],
            f"Inspect {log / 'quality.json'}")
    passed = {s["kind"]: s["result"] for s in report["checks"] if s["state"] == "passed"}
    proof = passed["logic"]["cases"]["drive.json"]
    require(proof["map"] == summary["map"] and proof["traceComplete"], "Motion evidence mismatch")
    outcome = passed["outcome"]["report"]
    require(outcome["result"] == "won", "A timed exit is not proof of travel")
    capture = Path(passed["visual"]["screenshot"]).read_bytes()
    require(hashlib.sha256(capture).hexdigest() == passed["visual"]["sha256"], "Stale capture")
    (log / "rolling.png").write_bytes(capture)
    runs = [r["cost"] for r in passed["performance"]["runs"]]
    require(len(runs) == repeats and all(r["fewest_mobile"] >= summary["trucks"] for r in runs),
            "Unexpected convoy size")
    call("quality.check", query)
    summary.update(package=package["id"], receipt=run["receipt"], victoryFrame=outcome["frames"],
                   runs=runs)
    print(summary["trucks"], "arrival confirmed", outcome["frames"],
          "ticks", [r["ticks"] for r in runs], flush=True)


def run(args, count, home, log):
    data = args.data.resolve()
    exe, project = prepare(args.studio.resolve(), data, home,
                           ROOT / "examples/forge/ConvoyTest", args.game.resolve())
    game = home / "Oreo.exe"
    spec = json.loads((project / "road.json").read_text(encoding="utf8"))
    with connect(exe, data, project, game=game) as call:
        road = call("map.generate", dict(spec=spec))
    image = base64.b64decode(road["base64"], validate=True)
    digest = hashlib.sha256(image).hexdigest()
    require(road["report"]["ok"] and digest == road["sha256"], "Invalid test track")
    write(log / "map.json", road["report"])
    (project / "Maps").mkdir()
    (project / "Maps/column.map").write_bytes(image)
    configure(project, count, args.repeats, args.check_vram)
    source = project / "Plugins/Column/game.json"
    rules = json.loads(source.read_text(encoding="utf8"))
    rules["attributes"]["size"]["initial"] = count
    summary = dict(trucks=count, map=digest, distanceCells=36)
    # Run the same assertions with orders disabled. Only a measured failure is
    # acceptable. A crash, unobserved assertion or lack of vehicles fails too.
    rules["attributes"]["idle"]["initial"] = 1
    write(source, rules)
    with connect(exe, data, project, game=game) as call:
        summary["stationary"] = measure(call, log, count, True, digest)
    rules["attributes"]["idle"]["initial"] = 0
    write(source, rules)
    with connect(exe, data, project, game=game) as call:
        summary["driving"] = measure(call, log, count, False, digest)
        if not args.logic_only:
            benchmark(call, log, summary, args.repeats)
    write(log / "summary.json", summary)


def main():
    cli = argparse.ArgumentParser(description=__doc__)
    for key in ["studio", "game", "data", "artifacts"]:
        cli.add_argument("--" + key, type=Path, required=True)
    cli.add_argument("--units", type=int, choices=[512, 2048], nargs="+", default=[512, 2048])
    cli.add_argument("--repeats", type=int, default=3, choices=range(1, 6))
    cli.add_argument("--logic-only", action="store_true")
    cli.add_argument("--check-vram", action="store_true")
    cli.add_argument("--keep-lab", action="store_true")
    args = cli.parse_args()
    if args.logic_only and args.check_vram:
        cli.error("--check-vram requires rendered games")
    out = args.artifacts.resolve()
    out.mkdir(parents=True)
    for count in dict.fromkeys(args.units):
        with contextlib.ExitStack() as stack:
            log = out / str(count)
            log.mkdir()
            if args.keep_lab:
                home = log / "Lab"
                home.mkdir()
            else:
                home = Path(stack.enter_context(tempfile.TemporaryDirectory(prefix="oreo-convoy-")))
            run(args, count, home, log)


if __name__ == "__main__":
    main()
