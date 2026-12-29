"""Isolated story.tactics integration cases for verify_campaign --mode events.

Use the real station, plugin graph and UI observer. Only a temporary copy
receives the test driver. The normal campaign and its package are unchanged.
"""
from __future__ import annotations

import json
from pathlib import Path
import shutil
from tempfile import TemporaryDirectory

from tools.forge_examples.workflow import connect, require


def read(path: Path) -> dict:
    return json.loads(path.read_bytes())


def write(path: Path, value: dict) -> None:
    path.write_bytes(json.dumps(value, ensure_ascii=False, separators=(",", ":")).encode("utf-8"))


def verify_events(studio, game, assets, mod, record):
    require(mod.resolve().parent == game.resolve().parent / "Mods", "Unexpected mod root")

    def observe(name, driver, frames, captures, rules, *, actors=(), tracks=(), lines=(), transition=False):
        with TemporaryDirectory(dir=mod.parent, prefix="QaEvent") as tmp:
            root = Path(tmp)
            shutil.copytree(mod, root, dirs_exist_ok=True)
            plugins = root / "Plugins"
            if lines:
                radio = plugins / "Radio/game.json"
                book = read(radio)
                book["hud"]["bubbles"].extend(lines)
                write(radio, book)
            path = plugins / "Tactics/game.json"
            data = read(path)
            data["events_station"] = rules
            data["act_station"]["tracks"].extend(tracks)
            data["act_station"]["cast"].extend(actors)
            if transition:
                add_sheets(data)
                logic = plugins / "Tactics/logic.lua"
                script = logic.read_text(encoding="utf-8")
                logic.write_text(script + COPY_CHECK, encoding="utf-8")
            write(path, data)
            beacon = plugins / "Beacon/logic.lua"
            script = beacon.read_text(encoding="utf-8")
            # The script scheduler also owns an on_frame wrapper. Inject the
            # driver only at the station's original combat-phase guard.
            guard = "\n    if phase~=2 and phase~=3 then return end"
            hook = "function on_frame(t)" + guard
            require(script.count(hook) == 1, "Update the station test hook")
            # The late marker proves that the critical logic was still
            # running after the final assertion, including on quiet frames.
            code = HEADER + driver + f'    if t=={frames - 4} then mark("pulses",49) end\n'
            beacon.write_text(script.replace(hook, code + guard), encoding="utf-8")
            case = read(root / "Acceptance/rescue.json")
            case.update(
                inputs=[s for s in case["inputs"] if s["frame"] <= 19],
                captures=captures, frames=frames, visual=True, resolutions=[[1280, 720]],
                assertions=[
                    dict(frame=22, actor="pilot", metric="attribute", name="phase", value=1),
                    dict(frame=frames - 2, actor="pilot", metric="attribute", name="pulses", value=49),
                ],
            )
            with connect(studio, assets, root, game=game) as call:
                proof = record(name, call("acceptance.run", dict(case=case)))
                require(proof["ok"], f"{name}: event assertions failed")
            result = {}
            for item in proof["runs"][0]["captures"]:
                file = Path(item["file"])
                hud = read(file.with_name(file.stem + "-visual.json"))["hud"]
                result[item["frame"]] = dict(
                    lines=[n["id"] for n in hud["callouts"] if n["kind"] == "bubble"],
                    layers=[n["id"] for n in hud["ground"]],
                )
            require(sorted(result) == captures, f"{name}: missing observation")
            record(name + "-frames", result)
            return result

    queue(observe)
    transitions(observe)
    actors(observe)
    sensors(observe)
    rules = [dict(id=f"flood{n}", on="signal", key="barrage", priority=n % 9 + 1,
                  mark="return", show=True) for n in range(96)]
    observe("burst", BURST, 64, [24, 27, 43, 61], rules)
    print("Verified speaker priority, stage cleanup, actions, sensors and 96 simultaneous rules", flush=True)


def queue(views):
    names = ["hold1", "hold2", "hold3", "expire", "alarm", "cancel"]
    lines = [dict(id=s, subject=2, text=s, frames=22, lift=40) for s in names]
    lines.extend(dict(id=f"extra{i}", subject=2, text=str(i), frames=120, lift=40) for i in range(20))
    shots = views("queue", QUEUE, 106, [27, 35, 60, 84], [], lines=lines)
    for frame, name in [(27, "hold1"), (35, "alarm"), (60, "hold2"), (84, "hold3")]:
        require(shots[frame]["lines"] == [name], f"Wrong speaker order at {frame}")


def add_sheets(data):
    sheets = data["hud"]["sheets"]
    sheets.append(dict(id="echo", marks=[dict(id="here", kind="circle", points=[4],
                                               radius=5, color="#D284E5", initial=True)]))
    data["act_echo"] = {"cast": [{"id": "new"}], "tracks": []}
    data["events_echo"] = []
    for i in range(3, 129):
        marks = [dict(id=f"test{n}", kind="circle", points=[2 + n], radius=1 + n,
                      color="#FF8627", initial=n == 0) for n in range(5)]
        sheets.append(dict(id=f"s{i}", marks=marks))
        data[f"act_s{i}"] = {"cast": [], "tracks": []}
        data[f"events_s{i}"] = []


def transitions(views):
    rules = [
        dict(id="repeated", on="signal", key="tick", mark="return", show=True, times=3, cooldown=9, priority=8),
        dict(id="waiting", on="signal", key="tick", mark="return", show=False, goal="convoy", delay=50),
        dict(id="nonstop", on="active", key="convoy", goal="convoy", priority=2, say="east", ttl=200),
        dict(id="former", on="signal", key="old", delay=10, speaker="pilot", say="gate", priority=9),
        dict(id="future", on="signal", key="old", delay=53, mark="return", show=False),
    ]
    shots = views("switch", SWITCH, 105, [61, 75, 89, 96], rules, transition=True)
    for frame, layers in [(61, ["here"]), (75, []), (89, ["test0"]), (96, ["here"])]:
        require(shots[frame]["layers"] == layers, f"Stale layers at {frame}")


def actors(views):
    tracks = [
        dict(id="orient", actors=["pilot"], steps=[
            dict(op="turn", dir=42), dict(op="wait", frames=6), dict(op="guard"), dict(op="signal", key="turned")]),
        dict(id="vanish", actors=["last"], steps=[dict(op="wait", frames=70), dict(op="guard")]),
        dict(id="closeup", actors=["lead", "second"], steps=[
            dict(op="move", to=2, form="wedge", range=8, timeout=90), dict(op="wait", frames=60)]),
        dict(id="walk", actors=["second"], steps=[dict(op="retreat", to=27, range=0, timeout=3, retry=0)]),
        dict(id="rush", actors=["pilot"], steps=[dict(op="assault", to=5, range=0, timeout=70, retry=0)]),
        dict(id="gun", actors=["pilot"], steps=[dict(op="attack", target="target")]),
        dict(id="off", actors=["left"], steps=[dict(op="guard")]),
    ]
    rules = [
        dict(id="complete", on="complete", key="orient", mark="return", show=True),
        dict(id="abort", on="abort", key="vanish", mark="return", show=False),
        dict(id="signal", on="signal", key="turned", say="east"),
    ]
    views("actors", ACTORS, 70, [29, 35, 49, 64], rules, tracks=tracks, actors=[dict(id="target")])


def sensors(views):
    rules = [
        dict(id="enters", on="enter", actor="left", zone="north", mark="return", show=True),
        dict(id="leaves", on="leave", actor="left", zone="north", mark="return", show=False),
        dict(id="ready", on="near", actor="left", target="right", range=3, say="screen", priority=3),
        dict(id="lost", on="lost", actor="right", say="gap", priority=8),
        dict(id="hurt", on="hurt", actor="hq", priority=7, say="east", times=3, cooldown=25),
        dict(id="low", on="low", actor="hq", percent=99, say="blackout", priority=9, times=2),
        dict(id="delayed", on="near", actor="left", target="right", range=3, delay=60, say="screen"),
    ]
    views("sensors", SENSORS, 216, [29, 50, 100, 210], rules)


COPY_CHECK = """
local snapshot=Plugin.dataAt{"hud","sheets",128}
snapshot.marks[1].id="mutated"
assert(Plugin.dataAt{"hud","sheets",128,"marks",1,"id"}=="test0")
assert(Plugin.dataAt{"hud","sheets",129}==nil)
"""


HEADER = """
local seen,why={},{}
Events.listen("story.tactics","finished",function(e) why[e.id]=e.reason end)
Events.listen("story.tactics","reaction",function(e) seen[e.id]=(seen[e.id] or 0)+1 end)
function on_frame(t)
    if t==23 then radio.bubble("") end
"""

QUEUE = """
    if t==24 then
        assert(radio.say{id="hold1",priority=4})
        assert(radio.say{id="hold2",priority=4})
        assert(not radio.say{id="hold2",priority=3})
        assert(radio.say{id="hold3",priority=4})
        assert(radio.say{id="expire",priority=3,ttl=7})
        assert(radio.say{id="cancel",priority=3,tag="convoy"})
        assert(radio.status().speechWaiting==5)
    elseif t==29 then
        assert(not radio.say{id="hold1",priority=4})
        assert(radio.say{id="alarm",priority=9})
        assert(radio.withdraw("convoy"))
    elseif t==42 then
        assert(radio.status().speechWaiting==2)
    elseif t==99 then
        assert(radio.status().speechWaiting==0)
        for i=1,16 do assert(radio.say{id="extra"..i,priority=3}) end
        assert(not radio.say{id="extra17",priority=1})
        assert(radio.say{id="extra18",priority=9})
        assert(radio.status().speechWaiting==16)
        assert(radio.bubble(""))
        assert(radio.status().speechWaiting==0)
    end
"""

SWITCH = """
    if t==24 then
        goal("convoy","start")
        assert(radio.bubble("gate"))
        assert(tactics.signal("old"))
    end
    if t>=24 and t<=54 then tactics.signal("tick") tactics.signal("tick") end
    if t==27 then
        assert(radio.status().speechWaiting==1)
        goal("convoy","done")
        assert(radio.status().speechWaiting==0)
        assert(tactics.release("pilot"))
        assert(tactics.bind{id="pilot",unit=pilot})
    elseif t==46 then
        assert(tactics.status().mask & 16 ~= 0)
    elseif t==52 then
        assert((seen.repeated or 0)==3 and not seen.waiting and not seen.former)
        assert(tactics.status().pending==1)
    elseif t==56 then
        assert(tactics.begin("echo"))
        assert(tactics.status().mask==1 and tactics.status().pending==0 and tactics.unit("pilot")==0)
    elseif t==70 then
        assert(tactics.endStage() and not tactics.signal("tick"))
        assert(tactics.status().closed and tactics.status().playing==0 and tactics.status().mask==0)
    elseif t==84 then
        assert(not seen.future and tactics.begin("station"))
        assert(tactics.unit("pilot")==pilot)
        assert(tactics.begin("s128"))
        assert(tactics.status().mask==1 and tactics.status().stage=="s128")
    elseif t==91 then
        assert(tactics.begin("echo"))
    end
"""

ACTORS = """
    if t==24 then
        assert(tactics.bind{id="target",unit=assert(vera.find{owner=enemy,type="YABRCK"}[1])})
        assert(not tactics.bind{id="pilot",unit=trucks[2].id})
        assert(tactics.unit("pilot")==pilot)
        assert(tactics.play("orient"))
        assert(tactics.play("vanish"))
        assert(tactics.play("closeup"))
    elseif t==27 then
        assert(tactics.play("walk"))
        assert(why.closeup=="replaced")
    elseif t==37 then
        assert(why.walk=="blocked" and why.orient=="done")
        assert(seen.complete==1 and seen.signal==1)
        assert(tactics.release("last") and tactics.bind{id="last",unit=trucks[3].id})
        assert(tactics.play("rush"))
    elseif t==43 then
        assert(why.vanish=="unbound" and seen.abort==1)
        assert(tactics.cancel("rush") and why.rush=="cancelled")
        assert(tactics.play("gun") and why.gun=="done","gun "..tostring(why.gun))
        assert(not tactics.play("off") and why.off=="unbound","off "..tostring(why.off))
    elseif t==58 then
        local s=tactics.status()
        assert(s.playing==0 and s.complete==2 and s.orders>=7 and s.abort>=5,
               "counts "..s.playing.." "..s.complete.." "..s.orders.." "..s.abort)
        assert(not tactics.show{id="intake",show=true})
        assert(not tactics.show{id="fence",show=true})
        assert(not tactics.contains{id="inbound",unit=pilot})
    end
"""

SENSORS = """
    if t==24 then
        local one=Mode.spawn(us,"E1",vera.cell(85,80))
        local two=Mode.spawn(us,"E1",vera.cell(86,80))
        assert(tactics.bind{id="left",unit=one} and tactics.bind{id="right",unit=two},"infantry spawn")
        assert(tactics.contains{id="north",unit=one},"zone")
        move(one,95,80)
    elseif t==32 then
        assert(seen.ready==1 and seen.enters==1,"missing entry")
        vera.action("Damage",hq,{id=warhead,value=160})
    elseif t==41 then
        assert(seen.low==1 and seen.hurt==1,"damage sensor")
        vera.action("Damage",hq,{id=warhead,value=160})
        vera.action("Damage",tactics.unit("right"),{id=warhead,value=9999})
    elseif t==66 then
        assert(seen.lost==1 and seen.hurt==1 and seen.low==1,"cooldown or loss")
        vera.action("Damage",hq,{id=warhead,value=160})
    elseif t==102 then
        assert(not seen.delayed and seen.hurt==2,"retired neighbor")
    elseif t==205 then
        assert(seen.enters==1 and seen.leaves==1 and seen.ready==1,"edge")
    end
"""

BURST = """
    if t==25 then tactics.signal("barrage") tactics.signal("barrage")
    elseif t==26 then
        local s=tactics.status()
        assert(s.triggers==8 and s.pending==88 and seen.flood8==1 and not seen.flood0)
    elseif t==41 then assert(tactics.status().triggers==96 and tactics.status().pending==0)
    elseif t==52 then tactics.signal("barrage")
    elseif t==55 then assert(tactics.status().triggers==96) end
"""
