"""Local-only preview tools. Author files are inputs; each run owns a private copy."""
from __future__ import annotations
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import tempfile
import time
from authoring import HERE, Problem, need, normal_file, encode, text

HIDDEN = getattr(subprocess, "CREATE_NO_WINDOW", 0)
OUTPUT = "StudioOutput"
VOLUME = ("VoiceVolume=0", "SoundVolume=0", "ScoreVolume=0", "MusicVolume=0", "InGameMusic=no")


def env():
    inherited = os.environ.copy()
    for k in list(inherited):
        if k.startswith(("OREO_STUDIO_", "OREO_LUA_SYNC_", "VERA20K_SPAWN_", "OREO_STORY_")) or k in {
                "RA2_DIR", "RA2_QUICKPLAY", "VERA20K_REQUIRE_RETAIL_ASSETS"}:
            inherited.pop(k)
    inherited["OREO_STUDIO_VOICE_VOLUME"] = "0"
    return inherited


def write(path, data):
    """Publish a complete file or leave the old one in place."""
    path.parent.mkdir(exist_ok=True, parents=True)
    with tempfile.NamedTemporaryFile(dir=path.parent, prefix=".stage-", delete=False) as f:
        tmp = Path(f.name)
        f.write(data)
    try:
        for attempt in range(10):
            try:
                os.replace(tmp, path)
                return
            except PermissionError:
                if attempt == 9:
                    raise
                time.sleep(.03)
    finally:
        tmp.unlink(missing_ok=True)


def materialize(root, files):
    for n, data in files.items():
        path = root / n
        need(path.resolve().is_relative_to(root.resolve()), "输出路径必须属于暂存目录")
        write(path, data)


def tool(kit, project):
    return [str(kit / "OreoStudio.exe"), "--mod", str(project), "--game", str(kit / "Oreo.exe")]


def checked(kit, draft, export=False, *, destination=None):
    normal_file(kit / "Mods", True)
    need(not export or "Plugins/Rehearsal/logic.lua" not in draft.files, "不能导出调试插件")
    with tempfile.TemporaryDirectory(dir=kit / "Mods", prefix="StoryBuild") as folder:
        # When the caller owns a destination we can use a standalone Forge project.
        # Its output (including the native chunk cache) then lives beside Source
        # inside this temporary directory rather than in the player's StudioOutput.
        project = Path(folder) if destination is None else Path(folder) / "Source"
        materialize(project, draft.files)
        if destination is None:
            command = tool(kit, project)
        else:
            need(export, "临时导出目标只能在构建时指定")
            command = [str(kit / "OreoStudio.exe"), "--mod", str(project)]
        check = subprocess.run(command + ["--story-check", "--json"], cwd=kit, env=env(), timeout=75,
                               capture_output=True, creationflags=HIDDEN)
        try:
            doc = json.loads(check.stdout)
        except ValueError:
            doc = {}
        if check.returncode or not doc.get("ok"):
            msg = doc.get("error") or (check.stderr + check.stdout).decode("utf8", "replace")
            raise Problem(draft.explain(msg or "原生工坊未返回检查结果"))
        if not export:
            return doc

        def rpc(i, name, params=None):
            return encode(dict(jsonrpc="2.0", id=i, method=name, params=params or {}))
        # Revision is read from the same isolated snapshot used for validation.
        with subprocess.Popen(command + ["--serve"], cwd=kit, env=env(), stdin=subprocess.PIPE,
                              stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, creationflags=HIDDEN) as p:
            def call(i, name, params=None):
                p.stdin.write(rpc(i, name, params))
                p.stdin.flush()
                line = p.stdout.readline()
                need(line, "工坊构建服务已关闭")
                result = json.loads(line)
                need(result.get("id") == i and "result" in result,
                     draft.explain(result.get("error", "构建服务未确认操作")))
                return result["result"]
            try:
                revision = call(1, "project.index")["revision"]
                pkg = call(2, "pack.build", dict(base=revision))
                receipt = call(3, "pack.verify", dict(id=pkg["id"]))
                need(pkg["verified"] and receipt["verified"] and receipt["id"] == pkg["id"], "战役包校验失败")
            finally:
                p.stdin.close()
                try:
                    p.wait(timeout=12)
                except subprocess.TimeoutExpired:
                    p.kill()
        if destination is not None:
            source = Path(pkg["path"])
            normal_file(source)
            need(source.resolve().is_relative_to((Path(folder) / OUTPUT).resolve()), "导出结果不在本次原生构建目录中")
            with source.open("rb") as reader, destination.open("xb") as writer:
                shutil.copyfileobj(reader, writer, length=1 << 20)
            pkg["path"] = str(destination)
        return pkg


def release(kit, project, draft):
    import hashlib
    pkg = checked(kit, draft, True)
    need(re.fullmatch("[a-f0-9]{64}", pkg["id"]), "工坊未返回有效的包编号")
    content = Path(pkg["path"]).read_bytes()
    need(hashlib.sha256(content).hexdigest() == pkg["id"], "工坊产物已改变")
    filename = kit / "Builds" / f"{project.name}-{pkg['id'][:16]}.oreopak"
    if not filename.is_file():
        filename.parent.mkdir(exist_ok=True)
        with filename.open("xb") as f:
            f.write(content)
    need(filename.read_bytes() == content, "发现同名不同内容的战役包，保留原文件")
    return filename, pkg


def profile(kit):
    cfg = text((kit / "config.toml").read_bytes(), "config.toml")
    match = re.search(r'''(?m)^\s*ra2_dir\s*=\s*("(?:[^"\\]|\\.)*"|'[^']*')''', cfg)
    need(match, "请在 config.toml 设置原版游戏路径 ra2_dir")
    value = match[1]
    folder = Path(json.loads(value) if value[0] == '"' else value[1:-1])
    if not folder.is_absolute():
        folder = kit / folder
    need(folder.is_dir(), "未找到原版数据 · " + str(folder))
    return ('[paths]\nra2_dir = ' + json.dumps(folder.resolve().as_posix(), ensure_ascii=False) + '\nsettings_dir = "."\n').encode("utf8")


def setup(kit, work, draft, seed, size):
    need(1 <= seed <= 2147483647 and size in [(1024, 768), (1280, 720), (1366, 768), (1600, 900), (1920, 1080)], "无效的窗口尺寸或地图种子")
    width, height = size
    normal_file(work, True)
    materialize(work / "Mods" / "StoryTest", draft.files)
    write(work / "config.toml", profile(kit))
    original = (HERE / "offline.ini").read_text(encoding="utf8")
    spawn = original.replace("Seed=1592590337", "Seed=" + str(seed)).replace("Bases=No", "Bases=Yes").replace("Credits=0", "Credits=10000")
    need(all(v in spawn.splitlines() for v in VOLUME), "隔离对局必须静音")
    write(work / "spawn.ini", spawn.encode())
    write(work / "spawnmap.ini", draft.files["Maps/" + draft.meta["map"]])
    prefs = ("[Intro]\nPlay=no\n[Audio]\n" + "\n".join(VOLUME) +
             f"\n[Video]\nScreenWidth={width}\nScreenHeight={height}\nWindowed=yes\n[VERA]\nGameResolution={width}x{height}\nFullScreen=no\n")
    for n in ("VERA.INI", "RA2MD.ini"):
        write(work / n, prefs.encode())


class Player:
    """One muted, single-player child. Commands are serialized by the owner."""

    def __init__(self, kit, hidden=False, keep=False):
        self.kit = kit.resolve()
        self.hidden = hidden
        self.keep = keep
        self.proc = None
        self.work = None
        self.last = {}
        self.serial = 0
        self.forced = False

    @property
    def running(self):
        return self.proc is not None and self.proc.poll() is None

    def start(self, draft, points=(), seed=1592590337, size=(1280, 720)):
        need(not self.running, "请先停止上一场排练")
        self.close()
        output = self.kit / OUTPUT
        output.mkdir(exist_ok=True)
        normal_file(output, True)
        self.work = Path(tempfile.mkdtemp(prefix="Play-Story-", dir=output))
        self.last = {}
        self.serial = 0
        self.forced = False
        try:
            setup(self.kit, self.work, draft, seed, size)
            settings = env()
            settings.update(OREO_STUDIO_PREVIEW="1", OREO_STORY_LAB="1", RUST_LOG="info,gameplay=info,ext_module=info")
            if self.hidden:
                settings["VERA20K_SPAWN_HIDDEN_WINDOW"] = "1"
            self._issue("break", points=points)
            with (self.work / "engine.log").open("wb") as log:
                self.proc = subprocess.Popen([str(self.kit / "Oreo.exe"), "--mod", "StoryTest", "-WIN", "-SPAWN"],
                                             cwd=self.work, env=settings, stdin=subprocess.DEVNULL, stdout=log,
                                             stderr=subprocess.STDOUT, creationflags=HIDDEN)
            self.until(lambda s: (s.get("ack") or {}).get("serial") == 1, 120, "等候首帧")
            need(self.last["ack"]["ok"], self.last["ack"]["message"])
            return self.last
        except BaseException:
            self.close()
            raise

    def tail(self):
        for name in ("logs/ra2.log", "engine.log"):
            log = self.work / name
            if log.is_file() and log.stat().st_size:
                with log.open("rb") as f:
                    f.seek(max(0, log.stat().st_size - 4096))
                    return f.read().decode("utf-8", "replace")[-1280:]
        return ""

    def poll(self):
        if self.work:
            try:
                self.last = json.loads((self.work / "rehearse.json").read_bytes())
            except (FileNotFoundError, PermissionError, ValueError):
                pass
        return self.last

    def until(self, condition, seconds=8, label="等候引擎"):
        end = time.monotonic() + seconds
        while True:
            if not self.running:
                raise Problem(f"排练已结束 · {self.proc.returncode if self.proc else '未启动'}\n" + self.tail())
            current = self.poll()
            if current and condition(current):
                return current
            if time.monotonic() > end:
                raise Problem(f"{label}超时 · 请检查游戏菜单或重开排练\n" + self.tail())
            time.sleep(.018)

    def _issue(self, op, **args):
        self.serial += 1
        data = encode(dict(serial=self.serial, op=op, **args))
        need(len(data) <= 8192, "排练请求过长")
        write(self.work / "rehearse.in", data)

    def ask(self, op, **args):
        need(self.running, "请先从源文件开局")
        before = self.poll()
        orders = before.get("vars", {}).get("story.lab:orders", 0)
        self._issue(op, **args)
        s = self.until(lambda v: (v.get("ack") or {}).get("serial") == self.serial,
                       60 if op in ("restore", "capture", "logic", "ui") else 8, "排练指令")
        need(s["ack"]["ok"], s["ack"]["message"])
        if op == "send":
            s = self.until(lambda v: v["vars"].get("story.lab:orders", 0) > orders or v["faults"], 8, "执行排练指令")
            need(not s["faults"], " · ".join(s["faults"]))
            need(s["vars"].get("story.lab:result", 0) > 0, "当前剧情状态不支持这条命令 · " + args["name"])
        if op == "step":
            s = self.until(lambda v: v["paused"] and v["frame"] > before["frame"], 6, "逐帧")
        return s

    def close(self):
        if self.running:
            try:
                self._issue("close")
                self.proc.wait(timeout=6)
            except (subprocess.TimeoutExpired, OSError):
                if self.running:
                    self.forced = True
                    self.proc.terminate()
                    self.proc.wait(timeout=8)
        self.proc = None
        if self.work and not self.keep:
            if self.work.resolve().parent == self.kit / OUTPUT and self.work.name.startswith("Play-Story-"):
                shutil.rmtree(self.work, ignore_errors=True)
            self.work = None
