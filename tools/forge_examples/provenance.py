"""Check rule, receiver and draw evidence in a disposable, muted project.

python -m tools.forge_examples.provenance --studio EXE --data DIR --work NEW_DIR [--game EXE]
A supplied --game additionally exercises the actual GPU and compiled package.
"""
from __future__ import annotations

import argparse
import json
from pathlib import Path

from .assets import png
from .workflow import ROOT, connect, hashes, plan, prepare, require

SAMPLE = ROOT / "examples/forge/Provenance"
MAP = "project/beacon.map"
CLEAR = "project/clear.map"
BINDING = dict(file="beacon.dds", target=dict(kind="ui", plugin="test.beacon", widget="lamp"))
SKILL = dict(kind="skill", plugin="test.beacon", ability="Pulse")
SEED = 1592590337
COLOR = (255, 178, 32, 255)


def scene(offset=0):
    """Reuse the SDK's terrain, with a controlled sight line and override."""
    terrain = (ROOT / "examples/gameplay/Breakwater/Maps/breakwater.map").read_text(encoding="ascii")
    head = terrain.partition("[Structures]")[0].replace("Breakwater - Relay 01", "Beacon")
    field = terrain.partition("[IsoMapPack5]")
    require(field[1], "SDK terrain missing")
    return head + f"""[Structures]
0=Neutral,GAPOWR,256,{50+offset},{43+offset},0,None,0,0,1,0,0,None,None,None,0,0
1=Computer,NAHAND,256,65,62,0,None,0,0,1,0,0,None,None,None,0,0

[Units]
0=<human player>,APOC,256,48,46,192,Guard,None,0,-1,0,-1,1,1

[APOC]
Primary=120mm
ElitePrimary=120mm
Sight=16

[120mm]
Damage=79
Range=16
ROF=90
Projectile=InvisibleAll
Warhead=AP
IsLaser=yes
LaserInnerColor=165,228,255
LaserOuterColor=31,94,225
LaserOuterSpread=0,0,0
LaserDuration=24

""" + field[1] + field[2]


def check_mute(root):
    for name in ("VERA.INI", "RA2MD.ini"):
        lines = (root / name).read_text(encoding="ascii").splitlines()
        require(all(row in lines for row in ("SoundVolume=0", "VoiceVolume=0",
                                              "ScoreVolume=0", "MusicVolume=0",
                                              "InGameMusic=no")), f"check {name} before launch")


def build_fixture(root: Path, studio: Path, data: Path, game: Path | None = None):
    """Return (isolated Studio, project), including a registered but unused DDS."""
    root = root.resolve()
    root.mkdir(parents=True, exist_ok=False)
    exe, project = prepare(studio, data, root, SAMPLE, game)
    if game:
        check_mute(root)
    origin = project / "Assets/src/signal.png"
    origin.parent.mkdir(parents=True)
    origin.write_bytes(png(COLOR, 16))
    (project / "Maps").mkdir()
    (project / "Maps/beacon.map").write_text(scene(), encoding="ascii")
    clear = scene(offset=5).replace("Damage=79\n", "")
    (project / "Maps/clear.map").write_text(clear, encoding="ascii")
    with connect(exe, data, project) as call:
        base = call("project.index")["revision"]
        built = call("asset.build", dict(base=base))
        require(built["ok"], built)
        call("project.apply", plan(call, base, built["edits"]))
        require(call("asset.audit")["current"], "source and deployed bytes diverged")
    return exe, project


def save(path, value):
    path.write_text(json.dumps(value, ensure_ascii=False, indent=2) + "\n", encoding="utf8")
    return value


def first(rows, kind):
    require(any(e["kind"] == kind for e in rows), f"no {kind} observed")
    return next(e for e in rows if e["kind"] == kind)


def check_impact(rows, hit, damage):
    impact = first(rows, "detonation")
    attack = first(rows, "AttackedBy")
    require(impact["weapon"] == "120mm" and impact["projectile"] == attack["projectile"] > 0
            and impact["baseDamage"] == impact["weaponDamage"] == damage
            and impact["subject"] == attack["subject"] == hit["subject"]
            and impact["other"] == attack["other"] == hit["other"]
            and impact["cell"] == hit["cell"], [impact, attack, hit])


def simulation(call, folder, map_id, button):
    label = Path(map_id).stem + "-" + button
    is_pulse = button == "lamp"
    opening, stop = (10, 13) if is_pulse else (3, 35)
    setup = dict(map=map_id, seed=SEED)
    call("sim.open", setup)
    call("sim.step", dict(frames=opening))
    actor = call("sim.query", dict(type="APOC"))["entities"][0]
    target = call("sim.query", dict(type="TRUCKA"))["entities"][0]
    slot = call("provenance.rules", dict(entity=actor["id"], key="Primary"))
    require(slot["fields"]["Primary"]["effective"] == "120mm", slot)
    rules = save(folder / (label + "-rules.json"), call(
        "provenance.rules", dict(section=slot["fields"]["Primary"]["effective"])))
    damage = rules["fields"]["Damage"]
    alias = call("provenance.rules", dict(section="120MM", key="damage"))
    require(alias["fields"]["damage"] == damage, "alias lost the registered INI spelling")
    root = next(row["afterPass"] for row in damage["passes"] if row["layer"] == "rules")
    changed = map_id == MAP
    require(root == 90 and damage["effective"] == (79 if changed else root)
            and damage["lastChange"] == ("scenario" if changed else "rules")
            and damage["changedAfterPriorPass"] == changed and damage["matchesLastPass"], damage)
    call("provenance.rules", dict(entity=actor["id"], section="120mm"), reject=True)
    call("provenance.trace", dict(frame=opening + 1), reject=True)
    mark = dict(name="ready")
    call("sim.checkpoint", mark)
    order = dict(op="command", plugin="test.beacon", name=button)
    if is_pulse:
        order["actor"] = actor["id"]
    step = dict(frames=stop - opening, orders=[order])
    outcome = call("sim.step", step)
    trace = save(folder / (label + "-sim.json"), call("provenance.trace"))
    require(not trace["omitted"] and not trace["limited"] and not trace["evicted"], label)
    rows = trace["records"]
    submitted = first(rows, "order")
    require(submitted["order"] == order and submitted["receipt"] == outcome["firstReceipts"][0]
            and submitted["receipt"]["applied"], submitted)
    packet = 29 if is_pulse else damage["effective"]
    hit = first(rows, "damage")
    require(hit["writeObserved"] and hit["targetType"] == "TRUCKA"
            and hit["healthBefore"] == target["health"] == 200
            and hit["entryPacket"] == packet and hit["warhead"] == "AP"
            and hit["versesForArmor"] == 0.75 and hit["applied"] == packet * 3 // 4
            and hit["healthAfter"] == 200 - hit["applied"]
            and hit["clock"]["frame"] == hit["receiverTick"] + 1, hit)
    if is_pulse:
        require(any(e["kind"] == "view" and e["changes"].get("test.beacon:pulses") == [0, 1]
                    for e in rows), rows)
    else:
        check_impact(rows, hit, packet)
    by_cell = call("provenance.trace", dict(kind="damage", frame=hit["clock"]["frame"],
                                             entity=target["id"], cell=target["cell"]))
    require(by_cell["records"] == [hit], by_cell)
    require(not call("provenance.trace", dict(cell=[12, 55], kind="damage"))["records"],
            "unrelated cell was returned")
    require(call("provenance.trace", dict(limit=1))["limited"], "page cap ignored")
    call("sim.restore", mark)
    require(not call("provenance.trace", dict(kind="damage"))["records"], "future hit survived restore")
    replayed = call("sim.step", step)
    require(replayed["hash"] == outcome["hash"] and replayed["eventHash"] == outcome["eventHash"]
            and call("provenance.trace")["records"] == rows, "observations changed after replay")
    call("sim.close")
    call("sim.open", dict(setup, trace=False))
    call("sim.step", dict(frames=opening))
    call("provenance.trace", reject=True)
    call("provenance.rules", dict(section="120mm"), reject=True)
    quiet = call("sim.step", step)
    require(quiet["hash"] == outcome["hash"], "observer changed simulation state")
    call("sim.close")
    return dict(hit=hit, rulesHash=rules["iniHash"], mapDigest=rules["scenario"]["sha256"],
                stateHash=outcome["hash"], observerOffHash=quiet["hash"])


def scripted_trial(call, root):
    check_mute(root)
    case = dict(version=1, title="Signal", plugin="test.beacon", map=MAP, seed=SEED, frames=18,
                visual=True, captures=[12], actors={"pilot": dict(owner="human", type="APOC"),
                                                   "truck": dict(owner="enemy", type="TRUCKA")},
                actions=[dict(frame=10, actor="pilot", op="cast", name="Pulse")],
                assertions=[dict(frame=12, actor="truck", metric="lostHealth", op="eq", value=21)])
    report = call("trial.run", dict(scenario=case))
    require(report["ok"], report.get("assertions"))
    args = dict(trial=report["trial"], frame=12)
    evidence = call("provenance.frame", args)
    require(evidence["clock"]["basis"] == "scenario-probe", evidence["clock"])
    image = call("provenance.assets", dict(BINDING, **args))["binding"]
    require(image["drawn"] and image["packageDrawn"] is None, image)
    return save(root / "Evidence/source-frame.json", evidence)


def capture(call, root, package, key, map_id, label, sim, at=None):
    check_mute(root)
    send = dict(frame=10, op="key", widget="lamp", key="C", command="lamp", arg=0)
    if key == "lamp":
        # This is the actual HUD. An ability command needs a selected owner.
        frame = 13
        inputs = [dict(frame=5, op="click", point=[516, 325]), send]
    else:
        frame = 30
        inputs = [dict(send, frame=3, key="L", command="laser", widget="laser")]
    player = dict(plugin="test.beacon", size=[1280, 720], inputs=inputs)
    proof = call("provenance.capture", dict(package=package, map=map_id, seed=SEED,
                                           player=player, frame=frame))
    args = dict(trial=proof["trial"], frame=frame)
    view = call("provenance.frame", args)
    require(view["package"] == package and view["compiled"]
            and view["receipt"]["mapDigest"] == sim["mapDigest"] == proof["mapDigest"]
            and view["clock"]["rulesHash"] == sim["rulesHash"]
            and view["clock"]["stateHash"] == proof["stateHash"]
            and view["clock"]["basis"] == "simulation-tick"
            and view["clock"]["capture"] == frame == view["clock"]["simulationTick"]
            and isinstance(view["clock"]["externalProgress"], int)
            and view["clock"]["visit"] > 0, view["clock"])
    runtime = view["runtime"]
    require(not runtime["evicted"] and not runtime["omitted"] and runtime["inputs"][-1]["passed"]
            and runtime["inputs"][-1]["sent"][0]["command"] == key, runtime["inputs"])
    rows = runtime["records"]
    hit = first(rows, "damage")
    require(all(hit[k] == sim["hit"][k] for k in ("entryPacket", "warhead", "armor", "kernel",
                                                 "healthBefore", "targetType", "cell"))
            and first(rows, "health")["healthAfter"] == sim["hit"]["healthAfter"], hit)
    if key == "laser":
        check_impact(rows, hit, hit["entryPacket"])
    else:
        require(runtime["published"]["test.beacon:pulses"] == 1, runtime)
    sample = view["lines"]
    require(not sample["omittedStores"] and sample["paths"], sample)
    if at is None:
        example = "buildingBlocked" if key == "lamp" else "buildingForegroundChanged"
        row = sample["examples"][example]
        require(row["owner"]["type"] == "GAPOWR", row)
        at = row["point"]
    view = save(root / "Evidence" / (label + "-frame.json"),
                call("provenance.frame", dict(args, point=at)))
    pixel = view["pixel"]["beamPath"]
    if key == "laser":
        require(pixel["laser"] and pixel["foreground"] and pixel["batchColorDelta"] > 0, pixel)
    elif map_id == MAP:
        require(pixel["bolt"] and pixel["zRejected"] and not pixel["batchColorDelta"], pixel)
    else:
        require(pixel["bolt"] and pixel["zPassed"] and not pixel["zRejected"]
                and pixel["batchColorDelta"] > 0, pixel)
    layer = call("visual.inspect", dict(args, layer="beamPath", point=at))
    require(layer["pixel"]["beamPath"] == pixel, "inspection disagrees with raw layer")
    src = save(root / "Evidence" / (label + "-binding.json"),
               call("provenance.assets", dict(BINDING, package=package, **args)))
    binding = src["binding"]
    bound = label != "unbound"
    require(binding["drawn"] == binding["packageDrawn"] == binding["packageMatched"] == bound, binding)
    if bound:
        require(binding["submission"]["sha256"] == src["files"][0]["packageSha256"], binding)
    return dict(args, stateHash=proof["stateHash"], clock=view["clock"], point=at, beamPath=pixel,
                screenshot=view["screenshot"], package=package, binding=binding["status"],
                submitted=binding["packageDrawn"], health=first(rows, "health")["healthAfter"])


def compare_icon(call, before, after):
    """An uploaded image may still be covered. Test the final color in this fixture."""
    def read(row, at=None):
        args = dict(trial=row["trial"], frame=row["frame"])
        if at is not None:
            args["point"] = at
        return call("provenance.frame", args)

    stamp = next(item for item in read(after)["hud"]["images"]
                 if item["widget"] == "lamp" and item["plugin"] == "test.beacon")
    x, y, width, height = stamp["rect"]
    at = [x + width // 2, y + height // 2]
    old, new = (read(item, at)["pixel"] for item in (before, after))
    require(old["lit"] == new["lit"] and old["final"] != new["final"]
            and max(abs(a - b) for a, b in zip(new["final"], COLOR, strict=True)) <= 2
            and any(item["id"] == "lamp" and item["plugin"] == "test.beacon"
                    for item in new["widgets"]), [old, new])
    return dict(point=at, before=old["final"], after=new["final"], expected=COLOR)


def endpoint(call, root, package):
    """Keep the target in the tactical viewport while the impact sprite is alive."""
    check_mute(root)
    player = dict(plugin="test.beacon", size=[1920, 1080],
                  inputs=[dict(frame=3, op="key", widget="laser", key="L", command="laser", arg=0)])
    proof = call("provenance.capture", dict(package=package, map=MAP, frame=27,
                                           seed=SEED, player=player))
    args = dict(trial=proof["trial"], frame=27)
    view = call("provenance.frame", args)
    lines = view["lines"]
    path = first(lines["paths"], "laser")
    impact = first(view["runtime"]["records"], "detonation")
    require(path["target"] == impact["impact"] and path["start"][0] < path["end"][0]
            and lines["examples"]["buildingForegroundChanged"]["delta"] > 0
            and not lines["omittedStores"] and not lines["pathsLimited"], lines)
    # The beam raster ends just before its endpoint. Sample one logical
    # pixel back toward the source, then convert to presented coordinates.
    origin = view["geometry"]["origin"]
    x, y = path["end"]
    point = [origin[0] + round(x - view["geometry"]["zoom"]), origin[1] + round(y)]
    sample = save(root / "Evidence" / "endpoint-frame.json",
                  call("provenance.frame", dict(args, point=point)))
    at = sample["pixel"]
    beam = at["beamPath"]
    require(at["objects"]["kind"] == "animation" and at["bodies"]["type"] == "TRUCKA"
            and beam["laser"] and beam["impactMasked"] and beam["maxImpactCoverage"] == 255
            and not beam["zRejected"] and not beam["batchColorDelta"], at)
    return dict(args, point=point, world=path["target"], beamPath=beam,
                animation=at["objects"]["type"], foreground=lines["foreground"],
                masked=lines["impactMasked"], screenshot=sample["screenshot"])


def lighting(root, exe, data, project, package):
    """Render the same explosion with controlled exposure and shader inputs."""
    from hashlib import sha256
    import os
    from unittest.mock import patch

    shader = root / "RenderFilters/LiveBuildingLight.wgsl"
    header, body = shader.read_text(encoding="utf-8-sig").split("\n", 1)
    spec = json.loads(header.split("@oreo ")[1])
    evidence = root / "Evidence"
    player = dict(plugin="test.beacon", size=[1280, 720],
                  inputs=[dict(frame=5, op="key", widget="flash", key="F", command="flash", arg=0)])
    frames = {}
    for title, hour, blast in (("midday", 12, 1), ("night", 0, 1), ("no-blast", 0, 0)):
        # Change only instance-local parameter defaults. Check what the
        # runtime actually bound and read the presented GPU result.
        expected = dict(hour=hour, cycle=0, blast=blast)
        for param in spec["parameters"]:
            if param["id"] in expected:
                param["default"] = expected[param["id"]]
        copy = evidence / (title + ".wgsl")
        copy.write_text("// @oreo " + json.dumps(spec, ensure_ascii=False, separators=(",", ":"))
                        + "\n" + body, encoding="utf8", newline="\n")
        check_mute(root)
        with patch.dict(os.environ, {"VERA20K_RESHADE_WGSL": str(copy)}):
            with connect(exe, data, project, game=root / "Oreo.exe") as call:
                shot = call("provenance.capture", dict(package=package, map=MAP, frame=11,
                                                      seed=SEED, player=player))
                view = call("provenance.frame", dict(trial=shot["trial"], frame=11, point=[815, 269]))
        save(evidence / (title + "-frame.json"), view)
        sources = view["lightSources"]
        active, grid = sources["filter"], sources["liveGrid"]
        require(active["customPipeline"] and active["liveLighting"]
                and all(active["parameters"].get(k) == v for k, v in expected.items()), active)
        require(grid["uploaded"] and grid["tick"] == view["clock"]["binaryFrame"]
                and any(v["type"] == "TWLT070" and v["matchingEntries"] and v["power"] > 0
                        for v in grid["explosions"]), grid)
        pixel = view["pixel"]
        require(pixel["bodies"]["type"] == "GAPOWR" and pixel["receiver"]["heightBand"] > 0, pixel)
        frames[title] = dict(trial=shot["trial"], stateHash=shot["stateHash"], point=pixel["at"],
                             shaderCopySha256=sha256(copy.read_bytes()).hexdigest(),
                             base=pixel["base"], lit=pixel["lit"], screenshot=shot["screenshot"])
    require(len({x["stateHash"] for x in frames.values()}) == 1, "filter changed simulation")
    require(len({tuple(x["base"]) for x in frames.values()}) == 1, "base scene varied")
    require(sum(frames["midday"]["lit"][:3]) > sum(frames["night"]["lit"][:3])
            > sum(frames["no-blast"]["lit"][:3]), frames)
    return frames


def model_readback(root, exe, data, project):
    """Resolve the model chosen by the game, then shadow its data in a sibling project."""
    import shutil
    from .assets import hva, voxel

    evidence = root / "Evidence"
    original = json.loads((evidence / "bound-frame.json").read_text(encoding="utf8"))
    actor = next(row for row in original["owners"] if row.get("type") == "APOC")
    material = actor["material"]
    require(material["catalog"] == "vxl" and actor["voxelPage"], actor)
    files = [(material["resolvedAtProbe"], voxel(), "body"),
             (material["animation"], hva(), "animation")]
    sibling = project.with_name("ModelProbe")
    shutil.copytree(project, sibling)
    manifest = sibling / "Assets/recipes.json"
    book = json.loads(manifest.read_text(encoding="utf8"))
    for source, binary, _ in files:
        name = source["file"].lower()
        require(Path(name).name == name and name.endswith((".vxl", ".hva"))
                and source["sha256"] and not source["modSupplies"], source)
        (manifest.parent / "src" / name).write_bytes(binary)
        book["recipes"].append(dict(id=name[-3:], source="src/" + name,
                                    output=name, plugin="test.beacon"))
    save(manifest, book)
    check_mute(root)
    with connect(exe, data, sibling, game=root / "Oreo.exe") as call:
        base = call("project.index")["revision"]
        built = call("asset.build", dict(base=base))
        require(built["ok"], built["diagnostics"])
        tx = call("project.apply", plan(call, base, built["edits"]))["transaction"]
        pkg = call("pack.build", dict(base=tx["revision"]))["id"]
        proof = call("provenance.capture", dict(package=pkg, map=MAP, frame=10, seed=SEED))
        args = dict(trial=proof["trial"], frame=10)
        save(evidence / "material-frame.json", call("provenance.frame", args))
        result = dict(args, package=pkg, files=[])
        for source, _, slot in files:
            name = source["file"].lower()
            row = save(evidence / (name + ".json"), call(
                "provenance.assets", dict(file=source["file"], package=pkg, **args)))["files"][0]
            require(row["file"] == row["packageFile"] == name
                    and row["status"] == "runtime-catalog" and row["packageSameBytes"]
                    and row["packageSha256"] != source["sha256"], row)
            observed = next(r for r in row["modelEvidence"]
                            if r["type"] == "APOC" and r["slot"] == slot)
            require(observed["catalog"] == "vxl" and observed["pageSubmitted"]
                    and observed["lookupMatches"] and observed["lookup"]["modSupplies"]
                    and observed["ownerPixels"] > 0, observed)
            result["files"].append(dict(previous=source, observed=observed))
        return result


def unit_bindings(studio, data, folder):
    """Asset and package checks only. The minimal INIs are not a game."""
    from struct import pack
    from .assets import hva, model, voxel

    exe, project = build_fixture(folder, studio, data)
    (project / "rulesmd.ini").write_text(
        "[VehicleTypes]\n0=HTNK\n[HTNK]\nStrength=400\nPrimary=120mm\nImage=orig\n",
        encoding="ascii")
    (project / "artmd.ini").write_text("[orig]\nVoxel=yes\n[dot]\nSequence=Rifle\n", encoding="ascii")
    assets = project / "Assets"
    manifest = assets / "recipes.json"
    book = json.loads(manifest.read_text(encoding="utf8"))
    sprite = pack("<8H12xI4B", 0, 2, 2, 1, 0, 0, 2, 2, 32, 0, 16, 31, 90)
    fixtures = {"ship.vxl": voxel(), "ship.hva": hva(), "rig.glb": model(), "dot.shp": sprite,
                "color.pal": bytes(i % 64 for i in range(768))}
    for name, body in fixtures.items():
        (assets / "src" / name).write_bytes(body)
        recipe = dict(id=name.split(".")[1], output=name, source="src/" + name, plugin="test.beacon")
        if name == "dot.shp":
            recipe["meta"] = dict(palette="pal")
        book["recipes"].append(recipe)
    save(manifest, book)
    receipts = {}
    with connect(exe, data, project) as call:
        base = call("project.index")["revision"]
        built = call("asset.build", dict(base=base))
        require(built["ok"], built["diagnostics"])
        base = call("project.apply", plan(call, base, built["edits"]))["transaction"]["revision"]
        original = hashes(project)
        target = dict(kind="unit", section="HTNK")
        for name in ("rig.glb", "ship.vxl", "dot.shp"):
            request = dict(file=name, target=target)
            if name.endswith(".glb"):
                call("provenance.bind", dict(request, base=base), reject=True)
                request["target"] = dict(target, modelSize=256)
            require(call("provenance.assets", request)["binding"]["status"] == "mismatch", name)
            proposed = call("provenance.bind", dict(request, base=base))
            tx = call("project.apply", edit(proposed))["transaction"]
            pkg = call("pack.build", dict(base=tx["revision"]))["id"]
            bound = call("provenance.assets", dict(request, package=pkg))
            require(bound["binding"]["matched"] and bound["binding"]["packageMatched"]
                    and bound["binding"]["drawn"] is None, bound["binding"])
            receipts[name] = dict(package=pkg, edits=proposed["edits"], binding=bound["binding"])
            if name == "ship.vxl":
                require(bound["binding"]["companion"]["valid"], bound["binding"])
                paired = call("provenance.assets", dict(file="ship.hva", package=pkg))["files"][0]
                require(paired["status"] == "bound" and paired["packageSameBytes"]
                        and any(r["kind"] == "unit-pose" and r["target"] == "rulesmd.ini/HTNK"
                                for r in paired["references"]), paired)
                pose = project / "ship.hva"
                try:
                    pose.write_bytes(hva(b"other"))
                    changed = call("provenance.assets", dict(request, package=pkg))["binding"]
                    require(changed["status"] == "invalid-companion" and not changed["matched"]
                            and not changed["packageMatched"] and not changed["companion"]["valid"],
                            changed)
                finally:
                    pose.write_bytes(fixtures["ship.hva"])
            call("project.undo", dict(base=tx["revision"], undo=tx["undo"]))
            require(hashes(project) == original, f"unit undo failed for {name}")
        # The HVA is valid on its own but belongs to a different body.
        pose = project / "ship.hva"
        try:
            pose.write_bytes(hva(b"other"))
            current = call("project.index")["revision"]
            mismatch = call("provenance.bind", dict(base=current, target=target,
                                                    file="ship.vxl"), reject=True)
            require("HVA" in mismatch["message"], mismatch)
        finally:
            pose.write_bytes(fixtures["ship.hva"])
        require(hashes(project) == original, "test modified the fixture")
    return save(folder / "unit-receipts.json", receipts)


def edit(plan_result):
    return {k: plan_result[k] for k in ("base", "candidate", "edits")}


def renamed_skill(call, project, base, package, shot):
    """Probe a new ability ID against the old package, keeping the same lamp and DDS."""
    game = json.loads((project / "Plugins/Beacon/game.json").read_text(encoding="utf8"))
    candidate = plan(call, base, [
        dict(op="set", target="test.beacon/abilities", expected=game["abilities"],
             value={"NewPulse": game["abilities"]["Pulse"]}),
        dict(op="set", target="test.beacon/archetypes/Relay", path="/abilities",
             expected=["Pulse"], value=["NewPulse"]),
    ])
    args = dict(file=BINDING["file"], target=SKILL, package=package)
    if shot:
        args.update(trial=shot["trial"], frame=shot["frame"])
        current = call("provenance.assets", args)["binding"]
        require(current["packageDrawn"] is True and current["skill"]["frameCommand"] == "identical",
                current)
    args["target"] = dict(SKILL, ability="NewPulse")
    stale = call("project.probe", dict(candidate, method="provenance.assets", params=args))["result"]
    binding = stale["binding"]
    require(stale["files"][0]["packageSameBytes"] and binding["matched"]
            and binding["skill"]["packageGameplay"] == "different"
            and binding["packageActual"] is None and binding["packageMatched"] is None
            and binding["packageDrawn"] is None and (not shot or binding["drawn"]), stale)
    return stale


def exercise(root, studio, data, game):
    exe, project = build_fixture(root, studio, data, game)
    folder = root / "Evidence"
    folder.mkdir()
    original = hashes(project)
    summary = dict(rendered=bool(game), checks={}, captures={})
    shots = summary["captures"]
    with connect(exe, data, project, game=(root / "Oreo.exe") if game else None) as call:
        base = call("project.index")["revision"]
        pkg = call("pack.build", dict(base=base))["id"]
        initial = save(folder / "orphan.json", call("provenance.assets", dict(BINDING, package=pkg)))
        row = initial["files"][0]
        require(row["registered"] and row["packed"] and row["referenceCount"] == 0
                and row["status"] == "unbound" and row["packageSameBytes"]
                and row["recipe"]["sourceSha256"] == original["Assets/src/signal.png"]
                and initial["binding"]["drawn"] is None
                and initial["binding"]["packageMatched"] is False, initial)
        call("provenance.bind", dict(BINDING, base="0" * 64), reject=True)
        call("provenance.bind", dict(base=base, file="../beacon.dds",
                                     target=BINDING["target"]), reject=True)
        call("provenance.assets", dict(BINDING, trial="../fake", frame=12), reject=True)
        check = summary["checks"]
        check["blocked"] = simulation(call, folder, MAP, "lamp")
        check["override"] = simulation(call, folder, MAP, "laser")
        if game:
            shots["fault"] = capture(call, root, pkg, "lamp", MAP, "unbound", check["blocked"])
        proposal = save(folder / "binding-plan.json", call("provenance.bind", dict(BINDING, base=base)))
        request = edit(proposal)
        alias = dict(BINDING, file="BEACON.DDS")
        case_plan = call("provenance.bind", dict(alias, base=base))
        require(edit(case_plan) == request and case_plan["binding"]["file"] == BINDING["file"],
                "file case alias changed the authored path")
        alternative = call("provenance.bind", dict(base=base, file=BINDING["file"], target=SKILL))
        require(edit(alternative) == request, "ability resolved a different button")
        probe = call("project.probe", dict(request, method="provenance.assets",
                                           params=dict(BINDING, package=pkg)))["result"]
        require(probe["binding"]["matched"] and not probe["binding"]["packageMatched"]
                and hashes(project) == original, "candidate leaked into the project or the old package")
        tx = call("project.apply", request)["transaction"]
        require(tx["files"] == ["Plugins/Beacon/ui.json"], tx)
        call("provenance.bind", dict(BINDING, base=tx["revision"]), reject=True)
        new = call("pack.build", dict(base=tx["revision"]))["id"]
        require(new != pkg, "unchanged package after binding")
        fixed = save(folder / "fixed.json", call(
            "provenance.assets", dict(id="beacon", target=SKILL, package=new)))
        require(fixed["binding"]["matched"] and fixed["binding"]["packageMatched"]
                and fixed["files"][0]["referenceCount"] == 1, fixed)
        by_alias = call("provenance.assets", dict(alias, package=new))
        require(by_alias["binding"]["packageMatched"] and by_alias["requestedFile"] == alias["file"]
                and by_alias["binding"]["packageFile"] == by_alias["files"][0]["file"]
                == BINDING["file"], by_alias)
        check["clear"] = simulation(call, folder, CLEAR, "lamp")
        check["default"] = simulation(call, folder, CLEAR, "laser")
        if game:
            source = scripted_trial(call, root)
            shots["source"] = dict(trial=source["trial"], clock=source["clock"])
            shots["bound"] = capture(call, root, new, "lamp", MAP, "bound", check["blocked"])
            require(shots["fault"]["stateHash"] == shots["bound"]["stateHash"],
                    "HUD-only change affected the simulation")
            require(shots["bound"]["clock"]["rulesHash"] == source["clock"]["rulesHash"],
                    "authored trial and package rule projections differ")
            summary["icon"] = compare_icon(call, shots["fault"], shots["bound"])
            shots["clear"] = capture(call, root, new, "lamp", CLEAR, "moved", check["clear"],
                                     at=shots["bound"]["point"])
            shots["laser"] = capture(call, root, new, "laser", MAP, "beam", check["override"])
            shots["default"] = capture(call, root, new, "laser", CLEAR, "base", check["default"],
                                       at=shots["laser"]["point"])
            shots["endpoint"] = endpoint(call, root, new)
            call("provenance.assets", dict(BINDING, trial=shots["bound"]["trial"],
                                           frame=13, package=pkg), reject=True)
        save(folder / "renamed-skill.json",
             renamed_skill(call, project, tx["revision"], new, shots.get("bound")))
        undo = call("project.undo", dict(base=tx["revision"], undo=tx["undo"]))
        require(hashes(project) == original and call("project.index")["revision"] == base, undo)
        summary.update(originalPackage=pkg, fixedPackage=new, rolledBack=True)
    if game:
        summary["lighting"] = lighting(root, exe, data, project, new)
        summary["body"] = model_readback(root, exe, data, project)
        require(hashes(project) == original, "model probe changed the original project")
    summary["units"] = unit_bindings(studio, data, root / "UnitBindings")
    return save(folder / "result.json", summary)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--studio", required=True, type=Path)
    parser.add_argument("--data", required=True, type=Path)
    parser.add_argument("--work", required=True, type=Path)
    parser.add_argument("--game", type=Path)
    args = parser.parse_args()
    root = args.work.resolve()
    result = exercise(root, args.studio.resolve(), args.data.resolve(),
                      args.game.resolve() if args.game else None)
    print(json.dumps(dict(ok=True, evidence=str(root / "Evidence/result.json"),
                          rendered=result["rendered"], rolledBack=result["rolledBack"])))


if __name__ == "__main__":
    main()
