"""Single-writer authoring session shared by the CLI and the local browser."""
from __future__ import annotations
from collections import deque
from pathlib import Path
import tempfile
import hashlib
import re
import threading
import time
from authoring import (Problem, need, compile_draft, defaults, parse, scan, snapshot, text,
                       normal_file, signature, MAX_SOURCE)
from studio import Player, OUTPUT, checked, materialize, write

COMMANDS = {"jump": "nodes", "done": "goals", "fail": "goals", "hide": "goals", "restart": "goals",
            "bubble": "bubbles", "track": "tracks", "cancelTrack": "tracks", "clip": "clips",
            "mark": "marks", "unmark": "marks", "event": "events", "signal": "signals",
            "preset": "presets", "run": "scripts", "flag": "flags"}
SIMPLE = ("again", "next", "skip", "cancel", "cut")
HOT = re.compile(r"Plugins/[^/]+/(?:logic\.lua|ui\.lua|ui\.json|game\.json|story-hud\.lua)\Z")
SOURCE = re.compile(r"(?:Missions/[a-z][a-z0-9_-]*/[A-Za-z0-9_.-]+\.(?:json|lua)|"
                    r"Library/characters\.json|QA\.json|Shared/[A-Za-z0-9_.-]+\.lua|Plugins/[A-Za-z0-9_-]+/(?:logic|ui)\.lua|"
                    r"Plugins/[A-Za-z0-9_-]+/(?:game|ui)\.json|flow\.json|Story\.json)\Z")
ERRORS = {"history mismatch": "改动会影响已经执行的逻辑或指令消耗。已保留本局，请选择预设重开。",
          "vision changes": "视野规则已变化，请重开关卡。",
          "finish input": "请先结束鼠标拖动、选点或当前输入，然后重试。",
          "restart required after": "当前模拟已经中止，需要重开关卡。"}


def readable(exc):
    msg = str(exc)
    for word, note in ERRORS.items():
        if word in msg:
            return note + "\n" + msg[:250]
    return msg[:1700]


def integer(n, low=0, high=2147483647):
    need(type(n) is int and low <= n <= high, f"请输入 {low} 到 {high} 的整数")
    return n


def ordinal(meta, channel, name):
    items = meta["ids"][channel]
    need(isinstance(name, str) and name in items, f"本关找不到 {name}")
    return items.index(name) + 1


def points_for(meta, points):
    need(isinstance(points, list) and len(points) <= 24, "最多设置 24 个断点")
    result = []
    for point in points:
        need(isinstance(point, dict), "无效的断点")
        kind, name, value = point.get("kind"), point.get("id"), point.get("value")
        if kind == "node":
            key = "story.radio:visit" + str(ordinal(meta, "nodes", name))
            value = 1
        elif kind == "flag":
            key = "story.lab:f" + str(ordinal(meta, "flags", name))
            integer(value, -2147483647)
        elif kind == "frame":
            key = "frame"
            integer(value, 1)
        elif kind == "field":
            need(isinstance(name, str) and re.fullmatch(r"[A-Za-z0-9_.-]+:[A-Za-z0-9_.-]+", name)
                 and len(name) <= 112, "需要 插件名:字段名")
            key = name
            integer(value, -2147483647)
        else:
            raise Problem("断点类型无效")
        result.append(dict(key=key, value=value))
    return result


def canonical(path, content):
    """Remove only presentation fields of the bundled stock plugins."""
    data = parse(content, path)
    hud = data.get("hud", {})
    if path == "Plugins/Beacon/game.json":
        hud.pop("storyClips", None)
    if path == "Plugins/Radio/game.json":
        hud.pop("skies", None)
        for row in hud.get("nodes", []):
            for k in ("text", "caption", "title", "shot", "voice"):
                row.pop(k, None)
            for option in row.get("options", []):
                option.pop("text", None)
        for role in hud.get("cast", {}).values():
            for k in ("name", "role", "color"):
                role.pop(k, None)
        for row in hud.get("bubbles", []):
            row.pop("text", None)
    if path == "Plugins/Goals/game.json":
        for row in hud.get("goals", []):
            for k in ("title", "hint"):
                row.pop(k, None)
    return data


def change_kind(a, b):
    if not a:
        return "start", []
    edits = sorted(k for k in set(a.files) | set(b.files) if a.files.get(k) != b.files.get(k))
    if not edits:
        return "same", edits
    if any(k not in a.files or k not in b.files or not HOT.fullmatch(k) for k in edits):
        return "restart", edits
    # Stale indices in the debug controller must never target something else.
    if a.meta["ids"] != b.meta["ids"]:
        return "restart", edits
    for k in edits:
        if k.endswith("logic.lua") or k.startswith("Plugins/Rehearsal/"):
            return "logic", edits
        if k.endswith("/game.json") and canonical(k, a.files[k]) != canonical(k, b.files[k]):
            return "logic", edits
    return "ui", edits


def ensure_kit(kit):
    for name in ("Oreo.exe", "OreoStudio.exe", "config.toml"):
        normal_file(kit / name)
    normal_file(kit / "Mods", True)


def project_dir(kit, name):
    need(isinstance(name, str) and re.fullmatch("[A-Za-z0-9][A-Za-z0-9_-]{0,47}", name), "工程文件夹名无效")
    project = kit / "Mods" / name
    normal_file(project, True)
    return project


def editable(files):
    return sorted(k for k in files if SOURCE.fullmatch(k) and ".." not in k and len(files[k]) <= MAX_SOURCE)


def preflight(kit, files, *, plan=False):
    from audit import inspect
    report = inspect(files, kit)
    error = next((i for i in report["issues"] if i["severity"] == "error"), None)
    if error:
        raise Problem(f'{error["file"]} 第 {error["line"]} 行 · {error["message"]}')
    if plan:
        from journey import policy
        policy(files, {s["stage"]: s for s in report["stages"]})
    return report


def validate_book(kit, files):
    """Every stage gets its own VM registration, even if not in today's preview."""
    preflight(kit, files, plan=True)
    _, levels, _ = defaults(files)
    first = None
    for stage in levels:
        try:
            candidate = compile_draft(files, stage, dev=True)
            points_for(candidate.meta, candidate.meta["breakpoints"])
            checked(kit, candidate)
        except Exception as exc:
            raise Problem(f"关卡 {stage} · {exc}") from exc
        public = compile_draft(files, stage, single=True)
        if first is None:
            first = public
        else:
            checked(kit, public)
    return first


class Lab:
    def __init__(self, kit, name, hidden=False, keep=False):
        self.kit = kit.resolve()
        ensure_kit(self.kit)
        self.lock = threading.RLock()
        self.player = Player(self.kit, hidden, keep)
        self.log = deque(maxlen=64)
        self.watch = True
        self.edition = 0
        self.start_id = 0
        self.last_build = None
        self.select(name)

    def create(self, name, title):
        """Validate an independent script-only starter before publishing a new folder."""
        from starter import make
        need(not self.player.running, "结束当前排练后再新建战役")
        root = self.kit / "Mods"
        raw = make(snapshot(project_dir(self.kit, "Storywatch"))[1], name, title)
        dst = root / name
        need(dst.resolve().parent == root and not dst.exists(), "工程目录已存在或不可用，请换一个名称")
        checked(self.kit, validate_book(self.kit, raw))
        with tempfile.TemporaryDirectory(dir=root, prefix="StoryNew") as tmp:
            new = Path(tmp) / name
            materialize(new, raw)
            need(new.resolve().parent == Path(tmp).resolve() and not dst.exists(), "同名目录已经存在")
            new.rename(dst)
        self.select(name)
        return self.note("已新建独立脚本战役 · " + name)

    def add_stage(self, name, title, previous, volume=""):
        """Check a new level first. Publish its flow entry last, after the level exists."""
        from starter import chapter
        need(not self.player.running, "请先结束排练")
        raw = snapshot(self.project)[1]
        changes = chapter(raw, name, title, previous, volume)
        folder = self.project / "Missions"
        target = folder / name
        need(not target.exists(), "该关卡文件夹已经存在，请更换编号")
        merged = {**raw, **changes}
        checked(self.kit, validate_book(self.kit, merged))
        originals = ("Plugins/Tactics/game.json", "flow.json")
        backup = self.kit / OUTPUT / "StoryBackups" / self.project.name / signature(raw)
        need(backup.resolve().is_relative_to(self.kit), "备份目录异常")
        materialize(backup, {p: raw[p] for p in originals})
        prefix = "Missions/" + name + "/"
        parts = {p[len(prefix):]: b for p, b in changes.items() if p.startswith(prefix)}
        with tempfile.TemporaryDirectory(dir=self.kit / "Mods", prefix="StoryChapter") as tmp:
            incoming = Path(tmp) / name
            materialize(incoming, parts)
            need(snapshot(self.project)[1] == raw, "工程同时被其他程序修改，请重新读取后再添加")
            folder.mkdir(exist_ok=True)
            normal_file(folder, True)
            need(not target.exists(), "同名目录已经存在")
            incoming.rename(target)
            done = []
            try:
                for rel in originals:
                    need((self.project / rel).read_bytes() == raw[rel], "外部文件已变化，创建关卡已取消")
                    write(self.project / rel, changes[rel])
                    done.append(rel)
            except Exception:
                for rel in reversed(done):
                    if (self.project / rel).read_bytes() == changes[rel]:
                        write(self.project / rel, raw[rel])
                if snapshot(target)[1] == parts:
                    target.rename(incoming)
                raise
        self.stage = name
        self.points_overridden = False
        self.refresh(True)
        return self.note("已建立关卡 · " + title + " · 可直接排练，原文件已备份")

    def note(self, msg, kind="ok"):
        self.log.appendleft({"when": time.strftime("%H:%M:%S"), "kind": kind, "text": str(msg)[:1700]})
        return msg

    def select(self, name):
        project = project_dir(self.kit, name)
        need(not self.player.running, "切换工程前请结束排练")
        self.project = project
        self.test = None
        self.overrides = {}
        self.active = self.pending = self.cache = self.seen = self.last_build = None
        self.stage = self.difficulty = None
        self.points = []
        self.points_overridden = False
        self.error = ""
        self.change = ""
        self.debounce = None
        self.dirty = False
        self.edition += 1
        try:
            self.refresh()
            self.note("已打开 " + name)
        except Exception as e:
            self.error = readable(e)
            self.note(self.error, "error")

    def read(self, stage=None, difficulty=None, force=False):
        cache = snapshot(self.project, None if force else self.cache)
        self.cache = cache
        self.seen = cache[0]
        self.debounce = None
        draft = compile_draft(cache[1], stage, difficulty, dev=True, story=self.overrides.get(stage))
        points_for(draft.meta, draft.meta["breakpoints"])
        return draft

    def refresh(self, force=False):
        candidate = self.read(self.stage, self.difficulty, force)
        self.stage, self.difficulty = candidate.meta["stage"], candidate.meta["difficulty"]
        self.pending = candidate
        self.edition += 1
        if not self.active and not self.points_overridden:
            self.points = candidate.meta["breakpoints"]
        self.change, _ = change_kind(self.active, candidate)
        self.error = ""
        return candidate

    def start(self, args):
        stage = args.get("stage", self.stage)
        difficulty = args.get("difficulty", self.difficulty)
        candidate = self.read(stage, difficulty, True)
        need(type(args.get("size", "1280x720")) is str, "无效的窗口尺寸")
        size = args.get("size", "1280x720")
        need(size in ("1024x768", "1280x720", "1366x768", "1600x900", "1920x1080"), "无效的窗口尺寸")
        seed = integer(args.get("seed", 1592590337), 1)
        points = args.get("points", candidate.meta["breakpoints"])
        bp = points_for(candidate.meta, points)
        entry = args.get("entry")
        if entry:
            need(isinstance(entry, dict) and entry.get("op") in ("jump", "preset"), "入口需要节点或预设")
            ordinal(candidate.meta, COMMANDS[entry["op"]], entry.get("id"))
        checked(self.kit, candidate)
        # Do not close an existing run before validating its replacement.
        self.stop()
        self.pending = candidate
        self.stage, self.difficulty = candidate.meta["stage"], candidate.meta["difficulty"]
        self.player.start(candidate, bp, seed, tuple(map(int, size.split("x"))))
        self.active = candidate
        self.start_id += 1
        self.points = points
        self.edition += 1
        self.error = ""
        self.change = "same"
        self.dirty = False
        self.note(f"源工程开局 · {self.stage} / {self.difficulty} · 种子 {seed}")
        if entry:
            # Wait for all plugins to complete on_start before firing the cue.
            self.player.until(lambda v: v["frame"] >= 1 or v["faults"])
            self.send(entry)
        return "排练已启动"

    def stop(self):
        if self.player.proc:
            self.player.close()
            self.note("已关闭本次排练" if not self.player.forced else "子进程未响应，已结束本次排练",
                      "warn" if self.player.forced else "ok")
        self.active = None
        self.change = "start"
        self.dirty = False
        self.edition += 1
        return "排练已结束"

    def apply(self, force=False):
        try:
            candidate = self.refresh(force)
            kind, paths = change_kind(self.active, candidate)
            if not self.player.running:
                self.active = None
                self.change = "start"
                checked(self.kit, candidate)
                return self.note("源文件检查通过 · 可直接开局")
            if kind == "same":
                return self.note("当前关卡内容已是最新")
            if kind == "restart" or self.dirty:
                self.change = "restart"
                return self.note("地图、素材、插件结构或调试索引已变更 · 请重开本关", "warn")
            checked(self.kit, candidate)
            work = self.player.work / "Mods" / "StoryTest"
            try:
                materialize(work, {k: candidate.files[k] for k in paths})
                v = self.player.ask(kind)
            except Exception as problem:
                # A timeout is ambiguous. Freeze automatic reload until restart.
                if "超时" in str(problem):
                    self.dirty = True
                try:
                    materialize(work, {k: self.active.files[k] for k in paths})
                except Exception:
                    self.dirty = True
                    raise
                raise Problem(candidate.explain(problem)) from problem
            self.active = candidate
            self.change = "same"
            return self.note(v["ack"]["message"] + " · 第 " + str(v["frame"]) + " 帧")
        except Exception as exc:
            self.error = readable(exc)
            self.change = "restart" if self.dirty or "history mismatch" in self.error else "error"
            self.note(self.error, "error")
            raise

    def observe(self):
        """Poll outside the game. A multi-file save is validated as a single snapshot."""
        if not self.watch or not self.lock.acquire(blocking=False):
            return
        try:
            now = time.monotonic()
            listing = scan(self.project)
            if listing == self.seen:
                self.debounce = None
                return
            if not self.debounce or self.debounce[0] != listing:
                self.debounce = listing, now
            elif now - self.debounce[1] >= .38:
                self.seen = listing
                self.debounce = None
                self.apply()
        except Exception as exc:
            msg = readable(exc)
            if msg != self.error:
                self.note(msg, "error")
                self.error = msg
        finally:
            self.lock.release()

    def send(self, args):
        need(self.active and self.player.running, "尚未开局")
        need(not self.dirty, "排练进程未确认上次操作，请重开关卡")
        meta = self.active.meta
        name = args.get("op")
        tag = args.get("id")
        value = args.get("value", 0)
        if name in SIMPLE:
            value = 0
        elif name == "choice":
            value = integer(value, 1, 3)
        elif isinstance(name, str) and name in COMMANDS:
            i = ordinal(meta, COMMANDS[name], tag)
            if name == "flag":
                name += str(i)
                integer(value, -2147483647)
            else:
                value = i
        else:
            raise Problem("没有这条排练指令")
        self.player.ask("send", name=name, arg=value)
        return self.note("已执行 · " + args["op"] + " " + str(tag if tag else value or ""))

    def export(self):
        files = snapshot(self.project)[1]
        from book import publish
        preflight(self.kit, files)
        self.last_build = publish(self.kit, self.project, files, points=points_for)
        b = self.last_build
        return self.note(f"已校验 {b['stages']} 关 · 复用 {b['reused']} 关 · " + Path(b["file"]).name)

    def source(self, name):
        need(isinstance(name, str) and SOURCE.fullmatch(name) and ".." not in name, "只能编辑工程内现有的 JSON 或 Lua")
        raw = snapshot(self.project)[1]
        need(name in editable(raw), "源文件不存在或超过 256 KiB")
        value = raw[name]
        return {"file": name, "hash": hashlib.sha256(value).hexdigest(), "text": text(value, name)}

    def save(self, args):
        current = self.source(args.get("file"))
        name = current["file"]
        value = args.get("text")
        need(isinstance(value, str) and "\0" not in value, "需要 UTF-8 文本")
        need(args.get("base") == current["hash"], "文件已在外部更改，请先复制草稿并重新读取")
        value = value.replace("\r\n", "\n").replace("\r", "\n")
        old = (self.project / name).read_bytes()
        if b"\r\n" in old:
            value = value.replace("\n", "\r\n")
        data = value.encode("utf8")
        need(len(data) <= MAX_SOURCE, "文件超过 256 KiB")
        raw = snapshot(self.project)[1]
        selected = self.stage
        structured = args.get("structured") is True
        if structured:
            need(name in ("flow.json", "Library/characters.json", "QA.json"), "不支持此配置文件")
            need(not self.player.running, "请先结束当前排练，再保存战役结构")
        if structured or name == "QA.json":
            preflight(self.kit, {**raw, name: data}, plan=True)
        if name.startswith("Missions/"):
            selected = name.split("/")[1]
        candidate = compile_draft({**raw, name: data}, selected, self.difficulty, dev=True)
        points_for(candidate.meta, candidate.meta["breakpoints"])
        checked(self.kit, candidate)
        if old != data:
            backup = self.kit / OUTPUT / "StoryBackups" / self.project.name / current["hash"] / name
            # All components are generated except the validated relative source.
            need(backup.resolve().is_relative_to(self.kit), "备份目录异常")
            need(old == raw[name] and hashlib.sha256(old).hexdigest() == current["hash"], "源文件已变化，保存取消")
            write(backup, old)
            need(self.source(name)["hash"] == current["hash"], "文件已在外部更改，已保留外部版本")
            write(self.project / name, data)
            self.note("已保存 · " + name)
        msg = "文件已保存"
        if self.watch or structured:
            try:
                msg = self.apply(True)
            except Exception as exc:
                msg = "源文件已保存，当前排练保留上一版 · " + readable(exc)
        return {"hash": hashlib.sha256(data).hexdigest(), "message": msg}

    def status(self):
        if self.player.proc and not self.player.running and self.active:
            code = self.player.proc.returncode
            self.note("游戏进程已结束 · " + str(code), "warn" if code else "ok")
            if code:
                self.error = self.player.tail()
            self.stop()
        meta = (self.active or self.pending)
        projects = [d.name for d in sorted((self.kit / "Mods").iterdir())
                    if re.fullmatch("[A-Za-z0-9][A-Za-z0-9_-]{0,47}", d.name) and (d / "Story.json").is_file()]
        return dict(project=self.project.name, projects=projects or [self.project.name], root=str(self.project),
                    live=self.player.running, session=self.start_id, meta=meta.meta if meta else {},
                    pending=self.pending.meta if self.pending else {}, version=self.edition,
                    files=editable(self.cache[1]) if self.cache else [], auto=self.watch,
                    state=self.player.poll() if self.player.running else {}, change=self.change,
                    qa=self.test.state() if self.test else {}, overrides=self.overrides.get(self.stage, {}),
                    points=self.points, log=list(self.log)[:20], error=self.error, build=self.last_build)

    @property
    def testing(self):
        return bool(self.test and self.test.busy)

    def test_campaign(self, req):
        from qa import Job
        need(not self.testing, "全战役测试正在进行")
        need(not self.player.running, "请先结束当前排练，以免争用游戏资源")
        case = None
        if req.get("index") is not None:
            need(self.test is not None, "没有实机测试记录")
            case = self.test.recipe(req["index"])
        files = snapshot(self.project)[1]
        if case and signature(files) != case["revision"]:
            need(req.get("current") is True, "工程已经变化。请用当前版本重新测试这条路线。")
        self.test = Job(self.kit, self.project, files, replay=case)
        self.test.begin()
        return self.note("后台静音测试已开始，使用独立测试档位")

    def preview_story(self, req):
        need(not self.player.running, "请先停止本次排练")
        sid = req.get("stage")
        values = req.get("values")
        need(sid == self.stage and isinstance(values, dict), "排练关卡已变化，请刷新")
        files = snapshot(self.project)[1]
        candidate = compile_draft(files, sid, self.difficulty, dev=True, story=values)
        checked(self.kit, candidate)
        self.overrides[sid] = values
        self.refresh(True)
        return self.note("已设置本次排练的起始剧情" if values else "已恢复本关排练初始值")

    def command(self, req):
        need(isinstance(req, dict), "请求格式错误")
        with self.lock:
            action = req.get("action")
            if action == "status":
                state = self.status()
                if req.get("version") == state["version"]:
                    for key in ("meta", "pending", "files", "projects"):
                        state.pop(key, None)
                return state
            if action == "audit":
                from audit import condensed, inspect
                return condensed(inspect(snapshot(self.project)[1], self.kit))
            if action == "historyQA":
                from records import history
                return history(self.kit, self.project)
            if action == "showQA":
                from records import Record
                need(not self.testing, "当前测试尚未结束")
                self.test = Record(self.kit, self.project, req.get("id"))
                return self.note("已打开报告 · " + self.test.report["created"])
            if action == "qa":
                return self.test_campaign(req)
            if action == "cancelQA":
                need(self.testing, "当前没有测试")
                self.test.cancel()
                return self.note("本场结束后停止，不再开启新对局")
            if action in ("select", "new", "chapter", "start", "export", "check", "previewStory"):
                need(not self.testing, "请等后台测试结束，或先停止测试")
            if action == "previewStory":
                return self.preview_story(req)
            if action == "load":
                return self.source(req.get("file"))
            if action == "save":
                return self.save(req)
            if action == "new":
                return self.create(req.get("project"), req.get("title"))
            if action == "chapter":
                return self.add_stage(req.get("id"), req.get("title"), req.get("previous"), req.get("volume", ""))
            if action == "select":
                self.select(req.get("project"))
                return "工程已切换"
            if action == "watch":
                need(type(req.get("enabled")) is bool, "需要勾选状态")
                self.watch = req["enabled"]
                return self.note("已开启保存即重载" if self.watch else "已暂停自动重载")
            if action == "choose":
                need(not self.player.running, "修改排练关卡需要结束当前排练")
                aim = self.read(req.get("stage"), req.get("difficulty"), True)
                self.stage, self.difficulty = aim.meta["stage"], aim.meta["difficulty"]
                self.points_overridden = False
                self.points = aim.meta["breakpoints"]
                self.pending = aim
                self.error = ""
                self.edition += 1
                return "关卡已切换"
            if action == "start":
                return self.start(req)
            if action == "stop":
                return self.stop()
            if action == "apply":
                return self.apply(True)
            if action == "export":
                return self.export()
            if action == "check":
                result = checked(self.kit, validate_book(self.kit, snapshot(self.project)[1]))
                return self.note("全卷注册检查通过 · " + result["report"].strip().splitlines()[-1])
            if action == "send":
                return self.send(req)
            if action == "break":
                need(self.active or self.pending, "请先修复源文件")
                bp = points_for((self.active or self.pending).meta, req.get("points"))
                if self.player.running:
                    self.player.ask("break", points=bp)
                self.points_overridden = True
                self.points = req["points"]
                return self.note(f"已设置 {len(bp)} 个断点")
            if action in ("play", "pause", "step", "capture", "restore"):
                args = {"arg": integer(req.get("slot"), 1, 8)} if action in ("capture", "restore") else {}
                s = self.player.ask(action, **args)
                return self.note(s["ack"]["message"] + ("" if action in ("capture", "restore") else " · 帧 " + str(s["frame"])))
            raise Problem("未识别的页面操作")
