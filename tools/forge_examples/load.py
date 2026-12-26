"""Benchmark the real packed ScaleTest samples in a private, muted installation.

This is a scheduler and renderer stress test. The agents do not receive combat
orders. Use --against-self to repeat the exact workload and check its baseline.
"""
from __future__ import annotations

import argparse
import contextlib
import json
from pathlib import Path
import tempfile

from .workflow import ROOT, connect, prepare, require


def dump(path, value):
    path.write_text(json.dumps(value, indent=2, ensure_ascii=False) + "\n", encoding="utf8")


def profile(count, gpu, repeats):
    frame, start, end = (266, 225, 302) if count == 2048 else (145, 112, 191)
    scenario = dict(map="sample/breakwater.map", seed=98654)
    budgets = dict(minMobile=count, minPictures=10, minTicks=48,
                   maxTickP99Ms=100, maxWorkingSetMiB=4096)
    if gpu:
        budgets["maxGpuLocalMiB"] = 5120
    return dict(version=1, shots=[
        dict(scenario, id="proof", frame=frame, regions=[
            dict(layer="bodies", metric="occupied", owner="TRUCKA", min=100),
            dict(layer="depth", metric="occupied", min=100)])],
        benchmarks=[dict(scenario, id="fleet", frames=end, warmup=start,
                         repeats=repeats, budgets=budgets)])


def run(call, log, count, baseline=None):
    base = call("project.index")["revision"]
    pack = call("pack.build", dict(base=base))
    params = dict(base=base, id=pack["id"])
    if baseline:
        params["baseline"] = baseline["receipt"]
        require(pack["id"] == baseline["id"], "Budget-only edit leaked into the package")
    result = call("quality.run", params)
    key = result["receipt"]
    r = call("quality.report", dict(receipt=key))
    name = f"{count}-repeat" if baseline else str(count)
    dump(log / f"{name}.json", r)
    states = [(c["kind"], c["state"]) for c in r["checks"]]
    print(name, states, flush=True)
    require(r["passed"] and not r["complete"], f"Inspect {name}.json")
    call("quality.check", dict(receipt=key))
    call("quality.seal", dict(receipt=key, base=base), reject=True)
    performance = next(c["result"] for c in r["checks"] if c["kind"] == "performance")
    for run in performance["runs"]:
        c = run["cost"]
        print(count, "units", c["fewest_mobile"], "sim p99", c["tick_p99_ms"],
              "draw p99", c["draw_wall_p99_ms"], "RAM", c["resources"]["peak_working_set_mib"],
              "VRAM", c["resources"]["peak_gpu_local_mib"], flush=True)
    return r


def main():
    p = argparse.ArgumentParser(description=__doc__)
    for key in ["studio", "game", "data", "artifacts"]:
        p.add_argument("--" + key, required=True, type=Path)
    p.add_argument("--units", type=int, choices=[512, 2048], nargs="+", default=[512, 2048])
    p.add_argument("--repeats", type=int, default=3, choices=range(1, 6))
    p.add_argument("--check-vram", action="store_true")
    p.add_argument("--against-self", action="store_true")
    p.add_argument("--keep-lab", action="store_true")
    args = p.parse_args()
    if args.against_self and args.repeats < 3:
        p.error("--against-self requires at least three runs")
    log = args.artifacts.resolve()
    log.mkdir(parents=True)
    for count in args.units:
        with contextlib.ExitStack() as stack:
            if args.keep_lab:
                root = log / f"Bench{count}"
                root.mkdir()
            else:
                root = Path(stack.enter_context(tempfile.TemporaryDirectory(prefix="oreo-fleet-")))
            print("Running", count, flush=True)
            exe, project = prepare(args.studio.resolve(), args.data.resolve(), root,
                                   ROOT / "examples/gameplay/ScaleTest", args.game.resolve())
            path = project / "Plugins/Scale/game.json"
            original = json.loads(path.read_text(encoding="utf8"))
            original["attributes"]["fleet"]["initial"] = count
            dump(path, original)
            policy = profile(count, args.check_vram, args.repeats)
            dump(project / "Quality.json", policy)
            with connect(exe, args.data.resolve(), project, game=root / "Oreo.exe") as call:
                baseline = run(call, log, count)
                if args.against_self:
                    # Generous relative tolerance here exercises the check on shared workstations.
                    # Actual limits for a release should be calibrated on its target machine.
                    policy["requireSameLogic"] = True
                    policy["benchmarks"][0]["maxIncreasePercent"] = {"maxWorkingSetMiB": 40.0}
                    policy["shots"][0]["regions"][0].update(maxChangedPermille=4)
                    dump(project / "Quality.json", policy)
                    repeat = run(call, log, count, baseline)
                    diff = call("quality.compare", dict(before=baseline["receipt"], after=repeat["receipt"]))
                    require(diff["sameRules"] and not diff["changedFiles"], "Uncontrolled comparison")
                    dump(log / f"{count}-comparison.json", diff)


if __name__ == "__main__":
    main()
