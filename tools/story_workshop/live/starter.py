"""Generate a new independent, minimal campaign. Never modify the source template."""
from __future__ import annotations
import json
import re
from pathlib import PureWindowsPath
from authoring import need, read_config


def pretty(value):
    return (json.dumps(value, ensure_ascii=False, indent=2) + "\n").encode()


def make(files, ident, title):
    need(isinstance(ident, str) and re.fullmatch(r"[a-z][a-z0-9_-]{1,31}", ident)
         and not PureWindowsPath(ident).is_reserved(), "工程名用 2 到 32 个小写英文、数字、短横线、下划线，以字母开头")
    need(isinstance(title, str) and title.strip() and len(title.strip()) <= 20
         and all(c.isprintable() for c in title), "请输入 1 到 20 字的战役标题")
    title = title.strip()
    radio = read_config(files, "Plugins/Radio/game.json", {})
    people = radio["hud"]["cast"]
    need("lu" in people and "qi" in people, "模板需要陆霁、祁远两位角色")
    retain = ("Plugins/Radio/", "Plugins/Tactics/", "Plugins/Goals/", "Plugins/Beacon/")
    data = {p: b for p, b in files.items() if p.startswith(retain) and p.endswith((".toml", ".lua", ".json"))}
    for name in ("Maps/polar.map", "signal-lu.png", "signal-qi.png"):
        need(name in files, "模板缺少 " + name)
        data[name] = files[name]
    data["mod.ini"] = f"[Mod]\nName={ident}\nVersion=1.0.0\n".encode()
    data["flow.json"] = pretty({
        "schema": 1, "id": ident, "season": 1, "title": title, "subtitle": "南极外站恢复了通讯。请向车队发送指令。",
        "story": {"variables": {"order": {"title": "首关命令", "default": 0, "min": 0, "max": 2}}},
        "plugin": "ice.beacon", "menu": {"start": "进入任务", "retry": "再试一次", "replay": "重新演出"},
        "difficulties": [{"id": "normal", "title": "标准", "description": "完成首次通话。", "stats": {}}],
        "stages": [{"id": "first", "title": "第一次呼叫", "map": "project/polar.map", "objective": "回应来自外站的联络。",
                   "briefing": "听完通话并选择一条回复。可以随时按 J 继续。", "reward": 0}], "items": []})
    data["Library/characters.json"] = pretty({k: people[k] for k in ("lu", "qi")})
    data["QA.json"] = pretty({"schema": 1, "difficulty": "normal", "compareSkip": True, "replay": True,
                              "checkpoints": True, "stages": {}, "cases": [], "incidents": []})
    data["Story.json"] = pretty({"schema": 1, "shared": ["common.lua"], "defaultMode": "script"})
    data["Plugins/Beacon/game.json"] = pretty({"mode": {"id": "beacon", "victory": "script", "vision": "revealed",
                                                        "baseBuilding": False, "production": False, "harvest": False}})
    data["Plugins/Beacon/ui.json"] = pretty([])
    data["Plugins/Beacon/logic.lua"] = b"-- Scripted campaign. See Missions/<stage>/mission.lua.\n"
    data["Plugins/Tactics/game.json"] = pretty({"hud": {"sheets": [{"id": "first", "title": "第一次呼叫", "entry": "intro", "marks": []}]},
                                               "act_first": {"cast": [], "tracks": []}, "events_first": []})
    data["Plugins/Goals/game.json"] = pretty({"hud": {"frameMs": 32, "title": title[:10], "goals": [
        {"id": "respond", "title": "回应呼叫", "kind": "main", "hint": "选择一个答复。"}]}})
    data["Plugins/Radio/game.json"] = pretty({"files": [], "hud": {"start": "intro", "auto": True, "typingMs": 33,
                                                                   "frameMs": 32, "cast": {k: people[k] for k in ("lu", "qi")}, "flags": {"answer": 0}, "skies": {}, "bubbles": [],
                                                                   "nodes": [{"id": "intro", "op": "line", "who": "qi", "text": "外站呼叫，能收到吗？", "frames": 100, "next": "choose"},
                                                                             {"id": "choose", "op": "choice", "who": "lu", "text": "信号很弱。我们怎么回复？",
                                                                              "options": [{"text": "守住位置", "to": "stay"}, {"text": "立即撤离", "to": "leave"}]},
                                                                             {"id": "stay", "op": "set", "var": "answer", "value": 1, "next": "hold"},
                                                                             {"id": "hold", "op": "line", "who": "lu", "text": "保存电力，等我过来。", "frames": 100, "next": "end"},
                                                                             {"id": "leave", "op": "set", "var": "answer", "value": 2, "next": "depart"},
                                                                             {"id": "depart", "op": "line", "who": "lu", "text": "离开天线，按原路撤回来。", "frames": 100, "next": "end"},
                                                                             {"id": "end", "op": "end"}]}})
    data["Shared/common.lua"] = """-- 所有关卡都可以用 Story.play("quietSky") 调用此段。
Story.scene("quietSky",function()
    Story.wait(1)
end)
""".encode()
    data["Missions/first/chapter.json"] = pretty({
        "mode": "script", "autoEntry": False, "startup": "opening", "commands": ["opening", "quietSky"],
        "variables": ["answer"], "scenes": {"snow": {"mode": "radio", "frames": 120,
                                                     "weather": [{"at": 0, "snow": 120, "ambient": 82}, {"at": 120, "snow": 30, "ambient": 100}]}},
        "presets": {"decision": {"title": "从抉择开始", "node": "choose", "steps": [{"op": "restart", "id": "respond"}]}}})
    data["Missions/first/mission.lua"] = """-- 本段由 chapter.json 的 startup 启动，不需要十七站的指挥部或车队。
Story.scene("opening",function()
    Story.objective("respond","restart")
    Story.weather("snow")
    Story.say("intro",true)
    Story.waitUntil(function() return Story.get("answer")~=0 end,120,"retry")
    Campaign.set("order",function() return Story.get("answer") end)
    Story.objective("respond","done")
    Story.wait(2)
    Story.finish(true)
end)

Story.scene("retry",function()
    Story.objective("respond","failed")
    Story.wait(2)
    Story.finish(false)
end)
""".encode()
    for name, base in (("dialogue", []), ("timeline", {}), ("events", []), ("actors", []), ("actions", []), ("marks", [])):
        data["Missions/first/" + name + ".json"] = pretty(base)
    return data


def chapter(files, ident, title, previous, volume=""):
    """Append a self-contained story level without cloning the station-specific rules."""
    from authoring import defaults, TACTICS, RADIO
    need(isinstance(ident, str) and re.fullmatch(r"[a-z][a-z0-9_-]{1,23}", ident)
         and not PureWindowsPath(ident).is_reserved(), "关卡编号用 2 到 24 个小写英文、数字、短横线、下划线，以字母开头")
    need(isinstance(title, str) and 0 < len(title.strip()) <= 20 and all(v.isprintable() for v in title),
         "关卡名称需要 1 到 20 字")
    title = title.strip()
    flow, stages, _ = defaults(files)
    need(len(stages) < 128 and ident not in stages, "关卡已存在或战役已满 128 关")
    need(isinstance(previous, str) and previous in stages, "请选择一关作为前置关卡")
    need(not stages[previous].get("finale"), "前置关卡是终章。请在 flow.json 调整 finale 后再接续新关卡。")
    need(isinstance(volume, str) and len(volume) <= 48 and all(v.isprintable() for v in volume),
         "卷名最多 48 字")
    volume = volume.strip() or stages[previous].get("volume", "")
    base = "Missions/" + ident + "/"
    need(not any(name.lower().startswith(base) for name in files), "同名关卡目录中已有文件")
    tactics = read_config(files, TACTICS + "/game.json", {})
    need("act_" + ident not in tactics and "events_" + ident not in tactics and
         not any(row.get("id") == ident for row in tactics["hud"]["sheets"]), "已有同名战场编排")
    speakers = read_config(files, "Library/characters.json", {}) or read_config(files, RADIO + "/game.json", {})["hud"]["cast"]
    need(speakers, "请在剧情工坊先建立一位发言人")
    speaker = next(iter(speakers))
    # The base map is only a starting point. A local map.map wins during assembly.
    source = stages[previous]["map"]
    local = "Missions/" + previous + "/map.map"
    need(local in files or "Maps/" + source.removeprefix("project/") in files, "前置关卡地图不可用")
    flow["stages"].append({"id": ident, "title": title, "map": source, "objective": "接听本关通讯。",
                           "briefing": "查看任务简报，按 J 继续。", "reward": 0, "requires": [previous]})
    if volume:
        flow["stages"][-1]["volume"] = volume
    tactics["hud"]["sheets"].append({"id": ident, "title": title, "marks": []})
    tactics["act_" + ident] = {"cast": [], "tracks": []}
    tactics["events_" + ident] = []
    page = ident + ".intro"
    scene = ident + ".opening"
    new = {"flow.json": pretty(flow), TACTICS + "/game.json": pretty(tactics),
           base + "radio.json": pretty({"inheritNodes": False, "inheritBubbles": False, "start": page}),
           base + "chapter.json": pretty({"mode": "script", "autoEntry": False, "startup": scene,
                                          "commands": [scene], "variables": [], "scenes": {}}),
           base + "dialogue.json": pretty([{"id": page, "who": speaker, "text": "收到。我们已抵达" + title + "。", "frames": 120}]),
           base + "mission.lua": (
        f'-- 关卡 {ident}。先验证对白和解锁，再将示例胜利条件替换为实际任务。\n'
        f'Story.scene("{scene}",function()\n'
        f'    Story.say("{page}",true)\n'
        '    Story.wait(1)\n'
        '    Story.finish(true)\n'
        'end)\n').encode("utf8")}
    for category in ("events", "actors", "actions", "marks", "timeline"):
        new[base + category + ".json"] = pretty({} if category == "timeline" else [])
    if local in files:
        new[base + "map.map"] = files[local]
    return new
