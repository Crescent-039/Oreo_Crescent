"""Build Mistwater, replay 25 field trials, undo the edit and verify the local package.

python -B -m tools.forge_examples.mistwater --studio PATH --data DIR --output NEW_DIR
Add --game PATH for a muted package run and a separate camera tour. Supply an
existing, fixed test executable with configured assets and muted game profiles.
--smoke skips field trials and the tour. --views-only requires --game and skips
field trials and publication. Neither quick mode counts as full acceptance.
"""
from __future__ import annotations

import argparse
import base64
import contextlib
import hashlib
import itertools
import json
from pathlib import Path
import shutil
import struct
import tempfile

from .crossing import check_mute
from .emerald import SPANS, checks as valley_checks, new_project, publish, save, verify_case
from .workflow import ROOT, connect, hashes, plan, require


NAME = "Mistwater"
MAP = f"project/{NAME}.map"
FILE = f"Maps/{NAME}.map"
PLUGIN = "mistwater.map"
SEED = 487
ASCENTS = {0: ([234, 267], 12), 2: ([236, 262], 12), 3: ([380, 355], 8), 4: ([109, 320], 8)}


def unpack_chunk(src, size):
    """Decode one bounded LZO1X stream from Studio's generated IsoMapPack5."""
    require(0 < size <= 8192 and src.endswith(b"\x11\0\0"), "Invalid terrain chunk")
    pos = 0
    out = bytearray()

    def byte():
        nonlocal pos
        require(pos < len(src), "Truncated terrain chunk")
        pos += 1
        return src[pos - 1]

    def literals(n):
        nonlocal pos
        require(pos + n <= len(src) and len(out) + n <= size, "Invalid literal length")
        out.extend(src[pos:pos + n])
        pos += n

    def length(n, mask):
        if n:
            return n
        n = mask
        while not (extra := byte()):
            n += 255
        return n + extra

    state = 0
    if src[0] > 17:
        count = byte() - 17
        literals(count)
        state = min(count, 4)
    while pos < len(src) - 3:
        tag = byte()
        if tag < 16 and not state:
            literals(length(tag, 15) + 3)
            state = 4
            continue
        if tag < 16:
            offset = (tag >> 2) + (byte() << 2) + (2049 if state == 4 else 1)
            count = 3 if state == 4 else 2
            state = tag & 3
        elif tag >= 64:
            offset = ((tag >> 2) & 7) + (byte() << 3) + 1
            count = (tag >> 5) + 1
            state = tag & 3
        else:
            mask = 31 if tag >= 32 else 7
            count = length(tag & mask, mask) + 2
            word = byte() + (byte() << 8)
            offset = (word >> 2) + (1 if tag >= 32 else 16384 + ((tag & 8) << 11))
            state = word & 3
        require(offset <= len(out) and len(out) + count <= size, "Invalid terrain back-reference")
        # Matches can overlap their own expansion.
        for _ in range(count):
            out.append(out[-offset])
        literals(state)
    require(pos == len(src) - 3 and len(out) == size, "Bad terrain chunk boundary")
    return out


def elevations(raw, count):
    """Measure cell levels in the exact tested map, independently of recipe tiers."""
    section = raw.split(b"[IsoMapPack5]", 1)[1].split(b"[", 1)[0]
    packed = base64.b64decode(b"".join(line.split(b"=", 1)[1] for line in section.splitlines()
                                     if b"=" in line), validate=True)
    data = bytearray()
    pos = 0
    while pos < len(packed):
        stored, size = struct.unpack_from("<HH", packed, pos)
        pos += 4
        require(pos + stored <= len(packed) and len(data) + size <= 11 * count,
                "Unexpected terrain payload size")
        data.extend(unpack_chunk(packed[pos:pos + stored], size))
        pos += stored
    levels = {(x, y): z for x, y, z in struct.iter_unpack("<HH5xBx", data)}
    require(len(data) == 11 * count and len(levels) == count, "Missing or duplicate cells")
    return levels


def inspect_terrain(spec, report, levels):
    terrain, economy = report["terrain"], report["economy"]
    require(report["ok"] and report["validation"] == "stock-theater"
            and report["size"] == [300, 300] and report["players"] == 6
            and terrain["maxLevel"] == max(levels.values()) == 12
            and terrain["sharedSea"] and economy["oreSpread"] == 0
            and economy["oreMin"] >= 285 and economy["buildableMin"] >= 260,
            "Lost high ground, balanced starting ore, building room or naval access")
    require([s["at"] for s in report["starts"]] == spec["starts"]
            and all(levels[tuple(s["at"])] == s["level"] == 0 for s in report["starts"]),
            "Incorrect starting coordinates or levels")
    require({tuple(r["slots"]) for r in report["routes"] if len(r["lengths"]) >= 2}
            == set(itertools.combinations(range(6), 2)), "Missing alternate land routes")
    paths = report["paths"]
    require(sum(p["sea"] for p in paths) == 2
            and {p["from"][1] for p in paths if p["bridgeCells"] == 17} == set(SPANS)
            and sum(p["slopeCells"] >= 4 for p in paths) >= 9,
            "Missing sea lanes, full bridge crossings or mountain passes")
    scenery = report["surface"]["scenery"]
    require({"hedge", "drain", "rail", "quay"} <= {s["kind"] for s in scenery}
            and sum(s["kind"] == "falls" for s in scenery) == 4,
            "Missing districts or waterfalls")
    for cell, level in ASCENTS.values():
        require(levels[tuple(cell)] == level, f"Incorrect summit level at {cell}")


def candidate(call, folder):
    spec = json.loads((ROOT / "examples/forge/maps/mistwater.json").read_text(encoding="utf-8"))
    require(call("map.describe")["examples"].get("mistwater") == spec,
            "Use a Studio build with the matching Mistwater preset")
    chosen = call("map.search", dict(name=NAME, spec=spec, attempts=1))
    save(folder, "proposal", chosen)
    require(chosen["ok"] and not chosen["saved"] and chosen["map"] == MAP
            and chosen["edit"]["spec"] == spec, "Unexpected change to the authored recipe")
    generated = call("map.generate", dict(spec=spec))
    raw = base64.b64decode(generated["base64"], validate=True)
    digest = hashlib.sha256(raw).hexdigest()
    report = chosen["report"]
    require(digest == report["sha256"] == chosen["sha256"] == generated["sha256"]
            == generated["report"]["sha256"], "Rebuilding the recipe changed the map")
    (folder / f"{NAME}.map").write_bytes(raw)
    (folder / "overview.png").write_bytes(base64.b64decode(report["preview"]["pngBase64"],
                                                            validate=True))
    levels = elevations(raw, report["items"]["cells"])
    # Separate the blocking rock from the visual river marker. Do not
    # sacrifice the original waterline to get a convincing waterfall.
    for line in report["surface"]["scenery"]:
        if line["kind"] != "falls":
            continue
        x, y = line["from"]
        u, v = line["to"]
        dx, dy = int(x == u), int(y == v)
        for i in range(max(abs(x-u), abs(y-v)) + 1):
            a = x + i * ((u > x) - (u < x))
            b = y + i * ((v > y) - (v < y))
            require([levels[a-d*dx, b-d*dy] for d in range(6)] == [0, 0, 0, 0, 4, 4],
                    f"Broken ledge above the pool at {a}, {b}")
    inspect_terrain(spec, report, levels)
    tx = plan(call, chosen["base"], [chosen["edit"]])
    audit = call("project.probe", dict(tx, method="map.analyze", params=dict(map=MAP)))
    save(folder, "analyze", audit)
    require(audit["ok"] and not audit["saved"] and audit["candidate"] == tx["candidate"]
            and all(audit["result"][key] == report[key] for key in
                    ("ok", "sha256", "surface", "terrain", "economy", "starts", "items")),
            "Staging changed the map or its terrain survey")
    return tx, digest, spec["starts"], levels


def checks(starts):
    for i, (dest, _) in ASCENTS.items():
        yield f"ascent-{i}", dict(kind="move", start=i, to=dest, frames=8000)
    # The six ports, starts and bridge approaches share Emerald Valley's layout.
    for check in valley_checks(starts):
        if check["kind"] == "bridge" and check["start"] == 2:
            # Fire from the western end of the middle deck. The more distant
            # bank position only damages this span within the trial budget.
            check["gunAt"] = [301, 306]
        yield f"{check['kind']}-{check['start']}", check


def ascent(trace, levels, target):
    path = trace["path"]
    require(trace["sampleStride"] == 1 and len(path) == trace["transitions"] + 1
            and path[0] == trace["from"] and path[-1] == trace["last"]
            and all(max(abs(x - u), abs(y - v)) == 1
                    for (x, y), (u, v) in zip(path, path[1:])), "Incomplete approach trace")
    z = [levels[tuple(cell)] for cell in path]
    require(z[0] == 0 and z[-1] == target and all(abs(b - a) <= 1 for a, b in zip(z, z[1:])),
            f"Expected a continuous climb from sea level to {target}")
    return dict(rise=z[-1] - z[0], transitions=trace["transitions"],
                levelChanges=[dict(at=cell, level=z[i]) for i, cell in enumerate(path)
                              if i == 0 or z[i] != z[i - 1]])


def verify_trial(trial, label, check, tx, digest, starts, levels, seed):
    result = trial["result"]
    case, = result["cases"]
    require(trial["ok"] and result["ok"] and result["passed"] == result["total"] == 1,
            f"{label} failed at {case['stage']}: {case.get('error', 'unknown error')}")
    setup, expected = case["record"]["setup"], case["record"]["expected"]
    require(not trial["saved"] and not result["saved"] and trial["base"] == tx["base"]
            and trial["candidate"] == result["revision"] == tx["candidate"] == setup["base"]
            and result["map"] == MAP == setup["map"]
            and result["seed"] == seed == setup["seed"] == expected["seed"]
            and result["mapDigest"] == digest == expected["mapDigest"]
            and case["frames"] == expected["frame"] and case["check"] == check
            and case["start"] == check["start"] == setup["battle"]["start"]
            and all(c["receipt"]["observed"] and c["receipt"]["applied"] for c in case["commands"]),
            f"{label} used the wrong inputs or lost an order")
    row = dict(verify_case(case), scenario=label, seed=seed)
    ev = case["evidence"]
    slot = case["start"]
    if check["kind"] == "move":
        trace = ev["movement"]
        require(trace["from"] == starts[slot], f"Wrong origin for {label}")
        if label.startswith("ascent-"):
            row.update(ascent(trace, levels, ASCENTS[slot][1]))
        else:
            require(trace["sampleStride"] == 1 and any(
                x == 304 and abs(y - SPANS[slot // 2]) <= 1 for x, y in trace["path"]),
                f"{label} missed the assigned crossing")
    elif check["kind"] == "bridge":
        bridge = ev["bridge"]
        x, y = bridge["bypass"]
        require(bridge["section"][1] == check["at"] and x == check["at"][0]
                and any(abs(y - span) <= 1 and span != check["at"][1] for span in SPANS)
                and ev["detour"]["last"] == ev["intact"]["last"] == check["to"],
                f"{label} failed to use another deck after demolition")
        row.update(collapsedAt=bridge["collapsedAt"], bypass=bridge["bypass"],
                   detourExtraCells=bridge["detourExtraCells"])
    elif check["kind"] == "shipyard":
        require(ev["sailing"]["last"] == check["to"], f"Wrong sailing destination for {label}")
    return row


def playability(call, folder, tx, digest, starts, levels):
    passed, failed = [], {}
    for label, check in checks(starts):
        params = dict(map=MAP, expected=digest, checks=[check], seed=SEED,
                      verifyReplay=True, includeReplay=True)
        trial = call("project.probe", dict(tx, method="map.playability", params=params))
        save(folder, label, trial)
        try:
            row = verify_trial(trial, label, check, tx, digest, starts, levels, SEED)
        except RuntimeError as error:
            failed[label] = str(error)
            print(error, flush=True)
            continue
        passed.append(row)
        print(label, row["frames"], row["hash"], flush=True)
    save(folder, "playability", dict(mapDigest=digest, passed=passed, failed=failed))
    require(not failed and len(passed) == 25, "Incomplete field trials, see playability.json")
    return passed


# The camera controller exists only in the private review mod. Trial actors
# are instruments, separate from the standard skirmish and its 25 replays.
VIEWS = {"falls": [154, 212], "village": [269, 326], "farm": [256, 351],
         "freight": [370, 274], "bridge": [298, 306], "ramp": [209, 267],
         "summit": [234, 267]}
HOLD = 24


def camera_plan():
    actors = {}
    captures, assertions = [], []
    for i, (name, cell) in enumerate(VIEWS.items()):
        frame = (i + 1) * HOLD - 4
        captures.append(frame)
        actors[name] = dict(owner="human", type="MTNK", at=cell)
        assertions.extend(dict(frame=frame, actor=name, metric=axis, value=value)
                          for axis, value in zip("xy", cell))
    return dict(version=1, plugin=PLUGIN, map=MAP, frames=HOLD * len(VIEWS), seed=SEED,
                actors=actors, captures=captures, assertions=assertions)


def camera_tour(call, folder, project, digest):
    dest = folder / "Views"
    dest.mkdir()
    plugin = project / "Plugins/Land"
    with (plugin / "plugin.toml").open("a", encoding="ascii") as manifest:
        manifest.write('data="game.json"\n')
    save(plugin, "game", dict(mode=dict(id="survey", victory="script", vision="revealed",
                                       heroOnly=True, followCamera=True, production=False)))
    points = ",".join(f"{{{x},{y}}}" for x, y in VIEWS.values())
    script = f"local cells,hold={{{points}}},{HOLD}\n" + """local elapsed=0
function on_frame()
    if elapsed%hold==0 then
        local point=cells[elapsed//hold+1]
        if point then
            local player=assert(vera.humans()[1])
            local target=vera.cell(point[1],point[2])
            local subject
            for _,id in ipairs(vera.find{owner=player,type="MTNK"}) do
                if vera.get(id,"Cell")==target then subject=id break end
            end
            assert(subject,"missing camera actor")
            Mode.hero(player,subject)
        end
    end
    elapsed=elapsed+1
end
"""
    (plugin / "logic.lua").write_text(script, encoding="ascii")
    shutil.copytree(plugin, dest / "Controller")
    scenario = camera_plan()
    save(dest, "scenario", scenario)
    original = hashes(project)
    require(original[FILE] == digest, "The camera tour must use the approved map")
    trial = call("test.parity", dict(scenario=scenario))
    save(dest, "parity", trial)
    desktop = trial["desktop"]
    require(trial["ok"] and not trial["saved"] and trial["sameObservations"]
            and trial["headless"]["state"]["mapDigest"] == digest
            and trial["matched"] == len(scenario["assertions"]) and desktop["map"] == MAP
            and desktop["preview"]["framesReached"] and not desktop["preview"]["probe"]["faults"]
            and desktop["preview"]["report"]["mode"] == "single" and hashes(project) == original,
            "Camera observations diverged or the source changed, see Views/parity.json")
    shots = desktop["captures"]
    require([s["frame"] for s in shots] == scenario["captures"], "Missing camera frames")
    rows = []
    for (name, cell), shot in zip(VIEWS.items(), shots):
        png = Path(shot["file"]).read_bytes()
        require(shot["captured"] and (shot["width"], shot["height"]) == (1280, 720)
                and hashlib.sha256(png).hexdigest() == shot["sha256"], f"Bad capture for {name}")
        (dest / f"{name}.png").write_bytes(png)
        row = dict(name=name, at=cell, frame=shot["frame"], sha256=shot["sha256"])
        if rows:
            # Exclude the sidebar, borders and most HUD elements. A changing
            # clock or a small animated sprite cannot establish a camera cut.
            trial_id = desktop["trial"]
            delta = call("visual.compare", dict(trial=trial_id, frame=rows[-1]["frame"],
                         other=trial_id, otherFrame=shot["frame"], layer="final",
                         rect=[160, 80, 800, 540], tolerance=12))
            save(dest, f"delta-{name}", delta)
            shutil.copyfile(delta["preview"], dest / f"delta-{name}.png")
            require(delta["changed"] * 6 > delta["pixels"], f"Insufficient change at {name}")
            row["changedPixels"] = delta["changed"]
        rows.append(row)
    require(len({s["sha256"] for s in shots}) == len(VIEWS), "Repeated camera frame")
    return rows


@contextlib.contextmanager
def test_project(source, game):
    if not game:
        yield source
        return
    # Studio accepts graphics only for a project inside the client's Mods.
    # Its own play folders hold isolated profiles; the game never moves.
    check_mute(game.parent)
    mods = game.parent / "Mods"
    require(mods.resolve(strict=True) == mods and mods.is_dir(), "Use a local test Mods folder")
    with tempfile.TemporaryDirectory(prefix="MistwaterCheck-", dir=mods) as tmp:
        project = Path(tmp)
        shutil.copytree(source, project, dirs_exist_ok=True)
        yield project


def main():
    cli = argparse.ArgumentParser(description=__doc__)
    for arg in ("studio", "data", "output", "game"):
        cli.add_argument("--" + arg, type=Path, required=arg != "game")
    mode = cli.add_mutually_exclusive_group()
    mode.add_argument("--smoke", action="store_true", help="Test the project and package only")
    mode.add_argument("--views-only", action="store_true", help="Test only the muted camera tour")
    args = cli.parse_args()
    if args.views_only and not args.game:
        cli.error("--views-only requires --game")
    studio, data = (p.resolve(strict=True) for p in (args.studio, args.data))
    game = args.game.resolve(strict=True) if args.game else None
    folder = args.output.resolve()
    folder.mkdir(parents=True)
    # Pass None to prepare even with --game. Only Studio is staged in Play.
    exe, source = new_project(folder, studio, data, None, name=NAME, title=NAME, plugin_id=PLUGIN)
    run = "smoke" if args.smoke else "views-only" if args.views_only else "full"
    summary = dict(mode=run, game=str(game) if game else None, passed=0, verifiedReplay=[],
                   package=None, testedPackage=False, views=[], complete=False)
    save(folder, "summary", summary)
    with test_project(source, game) as project, connect(exe, data, project, game=game) as call:
        original = hashes(project)
        tx, digest, starts, levels = candidate(call, folder)
        print("Validated map", digest, flush=True)
        summary.update(mapDigest=digest, candidate=tx["candidate"])
        if run == "full":
            passed = playability(call, folder, tx, digest, starts, levels)
            summary.update(verifiedReplay=passed, passed=len(passed))
        require(hashes(project) == original, "A preview wrote to the original project")
        save(folder, "summary", summary)
        if args.views_only:
            # This private copy will be discarded without an apply or a build.
            (project / "Maps").mkdir()
            shutil.copyfile(folder / f"{NAME}.map", project / FILE)
        else:
            if game:
                check_mute(game.parent)
            archive = publish(call, folder, project, tx, digest, original, bool(game), name=NAME)
            require(hashlib.sha256((folder / f"{NAME}.oreopak").read_bytes()).hexdigest() == archive,
                    "Exported archive differs from the verified build")
            if game:
                shutil.copytree(project / "Maps", source / "Maps")
            summary.update(package=archive, testedPackage=bool(game))
            save(folder, "summary", summary)
            print("Verified local package", archive, flush=True)
        if game and not args.smoke:
            check_mute(game.parent)
            summary["views"] = camera_tour(call, folder, project, digest)
    summary["complete"] = True
    save(folder, "summary", summary)
    print(f"{run}: {summary['passed']} verified replays, {len(summary['views'])} views", flush=True)


if __name__ == "__main__":
    main()
