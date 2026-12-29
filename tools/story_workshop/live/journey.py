"""Replayable, isolated routes through *published* campaign packages.

Each task starts with a new non-menu slot. The coordinator is reopened at every
stage. The runner sends only declared UI inputs and never posts a result.
"""
from __future__ import annotations
from collections import deque
from contextlib import contextmanager
from pathlib import Path
import json
import subprocess
import time
import uuid

from authoring import Problem, need, encode, read_config, defaults
from chapters import match, story_fields
from studio import HIDDEN, env, write


def number(value, a, b, label):
    need(type(value) is int and a <= value <= b, f"QA.json · {label} 需要 {a} 到 {b} 的整数")
    return value


def policy(files, index=None):
    flow, stages, modes = defaults(files)
    cfg = read_config(files, "QA.json", {})
    need(type(cfg.get("schema", 1)) is int and cfg.get("schema", 1) == 1 and not set(cfg) - {"schema", "difficulty", "maxRuns", "compareSkip", "replay",
         "checkpoints", "stages", "frames", "cases", "incidents", "advance", "delay"}, "QA.json · 不支持的配置项")
    cfg.setdefault("difficulty", "story" if "story" in modes else next(iter(modes)))
    need(isinstance(cfg["difficulty"], str) and cfg["difficulty"] in modes, "QA.json · 难度不存在")
    cfg["frames"] = number(cfg.get("frames", 3600), 15, 18000, "frames")
    cfg["delay"] = number(cfg.get("delay", 15), 2, 120, "delay")
    compare = cfg.setdefault("compareSkip", True)
    need(type(compare) is bool or compare == "all", "QA.json · compareSkip 应为布尔值或 all")
    cfg["maxRuns"] = number(cfg.get("maxRuns", max(48, len(stages) * 3)), 1, 1024, "maxRuns")
    for flag in ("replay", "checkpoints", "advance"):
        need(type(cfg.setdefault(flag, True)) is bool, "QA.json · " + flag + " 应为开关")
    table = cfg.setdefault("stages", {})
    need(isinstance(table, dict) and not set(table) - set(stages), "QA.json · stages 关卡名不正确")
    for sid in stages:
        spec = table.setdefault(sid, {})
        need(isinstance(spec, dict) and not set(spec) - {"delay", "frames", "advance", "checkpoint", "repeatFrames"},
             f"QA.json · {sid} 配置无效")
        number(spec.setdefault("frames", cfg["frames"]), 15, 18000, "frames")
        number(spec.setdefault("delay", cfg["delay"]), 2, 120, "delay")
        number(spec.setdefault("checkpoint", 10), 1, 1200, "checkpoint")
        number(spec.setdefault("repeatFrames", 4), 1, 240, "repeatFrames")
        need(type(spec.setdefault("advance", cfg["advance"])) is bool, f"QA.json · {sid} 的 advance 应为开关")
    for label in ("cases", "incidents"):
        need(isinstance(cfg.setdefault(label, []), list) and len(cfg[label]) <= 64, "QA.json · " + label + " 最多 64 条")
    ending_ids = {None, *(e["id"] for e in flow.get("story", {}).get("endings", []))}

    def checked_values(values):
        try:
            story_fields(flow, values)
        except Problem as exc:
            raise Problem("QA.json · " + str(exc)) from exc
    for case in cfg["cases"]:
        need(isinstance(case, dict) and set(case) <= {"title", "difficulty", "steps"} and isinstance(case.get("title"), str)
             and 0 < len(case["title"].strip()) <= 80 and isinstance(case.get("difficulty", cfg["difficulty"]), str)
             and case.get("difficulty", cfg["difficulty"]) in modes and isinstance(case.get("steps"), list)
             and 1 <= len(case["steps"]) <= 256, "QA.json · 无效的具名路线")
        for step in case["steps"]:
            need(isinstance(step, dict) and set(step) <= {"stage", "frames", "answers", "outcome", "inputs", "skip", "story", "ending", "retry"}
                 and isinstance(step.get("stage"), str) and step["stage"] in stages and step.get("outcome", "won") in ("won", "lost", "quit", "draw")
                 and isinstance(step.get("answers", {}), dict) and isinstance(step.get("story", {}), dict)
                 and type(step.get("skip", False)) is bool and type(step.get("retry", False)) is bool,
                 "QA.json · 路线步骤无效")
            number(step.get("frames", cfg["frames"]), 15, 18000, "frames")
            need((step.get("ending") is None or isinstance(step.get("ending"), str)) and step.get("ending") in ending_ids,
                 "QA.json · 未声明的结局")
            checked_values(step.get("story", {}))
            for key, value in step.get("answers", {}).items():
                opts = index[step["stage"]]["choices"].get(key, []) if index is not None else [1, 2, 3]
                need(type(value) is int and 1 <= value <= len(opts), f"QA.json · 找不到第 {value} 个选项 {key}")
            if "inputs" in step:
                need(isinstance(step["inputs"], list) and 1 <= len(step["inputs"]) <= 64 and "answers" not in step and not step.get("skip")
                     and all(type(op) is dict for op in step["inputs"]),
                     "QA.json · inputs 需要 1 到 64 个操作且不能和 answers、skip 同用")
    for case in cfg["incidents"]:
        need(isinstance(case, dict) and set(case) <= {"stage", "actor", "node", "choice", "expect", "frames", "story", "at"}
             and isinstance(case.get("stage"), str) and case["stage"] in stages and isinstance(case.get("actor"), str)
             and isinstance(case.get("node"), str) and isinstance(case.get("expect"), str),
             "QA.json · 关键角色提前阵亡测试无效")
        need(isinstance(case.get("story", {}), dict), "QA.json · 阵亡场景 story 需要键值表")
        checked_values(case.get("story", {}))
        if index is not None:
            group = index[case["stage"]]
            need(case["actor"] in group["actors"], "QA.json · 阵亡角色不存在 " + case["actor"])
            for name in ("node", "expect"):
                need(case[name] in group["timeline"], "QA.json · 阵亡测试节点不存在 " + case[name])
            if "choice" in case:
                number(case["choice"], 1, len(group["choices"].get(case["node"], [])), "choice")
        number(case.get("at", 10), 1, 1200, "at")
        number(case.get("frames", 500), 30, 3600, "frames")
        if "choice" in case:
            number(case["choice"], 1, 3, "choice")
    return cfg


@contextmanager
def connection(kit, package):
    args = [str(kit / "OreoStudio.exe"), "--campaign", str(package), "--game", str(kit / "Oreo.exe"), "--serve"]
    p = subprocess.Popen(args, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL,
                         env=env(), cwd=kit, creationflags=HIDDEN)
    serial = 0

    def call(method, **params):
        nonlocal serial
        serial += 1
        data = encode(dict(jsonrpc="2.0", id=serial, method=method, params=params))
        need(len(data) <= 128 << 10, "测试输入过大")
        p.stdin.write(data)
        p.stdin.flush()
        line = p.stdout.readline(4 << 20)
        need(line and line.endswith(b"\n"), "战役服务中断或回执过大")
        reply = json.loads(line)
        need(reply.get("id") == serial and "result" in reply, str(reply.get("error", "缺失战役回执"))[:950])
        return reply["result"]
    try:
        yield call
    finally:
        try:
            p.stdin.close()
        except OSError:
            pass
        try:
            p.wait(timeout=15)
        except subprocess.TimeoutExpired:
            p.kill()
            p.wait(timeout=5)
        p.stdout.close()


def projection(state):
    return {key: state.get(key) for key in ("stage", "difficulty", "story", "ending", "cleared", "credits", "finished",
                                            "next", "canRetry", "items", "stages", "last", "version")}


def visits(stage, result):
    timeline = stage["timeline"]
    trace = result.get("dialogue") or {}

    def name(index):
        return timeline[index - 1] if type(index) is int and 0 < index <= len(timeline) else "?"
    pages = [dict(frame=t, node=name(i), serial=s) for t, i, s in trace.get("pages", [])]
    buttons, choices = [], {}
    for entry in (result.get("player") or {}).get("steps", []):
        if not entry.get("page"):
            continue
        ident = name(entry["page"])
        buttons.append(dict(node=ident, widget=entry["widget"], frame=entry["frame"], passed=entry.get("passed", False)))
        if entry.get("answer") and entry.get("passed"):
            choices[ident] = entry["answer"]
    return pages, buttons, choices


def remaining(step, chosen, stage):
    """Generate new prefixes from the choices really encountered, in play order."""
    forced = step.get("answers", {})
    before = {}
    for key, actual in chosen.items():
        opts = stage["choices"].get(key, [])
        if key not in forced:
            for other in range(1, len(opts) + 1):
                if other != actual:
                    yield dict(stage=step["stage"], answers={**before, key: other})
        before[key] = actual


def available(state):
    return [s["id"] for s in state["stages"] if s["unlocked"] and not s["completed"]]


class Budget(Problem):
    pass


class Journey:
    def __init__(self, job, campaign, stages, config):
        self.job, self.kit, self.cfg = job, job.kit, config
        self.flow, self.stages = campaign, stages
        self.package = Path(job.report["build"]["file"])
        self.visited, self.picks, self.endings = set(), set(), set()
        self.tests = job.report["battles"]
        self.todo, self.scheduled = deque(), set()
        self.first = None
        self.prefix = []
        self.baseline = {}
        self.incident_inputs = {}

    def enqueue(self, plan):
        key = json.dumps(plan, sort_keys=True)
        if key not in self.scheduled:
            self.todo.append(plan)
            self.scheduled.add(key)

    def adaptive(self, stage, requested, skip):
        ids, cfg = stage["timeline"], self.cfg["stages"][stage["stage"]]
        answers = {}
        for k, v in requested.items():
            need(k in stage["choices"] and type(v) is int and 1 <= v <= len(stage["choices"][k]), f"QA.json · 选择不存在 {k} / {v}")
            answers[str(ids.index(k) + 1)] = v
        return [dict(frame=1, op="dialogue", dialogue=dict(answers=answers, delay=cfg["delay"],
                     advance=cfg["advance"], skip=skip))]

    def check_unlocks(self, state, cleared):
        rows = {s["id"]: s for s in state["stages"]}
        earlier = []
        done = self.flow["stages"]
        finished = len(cleared) == len(done) or any(x.get("finale") and x["id"] in cleared for x in done)
        need(state["finished"] == finished, "完成状态与终章条件不一致")
        for item in done:
            sid = item["id"]
            ok = sid in cleared or (not finished and set(item.get("requires", earlier)) <= cleared
                                    and match(item.get("when", []), state["story"]))
            if item.get("hidden") and not ok:
                need(sid not in rows, "提前暴露隐藏关卡 " + sid)
            else:
                need(sid in rows and ok == rows[sid]["unlocked"] and rows[sid]["completed"] == (sid in cleared),
                     "解锁或完成状态错误 " + sid)
            earlier = [sid]
        endings = self.flow.get("story", {}).get("endings", [])
        ending = next((e["id"] for e in endings if finished and match(e.get("when", []), state["story"])), None)
        need((state.get("ending") or {}).get("id") == ending, "结局条件与实际回执不一致")

    def play(self, slot, previous, step, difficulty, label, cleared):
        self.job.guard()
        if len(self.tests) >= self.cfg["maxRuns"]:
            raise Budget("已达到本次实机测试场数上限，剩余路线未验证")
        sid = step["stage"]
        stage = self.stages[sid]
        uid = len(self.tests) + 1
        row = dict(index=uid, stage=sid, label=label, difficulty=difficulty, ok=False, visits=[], route=self.prefix + [step])
        self.tests.append(row)
        self.job.progress(f"第 {uid} 场 · {label} · {stage['title']}")
        start = time.monotonic()
        with connection(self.kit, self.package) as call:
            state = call("flow.status", slot=slot)
            need(not state["running"], "档位仍在运行")
            if previous:
                need(projection(previous) == projection(state), "重新打开档位后结算或剧情发生变化")
            else:
                need(state["cleared"] == 0 and state["last"] is None, "测试档位非空")
            self.check_unlocks(state, cleared)

            def change(action, **args):
                return call("flow.change", slot=slot, version=state["version"], action=action, **args)
            if state["difficulty"] != difficulty:
                state = change("difficulty", id=difficulty)
            if step.get("retry"):
                need(state["canRetry"] and state["stage"] == sid, "失败后没有重试入口")
                state = change("retry")
            elif sid == state.get("next"):
                state = change("next")
            else:
                state = change("select", id=sid)
            need(state["stage"] == sid and state["canPlay"], "选择关卡失败 " + sid)
            self.incident_inputs.setdefault(sid, state["story"])
            inputs = step.get("inputs") or self.adaptive(stage, step.get("answers", {}), step.get("skip", False))
            frames = step.get("frames", self.cfg["stages"][sid]["frames"])
            dispatch = dict(version=state["version"], frames=frames, inputs=inputs)
            result = call("flow.play", slot=slot, **dispatch)
            visits_, buttons, choices = visits(stage, result)
            rec = result.get("last") or {}
            outcome = rec.get("outcome")
            row.update(frames=rec.get("frames", 0), outcome=outcome, choices=choices, visits=visits_, buttons=buttons,
                       before=state["story"], story=result.get("story", {}), credits=result.get("credits", 0),
                       firstClear=rec.get("firstClear"), ending=(result.get("ending") or {}).get("id"),
                       elapsed=round(time.monotonic() - start, 2), artifact=f"matches/{uid:04}.json")
            write(self.job.folder / row["artifact"], encode(dict(plan=dispatch, slot=slot, receipt=result)))
        expected = step.get("outcome", "won")
        need(outcome == expected,
             f"预计 {expected}，收到 {outcome} · {rec.get('reason','')}" +
             (" · 到达帧上限，请检查等待信号或增加本关帧数" if outcome == "quit" else ""))
        need(result["settled"] == (expected != "quit"), "结算状态不符")
        if not result.get("inputsPassed"):
            evidence = result.get("player") or {}
            errors = [v.get("error") for v in evidence.get("steps", []) if not v.get("passed")]
            raise Problem("未完成指定按钮操作 · " + str(errors[:4] or evidence.get("pending") or "无输入回执"))
        for node_id, value in step.get("answers", {}).items():
            need(choices.get(node_id) == value, f"{sid} 没有实际点选 {node_id} 的第 {value} 个选项")
        if len([b for b in buttons if b["passed"] and b["widget"].startswith("answer")]) > len(choices):
            self.job.issue("risk", "repeat-choice", "同一节点出现多次，自动路线仅能固定该节点的答案，请增设逐帧用例",
                           stage["source"].get(next(iter(choices), ""), dict(file="QA.json", line=1, node="", stage=sid)))
        need(not (result.get("dialogue") or {}).get("limited"), "本场超过 1024 次对白节点切换，轨迹不完整")
        first = outcome == "won" and sid not in cleared
        before = set(cleared)
        reward = next(s for s in state["stages"] if s["id"] == sid)["reward"] if first else 0
        need(rec["firstClear"] == first and rec["reward"] == reward and result["credits"] == state["credits"] + reward,
             "首通标记或奖励被重复发放")
        if not first:
            need(result["story"] == state["story"] and result["ending"] == state["ending"],
                 "未首通时写入了正式剧情")
        else:
            cleared.add(sid)
        need(result["cleared"] == len(cleared), "关卡完成数不符")
        self.check_unlocks(result, cleared)
        for k, v in step.get("story", {}).items():
            need(k in result["story"] and type(v) is type(result["story"][k]) and result["story"][k] == v,
                 f"剧情断言未满足 · {k} 应为 {v}，实际 {result['story'].get(k)}")
        if "ending" in step:
            need(step["ending"] == row["ending"], "结局与预期不一致")
        with connection(self.kit, self.package) as call:
            restored = call("flow.status", slot=slot)
            need(projection(result) == projection(restored), "结算后重开档位校验未通过")
        row.update(ok=True, reopened=True, replayed=sid in before)
        if outcome == "won":
            self.visited.add(sid)
        self.picks.update((sid, k, v) for k, v in choices.items())
        if row["ending"]:
            self.endings.add(row["ending"])
        self.job.flush()
        return result, row

    def failed(self, exc, sid):
        last = self.tests[-1] if self.tests else {}
        if last and not last["ok"]:
            last["error"] = str(exc)[:800]
        stage = self.stages.get(sid, {})
        node = (last.get("visits") or [{}])[-1].get("node")
        at = stage.get("source", {}).get(node, dict(file="flow.json", line=1, stage=sid, node=node or ""))
        self.job.issue("error", "battle", str(exc), at)

    def route(self, plan, label, *, auto=False, difficulty=None, baseline=False, compare=False):
        slot = "storyqa" + uuid.uuid4().hex[:18]
        difficulty = difficulty or self.cfg["difficulty"]
        state, cleared, steps = None, set(), []
        self.prefix = []
        sid = ""
        try:
            while len(steps) < len(plan) or (auto and not (state and state["finished"])):
                self.job.guard()
                options = available(state) if state else [
                    v["id"] for i, v in enumerate(self.flow["stages"])
                    if not v.get("requires", [1] if i else []) and match(v.get("when", []), self.job.defaults)]
                if len(steps) < len(plan):
                    step = dict(plan[len(steps)])
                    sid = step["stage"]
                else:
                    if not options:
                        from audit import location
                        blocked = next(v for v in self.flow["stages"] if v["id"] not in cleared)
                        loc = location(self.job.files, "flow.json", node=blocked["id"], stage=blocked["id"])
                        observed = {cond["key"]: state["story"][cond["key"]] for cond in blocked.get("when", [])}
                        details = " · 当前剧情 " + json.dumps(observed, ensure_ascii=False) if observed else ""
                        self.job.issue("error", "dead-end", label + " · 无关卡可继续且未进入终章，请检查 "
                                       + blocked["id"] + " 的 when 与 requires" + details, loc)
                        return None
                    sid = options[0]
                    step = {"stage": sid, "answers": {}}
                if auto:
                    need(sid in options, "路线重放后该关没有解锁 " + sid)
                    # Only branch at a fresh junction. A forced prefix has
                    # already queued the other available choices.
                    if len(steps) >= len(plan) and len(options) > 1:
                        for other in options[1:]:
                            self.enqueue(self.prefix + [{"stage": other, "answers": {}}])
                state, row = self.play(slot, state, step, difficulty, label, cleared)
                if baseline:
                    self.baseline[sid] = (row["story"], row["credits"], row["ending"], row["choices"])
                if compare:
                    if self.baseline.get(sid) != (row["story"], row["credits"], row["ending"], row["choices"]):
                        row["ok"] = False
                        raise Problem(f"{sid} 跳读与正常播放的选择、剧情、奖励或结局不一致")
                if auto:
                    for child in remaining(step, row["choices"], self.stages[sid]):
                        self.enqueue(self.prefix + [child])
                    step["answers"] = row["choices"]
                steps.append(step)
                self.prefix = steps.copy()
            if auto:
                need(state and state["finished"], "路线没有终点")
                self.job.report["routes"].append(dict(label=label, steps=steps, ending=(state.get("ending") or {}).get("id")))
            return steps
        except (Budget, InterruptedError):
            raise
        except Exception as exc:
            self.failed(exc, sid)
            return None

    def exercise(self):
        self.enqueue([])
        count = 0
        while self.todo:
            plan = self.todo.popleft()
            count += 1
            compare = self.cfg["compareSkip"] == "all" or (self.first is None and self.cfg["compareSkip"])
            label = "路线 " + str(count)
            path = self.route(plan, label, auto=True, baseline=compare)
            if path and compare:
                start = len(self.tests)
                skipped = self.route([dict(s, skip=True) for s in path], "跳读对照 " + str(count), compare=True)
                report = self.job.report
                # The driver can fall back to ordinary advance if no skip
                # button appears. Equal outcomes alone cannot prove coverage.
                presses = sum(1 for battle in self.tests[start:] for b in battle.get("buttons", [])
                              if b["widget"] == "skip" and b["passed"])
                if skipped and not presses:
                    self.job.issue("risk", "skip-unobserved", label + " · 跳读对照未实际触发跳读，请检查按钮或关闭跳读对照",
                                   dict(file="QA.json", line=1, node="", stage=path[0]["stage"]))
                verified = bool(skipped) and presses > 0
                report["skipCompared"] = verified and report.get("skipCompared", True)
                report.setdefault("comparisons", []).append(dict(label=label, ok=verified, presses=presses,
                                                                 normal=[b["index"] for b in self.tests[start - len(path):start]],
                                                                 skipped=[b["index"] for b in self.tests[start:]]))
            if path and not self.first:
                self.first = path
                if self.cfg["replay"]:
                    # The second play must use the original input state but may
                    # make another choice without modifying the earned timeline.
                    origin = path[0]
                    choices = self.stages[origin["stage"]]["choices"]
                    new = {}
                    for k, v in origin["answers"].items():
                        new[k] = v % len(choices[k]) + 1
                        break
                    replay = self.route([origin, dict(stage=origin["stage"], answers=new)], "重玩保护")
                    self.job.report["replayChecked"] = bool(replay)
            self.job.report["queued"] = len(self.todo)
        for case in self.cfg["cases"]:
            self.route(case["steps"], case["title"], difficulty=case.get("difficulty"))

    def coverage(self):
        missing = [sid for sid in self.stages if sid not in self.visited]
        choices = {(s, k, v) for s, stage in self.stages.items() for k, opts in stage["choices"].items()
                   for v in range(1, len(opts) + 1)}
        gaps = sorted(choices - self.picks)
        endings = {r["id"] for r in self.flow.get("story", {}).get("endings", [])}
        uncovered = sorted(endings - self.endings)
        self.job.report.update(coverage=dict(played=sorted(self.visited), missing=missing, choices=len(choices),
                               verifiedChoices=len(choices & self.picks), missingChoices=gaps,
                               endings=sorted(self.endings), missingEndings=uncovered), queued=len(self.todo))
        from audit import location
        for sid in missing:
            self.job.issue("risk", "unplayed", "未能通关 " + sid,
                           location(self.job.files, "flow.json", stage=sid, node=sid))
        for ident in uncovered:
            self.job.issue("risk", "ending", "未实测结局 " + ident,
                           location(self.job.files, "flow.json", node=ident))
        # Deep campaigns can have tens of thousands of choices. Keep a compact
        # list of every gap in coverage, with a bounded set of source links.
        if len(gaps) > 256:
            self.job.issue("risk", "unselected-total",
                           f"共 {len(gaps)} 个选项未验证，列出前 256 个。详见 report.json 的 coverage.missingChoices",
                           self.stages[gaps[0][0]]["source"][gaps[0][1]])
        for sid, k, v in gaps[:256]:
            self.job.issue("risk", "unselected", f"未验证 {k} 的第 {v} 个选项", self.stages[sid]["source"][k])
