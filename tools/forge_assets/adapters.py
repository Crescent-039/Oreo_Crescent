"""Only explicit CLI calls can launch Blender or Oreo FX in local batch mode."""
from __future__ import annotations

from hashlib import sha256
from io import BytesIO
import json
import os
from pathlib import Path
import struct
import subprocess
import tempfile
import wave

from .project import MAX_SOURCE, extension, local, read, register, require, sha


def _batch(executable: Path, names: set[str], arguments: list, work: Path, timeout: int):
    exe = local(executable)
    require(exe.is_file() and exe.name.casefold() in names, f"Expected {sorted(names)}")
    # Do not load startup add-ons, attach to an open editor, or inherit
    # another application's Python modules. Keep temporary data private.
    env = os.environ.copy()
    for key in ("PYTHONHOME", "PYTHONPATH", "BLENDER_USER_SCRIPTS", "BLENDER_SYSTEM_SCRIPTS"):
        env.pop(key, None)
    env.update(TEMP=str(work), TMP=str(work), TMPDIR=str(work),
               BLENDER_USER_CONFIG=str(work / "config"), BLENDER_USER_SCRIPTS=str(work / "scripts"),
               BLENDER_USER_DATAFILES=str(work / "data"), BLENDER_USER_EXTENSIONS=str(work / "extensions"),
               PYTHONDONTWRITEBYTECODE="1")
    proc = subprocess.run([str(exe), *map(str, arguments)], cwd=work,
                          stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                          creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0), env=env,
                          timeout=timeout, check=False)
    if proc.returncode:
        log = (proc.stdout + b"\n" + proc.stderr)[-1400:].decode("utf8", "replace")
        raise ValueError(f"{exe.name} failed ({proc.returncode})\n{log}")
    return proc.stdout


def glb_details(data: bytes) -> dict:
    require(len(data) >= 20, "Truncated GLB")
    magic, version, length, n, kind = struct.unpack_from("<4sIII4s", data)
    require(magic == b"glTF" and version == 2 and length == len(data)
            and kind == b"JSON" and n <= length - 20, "Expected GLB 2.0")
    doc = json.loads(data[20:20+n])
    require(doc.get("meshes") and not doc.get("skins"), "Export rigid mesh nodes only")
    require(not any("uri" in x for x in doc.get("buffers", [])), "Use embedded buffers")
    require(all(x.get("mimeType") == "image/png" and "bufferView" in x and "uri" not in x
                for x in doc.get("images", [])), "Use embedded PNG textures")
    require(any(n.get("name", "").lower() == "body" for n in doc.get("nodes", [])),
            "Missing body node. Pass --body with an exact Blender object name.")
    return dict(meshes=len(doc["meshes"]), images=len(doc.get("images", [])),
                clips=len(doc.get("animations", [])), nodes=len(doc["nodes"]))


def file_digest(path: Path) -> str:
    require(path.is_file(), "Expected a regular file")
    digest = sha256()
    with path.open("rb") as stream:
        for block in iter(lambda: stream.read(1 << 20), b""):
            digest.update(block)
    return digest.hexdigest()


def blender(args):
    src = local(args.input)
    require(src.suffix.lower() == ".blend" and extension(args.output) == "glb",
            "Expected .blend input and .glb output")
    before = file_digest(src)
    with tempfile.TemporaryDirectory(dir=local(args.project), prefix=".forge-blender-") as td:
        work = Path(td)
        target = work / "model.glb"
        script = Path(__file__).resolve().with_name("blender_export.py")
        cmd = ["--background", "--factory-startup", "--disable-autoexec", "--offline-mode",
               "--python-exit-code", "7", "--python", script, "--", src, target]
        if args.body:
            cmd.append(args.body)
        _batch(args.blender, {"blender", "blender.exe"}, cmd, work, args.timeout)
        data = read(target)
    require(file_digest(src) == before, "Blend file changed during export")
    origin = dict(tool="blender", blendSha256=before, **glb_details(data))
    return register(args, "glb", data, origin)


def oreofx(args):
    src = local(args.input)
    kind = extension(args.output)
    require(kind in {"png", "shp"}, "Expected .png or .shp output")
    extra = None
    origin = dict(tool="oreofx", mode="import")
    if src.suffix.lower() == ".json":
        require(args.oreofx is not None, "Rendering a project requires explicit --oreofx")
        require(args.palette is None, "Use --palette only with an existing SHP")
        project = read(src, 128 << 20)
        doc = json.loads(project.decode("utf-8-sig"))
        require(isinstance(doc, dict) and isinstance(doc.get("frames"), int),
                "Select an Oreo FX project JSON")
        with tempfile.TemporaryDirectory(dir=local(args.project), prefix=".forge-fx-") as td:
            work = Path(td)
            (work / "scene.json").write_bytes(project)
            task = (dict(name="render_animation", arguments=dict(path="effect.png", format="apng"))
                    if kind == "png" else dict(name="render_shp", arguments=dict(path="sprite")))
            (work / "batch.json").write_text(json.dumps([task]), encoding="utf8")
            output = _batch(args.oreofx, {"oreofx-mcp", "oreofx-mcp.exe"},
                            ["--batch", "batch.json", "--project", "scene.json"], work, args.timeout)
            report, = json.loads(output)
            require(report.get("state") == "completed" and report.get("progress") == 1,
                    "Oreo FX render did not complete")
            require(report.get("clipped") is False or args.allow_clipped,
                    "Oreo FX reports clipping. Adjust framing or pass --allow-clipped.")
            origin.update(mode="render", projectSha256=sha(project), clipped=report.get("clipped"),
                          fps=doc.get("fps"), first=doc.get("first"), last=doc.get("last"))
            if kind == "png":
                data = read(work / "effect.png")
            else:
                data = read(work / "sprite" / "FX.shp")
                extra = read(work / "sprite" / "FX.pal", 768)
    else:
        require(src.suffix.lower() == "." + kind and args.oreofx is None,
                "Choose matching existing files or render a project JSON")
        data = read(src)
        if kind == "shp":
            require(args.palette is not None, "Provide the matching PAL via --palette")
            extra = read(local(args.palette), 768)
        else:
            require(args.palette is None, "APNG does not use a PAL")
    if kind == "png":
        require(data.startswith(b"\x89PNG\r\n\x1a\n"), "Expected PNG/APNG")
    else:
        require(len(data) >= 32 and data[:2] == b"\x00\x00", "Expected SHP(TS)")
    defaults = {}
    if origin.get("fps"):
        defaults["fps"] = origin["fps"]
    if isinstance(origin.get("first"), int) and isinstance(origin.get("last"), int):
        defaults["frames"] = origin["last"] - origin["first"] + 1
    return register(args, kind, data, origin, extra=extra, defaults=defaults)


WRITERS = {"SaveImage", "OreoTerrainDDS", "OreoTerrainMixDDS"}


def workflow(path: Path) -> dict:
    data = read(path, 8 << 20)
    doc = json.loads(data.decode("utf-8-sig"))
    require(isinstance(doc, dict), "Expected a ComfyUI graph")
    if isinstance(doc.get("nodes"), list):
        names = [node.get("type") for node in doc["nodes"] if isinstance(node, dict)]
        layout = "editor"
    else:
        names = [node.get("class_type") for node in doc.values() if isinstance(node, dict)]
        layout = "api"
    names = [name for name in names if isinstance(name, str) and name]
    require(names, "No ComfyUI nodes")
    return dict(workflowSha256=sha(data), layout=layout, nodes=len(names),
                writers=sorted(set(names) & WRITERS))


def workflows(args):
    root = local(args.root)
    require(root.is_dir(), "Choose the workflows directory")
    rows, skipped = [], 0
    for path in sorted(root.rglob("*.json")):
        try:
            details = workflow(path)
        except (OSError, ValueError, RecursionError):
            skipped += 1
            continue
        rows.append(dict(file=path.relative_to(root).as_posix(), **details))
        if len(rows) >= args.limit:
            break
    return dict(workflows=rows, skipped=skipped)


def comfy(args):
    # A graph is provenance only. Never submit a queue request, import a
    # custom node, or guess an output by reading another user's history.
    info = workflow(local(args.workflow))
    src = local(args.input)
    kind = extension(src.name)
    require(kind in {"png", "webp", "dds"} and extension(args.output) == "dds",
            "Use an existing PNG, WebP or DDS result and a .dds output")
    data = read(src)
    require((kind == "png" and data.startswith(b"\x89PNG\r\n\x1a\n")) or
            (kind == "webp" and data.startswith(b"RIFF") and data[8:12] == b"WEBP") or
            (kind == "dds" and data.startswith(b"DDS ")), "Result signature mismatch")
    return register(args, kind, data, dict(tool="comfyui", mode="result", **info))


def _wav(data: bytes, pcm16: bool):
    with wave.open(BytesIO(data), "rb") as src:
        channels = src.getnchannels()
        rate = src.getframerate()
        width = src.getsampwidth()
        frames = src.getnframes()
        require(channels in (1, 2) and width in (1, 2, 3, 4) and rate > 0 and frames > 0,
                "Expected mono or stereo PCM")
        require(width <= 2 or pcm16, "24/32-bit input requires explicit --pcm16 for Oreo playback")
        raw = src.readframes(frames)
        require(len(raw) == frames * width * channels, "Truncated WAV")
    converted = pcm16 and width > 2
    if converted:
        # Keep the two most significant little-endian bytes of each integer.
        # Do not alter sample rate, timing, channel order, level or original file.
        pcm = bytearray(frames * channels * 2)
        pcm[0::2], pcm[1::2] = raw[width-2::width], raw[width-1::width]
        out = BytesIO()
        with wave.open(out, "wb") as dst:
            dst.setnchannels(channels)
            dst.setsampwidth(2)
            dst.setframerate(rate)
            dst.writeframes(pcm)
        result = out.getvalue()
    else:
        result = data
    return result, dict(tool="sonniss", sourceSha256=sha(data), sampleRate=rate,
                        channels=channels, frames=frames, sourceBits=width * 8, converted=converted)


def sonniss(args):
    root = local(args.library)
    require(root.is_dir() and not args.input.is_absolute() and not args.input.drive
            and ".." not in args.input.parts and args.input.suffix.lower() == ".wav",
            "Choose a WAV relative to the local Sonniss root")
    src = local(root / args.input)
    require(src.is_relative_to(root) and extension(args.output) == "wav", "Outside the WAV library")
    data, details = _wav(read(src), args.pcm16)
    return register(args, "wav", data, details)


def imported(args):
    path = local(args.input)
    kind = extension(path.name)
    require(kind in {"glb", "vxl", "hva", "shp", "pal", "png", "webp", "dds", "pcx"},
            "For WAV use sonniss with an explicit local library")
    return register(args, kind, read(path, MAX_SOURCE), {"tool": "import"})
