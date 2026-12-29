"""Link native, verified mission builds into one lazily loaded campaign."""
from __future__ import annotations
from pathlib import Path
import hashlib
import json
import os
import re
import shutil
import struct
import subprocess
import tempfile

from authoring import Problem, need, normal_file, compile_draft, encode, signature, parse
from chapters import whole_flow, segmented
from studio import OUTPUT, HIDDEN, checked, env, write

V1 = b"OREOPAK\x01"
V2 = b"OREOPAK\x02"
MAX_BYTES = 2 << 30


def sha(path):
    normal_file(path)
    h = hashlib.sha256()
    with path.open("rb") as f:
        for part in iter(lambda: f.read(1 << 20), b""):
            h.update(part)
    return h.hexdigest()


def directory(kit, *names):
    root = kit.resolve()
    for name in names:
        root = root / name
        root.mkdir(exist_ok=True)
        normal_file(root, True)
    return root


def catalog(path, tag):
    with path.open("rb") as f:
        need(f.read(8) == tag, "战役包格式不匹配")
        length, = struct.unpack("<I", f.read(4))
        need(0 < length <= 16 << 20, "战役目录过大")
        expected = f.read(32)
        data = f.read(length)
        need(len(data) == length and hashlib.sha256(data).digest() == expected, "战役目录校验失败")
        return parse(data, path.name), f.tell()


def compile_part(kit, cache, files, sid, compiler, check_points=None):
    published = compile_draft(files, sid, single=True)
    # Rehearsal commands, breakpoints and presets also have to register. A
    # development-only change never invalidates the public gameplay payload.
    dev = compile_draft(files, sid, dev=True)
    if check_points:
        check_points(dev.meta, dev.meta["breakpoints"])
    key = hashlib.sha256(("book.2/" + compiler + "/" + signature(published.files)).encode()).hexdigest()
    diagnostic = signature(dev.files)
    target = cache / (key + ".oreopak")
    info = cache / (key + ".json")
    row, trusted = {}, False
    if info.is_file() and target.is_file():
        normal_file(info)
        normal_file(target)
        try:
            if info.stat().st_size <= 2048:
                row = json.loads(info.read_bytes())
            trusted = (isinstance(row, dict) and row.get("key") == key
                       and target.stat().st_size <= 530 << 20 and sha(target) == row.get("id"))
        except (OSError, ValueError):
            trusted = False
    if not trusted or row.get("diagnostic") != diagnostic:
        checked(kit, dev)
        if not trusted:
            result = checked(kit, published, True)
            archive = Path(result["path"])
            need(sha(archive) == result["id"], f"{sid} · 构建内容发生变化")
            with tempfile.TemporaryDirectory(dir=cache) as folder:
                staged = Path(folder) / "checked.oreopak"
                shutil.copyfile(archive, staged)
                need(sha(staged) == result["id"], f"{sid} · 原生包复制校验失败")
                os.replace(staged, target)
            row = dict(id=result["id"], key=key)
        row["diagnostic"] = diagnostic
        write(info, encode(row))
    need(sha(target) == row["id"], "读取分关缓存时内容已改变")
    return target, dict(stage=sid, reused=trusted, id=row["id"], nodes=len(dev.meta["pages"]),
                        roles=len(dev.meta["roles"]), media=len(dev.meta["media"]))


def link(flow, pieces, target):
    directory_data = {"version": 2, "flow": encode(flow).decode("utf8"), "stages": [], "chunks": []}
    found, offset, repeated = {}, 0, 0
    for sid, package in pieces:
        header, start = catalog(package, V1)
        need(header["version"] == 1, "需要已校验的单关原生包")
        links = [pair for pair in header["files"] if pair["name"] != "flow.json"]
        directory_data["stages"].append(dict(id=sid, files=links))
        want = {p["blob"] for p in links}
        for chunk in header["chunks"]:
            key = chunk["key"]
            if key not in want:
                continue
            if key in found:
                repeated += chunk["stored"]
                continue
            length = chunk["stored"]
            need(0 < length <= 128 << 20 and 0 <= chunk["offset"] <= MAX_BYTES, "无效的分关文件索引")
            found[key] = (package, start + chunk["offset"], length)
            directory_data["chunks"].append(dict(chunk, offset=offset))
            offset += length
    header = encode(directory_data)
    need(len(header) <= 16 << 20 and offset + len(header) + 44 <= MAX_BYTES, "战役包过大，请拆分为多个战役")
    with target.open("xb") as f:
        f.write(V2 + struct.pack("<I", len(header)) + hashlib.sha256(header).digest() + header)
        for path, pos, size in found.values():
            with path.open("rb") as src:
                src.seek(pos)
                while size:
                    data = src.read(min(1 << 20, size))
                    need(data, "缓存读取时被截断")
                    f.write(data)
                    size -= len(data)
    return dict(chunks=len(found), deduplicated=repeated)


def verify(kit, path):
    proc = subprocess.run([str(kit / "OreoStudio.exe"), "--campaign", str(path), "--game", str(kit / "Oreo.exe"),
                           "--story-check", "--json"], cwd=kit, env=env(), timeout=600,
                          capture_output=True, creationflags=HIDDEN)
    try:
        doc = json.loads(proc.stdout)
    except ValueError:
        doc = {}
    need(not proc.returncode and doc.get("ok") and doc.get("id") == sha(path),
         doc.get("error") or (proc.stderr + proc.stdout).decode("utf8", "replace")[:1024] or "整包校验失败")
    return doc


def publish(kit, project, files, progress=None, checkpoint=None, points=None, testing=False):
    need(re.fullmatch(r"[A-Za-z0-9][A-Za-z0-9_-]{0,47}", project.name), "无效的工程名称")
    flow = whole_flow(files)
    cache = directory(kit, OUTPUT, "StoryCache", project.name)
    compiler = sha(kit / "OreoStudio.exe")
    volume = set()
    rows, pieces = [], []
    for i, level in enumerate(flow["stages"]):
        if checkpoint:
            checkpoint()
        sid = level["id"]
        volume.add(level.get("volume", ""))
        if progress:
            progress(f"校验并构建 {i+1}/{len(flow['stages'])} · {level['title']}")
        try:
            part, row = compile_part(kit, cache, files, sid, compiler, points)
        except Exception as exc:
            raise Problem(f"关卡 {sid} · {exc}") from exc
        pieces.append((sid, part))
        rows.append(row)
    dest = directory(kit, OUTPUT, "StoryQA", "Packages") if testing else directory(kit, "Builds")
    if progress:
        progress("核对各关独立脚本、地图和共享文件")
    with tempfile.TemporaryDirectory(dir=dest, prefix="campaign-") as folder:
        draft = Path(folder) / "verify.oreopak"
        if segmented(files):
            stats = link(flow, pieces, draft)
        else:
            shutil.copyfile(pieces[0][1], draft)
            stats = {"deduplicated": 0}
        doc = verify(kit, draft)
        if doc["format"] == 2:
            need({p["stage"] for p in doc["parts"]} == {sid for sid, _ in pieces}, "整包关卡目录不完整")
        need(sha(kit / "OreoStudio.exe") == compiler, "构建中工坊被替换，请重试")
        if checkpoint:
            checkpoint()
        name = dest / f"{project.name}-{doc['id'][:16]}.oreopak"
        if name.exists():
            need(sha(name) == doc["id"], "已有同名不同内容的战役包，未覆盖")
        else:
            try:
                os.link(draft, name)
            except OSError:
                if name.exists():
                    need(sha(name) == doc["id"], "发布文件发生冲突")
                else:
                    # FAT/exFAT on Windows do not provide hard links. The
                    # temporary file is on the same volume as its destination.
                    draft.rename(name)
    return dict(file=str(name), sha=doc["id"], bytes=name.stat().st_size, format=doc["format"],
                stages=len(rows), volumes=len(volume), nodes=sum(r["nodes"] for r in rows),
                reused=sum(r["reused"] for r in rows), parts=rows, **stats)
