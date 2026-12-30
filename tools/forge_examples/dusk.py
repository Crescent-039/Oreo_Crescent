"""Build Dusk Frontier, check its approaches with normal orders, and verify the package.

Run python -m tools.forge_examples.dusk --studio PATH --data PATH --output NEW_DIR
[--game PATH]. Provide a muted local client for the optional installed test.
"""
from __future__ import annotations

import argparse
import base64
import hashlib
import json
from pathlib import Path

from tools.forge_examples.emerald import new_project, playable_project, publish, save, verify_case
from tools.forge_examples.workflow import ROOT, connect, hashes, plan, require

NAME = "DuskFrontier"
MAP = f"project/{NAME}.map"


def candidate(call, folder):
    spec = json.loads((ROOT / "examples/forge/maps/dusk.json").read_text(encoding="utf-8"))
    desc = call("map.describe")
    require(spec == desc["examples"]["dusk"], "Studio preset and on-disk recipe differ")
    require(set(spec["surface"]) >= {"slopeContrast", "cropRows", "dayOffset"}, "Missing accents")
    chosen = call("map.search", dict(spec=spec, attempts=1, name=NAME))
    save(folder, "proposal", chosen)
    require(chosen["ok"] and not chosen["saved"] and chosen["edit"]["spec"] == spec,
            "Do not relax the map constraints")
    exact = call("map.generate", dict(spec=spec))
    raw = base64.b64decode(exact["base64"], validate=True)
    digest = hashlib.sha256(raw).hexdigest()
    report = chosen["report"]
    require(digest == chosen["sha256"] == exact["report"]["sha256"], "Generation drifted")
    (folder / f"{NAME}.map").write_bytes(raw)
    (folder / "frontier.png").write_bytes(
        base64.b64decode(report["preview"]["pngBase64"], validate=True))
    paths = report["paths"]
    require(report["ok"] and report["players"] == 4 and report["terrain"]["sharedSea"]
            and len(report["routes"]) == 6 and all(len(r["lengths"]) >= 2 for r in report["routes"])
            and sum(p["sea"] for p in paths) == 2
            and sum(p["bridgeCells"] > 0 for p in paths) == 3
            and sum(p["slopeCells"] >= 4 and p["steps"] == 8 for p in paths) == 4,
            "A road, waterway or ramp is inaccessible")
    require(len({(v["buildable"], v["sites3x3"], v["ore"], v["nearestOre"])
                 for v in report["starts"]}) == 1, "Unequal starting resources or space")
    tx = plan(call, chosen["base"], [chosen["edit"]])
    audit = call("project.probe", dict(tx, method="map.analyze", params=dict(map=MAP)))
    save(folder, "analyze", audit)
    require(audit["ok"] and audit["result"]["ok"] and audit["result"]["sha256"] == digest
            and audit["result"]["surface"] == report["surface"], "Candidate changed during staging")
    return tx, digest, spec["starts"]


def checks(starts):
    # Use normal fog and legal build radii. On the east bank send a dog
    # from the new barracks to uncover the complete shipyard footprint.
    ports = [
        ("America", "AMCV", [146, 190], [138, 189], [129, 214]),
        ("Russia", "SMCV", [350, 190], [358, 189], [367, 214]),
        ("Yuri", "PCV", [140, 297], [134, 298], [129, 285]),
        ("America", "AMCV", [355, 299], [361, 299], [367, 285]),
    ]
    recon = {1: ("NAHAND", "DOG", [356, 192]), 3: ("GAPILE", "ADOG", [358, 300])}
    for i, (x, y) in enumerate(starts):
        dx = -1 if i % 2 else 1
        side = "America" if dx > 0 else "Russia"
        yield f"mine-{i}", dict(kind="mine", start=i, country=side, frames=6200, near=[x + dx * 5, y])
        yield f"cross-{i}", dict(kind="move", start=i, to=[248 + dx * 20, 199 if i < 2 else 295],
                                 frames=7000)
        nation, mcv, origin, near, to = ports[i]
        port = dict(kind="shipyard", start=i, country=nation, frames=11000, near=near,
                    scout=dict(unit=mcv, to=origin), to=to)
        if i in recon:
            facility, unit, cell = recon[i]
            port["survey"] = dict(facility=facility, unit=unit, to=cell)
        yield f"port-{i}", port
    for i, y in enumerate((199, 247, 295)):
        yield f"bridge-{i}", dict(kind="bridge", country="Russia", start=2 if i == 2 else 0,
                                  frames=15000, unit="HTNK", gun="HTNK", gunAt=[238, y - 1],
                                  at=[243, y], to=[268, y], mobilize=["NAHAND", "NAWEAP"],
                                  **{"from": [228, y]})
    for i, (slot, dest) in enumerate([(0, [194, 218]), (3, [301, 273])]):
        yield f"ramp-{i}", dict(kind="move", start=slot, to=dest, frames=7000)


def playability(call, folder, tx, digest, starts):
    passed = []
    for label, check in checks(starts):
        params = dict(map=MAP, expected=digest, checks=[check], verifyReplay=True, includeReplay=True)
        trial = call("project.probe", dict(tx, method="map.playability", params=params))
        save(folder, label, trial)
        require(trial["ok"] and trial["result"]["mapDigest"] == digest, f"Bad trial for {label}")
        case = trial["result"]["cases"][0]
        row = verify_case(case)
        if label.startswith("ramp-"):
            # The target lies inside the plateau. Require the recorded path
            # to pass through a real opening, not just finish near the cliff.
            trace = case["evidence"]["movement"]
            cx, cy = (181, 217) if label == "ramp-0" else (314, 273)
            require(trace["sampleStride"] == 1 and any(
                abs(x - cx) <= 1 and abs(y - cy) <= 1 for x, y in trace["path"]),
                "No logged approach through the cliff opening")
        passed.append(dict(row, scenario=label))
        print(label, row["frames"], row["hash"], flush=True)
    require(len(passed) == 17, "Some tests did not run")
    return passed


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for arg in ("studio", "data", "output", "game"):
        parser.add_argument("--" + arg, type=Path, required=arg != "game")
    args = parser.parse_args()
    studio = args.studio.resolve(strict=True)
    data = args.data.resolve(strict=True)
    game = args.game.resolve(strict=True) if args.game else None
    folder = args.output.resolve()
    folder.mkdir(parents=True)
    exe, source = new_project(folder, studio, data, name=NAME,
                               title="Dusk Frontier", plugin_id="dusk.map")
    with playable_project(source, game) as project, connect(exe, data, project, game=game) as call:
        original = hashes(project)
        tx, digest, starts = candidate(call, folder)
        print("Prepared map", digest, flush=True)
        passed = playability(call, folder, tx, digest, starts)
        require(hashes(project) == original, "A preview modified the original project")
        archive = publish(call, folder, project, tx, digest, original, bool(game), name=NAME)
    save(folder, "summary", dict(mapDigest=digest, package=archive, testedPackage=bool(game),
                                 verifiedReplay=passed, passed=len(passed)))
    print(f"{len(passed)} verified trials, package {archive}", flush=True)


if __name__ == "__main__":
    main()
