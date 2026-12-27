"""Negative and interruption cases for bounded local repairs.

All mutations, including a deliberate missing image reference, stay in a
new project copy. The test does not read, modify or approve another task.
"""
from __future__ import annotations

import argparse
import json
from pathlib import Path
import time

import sys
sys.path.insert(0, str(Path.cwd()))
from tools.forge_examples.repair import GAME, DRIVE, DISPATCH, UI, PROJECT, save
from tools.forge_examples.workflow import connect, prepare, hashes, require, plan


def exercise(studio, game, data, work, sample):
    before = hashes(sample)
    work.mkdir(exist_ok=False, parents=True)
    exe, project = prepare(studio, data, work, sample, game)
    report = work / "evidence"
    report.mkdir()
    path = project / UI
    original = path.read_bytes()
    widgets = json.loads(original)
    lamp = next(w for w in widgets if w["id"] == "lamp")
    filename = lamp.pop("image")
    save(path, widgets)
    clone = hashes(project)
    probe = dict(kind="binding", file=filename, target=dict(kind="ui", plugin=PROJECT, widget="lamp"))
    launch = lambda: connect(exe, data, project, game=work / "Oreo.exe")
    with launch() as call:
        owner, executor, reviewer = [call("director.register", dict(agent=s))
                                     for s in ("leader", "operator", "critic")]
        base = call("project.index")["revision"]
        def new(key, **kwargs):
            body = dict(owner, key=key, title="边界验证 · " + key, base=base, reviewer=reviewer["agent"],
                        executor=executor["agent"], primary=probe, related=[DRIVE], allow=[UI],
                        criteria=["绘制按钮使用登记图片"], attempts=3, seconds=600)
            return call("repair.create", dict(body, **kwargs))

        call("job.submit", dict(base=base, steps=[dict(method="project.check")],
                                continuation=dict(kind="repair", id="0"*32)), reject=True)
        call("repair.create", dict(owner, key="missing-baseline", title="不可用的外部基线",
                                  base=base, reviewer=reviewer["agent"], primary=probe,
                                  related=[DRIVE], allow=[UI], criteria=["已有质量基线"],
                                  qualityBaseline="0"*64), reject=True)
        options = []
        for i in range(3):
            edit = dict(op="set", target=PROJECT + "/@layout/lamp", path="/tooltip",
                        expected=lamp["tooltip"], value=f"测试说明 {i}")
            proposal = plan(call, base, [edit])
            options.append(dict(hypothesis=f"文本假设 {i}", edits=[edit], candidate=proposal["candidate"]))
        pending = {key: new(key, **k)["id"] for key, k in [
            ("timeout", dict(seconds=10, primary=DISPATCH)),
            ("cancelled", dict(primary=DISPATCH)), ("clean", dict(primary=DRIVE, related=[probe])),
            ("repeated", {}), ("exhausted", dict(attempts=1)), ("changed", {})]}

        running = call("repair.status", dict(id=pending["cancelled"]))
        row = dict(id=running["id"], version=running["version"])
        job = dict(id=running["job"])
        require(call("job.status", job)["coordinator"] == "repair", "unowned repair job")
        call("job.cancel", job, reject=True)
        call("job.retry", job, reject=True)
        require(call("job.status", job)["state"] in ("queued", "waiting", "working"),
                "ordinary job operation interrupted an authorized repair")
        call("repair.cancel", dict(executor, **row, reason="not the coordinator"), reject=True)
        # Reconnect with an existing executable whose digest is deliberately
        # different. It must not run or orphan the authorized child.
        with connect(exe, data, project, game=exe) as other:
            error = other("repair.resume", dict(executor, **row), reject=True)
            require("runtime changed" in str(error), "expected incompatible runtime")
        after = call("repair.status", dict(id=running["id"]))
        require((after["version"], after["job"], after["phase"]) ==
                (running["version"], running["job"], running["phase"]), "lost coordinator")
        save(report / "wrong-runtime.json", dict(id=running["id"], job=job["id"],
                                                phase=after["phase"], rejected=True))
        call("repair.cancel", dict(owner, **row, reason="仅撤销本次试验"))
        require(len(set(pending.values())) == len(pending), "repair keys collided")
    # The submission service is gone. Observe durable state through a new one.
    with launch() as client:
        def collect(key):
            stop = time.monotonic() + 360
            while time.monotonic() < stop:
                record = client("repair.status", dict(id=pending[key]))
                if record["phase"] in ("stopped", "waiting", "review"):
                    return record
                time.sleep(.3)
            raise TimeoutError(key)
        for key in ("repeated","exhausted"):
            task = collect(key)
            require(task["phase"] == "waiting", task)
            body = dict(base=base, id=task["id"], version=task["version"],
                        options=options[:task["attempts"]])
            if key == "repeated":
                with connect(exe, data, project, game=exe) as wrong:
                    error = wrong("repair.propose", dict(executor, **body), reject=True)
                    require("runtime changed" in str(error), "unexpected proposal rejection")
                still = client("repair.status", dict(id=task["id"]))
                require(still["phase"] == "waiting" and still["version"] == task["version"]
                        and not still["options"] and not still["attempt"], "bad proposal consumed a slot")
                save(report / "wrong-proposal.json", dict(rejected=True, id=task["id"],
                                                         phase=still["phase"], used=still["attempt"]))
            client("repair.propose", dict(reviewer, **body), reject=True)
            client("repair.propose", dict(executor, **body))
        for key in ("clean","repeated","exhausted","timeout","cancelled"):
            task = collect(key)
            save(report/(key+".json"), task)
            print(key, task["phase"], task["reason"], flush=True)
            require(task["phase"] == "stopped" and task["reason"].startswith(key + ":"), task)
            require(not task["saved"] and not task["undo"], "unexpected write or rollback")
            if key == "repeated":
                failures = [j for j in task["jobs"] if j["stage"] == "testing"]
                require(task["attempt"] == len(failures) == 2 and
                        failures[0]["detail"]["signature"] == failures[1]["detail"]["signature"],
                        "repeated error ran extra candidates")
            if key == "exhausted":
                require(task["attempt"] == 1, "attempt budget ignored")
            client("repair.resume", dict(owner, id=task["id"], version=task["version"]), reject=True)
        last = collect("changed")
        require(last["phase"] == "waiting" and hashes(project) == clone, "unexpected editor change")
        # Simulate the author resolving the same fault while the agent is offline.
        path.write_bytes(original)
        current = hashes(project)
        body = dict(base=base, id=last["id"], version=last["version"], options=options[:1])
        client("repair.propose", dict(executor, **body), reject=True)
        state = client("repair.status", dict(id=last["id"]))
        require(state["next"]=="stale" and not state["current"], state)
        client("repair.cancel", dict(owner, id=last["id"], version=state["version"], reason="作者已修复"))
        save(report/"changed.json", state)
        require(hashes(project) == current and before == hashes(sample), "write escaped the experiment")
        require(client("repair.list")["total"] == 6, "unexpected extra repair")
        print("PASS all 6 stop conditions", flush=True)


def main():
    ap=argparse.ArgumentParser(description=__doc__)
    for n in ("studio", "game", "data", "work"):
        ap.add_argument("--"+n, type=Path, required=True)
    ap.add_argument("--project", type=Path, default=GAME)
    opt=ap.parse_args()
    exercise(opt.studio.resolve(), opt.game.resolve(), opt.data.resolve(), opt.work.resolve(), opt.project.resolve())


if __name__ == "__main__":
    main()
