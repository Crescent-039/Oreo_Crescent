"""Put immutable sources and a compare-and-swap manifest into a selected project."""
from __future__ import annotations

from contextlib import contextmanager
import hashlib
import json
import os
from pathlib import Path
import re
import stat
import tempfile

MAX_SOURCE = 96 << 20
MAX_MANIFEST = 256 << 10
FORMATS = {"png", "webp", "dds", "pcx", "shp", "pal", "hva", "vxl", "glb", "wav"}
META_FIELDS = {"scale", "anchor", "muzzles", "teamColor", "palette", "events", "fps",
               "frames", "size", "modelSize", "pictureSize"}


def require(condition, message):
    if not condition:
        raise ValueError(message)


def sha(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def encode(value) -> bytes:
    return (json.dumps(value, indent=2, ensure_ascii=False, allow_nan=False) + "\n").encode()


def ident(value: str) -> str:
    require(isinstance(value, str) and re.fullmatch(r"[A-Za-z][A-Za-z0-9._-]{0,47}", value),
            f"Invalid recipe or plugin ID {value!r}")
    return value


def extension(value: str) -> str:
    return Path(value).suffix.lower().lstrip(".")


def output_name(value: str) -> str:
    require(isinstance(value, str) and 1 <= len(value.encode()) <= 155
            and not value.startswith(".") and ".." not in value
            and not any(ord(c) < 32 or c in '\\/:|*<>"?~' for c in value)
            and not re.fullmatch(r"CON|AUX|PRN|NUL|CONIN\$|CONOUT\$|(?:COM|LPT)\d",
                                 value.split(".", 1)[0].rstrip(), re.I)
            and extension(value) in FORMATS, f"Invalid output {value!r}")
    return value


def plain(path: Path):
    mode = path.lstat()
    require(not stat.S_ISLNK(mode.st_mode) and not (getattr(mode, "st_file_attributes", 0) & 0x400),
            f"Refusing link or reparse point {path}")
    return mode


def folder(path: Path) -> Path:
    path.mkdir(exist_ok=True)
    require(stat.S_ISDIR(plain(path).st_mode), f"Invalid directory {path}")
    return path


def local(path: Path) -> Path:
    """All external paths come from CLI arguments, never a project manifest."""
    require(not str(path).startswith(("//", "\\\\")), "Choose a local path")
    absolute = path.resolve(strict=True)
    require(not str(absolute).startswith(("//", "\\\\")), "Choose a local path")
    return absolute


def read(path: Path, limit: int = MAX_SOURCE) -> bytes:
    mode = plain(path)
    require(stat.S_ISREG(mode.st_mode) and 0 < mode.st_size <= limit,
            f"Invalid file size or type {path}")
    with path.open("rb") as f:
        value = f.read(limit + 1)
    require(len(value) == mode.st_size, f"File changed during import {path}")
    return value


@contextmanager
def staged(directory: Path, data: bytes):
    f = tempfile.NamedTemporaryFile(dir=directory, delete=False)
    tmp = Path(f.name)
    try:
        with f:
            f.write(data)
            f.flush()
            os.fsync(f.fileno())
        yield tmp
    finally:
        tmp.unlink(missing_ok=True)


def immutable(path: Path, data: bytes):
    """Create atomically. Reusing any content address checks the bytes."""
    if os.path.lexists(path):
        require(read(path) == data, f"Corrupt source at {path.name}")
        return
    with staged(path.parent, data) as tmp:
        os.link(tmp, path)


def unique(pairs):
    result = {}
    for key, value in pairs:
        require(key not in result, f"Duplicate JSON key {key}")
        result[key] = value
    return result


def load_manifest(path: Path):
    if not os.path.lexists(path):
        return None, {"version": 1, "recipes": []}
    raw = read(path, MAX_MANIFEST)
    doc = json.loads(raw.decode("utf-8-sig"), object_pairs_hook=unique)
    require(isinstance(doc, dict) and set(doc) == {"version", "recipes"} and doc["version"] == 1
            and isinstance(doc["recipes"], list), "Invalid Assets/recipes.json")
    return sha(raw), doc


def register(args, source_format: str, source: bytes, origin: dict, *, extra=None, defaults=None):
    """Register only. Installing outputs still requires an explicit Forge transaction."""
    project = local(args.project)
    require(project.is_dir(), "Select a local mod directory")
    rid, plugin, output = ident(args.id), ident(args.plugin), output_name(args.output)
    dst = extension(output)
    require(source_format in FORMATS and 0 < len(source) <= MAX_SOURCE, "Unsupported source")
    require(dst == source_format or
            (dst in {"png", "dds"} and source_format in {"png", "webp", "dds", "pcx"}),
            f"Unsupported conversion {source_format} to {dst}")
    assets = folder(project / "Assets")
    manifest = assets / "recipes.json"
    before, doc = load_manifest(manifest)
    rows = doc["recipes"]
    names = {}
    files = {}
    for row in rows:
        require(isinstance(row, dict), "Invalid recipe")
        key = ident(row.get("id")).casefold()
        name = output_name(row.get("output")).casefold()
        require(key not in names and name not in files, "Duplicate recipe or output")
        names[key] = row
        files[name] = key
    wanted = [(rid, output, source_format, source)]
    if extra is not None:
        require(extra and len(extra) == 768 and dst == "shp", "Expected a 768-byte PAL")
        wanted.append((ident(rid + ".palette"), output_name(output[:-4] + ".pal"), "pal", extra))
    updates, blobs = [], {}
    changed = False
    for key, filename, fmt, data in wanted:
        old = names.get(key.casefold())
        require(old is None or (old["id"] == key and old.get("plugin") == plugin
                                and old["output"] == filename),
                f"{key} already belongs to another plugin or output")
        require(files.get(filename.casefold(), key.casefold()) == key.casefold(),
                f"{filename} already belongs to another recipe")
        digest = sha(data)
        component = digest + "." + fmt
        blobs[component] = data
        row = dict(old or {})
        row.pop("from", None)
        row.update(id=key, plugin=plugin, source="sources/" + component,
                   sha256=digest, output=filename)
        if key == rid:
            if args.depends is not None:
                dependencies = [ident(v) for v in args.depends]
                require(len(dependencies) == len(set(dependencies)) <= 32 and key not in dependencies,
                        "Dependencies must be unique, at most 32 and cannot include this recipe")
                row["depends"] = dependencies
            # Keep authoring hints, but never make an old frame rate, frame
            # count or size override the facts measured on this new source.
            meta = dict(row.get("meta", {}))
            meta.update(defaults or {})
            if args.meta is not None:
                raw = read(local(args.meta), MAX_MANIFEST)
                supplied = json.loads(raw.decode("utf-8-sig"), object_pairs_hook=unique)
                require(isinstance(supplied, dict), "--meta requires a JSON object")
                meta.update(supplied)
            if extra is not None:
                meta["palette"] = rid + ".palette"
            require(not set(meta) - META_FIELDS, f"Unknown metadata fields {sorted(set(meta) - META_FIELDS)}")
            if meta:
                row["meta"] = meta
        changed |= old != row
        if old is not None and old != row:
            require(args.replace == before, f"Changing {key} requires --replace {before}")
        if old is None:
            rows.append(row)
        else:
            rows[rows.index(old)] = row
        updates.append(row)
    require(args.replace is None or args.replace == before, "Manifest revision changed")
    require(len(rows) <= 128, "More than 128 recipes")
    payload = encode(doc)
    require(len(payload) <= MAX_MANIFEST, "Manifest exceeds 256 KiB")
    receipt = dict(version=1, origin=origin, recipes=updates)
    audit = encode(receipt)
    require(len(audit) <= MAX_MANIFEST, "Receipt too large")
    receipt_name = sha(audit) + ".json"
    # No file names from a recipe are used as paths under the project.
    lock = assets / ".import.lock"
    handle = lock.open("xb")
    try:
        with handle:
            require(load_manifest(manifest)[0] == before, "Manifest changed during import")
            src = folder(assets / "sources")
            logs = folder(assets / "receipts")
            for name, data in blobs.items():
                immutable(src / name, data)
            immutable(logs / receipt_name, audit)
            if changed:
                with staged(assets, payload) as tmp:
                    require(load_manifest(manifest)[0] == before, "Manifest changed during import")
                    os.replace(tmp, manifest)
    finally:
        lock.unlink(missing_ok=True)
    return dict(ok=True, manifest="Assets/recipes.json", manifestSha256=sha(payload) if changed else before,
                receipt="Assets/receipts/" + receipt_name, **receipt)
