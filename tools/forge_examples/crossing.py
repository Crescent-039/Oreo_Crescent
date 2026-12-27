"""Prove Crossing in private runtimes. No listening socket, network or existing save.

Run python -B -m tools.forge_examples.crossing --studio PATH --game PATH
--data PATH --artifacts NEW_DIRECTORY. Add --logic-only to omit the game window,
package and campaign. The normal invocation also runs the compiled game.
"""
from __future__ import annotations

import argparse
import base64
import configparser
import hashlib
import json
import math
from pathlib import Path
import shutil
import zipfile

from .workflow import ROOT, connect, hashes, prepare, require


PLUGIN = "pass.convoy"
MAP = "project/pass.map"
SEED = 906


def read(path):
    return json.loads(path.read_text(encoding="utf-8-sig"))


def save(path, value):
    path.write_text(json.dumps(value, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")


def digest(raw):
    return hashlib.sha256(raw).hexdigest()


def check_mute(home):
    for name in ("VERA.INI", "RA2MD.ini"):
        ini = configparser.ConfigParser()
        ini.read(home / name, encoding="ascii")
        for key in ("SoundVolume", "VoiceVolume", "ScoreVolume", "MusicVolume"):
            require(ini.getfloat("Audio", key) == 0, f"{name} / {key} must be muted")
        require(not ini.getboolean("Audio", "InGameMusic"), f"Music must be disabled in {name}")


def rebuild(call, project, evidence):
    recipes = ROOT / "examples/forge/Crossing"
    spec = read(recipes / "pass.json")
    grove = read(recipes / "grove.json")
    raw = call("map.generate", dict(spec=spec))
    routes = raw["report"]["paths"]
    require(raw["report"]["ok"] and len(routes) == 4, "Missing a section of road")
    require(routes[0]["bridgeCells"] == 13 and all(not p["bridgeCells"] for p in routes[1:]),
            "The mountain road must be independent of the bridge")
    decorated = call("map.decorate", dict(spec=spec, name="Pass", includeBase64=True, **grove))
    report = decorated["report"]
    require(decorated["ok"] and not decorated["saved"] and not report["changes"]["outsideRegion"],
            "Decoration affected the wrong cells")
    require(decorated["sourceSha256"] == digest(base64.b64decode(raw["base64"], validate=True))
            and report["decoration"]["placed"] == grove["count"], "Different source map or tree count")
    data = base64.b64decode(decorated["base64"], validate=True)
    require(digest(data) == decorated["sha256"] and data == (project / "Maps/pass.map").read_bytes(),
            "The playable map differs from the checked recipes")
    (evidence / "overview.png").write_bytes(base64.b64decode(report["preview"]["pngBase64"]))
    save(evidence / "terrain.json", dict(map=digest(data), routes=routes, revision=report))
    return digest(data)


def observe(call, controls, evidence, name):
    """Issue ordinary player messages. Record every simulation frame, compressing unchanged cells."""
    sim = call("sim.open", dict(map=MAP, seed=SEED))
    samples = []
    last_pose = None
    ids = []
    patrol = None
    watch_posts = {}
    evidence_rows = {}
    before_contact = []
    while not sim["ended"] and sim["frame"] < 1900:
        key = controls.get(sim["frame"])
        orders = [dict(op="command", plugin=PLUGIN, name=key)] if key else []
        sim = call("sim.step", dict(frames=1, orders=orders))
        require(not sim.get("error") and (sim["advanced"] or sim["ended"]), f"{name}: simulation failed")
        if key:
            require(len(sim["firstReceipts"]) == 1 and sim["firstReceipts"][0]["applied"],
                    f"{name}: {key} message not received")
        state = call("sim.query")
        frame = sim["frame"]
        v = {k.split(":", 1)[1]: val for k, val in state["view"].items()
             if k.startswith(PLUGIN + ":")}
        entities = {e["id"]: e for e in state["entities"]}
        if not ids:
            ids = [v[f"id{i}"] for i in range(1, 4)]
            require(len(set(ids)) == 3 and all(entities[i]["type"] == "TRUCKB" for i in ids),
                    "Cargo identities not bound to three in-world trucks")
            patrol, = [i for i, e in entities.items() if e["type"] == "TRUCKA"]
            require(entities[patrol]["cell"] == [65, 66], "Patrol is not on the collapsing deck")
            watch_posts = {i: e["cell"] for i, e in entities.items() if e["type"] in ("NAHAND", "NAPOWR")}
        require([v[f"id{i}"] for i in range(1, 4)] == ids, "Manifest changed during evacuation")
        coords = [entities[i]["cell"] if i in entities and entities[i]["alive"] else None for i in ids]
        status = [v[k] for k in ("bridge", "range", "lampOn", "detected", "arrived", "lost")]
        hp = [entities[i]["health"] if i in entities else 0 for i in ids]
        pose = (coords, hp, status)
        if pose != last_pose:
            samples.append(dict(frame=frame, cells=coords, hp=hp, state=status))
            last_pose = pose
        if not v["detected"]:
            before_contact.append(coords)
        # An object's location and the published cargo count are independent observations.
        for index, truck in enumerate(ids):
            if truck not in evidence_rows and v[f"arrived{index+1}"]:
                require(coords[index] and hp[index] > 0, "Credited a destroyed or absent truck")
                x, y = coords[index]
                require(80 <= x <= 88 and 65 <= y <= 67, f"{name}: credited outside delivery area")
                evidence_rows[truck] = dict(id=truck, manifest=index+1, frame=frame, at=[x, y])
        require(v["arrived"] == len(evidence_rows), "Credit was applied twice")
        if v["bridge"] == 2:
            require(patrol not in entities or entities[patrol]["health"] <= 0,
                    "Patrol survived the destroyed section")
    events = call("sim.events", dict(limit=800))
    require(sim["ended"] and not any(events.get(k) for k in ("limited", "evicted", "omitted", "dropped")),
            f"{name}: incomplete simulation or event record")
    records = [(e["frame"], e["record"].split()[2], e["subject"])
               for e in events["events"] if e.get("kind") == "sdk" and PLUGIN in e["record"]]
    arrivals = [(f, i) for f, label, i in records if label == "arrived"]
    losses = [(f, i) for f, label, i in records if label == "lost"]
    permanent = [i for _, i in arrivals + losses]
    require(len(set(permanent)) == len(permanent) and set(permanent).issubset(ids),
            f"{name}: stale, duplicate or non-manifest unit credited")
    require(arrivals == [(evidence_rows[i]["frame"], i) for _, i in arrivals]
            and len(arrivals) == v["arrived"] and len(losses) == v["lost"],
            f"{name}: award or loss not on the observed frame")
    outcomes = [label for _, label, _ in records if label in ("win", "loss")]
    require(outcomes == ["win" if len(arrivals) >= v["required"] else "loss"],
            f"{name}: wrong threshold or repeated settlement")
    require(sum(label == "bridgeBroken" for _, label, _ in records) == 1,
            f"{name}: missing collapse")
    if v["route"] == 1:
        require(v["bridge"] == 1 and any(label == "repaired" for _, label, _ in records),
                "Lifted blockade without repairing the bridge")
    if v["route"] == 2:
        require(v["bridge"] == 2 and not any(label == "repaired" for _, label, _ in records),
                "Mountain route reopened the bridge")
    for _, truck in arrivals:
        column = ids.index(truck)
        path = [s["cells"][column] for s in samples if s["cells"][column]]
        crossed = any(x == 65 and 65 <= y <= 67 for x, y in path)
        climbed = any(x == 65 and 46 <= y <= 50 for x, y in path)
        require((crossed, climbed) == (v["route"] == 1, v["route"] == 2),
                f"{name}: truck {truck} bypassed the assigned crossing")
        require(all(max(abs(x-a), abs(y-b)) <= 1 for (x, y), (a, b) in zip(path, path[1:])),
                f"{name}: discontinuous motion")
    contact = None
    if v["detected"]:
        frame, guard = next((f, i) for f, k, i in records if k == "post")
        unit = v["contactTarget"]
        row = next(s for s in samples if s["frame"] == frame)
        x, y = row["cells"][ids.index(unit)]
        gx, gy = watch_posts[guard]
        observed = math.isqrt(((gx-x)**2+(gy-y)**2)*256**2)
        reason = {1: "dusk", 2: "headlights", 3: "nearby"}[v["contactReason"]]
        require(v["contactDistance"] == observed and (frame, reason, unit) in records and
                observed <= row["state"][1]*256, f"{name}: sight report disagrees with geometry")
        require(any(f == frame and k == "interceptor" for f, k, _ in records),
                "Enemy never mobilized")
        contact = dict(frame=frame, tick=v["contactFrame"], post=guard, target=unit,
                       distanceLeptons=observed, radiusCells=row["state"][1], reason=reason)
    summary = dict(seed=SEED, result=outcomes[0], required=v["required"], manifest=ids,
                   arrivals=list(evidence_rows.values()), losses=losses, contact=contact,
                   endFrame=sim["frame"], finalHash=sim["hash"], map=sim["mapDigest"])
    save(evidence / f"{name}.json", dict(summary=summary, controls=controls, events=events,
         stateColumns=["bridge", "range", "lampOn", "detected", "arrived", "lost"], changes=samples))
    print(name, summary["result"], len(arrivals), "delivered", flush=True)
    return summary, before_contact


def check_waiting_positions(call, evidence):
    """Watch three real units until the player acts. Never trust a lone lead vehicle."""
    sim = call("sim.open", dict(map=MAP, seed=SEED))
    ids, previous, changes = [], None, []
    expected = [[56, 66], [53, 66], [50, 66]]
    for frame in range(1, 205):
        sim = call("sim.step", dict(frames=1, orders=[]))
        require(sim["frame"] == frame and not sim.get("error"), "waiting clock drifted")
        snapshot = call("sim.query")
        v = snapshot["view"]
        current = [v[f"{PLUGIN}:id{i}"] for i in range(1, 4)]
        if not ids:
            ids = current
        by_id = {e["id"]: e for e in snapshot["entities"]}
        require(ids == current and len(set(ids)) == 3 and all(
            i in by_id and by_id[i]["type"] == "TRUCKB" and by_id[i]["health"] > 0 for i in ids
        ), "waiting convoy changed identity")
        cells = [by_id[i]["cell"] for i in ids]
        if previous != cells:
            if previous is not None:
                require(all(abs(x - a) <= 1 and abs(y - b) <= 1
                            for (x, y), (a, b) in zip(cells, previous)), "convoy teleported")
            changes.append(dict(frame=frame, positions=cells))
            previous = cells
        if frame >= 100:
            require(cells == expected and v[PLUGIN + ":bridge"] == 2 and
                    v[PLUGIN + ":arrived"] == v[PLUGIN + ":lost"] == 0,
                    f"Convoy did not hold on the near bank at {frame}: {cells}")
    save(evidence / "waiting.json", dict(ids=ids, changes=changes, heldThrough=sim["frame"]))


def logic(studio, data, project, evidence):
    base = hashes(project)
    results = {}
    with connect(studio, data, project) as call:
        call("project.check")
        map_id = rebuild(call, project, evidence)
        suite = call("test.suite")
        save(evidence / "scenarios.json", suite)
        require(suite["ok"] and {"bridge.json", "manifest.json"} <= set(suite["scenarios"]),
                "Initial positions, collapse or losses failed")
        check_waiting_positions(call, evidence)
        lit, frames = observe(call, {100: "repair"}, evidence, "repair")
        dark, later = observe(call, {100: "repair", 200: "lamp"}, evidence, "dim")
        require(frames == later[:len(frames)], "Vehicles already diverged before first detection")
        bright, dim = lit["contact"], dark["contact"]
        require(bright["post"] == dim["post"] and bright["target"] == dim["target"]
                and bright["reason"] == "headlights" and dim["reason"] == "nearby"
                and bright["frame"] < dim["frame"] and
                bright["distanceLeptons"] > dim["distanceLeptons"],
                "The lamp did not change acquisition from matched approaches")
        require(lit["result"] == "win" and len(lit["arrivals"]) == 2 and
                len(dark["arrivals"]) == 3, "Expected both the minimum and the full delivery")
        results.update(repair=lit, dim=dark)
        for name, commands, delivered, lost in (
            ("bypass", {100: "detour", 130: "lamp"}, 3, 0),
            # The original encounter is timing-sensitive. Keep it on this
            # exact map and use a separately tested window for edited maps.
            ("edge470", {100: "detour", 470: "lamp"}, 1, 2),
            ("shortfall", {100: "detour", 520: "lamp"}, 1, 2),
            ("maintenance", {100: "repair", 200: "lamp", 230: "lamp", 310: "service", 376: "service"}, 3, 0),
            ("deadline", {1330: "repair", 1430: "lamp"}, 1, 0),
            ("noOrders", {}, 0, 0),
        ):
            observed, _ = observe(call, commands, evidence, name)
            require(len(observed["arrivals"]) == delivered and len(observed["losses"]) == lost,
                    f"{name}: unexpected manifest")
            results[name] = observed
        require(results["bypass"]["contact"] is None, "Light discipline failed on the long route")
        require(all(s["required"] == 2 and s["map"] == map_id for s in results.values()),
                "The sources and the observations no longer agree")

    # Change one placement in a second project. The deployed map and the
    # gameplay code have no scenario switches or forced movement here.
    variant = project.with_name("DeckProbe")
    shutil.copytree(project, variant)
    file = variant / "Maps/pass.map"
    raw = file.read_bytes()
    start = b"TRUCKB,256,51,66,192,"
    require(raw.count(start) == 1, "Ambiguous position of first vehicle")
    file.write_bytes(raw.replace(start, b"TRUCKB,256,64,66,192,"))
    with connect(studio, data, variant) as call:
        row, _ = observe(call, {100: "repair", 200: "lamp"}, evidence, "onDeck")
        frame, truck = row["losses"][0]
        trail = read(evidence / "onDeck.json")["changes"]
        x, y = next(s["cells"][0] for s in reversed(trail) if s["frame"] < frame)
        require(truck == row["manifest"][0] and 59 <= x <= 71 and 65 <= y <= 67 and
                len(row["losses"]) == 1 and len(row["arrivals"]) == 2 and row["result"] == "win",
                "The truck on the deck was not removed once at collapse")
        results["onDeck"] = row

    # No change to production expectations. The existing assertions must
    # detect a stale threshold when a successor changes this one rule.
    strict = project.with_name("ThresholdProbe")
    shutil.copytree(project, strict)
    config = strict / "Plugins/Convoy/game.json"
    rules = read(config)
    rules["mission"]["required"] = 3
    save(config, rules)
    with connect(studio, data, strict) as call:
        suite = call("test.suite")
        assertions = suite["scenarios"]["bridge.json"]["assertions"]
        require(not suite["ok"] and any(not item["passed"] and item["actual"] == 3 and
                item["assertion"]["name"] == "required" for item in assertions),
                "The checked tests no longer observe the quota")
        save(evidence / "thresholdRegression.json", suite)
        row, _ = observe(call, {100: "repair"}, evidence, "strict")
        require(row["required"] == 3 and row["arrivals"] == lit["arrivals"] and row["result"] == "loss",
                "The rule change did not affect the same two deliveries")
        results["strict"] = row
    require(hashes(project) == base, "A probe changed the development project")
    return results


def build(call, evidence):
    plan = call("quality.plan")
    require(plan["declared"] and plan["engineAvailable"], "Expected Quality.json and an offline client")
    base = plan["revision"]
    package = call("pack.build", dict(base=base))
    require(package["verified"] and {"Maps/pass.map", "flow.json", "light.png",
            "Gameplay.ogc", "Interface.ogc"}.issubset(package["files"]), "Missing campaign files")
    run = call("quality.run", dict(base=base, id=package["id"]))
    query = dict(receipt=run["receipt"])
    report = call("quality.report", query)
    save(evidence / "quality.json", report)
    endings = {}
    luma = {}
    for row in report["checks"]:
        print(row["kind"], row["case"], row["state"], flush=True)
    require(report["passed"] and report["complete"] and report["grade"] == "playthrough",
            "The build did not pass. See quality.json")
    for row in report["checks"]:
        result = row["result"]
        if row["kind"] == "players":
            for source in ("source", "compiled"):
                cases = {case["file"].split("/")[-1]: case["runs"] for case in result[source]["cases"]}
                required = {
                    "dispatch.json": [[1024, 768], [1280, 720], [1600, 900], [1920, 1080]],
                    "ridge.json": [[1024, 768], [1280, 720], [1920, 1080]],
                }
                for case, sizes in required.items():
                    require(sorted(r["size"] for r in cases[case] if r["ok"]) == sizes,
                            f"{source} inputs: {case}")
        if row["kind"] == "visual":
            luma[row["case"]] = {tuple(region["rect"]): region["observed"]
                                  for region in result["regions"]
                                  if region["spec"]["metric"] == "meanLuma"}
            raw = Path(result["screenshot"]).read_bytes()
            require(digest(raw) == result["sha256"], "Screenshot changed")
            (evidence / (row["case"] + ".png")).write_bytes(raw)
        if row["kind"] == "outcome":
            endings[row["case"]] = result["report"]["result"]
    require(endings == {"repair": "won", "detour": "won", "shortfall": "lost"},
            f"Unverified endings: {endings}")
    surface = (306, 349, 46, 24)
    background = (337, 148, 84, 51)
    light = {name: {"background": luma[name][background], "beam": luma[name][surface]}
             for name in ("lit", "unlit")}
    require(light["lit"]["beam"] > light["unlit"]["beam"]
            and abs(light["lit"]["background"] - light["unlit"]["background"]) <= 2,
            "The road changed without an isolated beam")
    call("quality.check", query)
    release = call("quality.seal", dict(query, base=base))
    require(not release["published"], "This proof is local only")
    shutil.copyfile(release["path"], evidence / "Validated.zip")
    with zipfile.ZipFile(evidence / "Validated.zip") as archive:
        require(len(archive.namelist()) == 2 and "Verification.json" in archive.namelist(),
                "Unexpected archive contents")
        raw = archive.read(next(name for name in archive.namelist() if name.endswith(".oreopak")))
    require(digest(raw) == package["id"], "The checked campaign changed")
    (evidence / "Crossing.oreopak").write_bytes(raw)
    return dict(package=package["id"], receipt=run["receipt"], endings=endings, light=light)


def campaign(studio, data, game, evidence, plans):
    """Only a campaign, runtime and external game data are available in Player."""
    home = evidence / "Player"
    home.mkdir()
    exe, package = prepare(studio, data, home, evidence / "Crossing.oreopak", game)
    check_mute(home)
    require(not (home / "Mods").exists(), "Player still has the development project")
    query = dict(slot="convoy")
    log = {}
    repair = plans["repair"]
    bypass = plans["detour"]

    def play(call, state, case, inputs, frames, expected, reward):
        check_mute(home)
        result = call("flow.play", dict(query, version=state["version"], frames=frames, inputs=inputs))
        log[case] = result
        save(evidence / "campaign.json", log)
        last = result["last"]
        require(result["inputsPassed"] and result["settled"] and last["outcome"] == expected
                and last["reward"] == reward and last["stage"] == "pass",
                f"Campaign {case} failed; see campaign.json")
        print(case, last["outcome"], "reward", last["reward"], flush=True)
        return result

    # A mounted campaign chooses its own seed. Miss the deadline after
    # reaching the gate with just one truck, independently of combat RNG.
    late = [dict(frame=1330, op="key", key="Z", widget="repair", command="repair", arg=0),
            dict(frame=1430, op="key", key="C", widget="lamp", command="lamp", arg=0),
            dict(frame=1640, op="check", widget="delivered", text="抵达   1 辆")]
    with connect(exe, data, package) as call:
        menu = call("flow.status", query)
        intro = call("flow.change", dict(query, version=menu["version"], action="continue"))
        require(intro["screen"] == "tutorial" and intro["cleared"] == 0, "No fresh tutorial")
        log.update(menu=menu, intro=intro)
        loss = play(call, intro, "late", late, 1850, "lost", 0)
        require(loss["canRetry"] and not loss["finished"] and loss["credits"] == 0,
                "Loss was treated as a clear")
    with connect(exe, data, package) as call:
        resume = call("flow.status", query)
        require(resume["version"] == loss["version"], "The failed attempt was not persisted")
        retry = call("flow.change", dict(query, version=resume["version"], action="retry"))
        won = play(call, retry, "bypass", bypass, 1050, "won", 1)
        require(won["last"]["firstClear"] and won["finished"] and won["credits"] == 1,
                "Missing first clear reward")
    with connect(exe, data, package) as call:
        resumed = call("flow.status", query)
        require(resumed["version"] == won["version"] and resumed["cleared"] == 1, "Clear did not persist")
        buy = dict(query, version=resumed["version"], action="buy", id="toolbox")
        unlocked = call("flow.change", buy)
        require(unlocked["credits"] == 0 and unlocked["stats"]["stores"] == 3, "Upgrade not applied")
        require(call("flow.change", buy, reject=True)["code"] == -32009, "Reused stale progress")
        replay = play(call, unlocked, "replay", repair, 910, "won", 0)
        require(not replay["last"]["firstClear"] and replay["credits"] == 0, "Duplicate award")
    with connect(exe, data, package) as call:
        final = call("flow.status", query)
        require(final["version"] == replay["version"] and final["stats"]["stores"] == 3
                and final["finished"] and final["cleared"] == 1, "Restart lost progress")
    log["final"] = final
    save(evidence / "campaign.json", log)
    return [log[k]["last"]["outcome"] for k in ("late", "bypass", "replay")]


def main():
    cli = argparse.ArgumentParser(description=__doc__)
    for key in ("studio", "game", "data", "artifacts"):
        cli.add_argument("--" + key, type=Path, required=key != "game")
    cli.add_argument("--logic-only", action="store_true", help="Stop before building or opening the client")
    args = cli.parse_args()
    if not args.logic_only and not args.game:
        cli.error("--game is required for a full run")
    studio, data, evidence = (p.resolve() for p in (args.studio, args.data, args.artifacts))
    game = args.game.resolve() if args.game and not args.logic_only else None
    evidence.mkdir(parents=True)
    home = evidence / "Lab"
    home.mkdir()
    exe, project = prepare(studio, data, home, ROOT / "examples/gameplay/Crossing", game)
    summary = dict(externalGameDataRequired=True, logic=logic(exe, data, project, evidence))
    save(evidence / "summary.json", summary)
    if game:
        check_mute(home)
        with connect(exe, data, project, game=home / "Oreo.exe") as call:
            summary.update(build(call, evidence))
        plans = {j["id"]: j["player"]["inputs"] for j in read(project / "Quality.json")["journeys"]}
        summary["campaign"] = campaign(studio, data, game, evidence, plans)
        save(evidence / "summary.json", summary)
    print(evidence / "summary.json")


if __name__ == "__main__":
    main()
