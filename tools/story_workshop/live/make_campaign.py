"""Build the three-part Polar Echo campaign from the existing, original Station demo."""
from __future__ import annotations
import argparse
from pathlib import Path
from authoring import HERE, defaults, need, parse, snapshot, text
from starter import pretty
from studio import materialize


def variable(title, default=False, maximum=None):
    v = {"title": title, "default": default}
    if maximum is not None:
        v.update(min=0, max=maximum)
    return v


def configuration():
    return {"variables": {
        "beaconLit": variable("开启引导灯"),
        "rescueSent": variable("派出救援车"),
        "doctorSaved": variable("林医生抵达"),
        "trucks": variable("抵达十七站的车辆", 0, 3),
        "decoder": variable("中继密钥"),
        "survivors": variable("通过走廊的车辆", 0, 3),
        "evacuated": variable("最终撤离车辆", 0, 3),
        "reputation": variable("守备队信任", 0, 5),
    }, "endings": [
        {"id": "daybreak", "title": "天亮以后", "when": [
            {"key": "doctorSaved", "value": True}, {"key": "decoder", "value": True},
            {"key": "evacuated", "op": "ge", "value": 2}]},
        {"id": "names", "title": "未完的点名", "when": [{"key": "doctorSaved", "value": True}]},
        {"id": "silence", "title": "最后一次呼叫"}
    ]}


def map_for(data, final):
    raw = text(data, "Maps/polar.map")
    line = "Signal at Dawn" if final else "The Quiet Corridor"
    raw = raw.replace("Polar Signal - Antarctic Station 17", "Polar Echo - " + line)
    for name, a, b in (("Ambient", ".675", ".745"), ("Red", ".806", ".990"),
                       ("Green", ".878", ".932"), ("Blue", "1.105", ".895")):
        before = next(x for x in raw.splitlines() if x.startswith(name + "="))
        raw = raw.replace("\n" + before + "\n", "\n" + name + "=" + str(float(b if final else a)) + "\n", 1)
    # Leave the source map, retail assets, houses and pathing data untouched.
    # Re-enter with only the trucks confirmed by the preceding battle.
    units = raw.split("[Units]\n")[1].split("[", 1)[0]
    army = [s for s in units.splitlines() if s and ",TRUCKA," not in s]
    if final:
        army.extend(["3=<human player>,YTNK,256,84,80,192,None,None,0,-1,0,-1,1,0",
                     "4=<human player>,LTNK,256,85,82,192,None,None,0,-1,0,-1,1,0"])
    raw = raw.replace("[Units]\n" + units, "[Units]\n" + "\n".join(army) + "\n\n")
    stops = [(74, 80), (76, 80), (78, 80)] if final else [(90, 80), (92, 80), (94, 80)]
    points = stops + [(75, 80), (86, 81), (86, 79), (81, 80), (80, 81)]
    keys = "".join(f"{i}={y*1000+x}\n" for i, (x, y) in enumerate(points, 44))
    return raw.replace("[Waypoints]\n", "[Waypoints]\n" + keys).encode("utf8")


def line(ident, who, content, duration=136, **extra):
    return dict(id=ident, who=who, text=content, frames=duration, **extra)


def radio(final):
    if not final:
        return [
            line("ice", "qi", "这段路我们刚走过。雪里又多出一排车辙，朝着站里。"),
            line("doctor", "lin", "听我说，追兵在模仿你们的呼号。让我听一次原始录音。"),
            line("lastPing", "qi", "救援车的信号在冰缝边消失了。只找到这台录音机。"),
            line("tape", "lu", "这是医生留在哨所的录音。最后一句，她念的是我们的识别码。"),
            {"id": "allocation", "op": "choice", "who": "lu", "text": "备用电池只够一处。接通中继解码，还是启动装甲掩护？",
             "options": [{"text": "接通中继", "to": "read"}, {"text": "装甲掩护", "to": "cover"}]},
            {"id": "read", "op": "set", "var": "grid", "value": 1, "next": "readback"},
            {"id": "cover", "op": "set", "var": "grid", "value": 2, "next": "armour"},
            line("readback", "qi", "我来守路口。车队沿中轴线进库，别开大灯。", 95),
            line("armour", "lu", "护卫车出发。没有密钥，我们只能靠目视辨认最后一班船。", 112),
            line("key", "lu", "解码完成。零号回声是一份遇难者名册，里面还有我们的名字。", 151),
            line("guard", "qi", "车进库了。中继灯灭了，海上还有一盏。我们得赌一次。", 139),
            line("failure", "lu", "西库收不到车队信号。走廊失守，切断中继。"),
        ]
    return [
        line("dawn", "lu", "04 时 56 分。风速在降。对面又开始点名了。", 132),
        line("decoded", "qi", "密钥核对上了。港口还在，装甲排正从西侧回来。", 110),
        line("blackout", "qi", "别再回电。没有密钥，谁也不知道问话的是谁。", 118),
        line("clear", "lin", "把我的名字划掉。还有，别照着名单念了。去车边，你能听见他们在说话。", 181,
             next="warm"),
        line("names", "lin", "纸上还有几个空格。给我一支笔，我去车里一个一个问。", 168, next="roll"),
        line("empty", "lu", "林医生，请回答。这里是十七站。……这是今天最后一次呼叫。", 168, next="fade"),
        dict(id="warm", op="card", title="天亮以后", caption="南极半岛  /  05:13", text="潮声里，船笛响了两次。", frames=111, next="end"),
        dict(id="roll", op="card", title="未完的点名", caption="西侧库房  /  05:13", text="她没有合上那本名册。", frames=111, next="end"),
        dict(id="fade", op="card", title="最后一次呼叫", caption="十七站  /  05:13", text="天线在风里继续转动。", frames=111, next="end"),
        {"id": "end", "op": "end"},
        line("failure", "qi", "无线电断了。撤离点已经失守，我们没能等到天亮。")
    ]


def prepare_part(files, sid, title):
    final = sid == "dawn"
    folder = f"Missions/{sid}/"
    main = "dawn" if final else "ice"

    def put(name, value):
        files[folder + name + ".json"] = pretty(value)
    files[folder + "map.map"] = map_for(files["Maps/polar.map"], final)
    files[folder + "mission.lua"] = (HERE / "polar" / (sid + ".lua")).read_bytes()
    put("dialogue", radio(final))
    put("timeline", {main: {"mode": "movie", "filter": "polar-signal.wgsl", "frames": 128,
                            "camera": [{"at": 0, "waypoint": 7 if final else 26, "zoom": 128},
                                       {"at": 120, "waypoint": 4, "zoom": 100}],
                            "weather": [{"at": 0, "snow": 80, "ambient": 78},
                                        {"at": 120, "snow": 24 if final else 105, "ambient": 109 if final else 81}]}})
    speech = [("triage", "林医生", "伤员先上车！"), ("roll", "北门卫兵", "排好队，别掉头。")] if final else [
        ("lock", "头车", "收到。开始解码。"), ("screen", "护卫车", "靠右，跟紧我。")]
    put("radio", {"inheritNodes": False, "inheritBubbles": False, "start": main,
                  "flags": {} if final else {"grid": 0}, "skies": {},
                  "bubbles": [dict(id=k, speaker=s, text=t, subject=1, color="#FDD292", frames=100, lift=48)
                              for k, s, t in speech]})
    put("tactics", {"sheet": {"title": title, "marks": [], "entry": main},
                    "cast": [{"id": "lead", "title": "先导车"}, {"id": "pilot", "title": "装甲卫兵", "type": "YTNK", "human": True}],
                    "tracks": [], "events": []})
    seconds = 19 if final else 15
    put("goals", {"frameMs": 32, "title": title, "goals": [
        {"id": "convoy", "kind": "main", "title": "保住撤离车队" if final else "护送车队进库",
         "waypoint": 47, "hint": "至少保住一辆运输车" if final else "车队将自动前往西库，请调动装甲车掩护",
         "marker": {"icon": "escort", "text": "撤离点" if final else "西库", "color": "#FFD38F", "lift": 52}},
        {"id": "hold", "kind": "main", "title": "坚守北门", "waypoint": 4,
         "marker": {"icon": "guard", "text": "北门", "progress": True, "lift": 28},
         "max": seconds, "timer": True, "hint": "守住指挥部和车队直到倒计时结束"}]})
    shots = {"sunrise": (30, 0, 90, 124)} if final else {"blue": (110, 62, 78, 95), "amber": (90, 80, 82, 92)}
    put("chapter", {"mode": "script", "autoEntry": False, "startup": "opening", "enemyType": "YABRCK",
                    "shared": ["IceRoad.lua"],
                    "previewStory": {"trucks": 3, "rescueSent": True, "doctorSaved": True,
                                     "reputation": 4 if final else 3, "decoder": final, "survivors": 3 if final else 0},
                    "commands": ["opening", "lost"], "locations": {"turn": 4, "shelter": 47},
                    "scenes": {k: {"mode": "radio", "frames": 130, "filter": "polar-signal.wgsl",
                                   "weather": [{"at": 0, "snow": a, "ambient": c},
                                               {"at": 130, "snow": b, "ambient": d}]}
                               for k, (a, b, c, d) in shots.items()},
                    "groups": {"fleet": [{"type": "TRUCKA", "at": 44, "role": "lead"},
                                         {"type": "TRUCKA", "at": 45}, {"type": "TRUCKA", "at": 46}],
                               "support": [{"type": "LTNK", "at": 48}, {"type": "YTNK", "at": 49}],
                               **({"medics": [{"type": "LTNK", "at": 50}]} if final else {})}})
    for name in ("marks", "actors", "actions", "events"):
        put(name, [])


def make(source):
    flow, original, _ = defaults(source)
    need(list(original) == ["station"], "请使用原始 Storywatch 工程")
    files = dict(source)
    flow.update(id="polar-echo-chronicle", title="零号回声", story=configuration(),
                subtitle="南极，04:17。守住十七站的车队，穿过静默走廊，在天亮前查清一份名册的来历。")
    flow["menu"].update(start="开始行动", retry="重新部署", replay="重演行动")
    flow["stages"][0].update(volume="冰原", reward=10)
    parts = [("relay", "静默走廊", "护送车队驶入西库，分配中继站最后的电力。",
              "先听取十七站的录音，再决定把电力交给中继还是装甲排。运输车会沿中轴线自动行驶，调动护卫车守住路口。守到倒计时结束，至少一辆车进入西库。"),
             ("dawn", "天亮以前", "保卫指挥部和撤离点，等待最后一班船。",
              "上一关进库的车辆在西库集合。中继密钥能带来装甲支援，林医生在场则能提供救护。调动部队守住北门，至少保住一辆车。")]
    for i, (sid, title, goal, brief) in enumerate(parts):
        level = dict(id=sid, title=title, objective=goal, briefing=brief,
                     map="project/chapter-" + sid + ".map", volume=("冰原", "归航")[i],
                     reward=(15, 25)[i], requires=[("station", "relay")[i]],
                     when=[{"key": ("trucks", "survivors")[i], "op": "ge", "value": (2, 1)[i]}],
                     hidden=bool(i), finale=bool(i))
        flow["stages"].append(level)
        prepare_part(files, sid, title)
    files["flow.json"] = pretty(flow)
    files["Story.json"] = pretty({"schema": 1, "partitioned": True, "shared": []})
    files.pop("Shared/RadioWatch.lua", None)
    files["Shared/IceRoad.lua"] = (HERE / "polar/IceRoad.lua").read_bytes()
    files["mod.ini"] = b"[Mod]\nName=PolarChronicle\nVersion=2.0.0\n"
    people = parse(source["Plugins/Radio/game.json"], "Radio")["hud"]["cast"]
    people["lin"] = {"name": "林医生", "role": "冰隙哨所  /  军医", "color": "#FFD39A"}
    files["Library/characters.json"] = pretty(people)
    for face in ("signal-qi.png", "signal-lu.png"):
        files["Library/Media/" + face] = files.pop(face)
    path = "Plugins/Beacon/logic.lua"
    anchor = "    local saved=ok and arrival and true or false"
    lua = text(files[path], path)
    need(lua.count(anchor) == 1, "原始关卡结算接口发生变化")
    files[path] = lua.replace(anchor, anchor + """
    if ok then
        Campaign.set("beaconLit",route==1)
        Campaign.set("rescueSent",choice==1)
        Campaign.set("doctorSaved",saved)
        Campaign.set("trucks",arrivals)
        if saved then Campaign.add("reputation",2) end
        if arrivals==3 then Campaign.add("reputation",1) end
    end""").encode()
    rescue = parse(source["Acceptance/rescue.json"], "rescue")
    loss = [r for r in rescue["inputs"] if r["frame"] < 200]
    retry = list(rescue["inputs"])
    for tick, cmd in ((264, "pulse"), (508, "pulse"), (657, "repair"), (824, "pulse"), (1111, "pulse"), (1234, "repair")):
        retry.append(dict(frame=tick, op="click", widget=cmd, command=cmd, arg=0))
    retry.sort(key=lambda r: r["frame"])
    previous = next(s["arg"] for s in reversed(retry) if s.get("widget") == "advance" and s.get("command") == "read")
    retry.append(dict(frame=rescue["frames"], plugin="story.radio", op="click", widget="advance", command="read", arg=previous + 8))
    files["QA.json"] = pretty({"schema": 1, "difficulty": "story", "frames": 3100, "maxRuns": 64,
                               "compareSkip": "all", "replay": True, "checkpoints": True,
                               "cases": [{"title": "开场退出不结算", "steps": [
                                   {"stage": "station", "frames": 32, "outcome": "quit",
                                    "story": {"trucks": 0, "doctorSaved": False, "reputation": 0}}]},
                                   {"title": "极夜失守后重试", "difficulty": "eclipse", "steps": [
                                       {"stage": "station", "frames": 2480, "inputs": loss, "outcome": "lost"},
                                       {"stage": "station", "frames": rescue["frames"] + 330, "inputs": retry, "retry": True,
                                        "story": {"rescueSent": True}}]}],
                               "incidents": [{"stage": "station", "actor": "hq", "node": "route", "choice": 1,
                                              "expect": "lost", "frames": 480}],
                               "stages": {"station": {"frames": 3600, "delay": 20, "checkpoint": 250, "repeatFrames": 52},
                                          "relay": {"frames": 1500, "delay": 22, "checkpoint": 260, "repeatFrames": 45},
                                          "dawn": {"frames": 1500, "delay": 22, "checkpoint": 410, "repeatFrames": 65}}})
    return files


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source", type=Path)
    parser.add_argument("target", type=Path)
    args = parser.parse_args()
    need(not args.target.exists(), "目标工程已存在")
    materialize(args.target, make(snapshot(args.source)[1]))
