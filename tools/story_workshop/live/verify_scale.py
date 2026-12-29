"""Exercise the native large-campaign packer. No game launch or player save."""
from __future__ import annotations
import argparse
import json
from pathlib import Path
import tempfile
import time

import audit
from authoring import LAB, Problem, snapshot
from book import catalog, publish, V2, verify
from control import points_for
from starter import pretty
from studio import write
from test_campaign import large, SOURCE


def check(ok, message):
    if not ok:
        raise AssertionError(message)


def run(kit, out, count):
    out.mkdir(parents=True, exist_ok=False)
    files = large(snapshot(SOURCE)[1], count)
    report = audit.inspect(files, kit)
    totals = report["counts"]
    print(totals, flush=True)
    check(report["ok"] and totals["actors"] > 12 and totals["nodes"] > 512, report["issues"][:2])
    builds = []
    forge = kit / "StudioOutput" / "Forge"
    original = set(forge.glob("StoryBuild*"))
    sources = set((kit / "Mods").glob("StoryBuild*"))

    def build(contents):
        start = time.monotonic()
        result = publish(kit, Path("LongWinter" + str(count)), contents, print, points=points_for, testing=True)
        result["seconds"] = round(time.monotonic() - start, 2)
        print(result["sha"], result["reused"], result["seconds"], flush=True)
        check(set(forge.glob("StoryBuild*")) == original, "unclaimed intermediate Forge artifacts")
        check(set((kit / "Mods").glob("StoryBuild*")) == sources, "temporary source directory left behind")
        catalog_data, _ = catalog(Path(result["file"]), V2)
        check(len(catalog_data["stages"]) == count, "stage count")
        for stage in catalog_data["stages"]:
            check(not any(f["name"].startswith((LAB, "Library", "Missions", "QA.json"))
                          for f in stage["files"]), "leaked authoring content")
        builds.append(result)
        return result

    first = build(files)
    same = build(files)
    check(first["sha"] == same["sha"] and same["reused"] == count, "unstable incremental pack")
    key = "Missions/relay03/dialogue.json"
    phrases = json.loads(files[key])
    phrases[0]["text"] = "中继站的声音变了"
    changed = build({**files, key: pretty(phrases)})
    check(first["sha"] != changed["sha"] and changed["reused"] == count - 1, "wrong invalidation count")
    check([p["stage"] for p in changed["parts"] if not p["reused"]] == ["relay03"], "wrong mission rebuilt")
    with tempfile.TemporaryDirectory(dir=out) as folder:
        broken = Path(folder) / "damaged.oreopak"
        data = bytearray(Path(changed["file"]).read_bytes())
        data[-1] ^= 1
        broken.write_bytes(data)
        try:
            verify(kit, broken)
        except Problem as exc:
            print("Corruption rejected:", str(exc)[:240], flush=True)
        else:
            raise AssertionError("damage to the final block was not detected")
    for result in builds:
        result["file"] = Path(result["file"]).name
    write(out / "scale.json", pretty(dict(counts=totals, runs=builds, corruptionRejected=True)))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--kit", required=True, type=Path, help="Isolated single-player tools directory")
    parser.add_argument("--output", required=True, type=Path, help="New directory for the measured results")
    parser.add_argument("--stages", type=int, default=16)
    args = parser.parse_args()
    if not 16 <= args.stages <= 128:
        parser.error("Choose 16–128 stages")
    run(args.kit.resolve(), args.output.resolve(), args.stages)
