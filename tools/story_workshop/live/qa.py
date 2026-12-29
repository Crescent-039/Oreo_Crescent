"""Whole-campaign testing shared by the browser and silent CLI."""
from __future__ import annotations
import argparse
import copy
import json
import threading
import time
import uuid
from pathlib import Path

import audit
from authoring import Problem, need, snapshot, encode, defaults
from chapters import story_fields
from book import directory, publish
from control import ensure_kit, points_for, project_dir
from journey import Budget, Journey, policy
from recovery import rehearsal
from studio import OUTPUT, write
from records import Record, save_summary, summary


class Job(Record):
    def __init__(self, kit, project, files, replay=None, *, logger=None):
        self.kit = kit.resolve()
        self.project = project
        self.files = files
        self.replay = replay
        self.logger = logger
        self.lock = threading.RLock()
        self.stop = threading.Event()
        self.started = time.monotonic()
        stamp = time.strftime("%Y%m%d-%H%M%S") + "-" + uuid.uuid4().hex[:7]
        self.folder = directory(self.kit, OUTPUT, "StoryQA", "Reports", stamp)
        self.report = dict(schema=1, id=stamp, project=project.name, created=time.strftime("%Y-%m-%d %H:%M:%S"),
                           mode="reproduce" if replay else "campaign", status="running", message="读取工程快照",
                           muted=True, hidden=True, battles=[], routes=[], checks=[], issues=[], queued=0,
                           file=str(self.folder / "report.html"), elapsed=0)
        self.public = {}
        self.worker = None
        self.flush()

    def begin(self):
        self.worker = threading.Thread(target=self.run, name="CampaignQA", daemon=False)
        self.worker.start()
        return self

    @property
    def busy(self):
        return self.worker.is_alive() if self.worker else self.report["status"] == "running"

    def cancel(self):
        self.stop.set()

    def guard(self):
        if self.stop.is_set():
            raise InterruptedError("已停止，当前对局和已有记录保留")

    def issue(self, severity, code, message, where):
        # Publish on the next progress update or final result. Serializing the whole
        # campaign once per uncovered choice made long, interrupted runs quadratic.
        self.report["issues"].append(dict(where, severity=severity, code=code, message=str(message)[:1000]))

    def progress(self, msg):
        self.report["message"] = msg
        if self.logger:
            self.logger(msg)
        self.flush()

    def flush(self):
        r = self.report
        r["elapsed"] = round(time.monotonic() - self.started, 1)
        with self.lock:
            self.public = copy.deepcopy(summary(r))
        write(self.folder / "report.json", encode(r))

    def state(self):
        with self.lock:
            return {**self.public, "running": self.busy, "stopping": self.stop.is_set() and self.busy}

    def run(self):
        r = self.report
        try:
            self.execute()
            self.guard()
            if any(i["severity"] == "error" for i in r["issues"]):
                result = "failed", "发现需要处理的问题"
            elif any(i["severity"] == "risk" for i in r["issues"]):
                result = "partial", "测试结束，仍有未覆盖的分支或风险"
            else:
                result = ("passed", "指定路线复测通过" if self.replay else "全战役测试通过")
        except InterruptedError as exc:
            result = "stopped", str(exc)
        except Budget as exc:
            self.issue("risk", "budget", str(exc), dict(file="QA.json", line=1, node="", stage=""))
            result = ("failed" if any(i["severity"] == "error" for i in r["issues"]) else "partial", str(exc))
        except Exception as exc:
            if not any(i["severity"] == "error" for i in r["issues"]):
                self.issue("error", "validation", str(exc), audit.diagnostic(self.files, exc))
            result = "failed", str(exc)[:600]
        r["status"], r["message"] = result
        r["issues"].sort(key=audit.priority)
        if r["status"] == "failed" and r["issues"] and r["issues"][0]["severity"] == "error":
            primary = r["issues"][0]
            prefix = f'{primary["file"]} · 第 {primary["line"]} 行' if primary.get("file") and primary.get("line") else ""
            r["message"] = " · ".join(filter(None, [prefix, primary["message"][:260]]))
        self.flush()
        from results import render
        write(self.folder / "report.html", render(r))
        save_summary(self)
        if self.logger:
            self.logger(r["message"] + " · " + r["file"])
        self.files = None
        return r

    def execute(self):
        r = self.report
        self.guard()
        self.progress("核对关卡依赖、角色、信号、台词与素材")
        r["audit"] = a = audit.inspect(self.files, self.kit)
        r["issues"].extend(a["issues"])
        need(a["ok"], "请先修复工程检查列出的错误")
        flow, levels, _ = defaults(self.files)
        self.defaults = story_fields(flow)[1]
        stages = {s["stage"]: s for s in a["stages"]}
        cfg = r["config"] = policy(self.files, stages)
        if self.replay:
            r["changed"] = self.replay["revision"] != a["revision"]
            r["source"] = self.replay["source"]
            r["sourceBattle"] = self.replay["index"]
            plan = dict(title="复测", difficulty=self.replay["difficulty"], steps=self.replay["steps"])
            policy({**self.files, "QA.json": encode(dict(cases=[plan]))}, stages)
            cfg["maxRuns"] = max(cfg["maxRuns"], len(plan["steps"]))
        r["maxRuns"] = cfg["maxRuns"]
        r["build"] = publish(self.kit, self.project, self.files, self.progress, self.guard, points_for, testing=True)
        engine = Journey(self, flow, stages, cfg)
        if self.replay:
            case = self.replay
            ok = engine.route(case["steps"], "复测 " + str(case["index"]), difficulty=case["difficulty"])
            if ok:
                row = engine.tests[-1]
                diff = [k for k, v in case["expected"].items() if row.get(k) != v]
                if diff:
                    row.update(ok=False, error="复测结果发生变化 · " + "、".join(diff))
                    engine.failed(Problem(row["error"]), row["stage"])
            return
        try:
            engine.exercise()
        finally:
            engine.coverage()
        checks = [(sid, None) for sid in levels if cfg["checkpoints"] and sid in engine.incident_inputs]
        checks.extend((case["stage"], case) for case in cfg["incidents"])
        for sid, case in checks:
            self.guard()
            try:
                rehearsal(self, sid, cfg, engine.incident_inputs, case)
            except InterruptedError:
                raise
            except Exception as exc:
                loc = stages[sid]["source"].get((case or {}).get("node"), audit.location(
                    self.files, "Missions/" + sid + "/chapter.json", stage=sid))
                self.issue("error", "incident" if case else "save", str(exc), loc)


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--kit", type=Path, required=True)
    p.add_argument("--project", default="PolarChronicle")
    p.add_argument("--inspect", action="store_true")
    a = p.parse_args()
    kit = a.kit.resolve()
    ensure_kit(kit)
    project = project_dir(kit, a.project)
    files = snapshot(project)[1]
    if a.inspect:
        result = audit.inspect(files, kit)
        print(json.dumps(result, ensure_ascii=False))
        return 0 if result["ok"] else 1
    result = Job(kit, project, files, logger=lambda s: print(s, flush=True)).run()
    return 0 if result["status"] == "passed" else 2


if __name__ == "__main__":
    raise SystemExit(main())
