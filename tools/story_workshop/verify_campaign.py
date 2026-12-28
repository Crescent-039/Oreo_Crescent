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


def verify(install: Path, assets: Path, output: Path) -> None:
    studio = install / "OreoStudio.exe"
    game = install / "Oreo.exe"
    mod = install / "Mods/Storywatch"
    for name in ("VERA.INI", "RA2MD.ini"):
        cfg = (install / name).read_text(encoding="utf-8-sig").splitlines()
        for field in ("VoiceVolume=0", "SoundVolume=0", "ScoreVolume=0",
                      "MusicVolume=0", "InGameMusic=no"):
            require(field in cfg, f"Please mute {field} in the isolated {name}")
    os.environ.pop("OREO_STUDIO_VOICE_VOLUME", None)
    output.mkdir(parents=True, exist_ok=False)

    def record(name, data):
        (output / (name + ".json")).write_text(json.dumps(data, ensure_ascii=False, indent=2),
                                               encoding="utf-8")
        return data

    with connect(studio, assets, mod, game=game) as call:
        suite = record("suite", call("acceptance.suite"))
        require(suite["ok"] and suite["passed"] == suite["total"] >= 6, "HUD scenario failed")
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
    opts = parser.parse_args()
    verify(opts.install.resolve(), opts.data.resolve(), opts.output.resolve())
