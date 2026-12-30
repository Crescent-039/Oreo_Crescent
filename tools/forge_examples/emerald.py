"""Generate, repair, play, replay and ship the six-start Emerald Valley preset.

Run python -m tools.forge_examples.emerald --studio PATH --data PATH
--output NEW_DIRECTORY [--game PATH]. Use --game with a muted test installation.
The game stays in place. The check mounts only a temporary mod.
"""
from __future__ import annotations

import argparse
import base64
import contextlib
import copy
import hashlib
import json
from pathlib import Path
import shutil
import tempfile

from tools.forge_examples.crossing import check_mute
from tools.forge_examples.workflow import ROOT, connect, hashes, plan, prepare, require

NAME = "EmeraldValley"
MAP = f"project/{NAME}.map"
FILE = f"Maps/{NAME}.map"
SPANS = (247, 307, 367)


def save(folder, name, value):
    (folder / (name + ".json")).write_text(
        json.dumps(value, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")


@contextlib.contextmanager
def playable_project(source, game):
    if not game:
        yield source
        return
    # Studio accepts graphics only for a project inside the client's Mods.
    # Its own play folders hold isolated profiles; the game never moves.
    check_mute(game.parent)
    mods = game.parent / "Mods"
    require(mods.resolve(strict=True) == mods and mods.is_dir(), "Use a local test Mods folder")
    with tempfile.TemporaryDirectory(prefix=source.name + "-play-", dir=mods) as tmp:
        project = Path(tmp)
        shutil.copytree(source, project, dirs_exist_ok=True)
        yield project
        # Preserve the published project in the output folder after the match.
        shutil.copytree(project, source, dirs_exist_ok=True)


def new_project(folder, studio, data, *, name=NAME, title="Emerald Valley", plugin_id="valley.map"):
    source = folder / "Source" / name
    plugin = source / "Plugins/Land"
    plugin.mkdir(parents=True)
    (source / "mod.ini").write_text(f"[Mod]\nName={title}\nVersion=1.0.0\n", encoding="ascii")
    (plugin / "plugin.toml").write_text(
        f'[plugin]\nid="{plugin_id}"\nversion="1.0.0"\napi="1.0"\n\n'
        '[runtime]\nsimulation="logic.lua"\n', encoding="ascii")
    (plugin / "logic.lua").write_text("-- Standard skirmish rules.\n", encoding="ascii")
    work = folder / "Play"
    work.mkdir()
    return prepare(studio, data, work, source, None)


def proposals(call, folder):
    example = json.loads((ROOT / "examples/forge/maps/emerald.json").read_text(encoding="utf-8"))
    require(example == call("map.describe")["examples"]["emerald"], "Studio preset drifted")
    spec = copy.deepcopy(example)
    spec["starts"][4][0], spec["starts"][5][0] = 188, 428
    request = dict(spec=spec, attempts=1, name=NAME)
    bad = call("map.search", request)
    save(folder, "cramped", bad)
    require(not bad["ok"] and not bad.get("edit"), "An invalid layout became a proposal")
    chosen = call("map.search", dict(request, adjustStarts=4))
    save(folder, "proposal", chosen)
    require(chosen["ok"] and not chosen["saved"] and chosen["edit"]["spec"] == example,
            "Search changed the recipe or relaxed a constraint")
    moved = chosen["attempts"][0]["adjustments"]
    require([c["slot"] for c in moved] == [4, 5], "Wrong start repairs")
    exact = call("map.generate", dict(spec=example))
    raw = base64.b64decode(exact["base64"], validate=True)
    digest = hashlib.sha256(raw).hexdigest()
    require(digest == exact["report"]["sha256"] == chosen["sha256"], "Repaired map drifted")
    (folder / (NAME + ".map")).write_bytes(raw)
    report = chosen["report"]
    (folder / "valley.png").write_bytes(base64.b64decode(report["preview"]["pngBase64"], validate=True))
    require(report["players"] == 6 and len(report["routes"]) == 15
            and all(len(q["lengths"]) >= 2 for q in report["routes"])
            and report["economy"]["oreSpread"] == 0 and report["terrain"]["sharedSea"]
            and sum(p["sea"] for p in report["paths"]) == 2
            and sum(p["bridgeCells"] > 0 for p in report["paths"]) == 3,
            "Missing connected routes, shared sea or balanced ore")
    tx = plan(call, chosen["base"], [chosen["edit"]])
    audit = call("project.probe", dict(tx, method="map.analyze", params=dict(map=MAP)))
    save(folder, "analyze", audit)
    require(audit["ok"] and audit["result"]["sha256"] == digest and audit["result"]["ok"],
            "Staged map differs from the generated map")
    return tx, digest, example["starts"]


def checks(starts):
    """All trials start with an MCV, no pre-placed army and one easy opponent."""
    survey = {1: ("NAHAND", "DOG", [433, 222]), 3: ("GAPILE", "ADOG", [434, 315])}
    for i, (x, y) in enumerate(starts):
        right = i % 2
        yield dict(kind="mine", start=i, country="Russia" if right else "America",
                   near=[x + (-5 if right else 5), y], frames=4700)
        yield dict(kind="move", start=i, to=[290 if right else 326, SPANS[i // 2]], frames=5400)
        country, mcv = (("America", "AMCV"), ("Russia", "SMCV"), ("Yuri", "PCV"))[i % 3]
        port = dict(kind="shipyard", start=i, country=country, frames=8000,
                    near=[x + (8 if right else -9), y - 1],
                    scout=dict(unit=mcv, to=[431 if right else 185, min(y, 390)]),
                    to=[447 if right else 169, (237, 287, 375)[i // 2]])
        if i in survey:
            building, infantry, cell = survey[i]
            port["survey"] = dict(facility=building, unit=infantry, to=cell)
        yield port
    for i, y in enumerate(SPANS):
        yield dict(kind="bridge", country="Russia", start=i * 2, frames=15000,
                   unit="HTNK", gun="HTNK", gunAt=[299, y - 1], at=[304, y],
                   to=[326, y], mobilize=["NAHAND", "NAWEAP"], **{"from": [290, y]})


def verify_case(case):
    ev = case["evidence"]
    kind = case["check"]["kind"]
    require(case["ok"] and case["replayVerified"] and case["commands"] and
            case["record"]["expected"]["stateHash"] == case["hash"],
            f"{kind} start {case['start']}: {case['stage']} {case.get('error', 'no receipt')}")
    if kind == "mine":
        miner = ev["miner"]
        require(miner["peakCargo"] > 0 and miner["incomeDuringUnload"] > 0 and
                miner["unload"]["frame"] > miner["harvestFrame"], "No ore deposit")
    elif kind == "move":
        require(ev["movement"]["arrived"] and ev["movement"]["last"] == case["check"]["to"],
                "MCV did not reach the opposite bank")
    elif kind == "shipyard":
        ship = ev["ship"]
        require(ev["sailing"]["arrived"] and
                ev["sailing"]["actor"] == ship["held"] == ship["launch"]["id"],
                "The ship did not leave its yard")
    elif kind == "bridge":
        bridge = ev["bridge"]
        require(all(ev[leg]["arrived"] for leg in
                    ("gunApproach", "columnApproach", "intact", "return", "detour"))
                and bridge["changes"][-1]["overlays"] == [bridge["destroyedId"]] * 3
                and bridge["bypass"] not in bridge["section"] and bridge["detourExtraCells"] > 0,
                "The convoy failed to reroute after demolition")
    return dict(kind=kind, slot=case["start"], frames=case["frames"], hash=case["hash"])


def playability(call, folder, tx, digest, starts):
    verified = []
    for check in checks(starts):
        label = f"{check['kind']}-{check['start']}"
        params = dict(map=MAP, expected=digest, checks=[check], verifyReplay=True, includeReplay=True)
        response = call("project.probe", dict(tx, method="map.playability", params=params))
        save(folder, label, response)
        result = response["result"]
        require(response["ok"] and digest == result["mapDigest"], "Wrong staged map")
        row = verify_case(result["cases"][0])
        verified.append(row)
        print(label, row["frames"], row["hash"], flush=True)
    require(len(verified) == 21, "Not all playability checks ran")
    return verified


def publish(call, folder, project, tx, digest, original, launch, *, name=NAME):
    map_id = f"project/{name}.map"
    file_id = f"Maps/{name}.map"

    def commit():
        applied = call("project.apply", tx)
        require(applied["saved"] and applied["transaction"]["revision"] == tx["candidate"] and
                hashes(project)[file_id] == digest, "Applied map differs from the approved preview")
        return applied["transaction"]

    receipt = commit()
    save(folder, "transaction", receipt)
    call("project.undo", dict(base=receipt["revision"], undo=receipt["undo"]))
    require(hashes(project) == original, "Undo did not restore the starting project")
    revision = commit()["revision"]
    save(folder, "check", call("project.check"))
    build = call("pack.build", dict(base=revision))
    save(folder, "build", build)
    ref = dict(id=build["id"])
    package = call("pack.verify", ref)
    require(build["verified"] and package["verified"] and package["files"][file_id]["sha256"] == digest,
            "Package validation did not match the staged map")
    extracted = call("pack.extract", ref)
    require(extracted["ok"] and hashes(Path(extracted["path"]))[file_id] == digest,
            "Extracted map differs from the approved preview")
    shutil.copyfile(build["path"], folder / (name + ".oreopak"))
    if launch:
        result = call("pack.play", dict(ref, map=map_id, frames=120))
        save(folder, "play", result)
        require(result["id"] == ref["id"] and result["map"] == map_id
                and all(result[k] for k in ("ok", "compiled", "healthy", "completed", "framesReached"))
                and result["report"]["mode"] == "single" and result["report"]["frames"] >= 120
                and not result["report"]["exit_code"] and not result["probe"]["faults"]
                and not result["probe"]["disabled"] and not result["script_errors"],
                "Muted client did not complete the packaged test")
    require(hashes(project) == {**original, file_id: digest}, "Unexpected project files")
    return ref["id"]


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
    exe, source = new_project(folder, studio, data)
    with playable_project(source, game) as project, connect(exe, data, project, game=game) as call:
        original = hashes(project)
        tx, digest, starts = proposals(call, folder)
        print("Validated map", digest, flush=True)
        verified = playability(call, folder, tx, digest, starts)
        require(hashes(project) == original, "A preview wrote to the project")
        archive = publish(call, folder, project, tx, digest, original, bool(game))
    save(folder, "summary", dict(mapDigest=digest, package=archive, testedPackage=bool(game),
                                 verifiedReplay=verified, passed=len(verified)))
    print(f"{len(verified)} verified trials, package {archive}", flush=True)


if __name__ == "__main__":
    main()
