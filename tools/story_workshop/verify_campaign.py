"""Regression journey for Storywatch. Run via python -m tools.story_workshop.verify_campaign.

The input is a prepared, isolated single-player installation of this branch.
All runs are hidden and muted. We use fresh, non-menu slots and never write
player progress to the default slot. No image, direct commands or injected
match outcomes are used by the compiled campaign tests.
"""
from __future__ import annotations

import argparse
import json
import os
from pathlib import Path
from uuid import uuid4

from tools.forge_examples.workflow import connect, require


def plan(project: Path, case: str, mode: str):
    data = json.loads((project / "Acceptance" / (case + ".json")).read_text(encoding="utf-8"))
    steps = data["inputs"]
    if mode == "loss":
        return 2480, [s for s in steps if s["frame"] < 200]
    if mode == "auto":
        return 3560, [
            dict(frame=190, op="check", widget="speaker", text="祁远", plugin="story.radio"),
            dict(frame=855, op="click", widget="answer2", plugin="story.radio", command="read", arg=42),
            dict(frame=1520, op="click", widget="answer1", plugin="story.radio", command="read", arg=73),
        ]
    if mode == "counter":
        for tick, action in [(264, "pulse"), (508, "pulse"), (657, "repair"),
                             (824, "pulse"), (1111, "pulse"), (1234, "repair")]:
            steps.append(dict(frame=tick, op="click", widget=action, command=action, arg=0))
        steps.sort(key=lambda s: s["frame"])
    previous = next(s["arg"] for s in reversed(steps)
                    if s.get("widget") == "advance" and s.get("command") == "read")
    steps.append(dict(frame=data["frames"], plugin="story.radio", op="click",
                      widget="advance", command="read", arg=previous + 8))
    return data["frames"] + 330, steps


def opening(call, mod: Path, record, reel: bool) -> None:
    """Compare actual tactical framing across sizes, including skipped shots."""
    def observe(name, ticks, source=None):
        case = json.loads((mod / "Acceptance" / ((source or name) + ".json")).read_text(encoding="utf-8"))
        case.update(visual=True, captures=ticks)
        result = record(name, call("acceptance.run", dict(case=case)))
        require(result["ok"], f"Invalid opening input: {name}")
        frames = {}
        for item in result["runs"][0]["captures"]:
            f = Path(item["file"])
            report = json.loads(f.with_name(f.stem + "-visual.json").read_text(encoding="utf-8"))
            g = report["geometry"]
            story = g.get("story", {})
            require(story.get("filter") == "polar-signal.wgsl", f"Missing shot: {name} {item['frame']}")
            x, y, width, height = g["tactical"]
            g["center"] = [g["worldCamera"][i] + v / g["zoom"]
                           for i, v in enumerate((x + width / 2, y + height / 2))]
            if story["movie"]:
                require([width, height] == g["size"], "Film lost full viewport")
                # The final camera move deliberately opens the letterbox.
                if item["frame"] < 820:
                    require(story["bars"] > 0, "Letterbox dropped before the handoff")
            else:
                require(story["bars"] == 0 and width < g["size"][0], "HUD was not restored")
            frames[item["frame"]] = g
        require(sorted(frames) == ticks, f"Missing visual capture: {name}")
        record(name + "-geometry", frames)
        return frames

    complete = observe("opening", [47, 184, 651, 840])
    # The script announces a new page on frame N, which first appears at
    # post-commit frame N+1. The old shot must still cover N, including on
    # the last transition to the interactive decision.
    cuts = {126: 125, 348: 221, 575: 226, 820: 244}
    boundaries = observe("boundaries", list(cuts), "opening")
    for tick, elapsed in cuts.items():
        state = boundaries[tick]["story"]
        require(state["movie"] and state["elapsed"] == elapsed, f"Movie gap at {tick}")
    title = observe("skip", [11, 17, 18, 25])
    trucks = observe("truckskip", [174, 182, 187, 192])
    speaker = complete[184]["story"]
    require(speaker["follow"] and speaker["follow"] == complete[651]["story"]["follow"],
            "Camera should reacquire the same truck")
    require(complete[47]["story"]["ambient"] > 1 and speaker["ambient"] < 0.9,
            "The relay lighting did not change")
    normal = complete[840]
    require(speaker["snow"] > complete[651]["story"]["snow"] > normal["story"]["snow"],
            "The storm did not clear")
    require(not normal["story"]["movie"], "The decision must be interactive")
    for view in [normal, title[17], title[25], trucks[182], trucks[192]]:
        require(not view["story"]["movie"] and abs(view["zoom"] - normal["zoom"]) < 0.001,
                "Zoom or control did not return to the player")
        # The shipped map's North Gate, waypoint 4, projects to (90, 2505).
        require(max(abs(v - ref) for v, ref in zip(view["center"], (90, 2505))) <= 2,
                f"Incorrect North Gate handoff: {view['center']}")
    print("Full opening and both skips hand off to the North Gate", flush=True)
    if reel:
        case = json.loads((mod / "Acceptance/opening.json").read_text(encoding="utf-8"))
        case.update(frames=900, assertions=[dict(frame=899, actor="pilot", metric="alive", value=1)])
        case["inputs"][-1]["frame"] = 898
        result = record("reel", call("acceptance.run", dict(case=case)))
        require(result["ok"], "Reel not captured")
        frames = Path(result["runs"][0]["captures"][0]["file"]).parent / "Frames"
        require(all((frames / f"frame-{tick:04}.png").is_file() for tick in range(1, 901)),
                "Reel missing frames")
        print(f"Captured 900 frames in {frames}", flush=True)


def verify(install: Path, assets: Path, output: Path, mode="campaign") -> None:
    studio = install / "OreoStudio.exe"
    game = install / "Oreo.exe"
    mod = install / "Mods/Storywatch"
    for name in ("VERA.INI", "RA2MD.ini"):
        cfg = (install / name).read_text(encoding="utf-8-sig").splitlines()
        for field in ("VoiceVolume=0", "SoundVolume=0", "ScoreVolume=0",
                      "MusicVolume=0", "InGameMusic=no"):
            require(field in cfg, f"Please mute {field} in the isolated {name}")
    os.environ.pop("OREO_STUDIO_VOICE_VOLUME", None)
    os.environ.pop("OREO_STUDIO_REEL", None)
    if mode == "reel":
        os.environ["OREO_STUDIO_REEL"] = "1"
    output.mkdir(parents=True, exist_ok=False)

    def record(name, data):
        (output / (name + ".json")).write_text(json.dumps(data, ensure_ascii=False, indent=2),
                                               encoding="utf-8")
        return data

    with connect(studio, assets, mod, game=game) as call:
        if mode in ("opening", "reel"):
            opening(call, mod, record, mode == "reel")
            return
        suite = record("suite", call("acceptance.suite"))
        require(suite["ok"] and suite["passed"] == suite["total"] >= 9, "HUD scenario failed")
        for case in suite["cases"]:
            print(case["file"], sum(r["steps"] for r in case["runs"]), "steps", flush=True)
        revision = call("project.index")["revision"]
        bundle = record("package", call("pack.build", dict(base=revision)))
        check = record("verification", call("pack.verify", dict(id=bundle["id"])))
        require(check["verified"] and check["id"] == bundle["id"], "Invalid package")
        require(bundle["id"] == call("pack.build", dict(base=revision))["id"], "Rebuild differs")
    package = Path(bundle["path"])
    for number, (case, level, attempts) in enumerate((
        ("rescue", "normal", ["win"]), ("rescue", "eclipse", ["loss", "counter"]),
        ("silence", "story", ["auto"]), ("timeout", "normal", ["win"]),
    ), 1):
        slot = dict(slot="qa" + uuid4().hex[:10])
        with connect(studio, assets, package, game=game) as call:
            state = call("flow.status", slot)

            def change(action, **extra):
                return call("flow.change", dict(slot, version=state["version"], action=action, **extra))

            if level != state["difficulty"]:
                state = change("difficulty", id=level)
            state = change("continue")
            require(state["difficulty"] == level, "Difficulty mismatch")
            for seq, attempt in enumerate(attempts):
                if seq:
                    require(state["canRetry"], "Defeat should offer a retry")
                    state = change("retry")
                frames, steps = plan(mod, case, attempt)
                state = record(f"play-{number}-{attempt}", call("flow.play", dict(
                    slot, version=state["version"], frames=frames, inputs=steps)))
                require(state["ok"] and state["settled"] and state["inputsPassed"], "Input failed")
                expected = "lost" if attempt == "loss" else "won"
                require(state["last"]["outcome"] == expected, f"Expected {expected}")
                print(level, case, attempt, expected, state["last"]["frames"], flush=True)
        with connect(studio, assets, package, game=game) as call:
            after = record(f"reopen-{number}", call("flow.status", slot))
            require(after["last"] == state["last"] and after["version"] == state["version"],
                    "Campaign progress did not survive reopening")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--install", type=Path, required=True, help="Prepared, muted single-player test directory")
    parser.add_argument("--data", type=Path, required=True, help="Original game data")
    parser.add_argument("--output", type=Path, required=True, help="New report directory")
    parser.add_argument("--mode", choices=["campaign", "opening", "reel"], default="campaign",
                        help="Full campaign, camera and cut checks, or the checks plus a 900-frame 720p capture")
    opts = parser.parse_args()
    verify(opts.install.resolve(), opts.data.resolve(), opts.output.resolve(), opts.mode)
