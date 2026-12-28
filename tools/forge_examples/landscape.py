"""Compile, simulate, resurface and undo a map in a new, private Studio mod.

python -m tools.forge_examples.landscape --studio PATH --data PATH --artifacts NEW_FOLDER
Runs offline. No game window, installed mods, or shared development server are needed.
"""
from __future__ import annotations

import argparse
import base64
from copy import deepcopy
import hashlib
import json
from pathlib import Path
import subprocess

if __package__:
    from .workflow import connect, hashes, plan, require
else:
    from workflow import connect, hashes, plan, require


NAME = "BothBanks"
MAP_ID = f"project/{NAME}.map"
BRIDGES = (97, 141)  # Centre lanes for the supplied 112 x 112 watershed.


def save(folder, label, value):
    (folder / f"{label}.json").write_text(
        json.dumps(value, ensure_ascii=False, indent=2) + "\n", encoding="utf8")


def battle(recipe):
    # Test tanks use the two crossings. The Apocalypse can break the north bridge.
    spec = deepcopy(recipe)
    spec["name"] = NAME
    spec["objects"] = [
        dict(kind="unit", type="MTNK", owner="human", at=[107, y]) for y in BRIDGES
    ] + [dict(kind="unit", type="APOC", owner="human", at=[111, 95])]
    spec["constraints"]["paths"] = [
        {"from": [107, y], "to": [133, y], "maxSteps": 28} for y in BRIDGES
    ]
    return spec


def checks():
    return [
        *[dict(kind="move", unit="MTNK", to=[133, y], frames=1400,
               **{"from": [107, y]}) for y in BRIDGES],
        dict(kind="move", start=0, to=[134, 97], frames=5200),
        dict(kind="mine", start=0, country="America", near=[77, 119], frames=5500),
        dict(kind="mine", start=1, country="Russia", near=[163, 119], frames=5500),
        dict(kind="bridge", unit="MTNK", at=[116, 97], to=[133, 97], gun="APOC",
             gunAt=[111, 95], frames=14800, **{"from": [107, 97]}),
    ]


def assert_map(raw, digest):
    require(hashlib.sha256(raw).hexdigest() == digest, "Map bytes changed since preview")


def demonstrate(call, folder, project):
    original = hashes(project)
    base = call("project.index")["revision"]
    schema = call("map.describe")
    presets = schema["surfacePresets"]
    spec = battle(schema["examples"]["watershed"])
    spec["surface"].update(presets["wetlands"], dayOffset=18, cropRows=62)
    params = dict(name=NAME, base=base, spec=spec, attempts=3)
    # An impossible path must produce diagnostics and no writable draft.
    bad = deepcopy(params)
    bad["spec"]["constraints"]["paths"][0]["maxSteps"] = 1
    rejected = call("map.search", bad)
    save(folder, "rejected", rejected)
    require(not rejected["ok"] and not rejected.get("edit")
            and all(a.get("error") for a in rejected["attempts"]), "Invalid path accepted")
    call("map.search", dict(params, attempts=9), reject=True)
    invalid = deepcopy(params)
    invalid["spec"]["surface"]["retention"] = -2
    call("map.search", invalid, reject=True)
    winner = call("map.search", params)
    save(folder, "search", winner)
    require(winner["ok"] and not winner["saved"] and winner["base"] == base, "No valid terrain")
    playable = [a for a in winner["attempts"] if a["ok"]]
    require(min(playable, key=lambda a: a["score"])["sha256"] == winner["sha256"],
            "First minimum score did not win")
    # Rebuild independently, then decode the exact physical map again.
    recipe = winner["edit"]["spec"]
    save(folder, "recipe", recipe)
    generated = call("map.generate", dict(spec=recipe))
    digest = winner["sha256"]
    raw = base64.b64decode(generated["base64"], validate=True)
    assert_map(raw, digest)
    report = call("map.analyze", {"base64": generated["base64"]})
    for key, expected in presets["wetlands"].items():
        require(report["surface"][key] == expected, f"Detail lost during search: {key}")
    for key in ("surface", "terrain", "economy", "starts", "items", "sha256"):
        require(report[key] == winner["report"][key], f"Inconsistent map survey: {key}")
    (folder / "terrain.png").write_bytes(base64.b64decode(report["preview"]["pngBase64"]))
    (folder / f"{NAME}.map").write_bytes(raw)
    tx = plan(call, base, [winner["edit"]])
    probe = call("project.probe", dict(tx, method="map.playability", params=dict(
        map=MAP_ID, expected=digest, checks=checks(), verifyReplay=True)))
    save(folder, "playability", probe)
    results = probe["result"]
    require(probe["ok"] and results["ok"] and results["mapDigest"] == digest
            and len(results["cases"]) == len(checks())
            and all(c["ok"] and c["replayVerified"] for c in results["cases"]),
            "A real command or its replay failed. See playability.json")
    require(hashes(project) == original, "Search or simulation mutated the source")
    first = call("project.apply", tx)["transaction"]
    target = project / "Maps" / f"{NAME}.map"
    require(first["revision"] == tx["candidate"] and target.read_bytes() == raw,
            "Published map differs from the tested candidate")
    call("map.search", dict(params, base=first["revision"]), reject=True)
    # map.surface expects the full style. Merge only the visual controls,
    # keeping the seed, DDS overrides and independent contact switches.
    style = dict(report["surface"], biome="tundra", weather="snow", snow=38, period=1800)
    style.update(presets["battlefield"])
    style["relief"] = 0
    args = dict(map=MAP_ID, base=first["revision"], surface=style, expected=digest)
    call("map.surface", dict(args, expected="0" * 64), reject=True)
    call("map.surface", dict(args, surface=dict(style, shoreDetail=101)), reject=True)
    changed = call("map.surface", dict(args, includeBase64=True))
    require(changed["report"]["surface"] == style, "Surface preview lost detail settings")
    altered = base64.b64decode(changed.pop("base64"), validate=True)
    assert_map(altered, changed["sha256"])
    save(folder, "style", changed)
    require(changed["report"]["surface"] == style, "An independent surface control changed")
    require(changed["ok"] and changed["sha256"] != digest and target.read_bytes() == raw,
            "Invalid texture proposal or unrequested write")
    # The emitter places the optional section last in this generated fixture.
    prefix, marker, _ = raw.partition(b"[OreoTerrain]")
    require(marker and altered.partition(marker)[0] == prefix, "Changed non-surface bytes")
    for key in ("terrain", "economy", "items", "starts"):
        require(changed["report"][key] == report[key], f"Style altered {key}")
    tx2 = plan(call, first["revision"], [changed["edit"]])
    second = call("project.apply", tx2)["transaction"]
    require(target.read_bytes() == altered, "Style commit differs from preview")
    call("project.plan", dict(base=second["revision"], edits=[changed["edit"]]), reject=True)
    same = call("map.surface", dict(map=MAP_ID, surface=style, expected=changed["sha256"]))
    require(not same["ok"] and same["report"]["unchanged"] and same["edit"] is None,
            "An unchanged style should not offer an empty transaction")
    off = call("map.surface", dict(map=MAP_ID, surface=None, expected=changed["sha256"]))
    require(off["ok"] and not off["report"].get("surface"), "Could not turn off the style")
    third = call("project.apply", plan(call, second["revision"], [off["edit"]]))["transaction"]
    paused = call("map.analyze", dict(map=MAP_ID))["pausedSurface"]
    require(paused == changed["report"]["surface"], "Paused style lost its settings")
    resumed = call("map.surface", dict(map=MAP_ID, surface=paused, expected=off["sha256"]))
    require(resumed["sha256"] == changed["sha256"], "Re-enabled style changed its parameters")
    call("project.undo", dict(base=third["revision"], undo=third["undo"]))
    require(target.read_bytes() == altered, "Undo did not restore the enabled style")
    call("project.undo", dict(base=second["revision"], undo=second["undo"]))
    require(target.read_bytes() == raw, "Could not restore the original map")
    call("project.undo", dict(base=first["revision"], undo=first["undo"]))
    require(hashes(project) == original and call("project.index")["revision"] == base,
            "Undo left files or changes in the project")
    return dict(seed=recipe["seed"], sha256=digest, valid=len(playable), tested=len(checks()),
                verifiedReplays=results["passed"], styleSha256=changed["sha256"], resumed=True, restored=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--studio", required=True, type=Path)
    parser.add_argument("--data", required=True, type=Path)
    parser.add_argument("--artifacts", required=True, type=Path, help="A new directory")
    args = parser.parse_args()
    studio, data = args.studio.resolve(strict=True), args.data.resolve(strict=True)
    folder = args.artifacts.resolve()
    folder.mkdir(parents=True, exist_ok=False)
    project = folder / "Mods" / "WatershedLab"
    project.parent.mkdir()
    init = subprocess.run([studio, "--mod", project, "--new", "--json"], cwd=project.parent,
                          capture_output=True, stdin=subprocess.DEVNULL,
                          creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0))
    require(init.returncode == 0, (init.stderr or init.stdout).decode("utf8", errors="replace")[-400:])
    with connect(studio, data, project) as call:
        report = demonstrate(call, folder, project)
    save(folder, "summary", report)
    print(json.dumps(report, ensure_ascii=False))


if __name__ == "__main__":
    main()
