"""Exercise the public Forge catalog and transaction API on disposable copies.

Run python -m tools.forge_examples.catalog --studio PATH [--data PATH].
The checks need only OreoStudio. They do not launch a match, read live mods
or touch the running Forge service. Run the player suite separately to check
the observed HUD inputs on a graphical client.
"""
from __future__ import annotations

import argparse
import json
import shutil
import tempfile
from pathlib import Path

from .workflow import ROOT, connect, hashes, require

EXAMPLES = ROOT / "examples" / "gameplay"
WIDGET = "lab.arc/@layout/arc"
NODE = "lab.arc/behaviors/AutoArc/nodes/discharge"
ABILITY = "lab.arc/abilities/Arc"
WEAPON = "rulesmd.ini/ArcCannon"
RULES = (
    b"; ANSI \x97 comment\r\n[VehicleTypes]\r\n0=APOC\r\n[APOC]\r\n"
    b"Primary = ArcCannon ; main gun\r\nImage=HULL\r\nTurret=yes\r\n"
    b"[ArcCannon]\r\n  Damage  =  40  ; preserve\r\nROF=60\r\n"
    b"Range=6.5\r\nProjectile=Spark\r\nWarhead=AP\r\n"
    b"[AP]\r\nCellSpread=1.5\r\n[Spark]\r\nAA=yes\r\n"
)


def check_catalog(studio: Path, data: Path, root: Path) -> dict:
    project = root / "EngineLab"
    shutil.copytree(EXAMPLES / project.name, project)
    (project / "rulesmd.ini").write_bytes(RULES)
    (project / "artmd.ini").write_bytes(b"[HULL]\nVoxel=yes\n")
    before = hashes(project)
    with connect(studio, data, project) as call:
        schema = call("catalog.describe")
        require(schema["iniFields"]["Primary"]["reference"] == "weapon", "Missing weapon schema")

        def query(target):
            return call("catalog.query", dict(target=target))

        def changed(plan, target):
            reply = call("project.probe", dict(plan, method="catalog.query",
                                                params=dict(target=target)))
            require(not reply["saved"], "A read probe wrote to disk")
            require(reply["result"]["revision"] == plan["candidate"], "Wrong project revision")
            return reply["result"]

        widget = query(WIDGET)
        base = widget["revision"]
        require(widget["value"]["command"] == "arc" and widget["kind"] == "widget",
                "Wrong widget resolved")
        require(widget["fields"]["/w"]["unit"] == "layoutPixels", "Missing pixel units")
        capture = widget["fields"]["/capture_hotkey"]
        require(capture["type"] == "boolean" and capture["default"] is False and
                capture["requiresWhenTrue"]["path"] == "/hotkey", "Bad hotkey capture schema")
        require("/capture_hotkey" not in query("lab.arc/@layout/arcCD")["fields"],
                "Cooldown display must not advertise hotkey capture")
        ability = query(ABILITY)
        require(ability["fields"]["/cooldown"]["unit"] == "frames", "Missing cooldown unit")
        require(ability["fields"]["/cost/attributes/charge"]["min"] == 1, "Broken cost rule")
        require({NODE, WIDGET} <= set(ability["impact"]["affected"]), "Missing stable dependents")
        require("Scenarios/arc.json" in ability["impact"]["scenarios"], "Missing regression case")
        require(query("lab.arc/commands/arc")["value"]["target"] == ABILITY, "Broken command")
        require(query("rulesmd.ini/APOC")["kind"] == "unit", "Missing unit")
        require(query(WEAPON)["fields"]["/Range"]["unit"] == "cells", "Missing range units")
        require(query(WEAPON)["fields"]["/Damage"]["line"] == 9, "Wrong INI source line")
        blast = query("rulesmd.ini/AP")
        require({"rulesmd.ini/APOC", WEAPON, ABILITY} <= set(blast["impact"]["affected"]),
                "Broken weapon or ability reference")
        require("rulesmd.ini/APOC" in query("artmd.ini/HULL")["impact"]["affected"],
                "Missing model dependency")
        page = dict(kind="widget", plugin="lab.arc", limit=3)
        first = call("catalog.query", page)
        second = call("catalog.query", dict(page, after=first["next"]))
        ids = [item["target"] for item in first["items"] + second["items"]]
        require(len(ids) == 6 and ids == sorted(set(ids)), "Unstable page cursor")
        filtered = call("catalog.query", dict(page, search="连锁电弧"))
        require(WIDGET in [w["target"] for w in filtered["items"]] and
                all("连锁电弧" in w["label"] for w in filtered["items"]), "Label lookup failed")

        edits = [
            dict(op="create", target="lab.arc/@layout/added", before="arc",
                 value=dict(id="added", kind="label", w=20, h=12, text="•")),
            dict(op="set", target=WIDGET, path="/w", expected=120, value=121),
            dict(op="create", target=WIDGET, path="/hotkey", value="Z"),
            dict(op="create", target=WIDGET, path="/capture_hotkey", value=True),
            dict(op="set", target=WEAPON, path="/Damage", expected=40, value=43),
            dict(op="set", target=NODE, path="/name", expected="Arc", value="Boost"),
            dict(op="create", target="lab.arc/tags/Queued", after="Jammed", value=True),
        ]
        args = dict(base=base, edits=edits)
        proposal = call("project.plan", args)
        require(not proposal["saved"] and proposal["recheckMultiplayer"], "Bad edit classification")
        plan = dict(args, candidate=proposal["candidate"])
        require(changed(plan, "@hotkey/Z")["value"] == [WIDGET], "Hotkey lost")
        require(changed(plan, WIDGET)["value"]["w"] == 121, "Edit used a stale array index")
        require(changed(plan, WIDGET)["value"]["capture_hotkey"] is True,
                "Button lost hotkey capture")
        for target in (WIDGET, "lab.arc/@layout/arcCD"):
            error = call("project.plan", dict(base=base, edits=[
                dict(op="create", target=target, path="/capture_hotkey", value=True)
            ]), reject=True)
            require("capture_hotkey" in str(error), "Capture requires a compatible widget and a key")
        require(changed(plan, "lab.arc/@layout/added")["value"]["w"] == 20,
                "Insert unexpectedly received the following edit")
        require(changed(plan, NODE)["value"]["name"] == "Boost", "Node edit failed")
        require(changed(plan, WEAPON)["value"]["Damage"] == 43, "Typed INI edit failed")
        require(hashes(project) == before, "Planning or probing changed the project")

        # An independent edit ahead of the invalid one must never leak onto disk.
        for patch, code in (
            (dict(op="set", target=WIDGET, path="/w", expected=200, value=121), -32009),
            (dict(op="set", target=WIDGET, path="/id", value="renamed"), -32000),
            (dict(op="set", target=WEAPON, path="/Damage", value="wrong"), -32000),
            (dict(op="create", target="rulesmd.ini/APOC", path="/Secondary",
                  value="x\n[Another]"), -32000),
        ):
            error = call("project.plan", dict(base=base, edits=[edits[0], patch]), reject=True)
            details = error.get("data", {})
            require(error["code"] == code and details.get("index") == 1 and
                    details.get("target") == patch["target"] and details.get("path") == patch["path"],
                    f"Missing structured error {error}")
        require(hashes(project) == before, "A failed plan changed project files")

        saved = call("project.apply", plan)
        require(saved["saved"], "Commit failed")
        require((project / "rulesmd.ini").read_bytes() == RULES.replace(b"40  ;", b"43  ;"),
                "INI update changed unrelated bytes")
        require(call("project.apply", plan, reject=True)["code"] == -32009, "Accepted a stale base")
        receipt = saved["transaction"]
        call("project.undo", dict(base=receipt["revision"], undo=receipt["undo"]))
        require(hashes(project) == before, "Undo did not restore every original byte")
        return dict(edits=len(edits), widgets=first["total"], staleRejected=True,
                    preservedIni=True, restored=True, typedErrors=4)


def check_acceptance(studio: Path, data: Path, root: Path) -> dict:
    project = root / "AegisLab"
    shutil.copytree(EXAMPLES / project.name, project)
    before = hashes(project)
    target = "lab.aegis/@layout/mirror"
    path = "Acceptance/mirror.json"
    with connect(studio, data, project) as call:
        mirror = call("catalog.query", dict(target=target))
        cases = call("catalog.query", dict(plugin="lab.aegis", kind="acceptance", search="反射"))
        require(any(item["target"] == path for item in cases["items"]),
                "Cannot search player acceptance by plugin and goal")
        base = mirror["revision"]
        require(path in mirror["impact"]["acceptance"], "Missing independent player test")
        require(call("catalog.query", dict(target="lab.aegis/commands/mirror"))
                ["value"]["binding"] == "runtime", "Invented a static command binding")
        spec = call("project.index", dict(target=path))["spec"]
        blocked = dict(op="acceptance", name="mirror", spec=spec)
        duplicate = call("project.plan", dict(base=base, edits=[blocked]), reject=True)
        require(duplicate["code"] == -32009, "Overwrote an existing acceptance contract")
        for name in ("../bad", "bad/name", "CON", "X..Y", "Mirror"):
            call("project.plan", dict(base=base, edits=[dict(blocked, name=name)]), reject=True)
        new = call("project.plan", dict(base=base, edits=[dict(blocked, name="newCase")]))
        require(new["acceptanceChanged"] and not new["recheckMultiplayer"],
                "Acceptance-only edits affected gameplay identity")
        for patch in (
            dict(op="remove", target=target, expected=mirror["value"]),
            dict(op="set", target=target, path="/command", expected="mirror", value="overload"),
        ):
            staged = call("project.plan", dict(base=base, edits=[patch]))
            require(not staged["acceptanceChanged"] and path in staged["impact"]["acceptance"],
                    "An input regression bypassed the impact graph")
            require(target in staged["impact"]["widgets"], "Missing touched widget")
        require(hashes(project) == before, "An acceptance probe changed the project")
        return dict(removalDetected=True, rewiringDetected=True, immutable=True, saved=False)


def check_flow(studio: Path, data: Path, root: Path) -> dict:
    project = root / "SignalRun"
    shutil.copytree(EXAMPLES / project.name, project)
    before = hashes(project)
    with connect(studio, data, project) as call:
        def query(target):
            return call("catalog.query", dict(target=target))

        first = query("flow.json/first")
        require(first.get("plugin") == "signal.run" and first.get("label") == first["value"]["title"],
                "Stage lost its owner or individual title")
        require(first["kind"] == "stage" and first["fields"]["/reward"]["unit"] == "credits",
                "Missing stage metadata")
        require(set(first["impact"]["stages"]) == {
            "flow.json/first", "flow.json/ridge", "flow.json/polar"
        }, "Implicit campaign dependency lost")
        require("flow.json/items/coil" in query("flow.json/items/buffer")["impact"]["items"],
                "Upgrade prerequisite lost")
        require("flow.json/ridge" in query("Maps/ridge.map")["impact"]["stages"],
                "Stage map omitted")
        edits = [
            dict(op="set", target="flow.json/first", path="/reward", expected=100, value=110),
            dict(op="set", target="flow.json/items/buffer", path="/cost", expected=60, value=65),
            dict(op="set", target="flow.json/difficulties/storm", path="/stats/strain",
                 expected=4, value=3),
        ]
        args = dict(base=first["revision"], edits=edits)
        proposal = call("project.plan", args)
        require(proposal["recheckPackMultiplayer"] and not proposal["acceptanceChanged"],
                "Flow incorrectly treated as an unpublished case")
        plan = dict(args, candidate=proposal["candidate"])
        view = call("project.probe", dict(plan, method="catalog.query",
                                         params=dict(target="flow.json")))["result"]["value"]
        require(view["stages"][0]["reward"] == 110 and view["items"][0]["cost"] == 65 and
                view["difficulties"][2]["stats"]["strain"] == 3, "Flow patch missed its target")
        forward = dict(op="create", target="flow.json/first", path="/requires", value=["polar"])
        call("project.plan", dict(args, edits=[forward]), reject=True)
        stale = dict(op="flow", expected="0" * 64, spec=view)
        require(call("project.plan", dict(args, edits=[stale]), reject=True)["code"] == -32009,
                "Stale whole-flow replacement accepted")
        require(hashes(project) == before, "Flow preview touched disk")
        return dict(dependencies=True, edits=len(edits), cycleRejected=True, saved=False)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--studio", type=Path, required=True)
    parser.add_argument("--data", type=Path, help="Optional game data path, no match is started")
    args = parser.parse_args()
    studio = args.studio.resolve(strict=True)
    with tempfile.TemporaryDirectory(prefix="OreoCatalog-") as tmp:
        # Match the usual project shape. Even if TEMP happens to be next
        # to a game executable, the examples remain in their own Mods root.
        root = Path(tmp) / "Mods"
        root.mkdir()
        data = args.data.resolve(strict=True) if args.data else Path(tmp)
        report = dict(catalog=check_catalog(studio, data, root),
                      acceptanceImpact=check_acceptance(studio, data, root),
                      flow=check_flow(studio, data, root))
    print(json.dumps(report, ensure_ascii=False, indent=2))


if __name__ == "__main__":
    main()
