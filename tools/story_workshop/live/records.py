"""Per-project access to finished QA reports. Never load arbitrary user paths."""
from __future__ import annotations
import copy
import re
from audit import priority
from authoring import normal_file, need, parse, encode
from book import directory
from studio import OUTPUT, write

ID = re.compile(r"[0-9]{8}-[0-9]{6}-[a-f0-9]{7}\Z")
FINISHED = ("passed", "partial", "failed", "stopped")


def summary(report):
    recent = []
    for b in report["battles"][-40:]:
        recent.append({k: b.get(k) for k in ("index", "stage", "label", "difficulty", "frames", "outcome", "choices",
                                             "ok", "ending", "error", "story", "credits", "reopened")})
    visible = {k: v for k, v in report.items() if k in ("schema", "id", "project", "created", "mode", "status", "message",
               "muted", "hidden", "queued", "file", "elapsed", "maxRuns", "skipCompared", "replayChecked",
               "source", "changed")}
    if "coverage" in report:
        # All missing options are retained in the disk report. UI polling only needs totals.
        visible["coverage"] = {k: v for k, v in report["coverage"].items() if k != "missingChoices"}
    visible.update(count=len(report["battles"]), passed=sum(bool(b["ok"]) for b in report["battles"]),
                   recent=recent, checks=report["checks"][-16:], issues=sorted(report["issues"], key=priority)[:60],
                   routes=len(report["routes"]), counts=report.get("audit", {}).get("counts", {}))
    return visible


def title(info):
    return {k: info.get(k) for k in ("id", "created", "project", "status", "mode", "count", "passed")}


def save_summary(job):
    write(job.folder / "index.json", encode(title(job.public)))


def read(path, limit):
    need(normal_file(path).st_size <= limit, "报告过大，请打开磁盘上的完整报告")
    obj = parse(path.read_bytes(), path.name)
    need(isinstance(obj, dict), "报告应为对象")
    return obj


def history(kit, project):
    root = directory(kit, OUTPUT, "StoryQA", "Reports")
    result = []
    for folder in sorted(root.iterdir(), reverse=True):
        if not ID.fullmatch(folder.name):
            continue
        try:
            normal_file(folder, True)
            if (folder / "index.json").is_file():
                h = read(folder / "index.json", 4096)
            else:
                h = summary(read(folder / "report.json", 2 << 20))
            if h["project"] == project.name and h["id"] == folder.name and h["status"] in FINISHED:
                result.append(title(h))
                if len(result) == 50:
                    break
        except (OSError, ValueError, KeyError, TypeError, AttributeError, RecursionError):
            continue
    return result


class Record:
    busy = False

    def __init__(self, kit, project, ident):
        need(isinstance(ident, str) and ID.fullmatch(ident), "无效的报告编号")
        self.folder = directory(kit, OUTPUT, "StoryQA", "Reports") / ident
        normal_file(self.folder, True)
        data = read(self.folder / "report.json", 64 << 20)
        need(data.get("id") == ident and data.get("project") == project.name and data.get("schema") == 1
             and data.get("status") in FINISHED, "报告不属于当前工程或尚未结束")
        data["file"] = str(self.folder / "report.html")
        self.report = data
        self.public = summary(data)

    def state(self):
        return {**self.public, "running": False, "stopping": False}

    def recipe(self, index):
        need(not self.busy and type(index) is int and 1 <= index <= len(self.report["battles"]), "没有这个实机测试记录")
        row = self.report["battles"][index - 1]
        need(row["index"] == index and isinstance(row["route"], list) and row["route"], "战报缺少可重放的路线")
        # A failed assertion is not an expected outcome. Retain the authored goal,
        # never promote the previous defect to the new success condition.
        expected = {k: row[k] for k in ("stage", "outcome", "ending", "story", "choices", "credits") if k in row}
        return copy.deepcopy(dict(index=index, steps=row["route"], difficulty=row["difficulty"],
                                  expected=expected if row["ok"] else {}, source=self.report["id"],
                                  revision=self.report["audit"]["revision"]))
