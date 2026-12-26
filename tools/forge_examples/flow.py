"""Replay the SignalRun campaign in a private, muted, local copy.

Run python -m tools.forge_examples.flow --studio PATH --data PATH.
Add --graphics for source games or --package for a clean standalone playthrough.
Use --compare to check the same route in both contexts, including real inputs.
Use --write-maps DIR to reproduce the source maps into a new folder.
No work is submitted to an existing service.
"""
from __future__ import annotations

import argparse
import base64
import hashlib
import json
import os
from pathlib import Path
import tempfile

from .workflow import ROOT, connect, hashes, prepare, require

SAMPLE = ROOT / "examples/gameplay/SignalRun"


def map_recipe(name):
    """The same relay, road and approach cells work in two different theaters."""
    snow = name == "polar"
    objects = [
        dict(kind="unit", type="APOC", owner="human", at=[49, 50], facing=192),
        dict(kind="building", type="GAPOWR", owner="Neutral", at=[48, 53], footprint=[2, 2]),
        dict(kind="building", type="NAHAND", owner="computer", at=[67, 43], footprint=[2, 2]),
        dict(kind="building", type="NAPOWR", owner="computer", at=[70, 44], footprint=[3, 2]),
    ]
    for i, point in enumerate([[44, 55], [42, 53], [43, 52], [46, 44], [45, 43], [51, 45],
                              [53, 45], [51, 55], [53, 56], [53, 54], [64, 51], [65, 53]]):
        objects.append(dict(kind="tree", type=("TREE06", "TREE12", "TREE14")[i % 3], at=point))
    terrain = [
        dict(kind="pave", rect=[47, 51, 4, 4]),
        dict(kind="hill", rect=[39, 58, 8, 8], levels=2),
        dict(kind="hill", rect=[43, 35, 11, 7], levels=2),
    ]
    if snow:
        terrain.append(dict(kind="water", rect=[56, 38, 6, 26]))
    else:
        terrain += [
            dict(kind="green", rect=[49, 43, 7, 3]),
            dict(kind="rough", rect=[54, 53, 8, 6]),
            dict(kind="hill", rect=[56, 38, 8, 7], levels=2),
        ]
    return dict(
        version=1, name="Signal Run - " + ("White Crossing" if snow else "Ridge"),
        theater="SNOW" if snow else "TEMPERATE", seed=2026 if snow else 1874,
        size=[48, 48], players=2, starts=[[36, 49], [74, 49]], homeOre=False,
        objects=objects, terrain=terrain, roads=[dict(**{"from": [41, 48]}, to=[69, 48], bridge=snow)],
        lighting=(dict(ambient=0.88, red=0.93, green=0.97, blue=1.07) if snow else
                  dict(ambient=0.93, red=1.04, green=0.99, blue=0.91)),
        constraints=dict(minBaseCells=150, minRoutes=2, paths=[{"from": [44, 48], "to": [66, 48],
                                                              "maxSteps": 22}]))


def maps(call, destination=None):
    generated = {}
    for name in ("ridge", "polar"):
        terrain = call("map.generate", {"spec": map_recipe(name)})
        payload = base64.b64decode(terrain["base64"], validate=True)
        require(hashlib.sha256(payload).hexdigest() == terrain["sha256"], "Unexpected map digest")
        report = call("map.analyze", {"base64": terrain["base64"]})
        require(report["ok"] and report["sha256"] == terrain["sha256"], f"Invalid {name} map")
        generated[name] = payload
    if destination:
        destination.mkdir(parents=True, exist_ok=False)
        for name, payload in generated.items():
            (destination / (name + ".map")).write_bytes(payload)
    else:
        for name, payload in generated.items():
            disk = (SAMPLE / "Maps" / (name + ".map")).read_bytes()
            require(disk.replace(b"\r\n", b"\n") == payload.replace(b"\r\n", b"\n"),
                    f"Generated map changed: {name}")
    return {k: hashlib.sha256(v).hexdigest() for k, v in generated.items()}


def playthrough(studio, data, project, slot="qa"):
    """Cross a service restart and settle real games with no injected outcomes."""
    from concurrent.futures import ThreadPoolExecutor
    import time

    receipts = []
    controls = []

    def change(call, state, action, item=None, *, reject=False):
        args = dict(slot=slot, version=state["version"], action=action)
        if item is not None:
            args["id"] = item
        return call("flow.change", args, reject=reject)

    def play(call, state, outcome, credit, *, frames=600, inputs=None):
        args = dict(slot=slot, version=state["version"], frames=frames)
        if inputs is not None:
            args["inputs"] = inputs
        after = call("flow.play", args)
        if inputs is not None:
            probe = after["player"]
            require(probe["passed"] and probe["size"] == [1280, 720] and
                    len(probe["steps"]) == len(inputs), f"Player input rejected: {probe}")
            controls.append(dict(stage=state["stage"], ticket=after["last"]["ticket"], **probe))
        last = after["last"]
        require(last["outcome"] == outcome, f"Expected {outcome}, got {last}")
        require(last["reward"] == credit, f"Unexpected credit: {last}")
        require(after["ok"] == after["settled"], "Match and input checks were mixed")
        if inputs is not None:
            require(after["inputsPassed"], "Input aggregate disagrees with the probe")
        require(after["credits"] == state["credits"] + credit, "Wallet and receipt disagree")
        require(last["revision"] == state["projectRevision"] and last["stage"] == state["stage"],
                "Settlement used a different stage or build")
        require(after["settled"] == (outcome != "quit"), "Incomplete match marked as decided")
        require(after["version"] != state["version"], "Version not consumed")
        receipts.append(last)
        return after

    query = {"slot": slot}
    with connect(studio, data, project) as call:
        if project.is_file():
            for action in ("job.list", "project.index", "pack.build", "session.open"):
                call(action, reject=True)
        slots = call("flow.slots")["slots"]
        require([v["slot"] for v in slots] == ["default", "second", "third"]
                and all(v["empty"] for v in slots), "Unexpected native slots")
        menu = call("flow.status", query)
        require(menu["screen"] == "menu" and menu["level"] == 1, "Expected a fresh profile")
        change(call, menu, "select", "polar", reject=True)
        change(call, menu, "buy", "buffer", reject=True)
        call("flow.change", dict(query, version=menu["version"], action="settle", result="won"),
             reject=True)
        call("flow.play", dict(query, version=menu["version"], inputs=[
            dict(frame=1, op="eval", script="Mode.finish(1)")]), reject=True)
        require(call("flow.status", query) == menu, "Invalid script consumed an attempt")
        brief = change(call, menu, "continue")
        require(brief["screen"] == "tutorial", "Missing briefing")
        require(change(call, menu, "menu", reject=True)["code"] == -32009, "Stale edit accepted")
        quit_early = play(call, brief, "quit", 0, frames=18)
        require(quit_early["canRetry"] and not quit_early["canAdvance"], "Quit granted access")
        retry = change(call, quit_early, "retry")
        with connect(studio, data, project) as observer, ThreadPoolExecutor(1) as pool:
            pending = pool.submit(play, call, retry, "won", 100)
            deadline = time.monotonic() + 20
            while not (running := observer("flow.status", query))["running"]:
                require(time.monotonic() < deadline and not pending.done(), "No live game visible")
                time.sleep(0.05)
            require(change(observer, running, "menu", reject=True)["code"] == -32009,
                    "A second process edited a live profile")
            require(not observer("flow.status", {"slot": "independent"})["running"],
                    "Leaked match into another slot")
            won = pending.result()
        require(won["canAdvance"] and won["level"] == 2, "First clear failed")
        require(change(call, retry, "menu", reject=True)["code"] == -32009, "Old version reused")
        keys = json.loads((SAMPLE / "Acceptance/keys.json").read_text("utf8"))["inputs"]
        replayed = play(call, won, "won", 0, inputs=keys)
        require(replayed["last"]["frames"] < won["last"]["frames"], "Surge did not save time")
        require(not replayed["last"]["firstClear"], "Clear counted twice")
    with connect(studio, data, project) as call:
        resumed = call("flow.status", query)
        require(resumed == {k: v for k, v in replayed.items() if k not in {"ok", "settled", "player", "inputsPassed"}},
                "Campaign changed across service restart")
        ridge = change(call, resumed, "next")
        require(ridge["stage"] == "ridge" and ridge["screen"] == "briefing", "Wrong stage")
        lost = play(call, ridge, "lost", 0)
        require(lost["canRetry"] and not lost["canAdvance"], "Loss unlocked a stage")
        change(call, lost, "buy", "antenna", reject=True)
        upgrade = change(call, lost, "buy", "buffer")
        require(upgrade["stats"]["capacity"] == 150, "Upgrade inactive")
        change(call, upgrade, "buy", "buffer", reject=True)
        second = play(call, change(call, upgrade, "retry"), "won", 120)
        polar = change(call, second, "next")
        owned = change(call, polar, "buy", "antenna")
        require(owned["stats"]["rate"] == 4, "Unworn gear applied")
        geared = change(call, owned, "equip", "antenna")
        require(geared["stats"]["rate"] == 8, "Gear inactive")
        storm = change(call, geared, "difficulty", "storm")
        defeated = play(call, storm, "lost", 0)
        # The exact same map, difficulty and loadout now win through real HUD
        # actions. One key and a click after the cooldown add 40 packets.
        surge = [dict(frame=5, op="key", key="Z", widget="surge", command="surge", arg=0),
                 dict(frame=65, op="click", widget="surge", command="surge", arg=0)]
        result = play(call, change(call, defeated, "retry"), "won", 160, inputs=surge)
        require(result["screen"] == "complete" and result["level"] == 4, "Missing completion")
        require(result["credits"] == 220 and not result["canAdvance"], "Wrong final balance")
        require(len({r["ticket"] for r in receipts}) == len(receipts), "Repeated match receipt")
        # The final scheduled event is deliberately after the match. The real
        # outcome still counts. Never pretend all input evidence is available.
        other = {"slot": "incomplete"}
        test = call("flow.status", other)
        ended = call("flow.play", dict(other, version=test["version"], frames=500,
                                         inputs=[dict(frame=440, op="check", widget="surge")]))
        require(ended["settled"] and ended["last"]["outcome"] == "won"
                and ended["last"]["reward"] == 100 and ended["ok"]
                and not ended["inputsPassed"] and not ended["player"]["passed"],
                "An incomplete input script overrode a real outcome")
        require(call("flow.status", query)["version"] == result["version"], "Slot leaked")
    return dict(receipts=receipts, controls=controls, credits=result["credits"], level=result["level"], screen=result["screen"])


def demonstrate(studio, data, root, game=None, write_maps=None, packed=False):
    """Show that the project digest and published assets exclude profile data."""
    exe, project = prepare(studio, data, root, SAMPLE, game)
    original = hashes(project)
    with connect(exe, data, project) as call:
        generated = maps(call, write_maps)
        if write_maps:
            return dict(ok=True, generated=generated)
        base = call("project.index")["revision"]
        require(call("project.check")["report"], "Project validation is empty")
        # This is a disposable copy. Removing one map must break the same
        # project.check action that the author sees inside the native editor.
        missing = project / "Maps/ridge.map"
        moved = root / "omitted.map"
        missing.rename(moved)
        try:
            reason = call("project.check", reject=True)["message"]
            require("ridge.map" in reason, f"Missing stage not diagnosed: {reason}")
        finally:
            moved.rename(missing)
        contract = call("flow.describe")
        require(contract["schema"] == 1 and contract["file"] == "flow.json", "Wrong flow contract")
        menu = call("flow.status", {"slot": "edit"})
        require(menu["stage"] == "first" and menu["projectRevision"] == base, "Wrong campaign menu")
        for bad in ("../edit", "slot:other", "x/y", ""):
            call("flow.status", dict(slot=bad), reject=True)
        require(not menu["stages"][1]["unlocked"], "Gate bypassed")
        before = call("pack.build", dict(base=base))
        body = dict(slot="edit", version=menu["version"], action="difficulty", id="storm")
        changed = call("flow.change", body)
        require(changed["stats"]["strain"] == 6, "Difficulty not projected")
        require(call("flow.change", body, reject=True)["code"] == -32009, "Duplicate spend possible")
        require(call("flow.status")["difficulty"] == "standard", "Changes leaked between slots")
        tests = call("test.suite")
        require(tests["ok"] and tests["passed"] == tests["total"] > 0, "Regression failed")
        journeys = None
        if game:
            checked = call("acceptance.suite", dict(base=base))
            require(checked["ok"] and checked["passed"] == checked["total"] == 2,
                    f"Keyboard / mouse acceptance failed: {checked}")
            journeys = sum(len(case["runs"]) for case in checked["cases"])
            require(journeys == 4, "Missing controls at a requested resolution")
    results = None
    if packed:
        standalone = root / "Standalone"
        standalone.mkdir()
        installed, package_file = prepare(studio, data, standalone, Path(before["path"]), game)
        before_bytes = package_file.read_bytes()
        require(hashlib.sha256(before_bytes).hexdigest() == before["id"], "Unexpected pack")
        require(not (standalone / "Mods").exists(), "Installed a source project")
        results = playthrough(installed, data, package_file)
        require(not (standalone / "Mods").exists(), "Created loose source files")
        require(package_file.read_bytes() == before_bytes, "Campaign rewrote the package")
        require(all(x["revision"] == before["id"] for x in results["receipts"]),
                "Receipt is not bound to the mounted campaign")
        # Checking an already-open package after replacement must refuse the
        # next launch even if the saved slot and the client's version still match.
        with connect(installed, data, package_file) as call:
            old = call("flow.status")
            package_file.write_bytes(before_bytes[:-2])
            try:
                call("flow.change", dict(version=old["version"], action="continue"), reject=True)
            finally:
                package_file.write_bytes(before_bytes)
            require(call("flow.status") == old, "Invalid mount consumed a version")
    elif game:
        results = playthrough(exe, data, project)
    with connect(exe, data, project) as call:
        after = call("pack.build", dict(base=base))
        require(before["id"] == after["id"], "Profile leaked into the published game")
        package = call("pack.verify", {"id": after["id"]})
        names = set(package["files"])
        require(package["verified"] and names == {"flow.json", "Gameplay.ogc", "Interface.ogc",
                                                  "Maps/ridge.map", "Maps/polar.map", "mod.ini"},
                f"Unexpected campaign package: {names}")
        require(call("project.index")["revision"] == base and hashes(project) == original,
                "Campaign play wrote to the project")
    return dict(ok=True, generated=generated, project=base, package=after["id"], packed=packed,
                scenarios=tests["passed"], journeys=journeys, playthrough=results)


def compare(a, b):
    """Each process has its own tickets. Everything observed must agree."""
    require(not a["packed"] and b["packed"], "Need the source result then the package result")
    for field in ("project", "package", "generated", "scenarios", "journeys"):
        require(a[field] == b[field], f"Mismatched input: {field}")

    def canonical(result):
        summary = result["playthrough"]
        return dict(summary, **{
            key: [{k: v for k, v in row.items() if k not in ("ticket", "revision")}
                  for row in summary[key]]
            for key in ("receipts", "controls")
        })

    def check(left, right, path):
        if type(left) is type(right):
            if isinstance(left, dict):
                for key in sorted(left.keys() | right.keys()):
                    field = f"{path}.{key}"
                    require(key in left and key in right, f"Missing value at {field}")
                    check(left[key], right[key], field)
                return
            if isinstance(left, list):
                require(len(left) == len(right), f"Different counts at {path}: {len(left)} vs {len(right)}")
                for index, (x, y) in enumerate(zip(left, right)):
                    check(x, y, f"{path}[{index}]")
                return
            if left == right:
                return
        raise RuntimeError(f"Mismatch at {path}: source={str(left)[:120]} package={str(right)[:120]}")

    for result in (a, b):
        route = result["playthrough"]
        require(len(route["receipts"]) == 7 and len(route["controls"]) == 2,
                "Expected the entire SignalRun route, including both input trials")
        stages = {r["ticket"]: r["stage"] for r in route["receipts"]}
        for trial in route["controls"]:
            require(trial["passed"] and stages.get(trial["ticket"]) == trial["stage"]
                    and len(trial["steps"]) == trial["expected"] > 0,
                    "Input trace is incomplete or belongs to a different match")
    check(canonical(a), canonical(b), "playthrough")
    return dict(ok=True, sameInputs=True, sameOutcomes=True, packed=b["playthrough"])


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--studio", type=Path, required=True)
    parser.add_argument("--game", type=Path)
    parser.add_argument("--data", type=Path, required=True)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--graphics", action="store_true")
    mode.add_argument("--package", action="store_true",
                      help="exercise the same campaign from the compiled .oreopak alone")
    mode.add_argument("--compare", action="store_true",
                      help="play both versions, comparing receipts and actual input traces")
    mode.add_argument("--write-maps", type=Path)
    args = parser.parse_args()
    studio = args.studio.resolve(strict=True)
    data = args.data.resolve(strict=True)
    game = None
    if args.graphics or args.package or args.compare:
        game = (args.game or studio.with_name("Oreo.exe")).resolve(strict=True)
    for key in list(os.environ):
        if key.upper().startswith(("OREO_", "VERA20K_", "RA2_")) and key != "VERA20K_GRAPHICS_API":
            os.environ.pop(key)
    with tempfile.TemporaryDirectory(prefix="Oreo-Flow-") as folder:
        result = demonstrate(studio, data, Path(folder), game, args.write_maps, args.package)
    if args.compare:
        with tempfile.TemporaryDirectory(prefix="Oreo-Compare-") as folder:
            package = demonstrate(studio, data, Path(folder), game, packed=True)
        result["comparison"] = compare(result, package)
    print(json.dumps(result, ensure_ascii=False, indent=2))


if __name__ == "__main__":
    main()
