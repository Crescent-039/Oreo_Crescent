"""Preview and verify map changes by running real player orders in a private mod.

python -m tools.forge_examples.cartography --studio PATH --data PATH --artifacts NEW_FOLDER
The script opens no game window and never writes to a source project.
"""
from __future__ import annotations

import argparse
import base64
from copy import deepcopy
import hashlib
import json
from pathlib import Path
import subprocess
import tempfile

if __package__:
    from .workflow import connect, hashes, plan, require
else:
    from workflow import connect, hashes, plan, require


ROOT = Path(__file__).resolve().parents[2]
MAP_ID = "project/Harbor.map"
ROUTE = dict(unit="MTNK", **{"from": [74, 78]}, to=[109, 78])
CHECKS = [
    dict(kind="move", **ROUTE, frames=1300),
    dict(kind="mine", country="America", near=[78, 95]),
    dict(kind="mine", country="Russia", start=1, near=[106, 95]),
    *[dict(kind="shipyard", country=side, near=[84, 89], to=[94, 99], frames=8000,
           scout=dict(unit="MTNK", to=[82, 89]))
      for side in ("America", "Russia", "Yuri")],
    dict(kind="bridge", **ROUTE, at=[84, 78], gun="APOC", gunAt=[81, 76], frames=14000),
]


def save(root, stem, data):
    (root / (stem + ".json")).write_text(
        json.dumps(data, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")


def harbor():
    return json.loads((ROOT / "examples/forge/maps/harbor.json").read_text(encoding="utf-8"))


def commit(call, *edits):
    tx = plan(call, call("project.index")["revision"], list(edits))
    result = call("project.apply", tx)
    require(result["saved"] and result["transaction"]["revision"] == tx["candidate"],
            f"Could not commit the planned map {result}")
    return result["transaction"]


def simulation(call, project, folder, verify):
    original = hashes(project)
    base = call("project.index")["revision"]
    digest = original["Maps/Harbor.map"]
    # Make any accidental replacement of the interactive world observable.
    call("player.open", dict(map=MAP_ID, seed=921, battle=dict(start=1)))
    paused = call("sim.status")
    call("player.open", dict(map=MAP_ID, battle=dict(start=2)), reject=True)
    call("map.playability", dict(map=MAP_ID, checks=CHECKS, expected="0" * 64), reject=True)
    call("map.playability", dict(map=MAP_ID, checks=[dict(kind="move", actor=1)]), reject=True)
    tests = call("map.playability", dict(map=MAP_ID, base=base, seed=487, expected=digest,
                  checks=CHECKS, verifyReplay=verify, includeReplay=True))
    save(folder, "playability", tests)
    negative = call("map.playability", dict(map=MAP_ID, base=base, checks=[
        dict(kind="move", unit="MTNK", to=[92, 92], frames=400),
        dict(kind="mine", country="America", ore=[92, 92], frames=4000),
        dict(kind="bridge", **ROUTE, gun="APOC", at=[92, 92]),
        dict(kind="shipyard", country="America", near=[84, 89], to=[94, 99], frames=4000),
    ]))
    save(folder, "obstructions", negative)
    require(call("sim.status") == paused, "Field checks changed the paused player session")
    require(hashes(project) == original, "Field checks wrote to the project")
    require(not negative["ok"] and negative["passed"] == 0 and
            [c["stage"] for c in negative["cases"]] == ["move", "ore", "inspectBridge", "shipyard"],
            f"Impossible field checks were not rejected at the expected stage: {negative}")
    failed = [(c["index"], c["stage"], c.get("error")) for c in tests["cases"] if not c["ok"]]
    require(tests["ok"] and tests["mapDigest"] == digest, f"Failed field checks: {failed}")
    for c in tests["cases"]:
        evidence = c["evidence"]
        kind = c["check"]["kind"]
        require(c["frames"] > 0 and c["commands"] and c["record"]["expected"]["stateHash"] == c["hash"],
                f"Missing frame receipts for check {c['index']}")
        require(not verify or c["replayVerified"], "Replay was not verified")
        if kind == "mine":
            truck = evidence["miner"]
            require(truck["peakCargo"] > 0 and truck["incomeDuringUnload"] > 0 and
                    truck["unload"]["frame"] > truck["harvestFrame"], "No delivered ore")
        elif kind == "shipyard":
            ship = evidence["ship"]
            require(ship["held"] == ship["launch"]["id"] and evidence["sailing"]["arrived"] and
                    evidence["sailing"]["actor"] == ship["held"], "No exit from a live shipyard")
        elif kind == "bridge":
            span = evidence["bridge"]
            require(span["changes"][-1]["overlays"] == [span["destroyedId"]] * 3 and
                    span["bypass"] not in span["section"] and evidence["detour"]["arrived"] and
                    span["detourExtraCells"] > 0, "Failed the post-collapse detour")
        else:
            require(evidence["movement"]["arrived"], "No movement")
    return dict(mapDigest=digest, passed=tests["passed"], rejected=negative["total"],
                frames=[row["frames"] for row in tests["cases"]], verifiedReplay=verify)


def preview(call, folder, stem, method, params):
    """Archive the native report, PNG, exact bytes and a reproducible edit."""
    p = call(method, dict(params, includeBase64=True))
    require(p == call(method, dict(params, includeBase64=True)), "Non-deterministic preview")
    require(p["ok"] and not p["saved"] and p["report"]["changes"]["outsideRegion"] == 0,
            f"Invalid {stem} proposal: {p['report']['issues']}")
    raw = base64.b64decode(p.pop("base64"), validate=True)
    require(hashlib.sha256(raw).hexdigest() == p["sha256"] and len(raw) == p["bytes"],
            "Preview bytes drifted from the manifest")
    image = base64.b64decode(p["report"]["preview"]["pngBase64"], validate=True)
    (folder / (stem + ".png")).write_bytes(image)
    (folder / (stem + ".map")).write_bytes(raw)
    save(folder, stem, p)
    return p, raw


def legacy_fixture(call, project, folder):
    """Create synthetic import inputs only in the fresh example mod, before testing patches."""
    source = base64.b64decode(call("map.generate", dict(spec=harbor()))["base64"])
    alternate = harbor()
    alternate["objects"].append(dict(kind="tree", type="TREE04", at=[55, 87]))
    image = base64.b64decode(call("map.generate", dict(spec=alternate))["base64"])

    def preview_part(raw):
        return raw[raw.index(b"[PreviewPack]"):raw.index(b"[Waypoints]")]

    require(preview_part(source) != preview_part(image), "Need a custom preview for the fixture")
    imported = source.replace(preview_part(source), preview_part(image))
    unit = b"220,74,78,32,Guard,None,7,-1,0,-1,1,0,Fan123 ; note"
    imported = imported.replace(b"256,74,78,0,None,None,0,-1,0,-1,1,0", unit)
    suffix = b"; legacy bytes\r\n[CustomNotes]\r\nName=\x81\x83\r\nData=keep me\r\n"
    imported = imported.replace(b"\n", b"\r\n") + suffix
    require(unit in imported, "Fixture is missing its original extended unit row")
    for ext in ("mpr", "yrm"):
        with (project / "Maps" / ("Imported." + ext)).open("xb") as f:
            f.write(imported)
    original = hashes(project)
    copies = {}
    for ext in ("mpr", "yrm"):
        changes = dict(
            relocate=[{"kind": "unit", "type": "MTNK", "from": [74, 78], "to": [75, 78]}],
            deposits=[dict(at=[59, 90], radius=2, density=6)])
        params = dict(map="project/Imported." + ext, name="ImportedCopy",
                      expected=hashlib.sha256(imported).hexdigest(),
                      region=[44, 68, 36, 42], changes=changes, includeBase64=True)
        p = call("map.patch", params)
        raw = base64.b64decode(p["base64"], validate=True)
        require(p["ok"] and not p["replace"] and
                p["report"]["preservation"]["preview"] == "retained-custom" and
                preview_part(raw) == preview_part(imported) and raw.endswith(suffix) and
                unit.replace(b",74,78,", b",75,78,") in raw and b"\n" not in raw.replace(b"\r\n", b""),
                f"Lost the custom preview, legacy bytes or a unit field for {ext}")
        tx = plan(call, p["base"], [p["edit"]])
        analysis = call("project.probe", dict(tx, method="map.analyze", params=dict(map=p["map"])))
        require(analysis["result"]["sha256"] == p["sha256"], "Changed bytes in imported copy")
        copies[ext] = dict(sha256=p["sha256"], preservation=p["report"]["preservation"])
    require(copies["mpr"] == copies["yrm"] and hashes(project) == original, "Import changed its source")
    save(folder, "imports", copies)
    return dict(extensions=list(copies), sharedDigest=copies["mpr"]["sha256"], synthetic=True)


def bridge_revision(call, project, folder, verify):
    """A low deck is three lanes wide but occupies water only in the overlay layer."""
    before = hashes(project)
    source = harbor()
    source["objects"].append(dict(kind="ship", type="DEST", at=[90, 84], owner="human"))
    request = dict(spec=source, name="BridgeTest", region=[69, 76, 46, 14])
    blocked = []
    for y in (84, 85, 86):
        changes = dict(roads=[{"from": [72, y], "to": [111, y], "bridge": True}])
        if y < 86:
            err = call("map.patch", dict(request, changes=changes), reject=True)
            require("[90, 84]" in err["message"], "Expected the occupied water cell in the diagnosis")
            blocked.append(err)
    changes["relocate"] = [{"kind": "unit", "type": "MTNK", "from": [74, 78], "to": [74, 86]}]
    p = call("map.patch", dict(request, changes=changes))
    require(p["ok"] and p["report"]["changes"]["layers"]["overlay"] == 69,
            "Could not build the three-lane deck two cells from the ship")
    tx = plan(call, p["base"], [p["edit"]])
    order = {"kind": "move", "unit": "MTNK", "from": [74, 86], "to": [109, 86], "frames": 1300}
    trial = call("project.probe", dict(tx, method="map.playability", params=dict(
        map=p["map"], expected=p["sha256"], checks=[order], verifyReplay=verify, includeReplay=True)))
    save(folder, "staged-bridge", dict(blocked=blocked, proposal=p, trial=trial))
    result = trial["result"]
    case = result["cases"][0]
    require(result["ok"] and result["mapDigest"] == p["sha256"] and
            [90, 86] in case["evidence"]["movement"]["path"] and
            (not verify or case["replayVerified"]), "Tank did not cross the newly added bridge")
    require(before == hashes(project), "Bridge test wrote to the project")
    return dict(blocked=len(blocked), crossedAt=[90, 86], frames=case["frames"],
                replayVerified=case["replayVerified"])


def editing(call, project, folder, verify):
    original = hashes(project)
    base = call("project.index")["revision"]
    target = project / "Maps" / "Harbor.map"
    digest = original["Maps/Harbor.map"]
    old = target.read_bytes()
    changes = dict(
        terrain=[dict(kind="green", rect=[51, 80, 7, 6])],
        deposits=[dict(at=[59, 90], radius=2, density=6)],
        objects=[dict(kind="building", type="CAOILD", at=[66, 88]),
                 dict(kind="tree", type="TREE03", at=[50, 88])],
        relocate=[{"kind": "unit", "type": "MTNK", "from": [74, 78], "to": [75, 78]}],
    )
    params = dict(map=MAP_ID, region=[44, 68, 36, 42], changes=changes, expected=digest, base=base)
    p, raw = preview(call, folder, "patch", "map.patch", params)
    report = p["report"]
    require(p["edit"]["expected"] == p["sourceSha256"] == digest and p["replace"] and
            report["changes"]["layers"] == dict(add=1, overlay=13, relocate=1, terrain=42, tree=1),
            "Missing regional changes or stale-source protection")
    require(report["preservation"]["startsUnchanged"] and
            report["preservation"]["overlayPlanesVerified"] and
            report["preservation"]["preview"] == "updated", "Could not verify pack preservation")
    # Verify the actual serialized bytes, independently of the change report.
    require(raw[:raw.index(b"[PreviewPack]")] == old[:old.index(b"[PreviewPack]")],
            "Map metadata, triggers or preview bounds changed")
    for row in old.splitlines():
        if b",MTNK," in row or b",APOC," in row:
            require(row.replace(b",74,78,", b",75,78,") in raw, "A unit lost its original fields")
    parsed = call("map.analyze", dict(base64=base64.b64encode(raw).decode("ascii")))
    require(parsed["sha256"] == p["sha256"] and parsed["items"] == report["items"],
            "Reopening the preview did not match the proposal")

    # A v1 recipe can also be forked without adding its source file to the project.
    fork = call("map.decorate", dict(spec=harbor(), name="Cove", region=[50, 80, 24, 24],
                                     style="scatter", count=12, seed=321, base=base))
    require(fork["ok"] and not fork["replace"] and fork["sourceSha256"] == digest,
            "Recipe did not use the same source bytes")
    trial = plan(call, base, [fork["edit"]])
    analysis = call("project.probe", dict(trial, method="map.analyze", params=dict(map=fork["map"])))
    require(analysis["result"]["sha256"] == fork["sha256"], "Wrong fork was staged")
    verge = call("map.decorate", dict(map=MAP_ID, region=[68, 69, 16, 15],
                                      style="verge", count=3, seed=321))
    require(verge["ok"] and verge["report"]["decoration"]["placed"] == 3, "Missing roadside trees")

    # Conflict, malformed input, region spill, and unsatisfied requirements are distinct.
    zero = "0" * 64
    rejected = {}
    for name, overrides in (
            ("base", dict(base=zero)), ("digest", dict(expected=zero)),
            ("path", dict(map="project/../../Harbor.map")),
            ("escape", dict(region=[59, 90, 1, 1], changes=dict(deposits=changes["deposits"]))),
            ("reserved", dict(changes=dict(objects=[dict(kind="tree", type="TREE05", at=[79, 91])]))),
            ("unknown", dict(changes=dict(ini=["[Injected]"])))):
        rejected[name] = call("map.patch", dict(params, **overrides), reject=True)
    for field in ("sourceSha256", "resultSha256"):
        stale = deepcopy(p["edit"])
        stale["spec"][field] = zero
        rejected[field] = call("project.plan", dict(base=base, edits=[stale]), reject=True)
    # A hand-crafted cross-map replacement must fail even if the caller knows its digest.
    crossed = dict(fork["edit"], name="Harbor", expected=digest)
    rejected["differentSource"] = call("project.plan", dict(base=base, edits=[crossed]), reject=True)
    impossible = call("map.patch", dict(params, constraints=dict(minOre=999999)))
    cramped = call("map.decorate", dict(map=MAP_ID, region=[78, 90, 3, 3], count=1))
    for name, response in (("economy", impossible), ("cramped", cramped)):
        require(not response["ok"] and response["edit"] is None and response["report"]["issues"],
                f"Expected an unusable preview for {name}")
        rejected[name] = response["report"]["issues"]

    # Use the staged map's digest and spawn coordinates, before touching the project.
    tx = plan(call, base, [p["edit"]])
    drive = dict(CHECKS[0], **{"from": [75, 78]})
    trial = call("project.probe", dict(tx, method="map.playability", params=dict(
        map=MAP_ID, expected=p["sha256"], checks=[drive], verifyReplay=verify)))
    save(folder, "staged-movement", trial)
    observed = trial["result"]
    require(trial["ok"] and observed["ok"] and observed["mapDigest"] == p["sha256"] and
            observed["cases"][0]["evidence"]["movement"]["arrived"] and
            (not verify or observed["cases"][0]["replayVerified"]), "Staged unit did not arrive")
    require(hashes(project) == original, "Preview, probe or failed transaction changed a file")
    first = call("project.apply", tx)["transaction"]
    require(first["revision"] == tx["candidate"] and target.read_bytes() == raw,
            "Committed bytes differ from preview")
    rejected["staleEdit"] = call("project.plan", dict(base=first["revision"], edits=[p["edit"]]),
                                 reject=True)

    tree_params = dict(map=MAP_ID, region=[48, 75, 21, 23], expected=p["sha256"],
                       base=first["revision"], style="grove", count=14, spacing=2, seed=321)
    d, decorated = preview(call, folder, "decorated", "map.decorate", tree_params)
    planted = d["report"]["decoration"]
    require(planted["placed"] == 14 and planted["protectedPathCells"] > 0 and
            d["report"]["changes"]["layers"] == dict(tree=14), "Unexpected decoration layers")
    sites = [t["at"] for t in planted["trees"]]
    for i, (x, y) in enumerate(sites):
        require(all(max(abs(x-a), abs(y-b)) >= 2 for a, b in sites[:i]), "Trees too close")
    require(d["sha256"] != call("map.decorate", dict(tree_params, seed=322))["sha256"],
            "Decoration seed did not affect this fixture")
    second = commit(call, d["edit"])
    require(target.read_bytes() == decorated and
            call("map.analyze", dict(map=MAP_ID))["sha256"] == d["sha256"],
            "Reopening decorated map failed")
    clear = call("map.patch", dict(map=MAP_ID, region=[48, 75, 21, 23],
                 changes=dict(removeTrees=[[48, 75, 21, 23]], removeOre=[[57, 88, 5, 5]])))
    require(clear["ok"] and clear["report"]["changes"]["layers"] == dict(tree=15, overlay=13)
            and clear["report"]["items"]["terrainObjects"] == 0, "Layer clearing lost map data")
    require(target.read_bytes() == decorated, "Clearing preview silently saved")
    for tx in (second, first):
        call("project.undo", dict(base=tx["revision"], undo=tx["undo"]))
    require(hashes(project) == original and call("project.index")["revision"] == base,
            "Undo did not restore the source project byte-for-byte")
    save(folder, "rejections", rejected)
    return dict(changedCells=report["changes"]["cells"], trees=planted["placed"],
                stagedArrivalFrame=observed["cases"][0]["frames"], rejected=len(rejected),
                stagedReplayVerified=verify, patch=p["sha256"], decorated=d["sha256"], restored=True)


def demonstrate(studio, data, folder, args):
    project = folder / "Mods" / "ChartLab"
    project.parent.mkdir(parents=True)
    subprocess.run([studio, "--mod", project, "--new", "--json"], cwd=project.parent,
                   stdout=subprocess.DEVNULL, check=True,
                   creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0))
    with connect(studio, data, project) as call:
        receipt = commit(call, dict(op="map", name="Harbor", spec=harbor()))
        report = dict(revision=receipt["revision"])
        if not args.simulate_only:
            report["imports"] = legacy_fixture(call, project, folder)
            report["revision"] = call("project.index")["revision"]
        if not args.edit_only:
            report["simulation"] = simulation(call, project, folder, not args.quick)
        if not args.simulate_only:
            report["bridge"] = bridge_revision(call, project, folder, not args.quick)
            report["editing"] = editing(call, project, folder, not args.quick)
        save(folder, "report", report)
        print(json.dumps(report, ensure_ascii=False))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--studio", required=True, type=Path)
    parser.add_argument("--data", required=True, type=Path)
    parser.add_argument("--artifacts", type=Path, help="A new folder for the mod and JSON evidence")
    parser.add_argument("--quick", action="store_true", help="Skip second-pass simulation replay")
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--simulate-only", action="store_true", help="Run the seven field checks and failure cases")
    mode.add_argument("--edit-only", action="store_true", help="Run local edits, staged movement and rollback")
    args = parser.parse_args()
    studio, data = args.studio.resolve(), args.data.resolve()
    if args.artifacts:
        folder = args.artifacts.resolve()
        folder.mkdir(parents=True, exist_ok=False)
        demonstrate(studio, data, folder, args)
    else:
        with tempfile.TemporaryDirectory(prefix="forge-cartography-") as temp:
            demonstrate(studio, data, Path(temp), args)


if __name__ == "__main__":
    main()
