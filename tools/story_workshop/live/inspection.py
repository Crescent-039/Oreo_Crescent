"""Open an assembled chapter in the existing visual editor without flattening the source project."""
from __future__ import annotations

import hashlib
import io
import json
import re
import wave

from audit import entrypoints, sources
from authoring import FLOW, GOALS, RADIO, TACTICS, normal_file, parse, need, plain_name


def positions(data):
    marks = {}
    section = False
    for raw in data.splitlines():
        row = raw.strip()
        if row.startswith(b"["):
            section = row.lower().startswith(b"[waypoints]")
        elif section:
            m = re.match(rb"(\d{1,10})\s*=\s*(\d{1,10})", row)
            if m:
                x = int(m[2])
                marks[m[1].decode()] = [x % 1000, x // 1000]
    return marks


def seed(draft, project, remember, source):
    files = draft.files

    def cfg(path):
        return parse(files[path], path)
    scene = {"flow": cfg(FLOW), "goals": cfg(GOALS + "/game.json"), "tactics": cfg(TACTICS + "/game.json"),
             "radio": cfg(RADIO + "/game.json"), "layout": cfg(RADIO + "/ui.json")}
    level = scene["flow"]["stages"][0]
    media, lengths = {}, {}
    names = {w["image"] for w in scene["layout"] if "image" in w} | set(scene["radio"].get("files", []))
    for name in sorted(names):
        if not plain_name(name, (".wav", ".png")) or name not in files:
            continue
        content = files[name]
        if name.endswith(".wav"):
            try:
                with wave.open(io.BytesIO(content), "rb") as audio:
                    lengths[name] = round(audio.getnframes() / max(1, audio.getframerate()), 3)
            except (wave.Error, EOFError):
                lengths[name] = 0
        key = hashlib.sha256(content).hexdigest() + name[-4:]
        remember(key, content)
        media[name] = "chapter-media/" + key
    entries = {node for _, _, line in sources(source, level["id"]) for node in entrypoints(line)}
    points = positions(files["Maps/" + draft.meta["map"]])
    return {"project": scene, "files": list(media), "durations": lengths, "assets": media,
            "base": "chapter-media/", "maps": {level["map"]: points}, "waypoints": points,
            "inspection": {"project": project, "stage": level["id"], "title": level["title"],
                           "entries": sorted(entries), "scripted": draft.meta["mode"] == "script"}}


def page(path, draft, project, remember, source):
    need(normal_file(path).st_size < 160 << 20, "剧情工坊模板过大")
    template = path.read_bytes()
    marker = b'<script id="seed" type="application/json">'
    head, found, tail = template.partition(marker)
    _, closed, foot = tail.partition(b"</script>")
    need(found and closed and b"boot.inspection" in foot, "请更新工具包中的 02-剧情工坊.html 后再试读分关。")
    data = json.dumps(seed(draft, project, remember, source), ensure_ascii=False, separators=(",", ":"))
    safe = data.replace("<", r"\u003c").replace(">", r"\u003e").replace("&", r"\u0026")
    return head + found + safe.encode("utf-8") + closed + foot
