"""Blind HUD journeys, developer controls and ablations on immutable packages.

Run with --studio PATH --game PATH --data DIRECTORY --work NEW_DIR.
Only edits fresh copies. Each match starts at the same map, resolution and seed.
"""
from __future__ import annotations

import argparse
import base64
import json
from pathlib import Path

from .workflow import ROOT, connect, hashes, prepare, require

GAME = ROOT / "examples/gameplay/Crossing"
BASIC = dict(map="project/pass.map", seed=906, frames=1860, size=[1280, 720])
GOAL = [80, 65, 88, 67]
JOURNEY = dict(BASIC, start=12, interval=50, focus=["TRUCKB"], destination=GOAL,
               markers=["补给已交接", "大桥已修复", "绕行中"])
ROUTE = {"from": [51, 66], "to": [84, 66], "destination": GOAL}
HINTS = [dict(widget="routeHint", contains="绕"), dict(widget="lightHint", contains="发现"),
         dict(widget="detour", contains="绕")]
VARIANTS = ("standard", "missing", "covered", "blocked")
POLICIES = ("novice", "cautious", "rush")


def read(path):
    return json.loads(path.read_text(encoding="utf-8-sig"))


def save(path, obj):
    path.write_text(json.dumps(obj, ensure_ascii=False, indent=2) + "\n", encoding="utf8")


def ablate(call, project, variant, recipe):
    if variant == "standard":
        return
    if variant == "blocked":
        # Keep the real generator's footprint checks. The requirement that a
        # route already exists obviously does not apply to this negative fixture.
        spec = read(recipe)
        spec["constraints"]["paths"] = spec["constraints"]["paths"][1:]
        # Invisible lamps on the perimeter let trucks pass. Replace them,
        # preserving all original structures inside the delivery zone.
        for lamp in spec["objects"]:
            if lamp["type"] == "INGRNLMP" and lamp["at"] in ([79, 64], [79, 68]):
                lamp["at"][0] -= 1
        for x in range(79, 91):
            for y in range(59, 74):
                if x in (79, 90) or y in (59, 73):
                    spec["objects"].append(dict(type="CAURB01", kind="building", at=[x, y]))
        result = call("map.generate", dict(spec=spec))
        require(result["report"]["ok"], result["report"]["issues"])
        (project / "Maps/pass.map").write_bytes(base64.b64decode(result["base64"], validate=True))
        return
    path = project / "Plugins/Convoy/ui.json"
    ui = read(path)
    nodes = {node["id"]: node for node in ui}
    if variant == "missing":
        nodes["routeHint"]["text"] = "桥被炸断！按 Z 抢修大桥"
        nodes["compare"]["text"] = "亮灯时抢修更快"
        nodes["detour"].update(text="X   ？", tooltip="未标注")
        flow = read(project / "flow.json")
        flow["stages"][0]["briefing"] = "桥断后选用抢修。入夜后注意灯光，不要暴露车队。"
        save(project / "flow.json", flow)
    elif variant == "covered":
        hint = nodes["lightHint"]
        ui.append(dict({k: hint[k] for k in ("x", "y", "w", "h", "anchor")},
                       id="notice", kind="panel", background="#152734", color="#152734",
                       text="值守中"))
    else:
        raise ValueError(variant)
    save(path, ui)


def run(studio, game, data, work, sample, variant, recipe, policies, replay):
    work.mkdir(exist_ok=False)
    exe, project = prepare(studio, data, work, sample, game)
    reports = work / "reports"
    reports.mkdir()
    original = hashes(sample)
    with connect(exe, data, project, game=work / "Oreo.exe") as call:
        ablate(call, project, variant, recipe)
        current = hashes(project)
        rev = call("project.index")["revision"]
        built = call("pack.build", dict(base=rev))
        archive = built["id"]
        surveys = call("quality.plan")["policy"].get("blindSurveys", {})
        if JOURNEY["map"] in surveys:
            require(dict(surveys[JOURNEY["map"]], map=JOURNEY["map"]) == JOURNEY,
                    "the workbench and the automated blind run diverged")
        save(reports / "pack.json", built)
        require(call("pack.verify", dict(id=archive))["verified"], "package integrity")
        ids = []
        for strategy in policies:
            proof = call("blind.run", dict(JOURNEY, id=archive, policy=strategy))
            save(reports / f"{strategy}.json", call("blind.report", dict(id=proof["id"], trace=True)))
            ids.append(proof["id"])
            print(variant, strategy, proof["outcome"], proof["frames"], proof["metrics"]["firstCommand"], flush=True)
            if replay and strategy == policies[0]:
                twice = call("blind.replay", dict(id=proof["id"]))
                save(reports / "replay.json", twice)
                require(twice["ok"], twice)
        # The controls are derived only now and are never included in any
        # player view. They exercise normal delivery, not a victory override.
        routes = read(project / "Quality.json")["journeys"]
        for entry in routes:
            if entry["id"] not in {"repair", "detour"}:
                continue
            inputs = [edge for edge in entry["player"]["inputs"] if edge["op"] != "check"]
            if variant == "missing" and entry["id"] == "detour":
                # The label was intentionally removed. Require its replacement
                # and the original command, payload, widget and outcome.
                inputs = [dict(e, text="X   ？") if e.get("widget") == "detour" else e for e in inputs]
            proof = call("blind.control", dict(BASIC, id=archive, inputs=inputs))
            save(reports / ("control-" + entry["id"] + ".json"), proof)
            ids.append(proof["id"])
            print(variant, "control", entry["id"], proof["outcome"], proof["frames"], flush=True)
        result = call("blind.assess", dict(ids=ids, route=ROUTE, hints=HINTS))
        save(reports / "comparison.json", result)
        require(not result["automaticChanges"], "live project modified")
        require(result["players"] == len(policies), "blind participants and controls mixed")
        require(result["route"]["footprintBarrier"] == (variant == "blocked"), result["route"])
        if variant == "blocked":
            require(result["controlLosses"] == 2 and not result["wins"], "cut was ineffective")
        else:
            require(result["controlWins"] == 2, "lost a reachable control")
        for play in result["runs"]:
            if play["mode"] == "reference":
                continue
            route, light, detour = play["hints"]
            if variant == "covered":
                require(light["status"] == "obscured", light)
                trace = read(reports / (play["mode"] + ".json"))["trace"]
                require(all("入夜后亮灯" not in str(t["screen"]) for t in trace), "covered text was leaked")
            else:
                require(light["status"] == "visible", light)
            if variant == "missing":
                require(route["status"] == "missing_text" and detour["status"] == "missing_text", play["hints"])
            else:
                require(route["status"] == "visible" and detour["status"] == "visible", play["hints"])
        require(hashes(sample) == original and hashes(project) == current, "testing changed content")
        print("PASS", variant, result["wins"], "/", result["players"], flush=True)
        return result


def main():
    ap = argparse.ArgumentParser(description=__doc__)
    for name in ("studio", "game", "data", "work"):
        ap.add_argument("--" + name, type=Path, required=True)
    ap.add_argument("--project", type=Path, default=GAME)
    ap.add_argument("--recipe", type=Path)
    ap.add_argument("--variant", choices=VARIANTS, action="append")
    ap.add_argument("--policy", choices=POLICIES, action="append")
    ap.add_argument("--no-replay", action="store_true")
    a = ap.parse_args()
    a.work.mkdir(exist_ok=False, parents=True)
    recipe = a.recipe or (ROOT / "examples/forge/Crossing/pass.json")
    summary = {}
    for variant in a.variant or VARIANTS:
        summary[variant] = run(a.studio.resolve(), a.game.resolve(), a.data.resolve(),
                               a.work.resolve() / variant, a.project.resolve(), variant,
                               recipe.resolve(), a.policy or POLICIES, not a.no_replay)
        save(a.work / "summary.json", summary)


if __name__ == "__main__":
    main()
