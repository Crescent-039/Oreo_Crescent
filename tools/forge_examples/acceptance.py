"""Verify real HUD inputs in muted local matches against protected independent goals.

Requires OreoStudio, Oreo, and the owner's game data. All project writes and
saved progress are confined to a new private folder. No service or network.
"""
from __future__ import annotations
import argparse
import contextlib
import json
import shutil
import tempfile
from pathlib import Path

from .workflow import ROOT, connect, hashes, plan, prepare, require

MIRROR = "lab.aegis/@layout/mirror"


def write_json(path, obj):
    path.write_text(json.dumps(obj, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")


def exercise(studio, game, data, work, quick=False):
    source = ROOT / "examples/gameplay/AegisLab"
    studio, project = prepare(studio, data, work, source, game)
    game = work / "Oreo.exe"
    original = hashes(project)
    wrong = dict(op="set", target=MIRROR, path="/command", expected="mirror", value="overload")
    failures = {}
    with connect(studio, data, project, game=game) as call:
        index = call("acceptance.list")
        base = index["revision"]
        targets = {v["file"] for v in index["cases"]}
        require({"Acceptance/mirror.json", "Acceptance/mirror-key.json"} <= targets, "Goals missing")
        widget = call("catalog.query", dict(target=MIRROR))["value"]
        for name in ("mirror", "mirror-key"):
            result = call("acceptance.run", {"base": base, "case": name + ".json"})
            write_json(work / (name + ".json"), result)
            require(result["ok"] and result["runs"], f"Positive input failed {name}")
            for row in result["runs"]:
                packets = [x for step in row["input"]["steps"] for x in step["sent"]]
                require(packets == [dict(plugin="lab.aegis", command="mirror", arg=0)],
                        f"Expected exactly one packet for {name}")
                require(all(a["passed"] for a in row["assertions"]), "State mismatch")
                require(row["captures"] and all(Path(x["file"]).is_file()
                                                for x in row["captures"]), "No frame evidence")
            print("PASS", name, [r["size"] for r in result["runs"]], flush=True)

        # The same button can dispatch a different command with zero pixel
        # difference. A fully transparent panel is still a pointer blocker.
        blocker = {k: widget[k] for k in ("anchor", "x", "y", "w", "h")}
        blocker.update(id="glass", kind="panel", background="#00000000", color="#00000000")
        mutations = [
            ("cooldown", dict(op="set", target="lab.aegis/abilities/Mirror",
                              path="/cooldown", expected=145, value=144), "state"),
            ("caption", dict(op="set", target="lab.aegis/@layout/name",
                             path="/text", expected="棱镜重坦", value="错误名称"), "caption_mismatch"),
            ("visible", dict(op="set", target="lab.aegis/@layout/overloadActive",
                             path="/show_if", expected="house.overheated",
                             value="house.mirroring"), "unexpected_visible_widget"),
            ("wrong", wrong, "command_mismatch"),
            ("missing", dict(op="remove", target=MIRROR, expected=widget), "widget_not_visible"),
            ("covered", dict(op="create", target="lab.aegis/@layout/glass",
                             value=blocker), "widget_occluded"),
            ("unbound", dict(op="set", target=MIRROR, path="/hotkey", expected="Z",
                             value="V"), "hotkey_binding_mismatch"),
            ("charge", dict(op="set", target="lab.aegis/abilities/Mirror",
                           path="/cost/attributes/charge", expected=25, value=26), "state"),
        ]
        for label, edit, expected in mutations:
            proposal = plan(call, base, [edit])
            if label == "wrong" and not quick:
                # Deliberately omit verify. A candidate must not bypass the
                # protected journeys by opting out of the older suite.
                full = call("project.apply", proposal)
                write_json(work / "denied-apply.json", full)
                require(not full["ok"] and not full["saved"] and not full["verified"],
                        "Failed candidate was committed")
                require(full["tests"]["ok"] and not full["playerTests"]["ok"],
                        "This regression should be invisible to direct simulation casts")
                check = next(c for c in full["playerTests"]["cases"]
                             if c["file"] == "Acceptance/mirror.json")
            else:
                case = "mirror-key.json" if label == "unbound" else "mirror.json"
                check = call("project.probe", dict(proposal, method="acceptance.run",
                                                     params={"case": case}))["result"]
            write_json(work / ("failed-" + label + ".json"), check)
            require(not check["ok"] and check["status"] == "failed", "Missed " + label)
            for entry in check["runs"]:
                first = entry["firstFailure"]
                got = first.get("detail", {}).get("error", first.get("stage"))
                require(got == expected, f"Expected {expected}, got {first}")
                if label == "covered":
                    require(first["detail"]["blocker"]["id"] == "glass", "Wrong blocker")
            print("BLOCK", label, expected, flush=True)
            failures[label] = expected
            require(hashes(project) == original, "Candidate leaked into source")
        # Acceptance documents are add-only; this operation cannot replace a goal.
        spec = json.loads((project / "Acceptance/mirror.json").read_text(encoding="utf-8"))
        spec["assertions"][-1]["value"] = 1
        call("project.plan", dict(base=base, edits=[dict(op="acceptance", name="mirror", spec=spec)]),
             reject=True)
        require(index == call("acceptance.list"), "Protection changed under test")
        if not quick:
            package = call("pack.build", {"base": base})
            candidate = call("pack.inputs", dict(base=base, id=package["id"]))
            write_json(work / "pack-inputs.json", candidate)
            require(candidate["ok"] and not candidate["stateAssertions"], "Published dispatch failed")
            require(all(c["seed"] == 20261226 for c in candidate["cases"]),
                    "Package dispatch ignored the acceptance seed")
            # Build the wrong package in a separate copy, with the exact
            # same acceptance documents and map, outside the apply gate.
            rogue = work / "Mods/IncorrectBinding"
            shutil.copytree(source, rogue)
            path = rogue / "Plugins/Prism/ui.json"
            layout = json.loads(path.read_text(encoding="utf-8"))
            next(d for d in layout if d["id"] == "mirror")["command"] = "overload"
            write_json(path, layout)
            with connect(studio, data, rogue, game=game) as other:
                rev = other("project.index")["revision"]
                build = other("pack.build", dict(base=rev))
                require(other("pack.verify", dict(id=build["id"]))["verified"], "Bad test fixture")
                report = other("pack.inputs", dict(id=build["id"], case="mirror.json"))
                write_json(work / "wrong-pack.json", report)
                require(not report["ok"] and all(r["firstFailure"]["error"] == "command_mismatch"
                        for r in report["cases"][0]["runs"]), "Wrong package passed input test")
            print("PASS compiled dispatch and wrong-package detection", flush=True)
    require(hashes(project) == original, "Source modified by acceptance")
    return dict(ok=True, blocked=failures, saved=False, packageTest=not quick, revision=base)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("studio", "game", "data"):
        parser.add_argument("--" + name, type=Path, required=True)
    parser.add_argument("--artifacts", type=Path)
    parser.add_argument("--quick", action="store_true", help="skip package and guarded apply checks")
    args = parser.parse_args()
    with contextlib.ExitStack() as stack:
        if args.artifacts:
            work = args.artifacts.resolve()
            work.mkdir(parents=True)
        else:
            work = Path(stack.enter_context(tempfile.TemporaryDirectory(prefix="OreoInput-")))
        output = exercise(args.studio.resolve(), args.game.resolve(), args.data.resolve(), work,
                          args.quick)
        write_json(work / "summary.json", output)
        print(json.dumps(output))


if __name__ == "__main__":
    main()
