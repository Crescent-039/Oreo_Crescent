"""Create both secondary editing examples from the single checked-in Storywatch project."""
from __future__ import annotations
import argparse
import json
from pathlib import Path
import tempfile

from authoring import compile_draft, need, snapshot
from starter import make, pretty
from studio import materialize


def branch(files):
    """Reuse the station mechanics. Maps and chapter-local overlays remain independent."""
    flow = json.loads(files["flow.json"])
    board = json.loads(files["Plugins/Tactics/game.json"])
    need([row["id"] for row in flow["stages"]] == ["station"], "请使用未改动的 Storywatch 样例")
    flow["id"] = "polar-branch-qa"
    flow["stages"][0]["reward"] = 10
    result = dict(files)
    for n, (key, title, prior) in enumerate((
            ("west", "西岸 · 守住港口", []),
            ("east", "东麓 · 恢复供电", ["station"]),
            ("relay", "中继站再启动", ["west", "east"])), 2):
        level = dict(flow["stages"][0], id=key, title=title, map="project/" + key + ".map", reward=10*n)
        if prior:
            level["requires"] = prior
        flow["stages"].append(level)
        sheet = dict(board["hud"]["sheets"][0], id=key, title=title)
        sheet["entry"] = sheet.pop("entry")
        board["hud"]["sheets"].append(sheet)
        for field in ("act_", "events_"):
            board[field+key] = board[field+"station"]
        result["Maps/"+key+".map"] = files["Maps/polar.map"]
        folder = "Missions/"+key+"/"
        result[folder+"chapter.json"] = pretty(dict(startup="chapterMark",
            variables=["chapterNo", "relaySeen"], commands=["chapterMark"]))
        result[folder+"mission.lua"] = (
            'Story.scene("chapterMark",function()\n'
            f'    Story.set("chapterNo",{n})\n'
            'end)\n').encode()
    result["flow.json"] = pretty(flow)
    result["Plugins/Tactics/game.json"] = pretty(board)
    return result


def create(root):
    files = snapshot(root / "Storywatch")[1]
    examples = {"first-call": make(files, "first-call", "冰原呼叫"), "PolarBranch": branch(files)}
    for name, items in examples.items():
        need(not (root/name).exists(), f"{name} 已存在，生成中止")
        compile_draft(items)
    with tempfile.TemporaryDirectory(dir=root) as tmp:
        for name, items in examples.items():
            materialize(Path(tmp)/name, items)
        for name in examples:
            (Path(tmp)/name).rename(root/name)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--mods", type=Path, required=True, help="Existing Mods directory containing Storywatch")
    create(parser.parse_args().mods.resolve())
