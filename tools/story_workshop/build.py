"""Build an offline dialogue editor from the Workshop source folder.

Usage: python tools/story_workshop/build.py --output story.html
Only the JSON authoring documents and local portrait/voice media
are embedded. The application never starts a server or evaluates map scripts.
"""
from __future__ import annotations

import argparse
import base64
import json
from pathlib import Path
import re
import wave

HERE = Path(__file__).resolve().parent
PROJECT = HERE.parents[1] / "examples/gameplay/Storywatch"
DOCS = {
    "radio": "Plugins/Radio/game.json",
    "goals": "Plugins/Goals/game.json",
    "layout": "Plugins/Radio/ui.json",
    "flow": "flow.json",
    "tactics": "Plugins/Tactics/game.json",
}
BASENAME = re.compile(r"[A-Za-z0-9_-][A-Za-z0-9_.-]{0,95}")


def media_type(name: str) -> str:
    if not BASENAME.fullmatch(name) or ".." in name:
        raise ValueError(f"Invalid asset name {name!r}")
    return {".png": "image/png", ".wav": "audio/wav"}[Path(name).suffix.lower()]


def voice_time(path: Path) -> float:
    with wave.open(str(path), "rb") as f:
        if not (f.getsampwidth() == 2 and f.getnchannels() in (1, 2)
                and 8000 <= f.getframerate() <= 48000
                and 0 < f.getnframes() <= f.getframerate() * 30):
            raise ValueError(f"Expected up to 30 seconds of PCM16, mono or stereo: {path.name}")
        if path.stat().st_size > 4 * 1024 * 1024:
            raise ValueError(f"Oversized voice line: {path.name}")
        return f.getnframes() / f.getframerate()


def load_project(folder: Path, embed: bool = True) -> dict:
    project = {k: json.loads((folder / path).read_text(encoding="utf-8-sig"))
               for k, path in DOCS.items() if k != 'tactics' or (folder / path).is_file()}
    radio = project["radio"]
    book = radio["hud"]
    declared = set(radio.get("files", []))
    names = {w["image"] for w in project["layout"] if w["kind"] == "image"}
    names.update(name for name in declared if name.lower().endswith(".wav"))
    for node in book["nodes"]:
        if "voice" not in node:
            continue
        if node["voice"] not in declared or media_type(node["voice"]) != "audio/wav":
            raise ValueError(f"Undeclared voice at {node['id']}")
    media = {}
    durations = {}
    size = 0
    for name in sorted(names):
        mime = media_type(name)
        path = folder / name
        if path.is_symlink() or not path.is_file() or path.resolve().parent != folder.resolve():
            raise ValueError(f"Expected a local regular file: {name}")
        size += path.stat().st_size
        if size > 96 * 1024 * 1024:
            raise ValueError("Too much embedded media. Select a smaller example.")
        if mime == "audio/wav":
            durations[name] = round(voice_time(path), 3)
        if embed:
            data = base64.b64encode(path.read_bytes()).decode("ascii")
            media[name] = f"data:{mime};base64,{data}"
    maps = {}
    levels = folder / "Maps"
    files = {item["map"].removeprefix("project/") for item in project["flow"]["stages"]}
    if levels.is_dir() and not levels.is_symlink():
        for f in sorted(levels.iterdir()):
            if len(files) < 128 and f.suffix.lower() in {".map", ".mpr", ".yrm"}:
                files.add(f.name)
    for name in sorted(files):
        if (not BASENAME.fullmatch(name) or ".." in name
                or Path(name).suffix.lower() not in {".map", ".mpr", ".yrm"}):
            continue
        level = levels / name
        if level.is_file() and not level.is_symlink() and level.resolve().parent == folder.resolve() / "Maps":
            waypoints = maps["project/" + name] = {}
            if level.stat().st_size >= 16 * 1024 * 1024:
                continue
            # Include only the named positions, never the terrain or art.
            text = level.read_text(encoding="latin-1")
            section = re.search(r"(?ims)^\[Waypoints\]\s*(.*?)(?=^\[|\Z)", text)
            if section:
                for number, cell in re.findall(r"(?m)^\s*(\d+)\s*=\s*(\d+)", section[1]):
                    waypoints[number] = [int(cell) % 1000, int(cell) // 1000]
    return {
        "project": project, "files": sorted(names | declared),
        "assets": media, "durations": durations, "maps": maps,
        "waypoints": maps.get(project["flow"]["stages"][0]["map"], {}),
        "base": "Mods/" + folder.name + "/",
    }


def build(folder: Path, destination: Path, embed: bool = True) -> dict:
    if destination.suffix.lower() != ".html":
        raise ValueError("The output must be an .html file")
    seed = load_project(folder, embed)
    source = (HERE / "template.html").read_text(encoding="utf-8")
    parts = {"STYLE": "style.css", "APP": "app.js", "MODEL": "model.js", "GRAPH": "graph.js",
             "TACTICS": "tactics.js", "BOARD": "board.js", "BOARD_STYLE": "board.css"}
    for slot, name in parts.items():
        source = source.replace("/*@" + slot + "*/", (HERE / name).read_text(encoding="utf-8"))
    source = source.replace("/*@SEED*/", json.dumps(
        seed, ensure_ascii=False, separators=(",", ":")
    ).replace("<", "\\u003c").replace(">", "\\u003e").replace("&", "\\u0026"))
    destination.parent.mkdir(exist_ok=True, parents=True)
    with destination.open("w", encoding="utf-8", newline="\n") as page:
        page.write(source)
    return seed


def main() -> None:
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--project", type=Path, default=PROJECT)
    p.add_argument("--output", type=Path, required=True)
    p.add_argument("--external-media", action="store_true",
                   help="Resolve loose media relative to Mods/<project>/ beside the HTML.")
    args = p.parse_args()
    data = build(args.project, args.output, not args.external_media)
    print(f"{len(data['project']['radio']['hud']['nodes'])} nodes, "
          f"{len(data['durations'])} voice clips, {sum(data['durations'].values()):.2f} s")


if __name__ == "__main__":
    main()
