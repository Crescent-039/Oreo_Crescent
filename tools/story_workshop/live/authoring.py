"""Assemble immutable workshop inputs. No game or Lua code runs in this module."""
from __future__ import annotations
import copy
import hashlib
import json
import re
import stat
from dataclasses import dataclass
from pathlib import Path

HERE = Path(__file__).resolve().parent
OWNER = "Plugins/Beacon"
RADIO = "Plugins/Radio"
GOALS = "Plugins/Goals"
TACTICS = "Plugins/Tactics"
FLOW = "flow.json"
LAB = "Plugins/Rehearsal"
RESERVED = {".git", "StudioOutput", ".cache", "Builds", "__pycache__", ".vscode"}
KEY = re.compile(r"[a-zA-Z][a-zA-Z0-9_.-]{0,47}\Z", re.ASCII)
STAGE = re.compile(r"[a-z][a-z0-9_-]{0,47}\Z", re.ASCII)
MAX_SOURCE = 256 * 1024
MAX_ASSETS = 2 << 30


class Problem(ValueError):
    """Author-facing diagnostics. Never use invalid input to launch a partial project."""


def need(ok, message):
    if not ok:
        raise Problem(message)


def normal_file(p, folder=False):
    s = p.lstat()
    need(not stat.S_ISLNK(s.st_mode) and not getattr(s, "st_file_attributes", 0) & 0x400
         and (stat.S_ISDIR(s.st_mode) if folder else stat.S_ISREG(s.st_mode)),
         f"要求普通文件或目录，不能用符号链接或重解析点 · {p.name}")
    return s


def plain_name(name, ext):
    return isinstance(name, str) and KEY.fullmatch(name) and ".." not in name and name.endswith(ext)


def key(v, what):
    need(isinstance(v, str) and KEY.fullmatch(v), f"{what} 编号无效 · {v!r}")
    return v


def scan(root: Path):
    """A metadata-only pass for debounce. The full read checks paths again."""
    inventory = {}
    size = 0

    def visit(p, depth):
        nonlocal size
        normal_file(p, True)
        need(depth <= 6, "文件夹嵌套超过六层")
        for f in sorted(p.iterdir()):
            if f.name.startswith(".") or f.name in RESERVED or f.name.endswith(("~", ".swp", ".tmp", ".bak")):
                continue
            name = f.relative_to(root).as_posix()
            need("\\" not in name and ":" not in name and len(name) <= 240, f"路径不符合工程约定 · {name}")
            if stat.S_ISDIR(f.lstat().st_mode):
                visit(f, depth + 1)
                continue
            info = normal_file(f)
            size += info.st_size
            need(len(inventory) < 32768 and size <= MAX_ASSETS and info.st_size <= 128 << 20,
                 "工程超过 32768 个文件、2 GiB 总量或单个素材超过 128 MiB")
            inventory[name] = info.st_size, info.st_mtime_ns
    visit(root, 0)
    need(len(inventory) == len({x.lower() for x in inventory}), "工程含大小写冲突路径")
    return inventory


def snapshot(root, cache=None):
    before = scan(root)
    files = {}
    for n, stamp in before.items():
        if cache and cache[0].get(n) == stamp:
            files[n] = cache[1][n]
        else:
            files[n] = (root / n).read_bytes()
    need(scan(root) == before, "写入仍在进行，等待本次保存完成")
    return before, files


def text(data, path):
    try:
        return data.decode("utf-8-sig").replace("\r\n", "\n")
    except UnicodeError as e:
        raise Problem(f"{path} · 请保存为 UTF-8") from e


def parse(data, path):
    def obj(pairs):
        result = {}
        for k, v in pairs:
            need(k not in result, f"{path} · 重复的键 {k}")
            result[k] = v
        return result
    try:
        return json.loads(text(data, path), object_pairs_hook=obj)
    except json.JSONDecodeError as e:
        raise Problem(f"{path} 第 {e.lineno} 行第 {e.colno} 列 · {e.msg}") from e


def encode(data):
    return (json.dumps(data, ensure_ascii=False, allow_nan=False, separators=(",", ":")) + "\n").encode("utf-8")


def signature(files):
    h = hashlib.sha256()
    for name in sorted(files):
        h.update(name.encode() + b"\0" + hashlib.sha256(files[name]).digest())
    return h.hexdigest()


def by_id(rows, path):
    need(isinstance(rows, list), path + " 应为数组")
    index = {}
    for row in rows:
        need(isinstance(row, dict), path + " 每项都应是对象")
        name = key(row.get("id"), path)
        need(name not in index, f"{path} · 重复编号 {name}")
        index[name] = row
    return index


def defaults(files):
    need(FLOW in files, "缺少 flow.json，请打开战役源工程")
    flow = parse(files[FLOW], FLOW)
    need(isinstance(flow, dict) and flow.get("plugin") == "ice.beacon", "此版使用十七站的关卡插件接口，flow.plugin 应为 ice.beacon")
    stages = by_id(flow.get("stages"), "flow.stages")
    diffs = by_id(flow.get("difficulties"), "flow.difficulties")
    need(1 <= len(stages) <= 128 and 1 <= len(diffs) <= 16, "战役需要 1 到 128 关和 1 到 16 种难度")
    for name in stages:
        need(STAGE.fullmatch(name), f"关卡编号只允许小写英文、数字、短横线与下划线 · {name}")
    return flow, stages, diffs


def read_config(files, name, default, kind=dict):
    data = parse(files[name], name) if name in files else default
    need(isinstance(data, kind), f"{name} 的顶层格式不正确")
    return data


class Source:
    """Join local closures with a line table, without loadfile or evaluating user Lua."""

    def __init__(self):
        self.parts = []
        self.lines = []
        self.pos = 1

    def append(self, code, source=None):
        cooked = code.rstrip("\n") + "\n"
        end = self.pos + cooked.count("\n")
        if source:
            self.lines.append((self.pos, end, source))
        self.parts.append(cooked)
        self.pos = end

    def finish(self):
        return "".join(self.parts).encode("utf-8")


@dataclass
class Draft:
    files: dict
    meta: dict
    lines: list

    origins: dict

    def explain(self, error):
        msg = str(error)

        def at(label):
            return label + " · " + msg[:780]
        clip = re.search(r"storyClips\[(\d+)\]", msg)
        if clip:
            return at(self.origins.get("clip:" + clip[1], "chapter.json"))
        node = re.search(r'story\.radio / "([^"]+)"', msg)
        if node:
            return at(self.origins.get("shot:" + node[1], self.origins.get("node:" + node[1], RADIO + "/game.json")))
        item = re.search(r"(?: at |unknown story node: )([A-Za-z0-9_.-]+)", msg)
        if item and "story.radio" in msg:
            return at(self.origins.get("node:" + item[1], RADIO + "/game.json"))
        fault = re.search(r"unknown (?:actor or group|shot|location|group|track|dialogue|objective|speaker|scene|timeout scene|command|startup scene) ([A-Za-z0-9_.-]+)", msg)
        if fault and self.origins.get("call:" + fault[1]):
            return at(self.origins["call:" + fault[1]])
        if "ice.beacon" in msg or "Beacon/logic" in msg:
            for m in re.finditer(r":(\d+):", msg):
                lineno = int(m[1])
                for start, end, label in self.lines:
                    if start <= lineno < end:
                        return at(f"{label} 第 {lineno-start+1} 行")
        for folder, ident in [(TACTICS, "story.tactics"), (GOALS, "story.goals"), (RADIO, "story.radio")]:
            if ident + "/simulation.lua" in msg:
                return at(folder + "/logic.lua")
        return msg[:1000]


def local_modules(files, stage):
    """Optional shared scripts are linked only into the missions that opt in."""
    path = f"Missions/{stage}/chapter.json"
    scripts = read_config(files, path, {}).get("shared", [])
    need(isinstance(scripts, list) and len(scripts) <= 48 and all(plain_name(n, ".lua") for n in scripts)
         and len(set(scripts)) == len(scripts), path + " · shared 需要不重复的 Lua 文件名数组")
    return scripts


def sources(files, stage_ids, dev):
    header = read_config(files, "Story.json", {})
    need(header.get("schema", 1) == 1, "Story.json 目前只接受 schema 1")
    shared = header.get("shared", [])
    need(isinstance(shared, list) and len(shared) <= 48, "Shared 最多声明 48 个文件")
    src = Source()
    path = OWNER + "/logic.lua"
    src.append('local chapterFlow=Plugin.data("flow")\nlocal chapterID=chapterFlow and chapterFlow.stage or "' + stage_ids[0] + '"')
    src.append('local chapter=Plugin.data("chapter_"..chapterID) or {}\nlocal chapterEnemy')
    src.append(text((HERE / "campaign.lua").read_bytes(), "campaign.lua"), "Tools/live/campaign.lua")
    src.append('if chapter.mode=="script" then')
    src.append(text((HERE / "scripted.lua").read_bytes(), "scripted.lua"), "Tools/live/scripted.lua")
    src.append("else")
    src.append(text(files[path], path), path)
    src.append("chapterEnemy=function() return enemy end\nend")
    src.append("do\nlocal function buildKit()")
    kit = text((HERE / "story.lua").read_bytes(), "story.lua").rstrip()
    need(kit.endswith("return S"), "缺少完整的 Story 指令库")
    src.append(kit.removesuffix("return S"), "Tools/live/story.lua")
    if dev:
        src.append(text((HERE / "probe/story.lua").read_bytes(), "probe/story.lua"), "Tools/live/probe/story.lua")
    src.append("return S")
    src.append("end\nlocal Story=buildKit()\nlocal function installCommon(Story)")
    used = set()
    for name in shared:
        need(plain_name(name, ".lua") and name not in used, f"Shared 声明无效或重复 · {name}")
        used.add(name)
        path = "Shared/" + name
        need(path in files, f"找不到 {path}")
        src.append("do")
        src.append(text(files[path], path), path)
        src.append("end")
    src.append("end\nlocal missions={}")
    for stage in stage_ids:
        path = "Missions/" + stage + "/mission.lua"
        modules = local_modules(files, stage)
        if path in files or modules:
            src.append(f'missions["{stage}"]=function(Story)')
            for name in modules:
                module = "Shared/" + name
                need(name not in used, f"{module} 已经在 Story.json 全局引入")
                need(module in files, f"Missions/{stage}/chapter.json · 找不到 {module}")
                src.append("do")
                src.append(text(files[module], module), module)
                src.append("end")
            if path in files:
                src.append(text(files[path], path), path)
            src.append("end")
    src.append("Story.install(installCommon,missions)")
    if dev:
        src.append('Plugin.provide("rehearse",Story.rehearse)')
    src.append("end")
    return src.finish(), src.lines


def stage_map(files, dest, stage, spec):
    local = f"Missions/{stage}/map.map"
    if local in files:
        name = f"chapter-{stage}.map"
        need("Maps/" + name not in files, f"地图文件冲突 · {name}")
        spec["map"] = "project/" + name
        dest["Maps/" + name] = files[local]
    ref = spec.get("map", "")
    need(ref.startswith("project/") and "/" not in ref[8:] and ".." not in ref
         and "Maps/" + ref[8:] in dest, f"关卡 {stage} 缺少工程内的地图 · {ref}")
    return ref[8:]


def extra_docs(files, selected, sheets, radio, tactics):
    """One optional overlay per chapter. Do not mutate any shared authored row."""
    nodes = radio["hud"]["nodes"]
    pages = by_id(nodes, "Radio.nodes")
    chapters, clips = {}, []
    for stage in selected:
        folder = "Missions/" + stage + "/"
        sheet = sheets[stage]
        opts = read_config(files, folder + "chapter.json", {})
        allowed = {"entry", "groups", "locations", "signals", "startup", "presets", "scenes", "breakpoints", "commands", "variables", "mode", "enemyType", "autoEntry", "previewStory", "shared"}
        need(not set(opts) - allowed, folder + "chapter.json 含未知字段 · " + ", ".join(sorted(set(opts) - allowed)))
        need(opts.get("mode", "station") in ("station", "script"), folder + "mode 只支持 station 或 script")
        if "enemyType" in opts:
            key(opts["enemyType"], folder + "enemyType")
        need(type(opts.get("autoEntry", True)) is bool, folder + "autoEntry 应为布尔值")
        for field, limit in (("signals", 128), ("variables", 96), ("commands", 128)):
            names = opts.get(field, [])
            need(isinstance(names, list) and len(names) <= limit, folder + f"{field} 应为不超过 {limit} 项的数组")
            for name in names:
                key(name, folder + field)
            need(len(names) == len(set(names)), folder + field + " 中有重名")
        if "startup" in opts:
            key(opts["startup"], folder + "startup")
        if "entry" in opts:
            sheet["entry"] = opts["entry"]
        rows = read_config(files, folder + "dialogue.json", [], list)
        local = by_id(rows, folder + "dialogue.json")
        for pid, node in local.items():
            need(pid not in pages, f"{folder} 对白 {pid} 与已有节点重名，请加关卡前缀")
            if "op" not in node:
                node["op"] = "line"
            if node["op"] == "line" and "next" not in node:
                node["next"] = "storyLineEnd"
                if "storyLineEnd" in pages:
                    need(pages["storyLineEnd"]["op"] == "end", "storyLineEnd 只能用于收尾节点")
                if "storyLineEnd" not in pages:
                    last = {"id": "storyLineEnd", "op": "end"}
                    nodes.append(last)
                    pages["storyLineEnd"] = last
            nodes.append(node)
            pages[pid] = node
        timeline = read_config(files, folder + "timeline.json", {})
        for pid, track in timeline.items():
            need(pid in local, f"{folder}timeline.json · {pid} 不属于本关的 dialogue.json")
            need("shot" not in local[pid] and isinstance(track, dict), f"{pid} 分镜重复或无效")
            local[pid]["shot"] = track
        events = read_config(files, folder + "events.json", [], list)
        table = tactics["events_" + stage]
        table.extend(events)
        by_id(table, folder + "events.json")
        need(len(table) <= 96, f"{stage} · 事件数超过 96")
        for role in ("actors", "actions", "marks"):
            additions = read_config(files, folder + role + ".json", [], list)
            target, limit = {"actors": (tactics["act_" + stage]["cast"], 32),
                             "actions": (tactics["act_" + stage]["tracks"], 32), "marks": (sheet["marks"], 24)}[role]
            target.extend(additions)
            by_id(target, folder + role + ".json")
            need(len(target) <= limit, f"{stage} · {role} 数量超过 {limit}")
        scenes = opts.get("scenes", {})
        need(isinstance(scenes, dict), folder + "scenes 应为镜头与环境预设表")
        links = {}
        for name, spec in scenes.items():
            key(name, folder + "scenes")
            need(isinstance(spec, dict) and spec.get("mode") in ("radio", "guide", "movie", "stop"),
                 f"镜头预设 {name} 模式不正确")
            need("skip" not in spec and "start" not in spec, f"镜头预设 {name} 的起点由当前帧决定")
            clips.append(spec)
            links[name] = len(clips)
        need(len(clips) <= 256, "单关最多 256 个指令镜头预设")
        opts["scenes"] = links
        for section in ("locations", "groups", "presets"):
            need(isinstance(opts.get(section, {}), dict), f"{stage}/{section} 应为对象")
        for name, point in opts.get("locations", {}).items():
            key(name, "地点")
            need(type(point) is int and 0 <= point <= 2147483647, f"{name} 的地图路径点无效")
        for name, group in opts.get("groups", {}).items():
            key(name, "编队")
            need(isinstance(group, list) and 1 <= len(group) <= 24, f"{name} 编队数量应为 1 到 24")
            for line in group:
                need(isinstance(line, dict) and line.get("side", "us") in ("us", "enemy")
                     and isinstance(line.get("type"), str) and KEY.fullmatch(line["type"])
                     and (line.get("at") in opts.get("locations", {}) or type(line.get("at")) is int),
                     f"{stage} · {name} 编队的单位类型、阵营或位置不正确")
        if sheet.get("entry"):
            need(sheet["entry"] in pages, f"{stage} 开场节点不存在 · {sheet['entry']}")
        need(len(opts.get("presets", {})) <= 64, folder + "最多 64 个场景预设")
        for name, preset in opts.get("presets", {}).items():
            key(name, "场景预设")
            need(isinstance(preset, dict) and preset.get("node") in pages and
                 set(preset) <= {"title", "node", "steps", "flags"}, f"{name} · 调试预设需要已有节点")
            need(isinstance(preset.get("steps", []), list) and len(preset.get("steps", [])) <= 32,
                 f"{name} · 调试预设最多 32 步")
            need(isinstance(preset.get("flags", {}), dict) and isinstance(preset.get("title", name), str),
                 f"{name} · 场景标题或变量表格式无效")
            for k, v in preset.get("flags", {}).items():
                key(k, "预设变量")
                need(type(v) is int and abs(v) <= 2147483647, f"{name}/{k} 需要整数")
            for step in preset.get("steps", []):
                need(isinstance(step, dict) and set(step) <= {"op", "id", "value"} and isinstance(step.get("op"), str)
                     and type(step.get("value", 0)) is int and 0 <= step.get("value", 0) <= 10000,
                     f"{name} · 每步填写 op、id 或 value")
        opts["refs"] = {"roles": {row["id"]: True for row in tactics["act_" + stage]["cast"]},
                        "tracks": {row["id"]: True for row in tactics["act_" + stage]["tracks"]},
                        "marks": {row["id"]: True for row in sheet["marks"] if not row.get("goal") and not row.get("triggerOnly")}}
        chapters[stage] = opts
    need(len(nodes) <= 512, "单关最多 512 个剧本节点，请把公共对白拆到 Missions 各关")
    return chapters, clips


def source_locations(files, selected):
    result = {}
    count = 0
    for stage in selected:
        parent = "Missions/" + stage + "/"
        for node in read_config(files, parent + "dialogue.json", [], list):
            result["node:" + node["id"]] = parent + "dialogue.json"
        for name in read_config(files, parent + "timeline.json", {}):
            result["shot:" + name] = parent + "timeline.json"
        for name in read_config(files, parent + "chapter.json", {}).get("scenes", {}):
            count += 1
            result["clip:" + str(count)] = parent + "chapter.json / " + name
    common = read_config(files, "Story.json", {}).get("shared", [])
    need(isinstance(common, list) and len(common) <= 48 and all(plain_name(n, ".lua") for n in common),
         "Story.json · shared 需要 Lua 文件名数组，最多 48 个文件")
    modules = [name for s in selected for name in local_modules(files, s)]
    for path in [f"Missions/{s}/mission.lua" for s in selected] + ["Shared/" + n for n in modules + common]:
        if path not in files:
            continue
        for i, line in enumerate(text(files[path], path).splitlines(), 1):
            for ref in re.finditer(r"""Story\.\w+\(\s*["']([A-Za-z0-9_.-]+)["']""", line):
                result.setdefault("call:" + ref[1], f"{path} 第 {i} 行")
    return result


def compile_draft(files, stage=None, difficulty=None, *, dev=False, single=False, story=None):
    """Assemble plain SDK plugins. The preview only embeds the elected chapter."""
    import chapters
    flow, levels, modes = defaults(files)
    need(story is None or dev, "剧情变量覆盖只能用于排练")
    fields, initial = chapters.story_fields(flow, story)
    split = single or dev or len(levels) == 1
    default_mode = read_config(files, "Story.json", {}).get("defaultMode", "station")
    need(default_mode in ("station", "script"), "Story.json 的 defaultMode 应为 station 或 script")
    stage = stage or next(iter(levels))
    difficulty = difficulty or next(iter(modes))
    need(stage in levels and difficulty in modes, "关卡或难度不存在")
    if dev:
        preview = read_config(files, "Missions/" + stage + "/chapter.json", {}).get("previewStory", {})
        need(isinstance(preview, dict), "previewStory 应为战役变量表")
        fields, initial = chapters.story_fields(flow, {**preview, **(story or {})})
    selected = [stage] if split else list(levels)
    dest = {n: b for n, b in files.items() if not n.startswith(("Missions/", "Shared/", "Rehearsal/", "Library/", "Acceptance/", "Scenarios/"))
            and n not in ("Story.json", "QA.json")}
    need(not any(x.lower().startswith(LAB.lower() + "/") for x in dest), "Rehearsal 是排练专用插件名")
    for k in (RADIO, GOALS, TACTICS, OWNER):
        for prefix in ("game.json", "logic.lua", "plugin.toml"):
            need(f"{k}/{prefix}" in dest, f"缺少 {k}/{prefix}，请打开完整的剧情工程")
    radio, goals, tactics, owner = [read_config(files, x + "/game.json", {}) for x in (RADIO, GOALS, TACTICS, OWNER)]
    opts = chapters.configure(files, stage, radio, goals, tactics) if split else {}
    sheets = by_id(tactics["hud"]["sheets"], "Tactics.sheets")
    maps = {}
    for sid in selected:
        need(sid in sheets, f"请先在剧情工坊为 {sid} 建立战场编排")
        maps[sid] = stage_map(files, dest, sid, levels[sid])
    if split:
        for name in list(dest):
            if name.startswith("Maps/") and name != "Maps/" + maps[stage]:
                del dest[name]
        tactics["hud"]["sheets"] = [sheets[stage]]
        for k in list(tactics):
            if (k.startswith("act_") or k.startswith("events_")) and k not in ("act_" + stage, "events_" + stage):
                del tactics[k]
    if fields:
        owner["campaignKeys"] = fields
    if dev:
        # Rehearsal has no player profile, settlement or access to locked progress.
        stats = {}
        for obj in (levels[stage], modes[difficulty]):
            for k, value in obj.get("stats", {}).items():
                need(type(value) is int, "难度修正值必须为整数")
                stats[k] = stats.get(k, 0) + value
        owner["flow"] = {"stage": stage, "difficulty": difficulty, "campaign": flow["id"],
                         "season": flow.get("season", 1), "tutorial": levels[stage].get("tutorial", False),
                         "credits": 0, "level": 1, "completed": {}, "owned": {}, "stats": stats}
        if fields:
            owner["flow"]["story"] = initial
        dest.pop(FLOW, None)
    else:
        dest[FLOW] = encode(chapters.one_flow(flow, stage) if single and len(levels) > 1 else flow)
    configs, clips = extra_docs(files, selected, sheets, radio, tactics)
    origins = source_locations(files, selected)
    if split:
        chapters.select_cast(files, dest, radio, opts, sheets[stage], origins)
    if default_mode != "station":
        for part in configs.values():
            part.setdefault("mode", default_mode)
    options = copy.deepcopy(configs[stage])
    presets = copy.deepcopy(options.get("presets", {}))
    for sid, cfg in configs.items():
        cfg.pop("presets", None)
        cfg.pop("previewStory", None)
        cfg.pop("shared", None)
        cfg.pop("breakpoints", None)
        if not dev:
            cfg.pop("commands", None)
            cfg.pop("variables", None)
            cfg.pop("signals", None)
        owner["chapter_" + sid] = cfg
    owner["storyTickMs"] = radio["hud"].get("frameMs", 32)
    owner.setdefault("hud", {})["storyClips"] = clips
    logic, lines = sources(files, selected, dev)
    dest[OWNER + "/logic.lua"] = logic
    manifest = text(files[OWNER + "/plugin.toml"], "Beacon/plugin.toml")
    need('presentation =' not in manifest, "请将已有的关卡界面脚本与 Story UI 适配后再合成")
    dest[OWNER + "/plugin.toml"] = (manifest.rstrip() + '\npresentation = "story-hud.lua"\n').encode()
    dest[OWNER + "/story-hud.lua"] = (HERE / "story-hud.lua").read_bytes()
    for part, data in [(TACTICS, tactics), (OWNER, owner), (RADIO, radio), (GOALS, goals)]:
        dest[part + "/game.json"] = encode(data)
    nodes = radio["hud"]["nodes"]
    sheet = sheets[stage]
    actor = tactics["act_" + stage]
    events = tactics["events_" + stage]
    flagset = set(radio["hud"].get("flags", {})) | set(options.get("variables", []))
    flagset.update(n["var"] for n in nodes if "var" in n)
    for preset in presets.values():
        flagset.update(preset.get("flags", {}))
    signals = set(options.get("signals", []))
    signals.update(n["signal"] for n in nodes if "signal" in n)
    signals.update(e["key"] for e in events if e.get("on") == "signal" and "key" in e)
    for ident in flagset | signals:
        key(ident, "信号或变量")
    need(len(flagset) <= 96 and len(signals) <= 128, "单关监视上限为 96 个变量和 128 个信号")
    pages = [{"id": n["id"], "kind": n["op"], "title": n.get("title"), "label": n.get("text") or n.get("title") or n.get("name")
              or n.get("signal") or n.get("var") or n["op"],
              "choices": [o["text"] for o in n.get("options", [])]} for n in nodes]
    actors = radio["hud"].get("cast", {})
    faces = {row["id"]: row["image"] for row in read_config(dest, RADIO + "/ui.json", [], list)
             if "image" in row and plain_name(row["image"], ".png")}
    for page, node in zip(pages, nodes):
        speaker = actors.get(node.get("who"), {})
        page.update(speaker=speaker.get("name"), role=speaker.get("role"), portrait=faces.get(speaker.get("portrait")),
                    frames=node.get("frames"), voice=node.get("voice"), target=node.get("next"),
                    source=origins.get("node:" + page["id"], RADIO + "/game.json"))
    ids = lambda arr: [v["id"] for v in arr]
    idx = {"nodes": ids(nodes), "goals": ids(goals["hud"]["goals"]), "actors": ids(actor["cast"]),
           "tracks": ids(actor["tracks"]), "marks": ids(sheet["marks"]), "signals": sorted(signals),
           "flags": sorted(flagset), "bubbles": ids(radio["hud"].get("bubbles", [])),
           "presets": list(presets), "clips": list(options["scenes"]),
           "scripts": list(options.get("commands", [])), "events": ids(events)}
    channel = {"jump": "nodes", "done": "goals", "fail": "goals", "restart": "goals", "hide": "goals",
               "bubble": "bubbles", "track": "tracks", "cancelTrack": "tracks", "mark": "marks", "unmark": "marks",
               "signal": "signals", "clip": "clips", "run": "scripts"}
    for name, preset in presets.items():
        for step in preset.get("steps", []):
            category = channel.get(step["op"])
            need(category and step.get("id") in idx[category], f"{stage} · 预设 {name} 的指令或对象不存在 · {step}")
    info = {"stages": [[k, v["title"]] for k, v in levels.items()],
            "difficulties": [[k, v["title"]] for k, v in modes.items()],
            "stage": stage, "difficulty": difficulty, "map": maps[stage], "title": flow["title"], "frameMs": owner["storyTickMs"],
            "pages": pages, "ids": idx, "groups": list(options.get("groups", {})), "locations": options.get("locations", {}),
            "manualMarks": list(options["refs"]["marks"]), "mode": options.get("mode", "station"), "breakpoints": options.get("breakpoints", []), "presets": {k: v.get("title", k) for k, v in presets.items()},
            "goalNames": [r["title"] for r in goals["hud"]["goals"]]}
    info.update(story=initial, storyVariables=flow.get("story", {}).get("variables", {}),
                roles=actors, volume=levels[stage].get("volume", ""))
    if dev:
        lab = copy.deepcopy(idx)
        lab["presets"] = list(presets.values())
        lab["events"] = ids(events)
        for name in ("logic.lua", "plugin.toml"):
            dest[f"{LAB}/{name}"] = (HERE / "probe" / name).read_bytes()
        dest[LAB + "/game.json"] = encode(lab)
        dest[RADIO + "/logic.lua"] += b"\n" + (HERE / "probe/radio.lua").read_bytes()
        dest[TACTICS + "/logic.lua"] += b"\n" + (HERE / "probe/tactics.lua").read_bytes()
    if split:
        info["media"] = chapters.choose_media(files, dest, stage, opts)
    for name, content in dest.items():
        if name.startswith("Plugins/") and name.endswith((".lua", ".json")):
            need(len(content) <= MAX_SOURCE, f"{name} 超过 256 KiB。请缩短本关的脚本或对白")
    return Draft(dest, info, lines, origins)
