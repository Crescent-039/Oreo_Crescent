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
ALTERNATIVES = [
    dict(name="repair", command="repair", arg=0, widget="direct", text="大桥已修复    驶向东岸"),
    dict(name="detour", command="detour", arg=0, widget="mountain", text="绕行中    沿山路去东岸"),
]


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
        # Retain every tree from the decorated level. The two gate lights
        # are passable, so place the new perimeter outside both of them.
        path = project / "Maps/pass.map"
        previous = path.read_bytes()

        def sections(data):
            lines = data.decode("utf8").replace("\r\n", "\n").strip()
            return dict(section.split("]\n", 1) for section in lines[1:].split("\n["))

        source = sections(previous)
        for row in source["Terrain"].splitlines():
            if row.strip():
                pos, name = row.strip().split("=", 1)
                spec["objects"].append(dict(type=name, kind="tree", at=[int(pos) % 1000, int(pos) // 1000]))
        for x in range(78, 91):
            for y in range(59, 73):
                if x in (78, 90) or y in (59, 72):
                    spec["objects"].append(dict(type="CAURB01", kind="building", at=[x, y]))
        result = call("map.generate", dict(spec=spec))
        require(result["report"]["ok"], result["report"]["issues"])
        blocked = base64.b64decode(result["base64"], validate=True)
        changed = sections(blocked)
        require(source.keys() == changed.keys() and
                all(source[k].strip() == changed[k].strip() for k in source if k not in ("PreviewPack", "Structures")),
                "blocked experiment changed unrelated map content")
        require(changed["Structures"].strip().startswith(source["Structures"].strip() + "\n")
                and len(changed["Structures"].strip().splitlines()) == len(source["Structures"].strip().splitlines()) + 50,
                "unexpected barrier change")
        path.write_bytes(blocked)
        return
    path = project / "Plugins/Convoy/ui.json"
    ui = read(path)
    nodes = {node["id"]: node for node in ui}
    if variant == "missing":
        # Retain all Z information, in particular its live countdown, crossing
        # time and sentry warning. Only remove the X alternative from copy.
        for name in ("routeHint", "compare"):
            other, separator, hidden = nodes[name]["text"].partition("     X ")
            require(separator and hidden and "Z" in other, f"no separate X text in {name}")
            nodes[name]["text"] = other
        nodes["detour"].update(text="X   ？", tooltip="未标注")
        flow = read(project / "flow.json")
        stage = flow["stages"][0]
        detail = "，或按 X 立即绕山路"
        require(stage["briefing"].count(detail) == 1, "detour briefing changed")
        stage["briefing"] = stage["briefing"].replace(detail, "")
        save(project / "flow.json", flow)
    elif variant == "covered":
        hint = nodes["lightHint"]
        # Three labels share this rectangle at different times. Hide only
        # the opening risk hint, neither the live distance nor the quota.
        ui.append(dict({k: hint[k] for k in ("x", "y", "w", "h", "anchor", "show_if")},
                       id="notice", kind="panel", background="#152734", color="#152734",
                       text="值守中"))
    else:
        raise ValueError(variant)
    save(path, ui)


def check_perturbation(variant, trace):
    """Check the actual visible screens after play, never steer the player."""
    captions = [caption.strip() for row in trace for caption in row["screen"]["labels"]]
    for text in captions:
        if "队尾" in text:
            require("队尾距终点约" in text and text.endswith("格"), f"truncated distance: {text}")
    if variant != "covered":
        require(any("夜间发现距离" in t and "亮灯12格" in t and "熄灯4格" in t for t in captions),
                "night warning missing or truncated")
    if variant == "covered":
        hidden = {obj["widget"] for row in trace for obj in row["obscured"] if obj["by"] == "notice"}
        require(hidden == {"lightHint"}, f"risk cover affected {sorted(hidden)}")
        require(not any("入夜后亮灯" in str(row["screen"]) or "夜间发现距离" in str(row["screen"])
                        for row in trace), "covered text was leaked")
    elif variant == "missing":
        offered = False
        for row in trace:
            screen = row["screen"]
            buttons = [b["text"] for b in screen["buttons"] if b["available"]]
            if any(name.startswith(("Z", "X")) for name in buttons):
                offered = True
                require("Z   抢修大桥" in buttons and "X   ？" in buttons,
                        "missing label changed route availability")
                labels = " ".join(screen["labels"])
                require("Z 抢修约" in labels and "含抢修约" in labels and "桥头有敌哨" in labels
                        and "绕" not in str(screen) and "山路" not in str(screen), "unexpected route copy")
        require(offered, "no sample offered the route choice")


def check_covered(call, project, reports):
    # The same fault must break authored visibility checks even when the
    # widget still exists and its underlying text property is unchanged.
    case = read(project / "Acceptance/dispatch.json")
    case.update(frames=128, captures=[16, 22], resolutions=[[1280, 720]])
    for key in ("inputs", "assertions"):
        case[key] = [item for item in case[key] if item["frame"] <= 124]
    probe = call("acceptance.run", dict(case=case))
    save(reports / "covered-acceptance.json", probe)
    steps = probe["runs"][0]["input"]["steps"]
    hint = next(step for step in steps if step["widget"] == "lightHint")
    require(not probe["ok"] and not hint["passed"] and hint["error"] == "widget_occluded"
            and hint["hit"]["obscured"] and hint["hit"]["cover"] == "notice",
            "authored test passed despite a covered caption")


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
            sign = next(item for item in ALTERNATIVES if item["name"] == entry["id"])
            inputs.append(dict(frame=220, op="check", widget=sign["widget"], text=sign["text"]))
            proof = call("blind.control", dict(BASIC, id=archive, inputs=inputs))
            save(reports / ("control-" + entry["id"] + ".json"), proof)
            ids.append(proof["id"])
            print(variant, "control", entry["id"], proof["outcome"], proof["frames"], flush=True)
        result = call("blind.assess", dict(ids=ids, route=ROUTE, hints=HINTS, alternatives=ALTERNATIVES))
        save(reports / "comparison.json", result)
        # A reference does not declare the analysis rectangle. Even when
        # loaded first it cannot narrow a real player's goal to one cell.
        implicit = {key: ROUTE[key] for key in ("from", "to")}
        same = call("blind.assess", dict(ids=ids[::-1], route=implicit, alternatives=ALTERNATIVES))
        require(same["route"] == result["route"] and same["route"]["destination"] == GOAL,
                "route analysis dropped the declared destination")
        narrowed = dict(ROUTE, destination=ROUTE["to"] * 2)
        error = call("blind.assess", dict(ids=ids, route=narrowed), reject=True)
        require("route.destination" in str(error), "expected explicit goal mismatch")
        save(reports / "route-scope.json", dict(implicit=same["route"], rejected=narrowed))
        require(not result["automaticChanges"], "live project modified")
        require(result["players"] == len(policies), "blind participants and controls mixed")
        require(result["route"]["footprintBarrier"] == (variant == "blocked"), result["route"])
        if variant == "blocked":
            require(result["controlLosses"] == 2 and not result["wins"] and
                    result["lostRoutes"] == ["detour", "repair"], "cut was ineffective")
            partial = call("blind.assess", dict(ids=ids[:-1], route=ROUTE, alternatives=ALTERNATIVES))
            require(all(r.get("finding") in (None, "undetermined") for r in partial["runs"]),
                    "one failed control does not establish that the route is blocked")
            unsigned = call("blind.assess", dict(ids=ids, route=ROUTE))
            require(not unsigned["lostRoutes"] and
                    all(r.get("finding") in (None, "undetermined") for r in unsigned["runs"]),
                    "unidentified control variants are not separate confirmed routes")
            save(reports / "negative-claims.json", dict(partial=partial, unsigned=unsigned))
        else:
            require(result["controlWins"] == 2 and result["wonRoutes"] == ["detour", "repair"],
                    "lost a reachable control")
        for play in result["runs"]:
            if play["mode"] == "reference":
                continue
            route, light, detour = play["hints"]
            check_perturbation(variant, read(reports / (play["mode"] + ".json"))["trace"])
            if variant == "covered":
                require(light["status"] == "obscured", light)
            else:
                require(light["status"] == "visible", light)
            if variant == "missing":
                require(route["status"] == "missing_text" and detour["status"] == "missing_text", play["hints"])
            else:
                require(route["status"] == "visible" and detour["status"] == "visible", play["hints"])
        if variant == "covered":
            check_covered(call, project, reports)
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
