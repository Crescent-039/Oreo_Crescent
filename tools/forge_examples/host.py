"""Host one first-time player in a fresh muted copy.

Only hand the contents of --visitor to the guest. Point the guest's local
runner at that directory, never at the source, owner console or QA reports.
"""
from __future__ import annotations

import argparse
import json
from pathlib import Path
import shutil
import subprocess
import time

from .blind import GAME, HINTS, VARIANTS, ablate, check_perturbation, save
from .guest import rpc, wait_screen
from .workflow import ROOT, hashes, prepare, require


def play(call, folder, project, visitor, port, map_id, settings, variant):
    index = call("project.index")
    build = call("pack.build", dict(base=index["revision"]))
    require(build["verified"] and call("pack.verify", dict(id=build["id"]))["verified"],
            "invalid playtest build")
    save(folder / "build.json", build)
    player = call("blind.open", dict(settings, id=build["id"], map=map_id))
    token = player["token"]
    session = visitor / "session.json"
    ack = visitor / "session.ended.json"
    finished = False
    try:
        # No real client is allowed to see the owner capability.
        first = wait_screen(port, token)
        require(first["state"] == "decision", "No playable first observation")
        with session.open("x", encoding="utf8") as f:
            json.dump(dict(port=port, token=token), f)
        print("Guest ready:", visitor / "guest.py", session, flush=True)
        while True:
            state = rpc(port, token, "blind.observe")
            if state["state"] == "ended":
                break
            time.sleep(.35)
        # A remote tool may still be returning the last response. Keep this
        # capability alive until the guest UI acknowledges the final screen.
        deadline = time.monotonic() + 30
        while not ack.exists() and time.monotonic() < deadline:
            time.sleep(.2)
        report = call("blind.finish")
        finished = True
    finally:
        session.unlink(missing_ok=True)
        if not finished:
            try:
                call("blind.finish", {"abort": True})
            except (OSError, ValueError):
                pass
    data = dict(id=report["id"])
    trace = call("blind.report", dict(data, trace=True))
    save(folder / "visitor.json", trace)
    require(trace["mode"] == "guest" and trace["package"] == build["id"], "wrong visitor record")
    require(all(row["observation"]["simulationTick"] == row["frame"] for row in trace["trace"]),
            "observation did not follow committed ticks")
    checks = {"ids": [report["id"]]}
    if map_id == "project/pass.map" and (project / "Plugins/Convoy").is_dir():
        checks["hints"] = HINTS
    save(folder / "analysis.json", call("blind.assess", checks))
    replay = call("blind.replay", data)
    save(folder / "replay.json", replay)
    require(replay["ok"], "guest replay diverged")
    check_perturbation(variant, trace["trace"])
    print("Finished", report["outcome"], report["frames"], folder / "visitor.json", flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for key in ("studio", "game", "data", "work", "visitor"):
        parser.add_argument("--" + key, type=Path, required=True)
    parser.add_argument("--project", type=Path, default=GAME)
    parser.add_argument("--map", default="project/pass.map")
    parser.add_argument("--variant", choices=VARIANTS, default="standard")
    args = parser.parse_args()
    source = args.project.resolve(strict=True)
    work = args.work.resolve()
    visitor = args.visitor.resolve()
    data = args.data.resolve(strict=True)
    require(args.variant == "standard" or (source == GAME.resolve() and args.map == "project/pass.map"),
            "negative fixtures are only for the Crossing example")
    for a, b in [(source, work), (source, visitor), (work, visitor), (data, work), (data, visitor)]:
        require(not a.is_relative_to(b) and not b.is_relative_to(a), "use separate fresh directories")
    original = hashes(source)
    work.mkdir(parents=True, exist_ok=False)
    visitor.mkdir(parents=True, exist_ok=False)
    shutil.copyfile(Path(__file__).with_name("guest.py"), visitor / "guest.py")
    studio, project = prepare(args.studio.resolve(strict=True), data, work, source,
                              args.game.resolve(strict=True))
    for filename in ("VERA.INI", "RA2MD.ini"):
        options = (work / filename).read_text()
        require(all(opt in options for opt in ("VoiceVolume=0", "SoundVolume=0", "MusicVolume=0",
                                              "ScoreVolume=0", "InGameMusic=no")), "not muted")
    command = [studio, "--game", work / "Oreo.exe", "--mod", project,
               "--data", data, "--listen", "0"]
    with (work / "host.log").open("xb") as log, subprocess.Popen(
            command, cwd=work, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
            stderr=log, creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0)) as host:
        call = None
        try:
            hello = json.loads(host.stdout.readline())
            port = hello["port"]

            def request(method, params=None):
                return rpc(port, hello["token"], method, params, timeout=660)

            call = request
            ablate(call, project, args.variant, ROOT / "examples/forge/Crossing/pass.json")
            current = hashes(project)
            settings = call("quality.plan")["policy"].get("blindSurveys", {}).get(args.map, {})
            play(call, work, project, visitor, port, args.map, settings, args.variant)
            require(hashes(source) == original and hashes(project) == current, "playtest changed content")
        finally:
            if call is not None:
                try:
                    call("system.shutdown")
                except (OSError, ValueError):
                    pass
            try:
                host.wait(timeout=15)
            except subprocess.TimeoutExpired:
                host.terminate()
                host.wait(timeout=15)


if __name__ == "__main__":
    main()
