"""Run a disposable asset -> transaction -> package -> undo demonstration.

python -m tools.forge_examples.assets --studio PATH [--data PATH]
No art downloads, running editor, GPU or game window. --data additionally
runs the EngineLab headless regression suite on the candidate.
"""
from __future__ import annotations

import argparse
import base64
from hashlib import sha256
import json
from pathlib import Path
import shutil
from struct import pack
import tempfile
import zlib

from .workflow import ROOT, connect, hashes, require


def png(color, side=8):
    def chunk(tag, data):
        return pack(">I", len(data)) + tag + data + pack(">I", zlib.crc32(tag + data))

    pixels = (b"\0" + bytes(color) * side) * side
    return (b"\x89PNG\r\n\x1a\n"
            + chunk(b"IHDR", pack(">IIBBBBB", side, side, 8, 6, 0, 0, 0))
            + chunk(b"IDAT", zlib.compress(pixels)) + chunk(b"IEND", b""))


IDENTITY = (1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0)


def voxel():
    column = pack("<ii7B", 0, 6, 0, 2, 16, 20, 17, 30, 2)
    return (pack("<16s4I", b"Voxel Animation", 1, 1, 1, len(column))
            + bytes(770) + pack("<16sIII", b"hull", 0, 0, 0) + column
            + pack("<III19f4B", 0, 4, 8, 1, *IDENTITY, 0, 0, 0, 1, 1, 2, 1, 1, 2, 4))


def hva(section=b"hull"):
    return pack("<16sII16s24f", b"unit", 2, 1, section, *IDENTITY, *IDENTITY)


def model():
    # Three positions, two key times and two translation keys. All buffers
    # are embedded. The body extends two units along glTF's forward axis.
    binary = pack("<17f", -1, 0, -1, 1, 0, -1, 0, 1, 1, 0, 1, 0, 0, 0, 0, 1, 0)
    doc = dict(asset={"version": "2.0"}, scene=0, scenes=[dict(nodes=[0])],
               nodes=[dict(name="body", mesh=0)],
               meshes=[dict(primitives=[dict(attributes=dict(POSITION=0))])],
               buffers=[dict(byteLength=len(binary))],
               bufferViews=[dict(buffer=0, byteOffset=k, byteLength=n)
                            for k, n in [(0, 36), (36, 8), (44, 24)]],
               accessors=[dict(bufferView=i, componentType=5126, count=n, type=t)
                          for i, (n, t) in enumerate([(3, "VEC3"), (2, "SCALAR"), (2, "VEC3")])],
               animations=[dict(name="fire", samplers=[dict(input=1, output=2, interpolation="LINEAR")],
                                channels=[dict(sampler=0, target=dict(node=0, path="translation"))])])
    src = json.dumps(doc, separators=(",", ":")).encode()
    src += b" " * (-len(src) % 4)
    return (pack("<4sIII4s", b"glTF", 2, 28 + len(src) + len(binary), len(src), b"JSON") + src
            + pack("<I4s", len(binary), b"BIN\0") + binary)


def setup(project: Path):
    asset = project / "Assets"
    source = asset / "src"
    source.mkdir(parents=True)
    (source / "badge.png").write_bytes(png((10, 140, 253, 128)))
    (source / "mask.png").write_bytes(png((255, 0, 0, 255)))
    (source / "rig.glb").write_bytes(model())
    (source / "unit.vxl").write_bytes(voxel())
    (source / "unit.hva").write_bytes(hva())
    (source / "colors.pal").write_bytes(bytes(i % 64 for i in range(768)))
    (source / "dot.shp").write_bytes(
        pack("<8H12xI4B", 0, 2, 2, 1, 0, 0, 2, 2, 32, 0, 16, 31, 90))
    recipes = [
        dict(id="badge", source="src/badge.png", output="badge.png",
             meta=dict(size=[8, 8], pictureSize=[4, 4], teamColor="tint", scale=0.5, anchor=[4, 7])),
        {"id": "texture", "from": "badge", "output": "tile.dds"},
        dict(id="tint", source="src/mask.png", output="badge.mask.png"),
        dict(id="colors", source="src/colors.pal", output="colors.pal"),
        dict(id="sprite", source="src/dot.shp", output="dot.shp",
             meta=dict(palette="colors", teamColor="indexed")),
        dict(id="pose", source="src/unit.hva", output="unit.hva"),
        dict(id="unit", source="src/unit.vxl", output="unit.vxl",
             meta=dict(frames=2, teamColor="indexed")),
        dict(id="rig", source="src/rig.glb", output="rig.glb",
             meta=dict(scale=2, anchor=[0, 0, 0], modelSize=256, muzzles=dict(main=[0, 1, 2]),
                       events=[dict(name="shot", clip="fire", frame=1, muzzle="main", asset="badge")])),
    ]
    for recipe in recipes:
        recipe["plugin"] = "lab.arc"
    manifest = asset / "recipes.json"
    manifest.write_text(json.dumps(dict(version=1, recipes=recipes), indent=2), encoding="utf8")
    return source, manifest


def invalid_cases(call, source, manifest, plan):
    original = manifest.read_bytes()
    for changes in (dict(source="../mod.ini"), dict(source="C:/bad.png"),
                    dict(depends=["texture"]), dict(depends=["notDefined"]),
                    dict(output="RIG.GLB"), dict(command="forbidden")):
        broken = json.loads(original)
        broken["recipes"][0].update(changes)
        manifest.write_bytes(json.dumps(broken).encode())
        call("asset.plan", reject=True)
    broken = json.loads(original)
    broken["recipes"][-1]["meta"]["events"][0]["frame"] = 2
    manifest.write_bytes(json.dumps(broken).encode())
    check = call("asset.build", dict(base=plan["base"]))
    require(not check["ok"] and not check["edits"]
            and any("events/0" in d["message"] for d in check["diagnostics"]), check)
    manifest.write_bytes(original)
    (source / "unit.hva").write_bytes(hva(b"wrong"))
    check = call("asset.inspect", dict(id="unit"))
    require(not check["ok"] and "section" in str(check["diagnostics"]), "HVA mismatch accepted")
    (source / "unit.hva").write_bytes(hva())
    initial = (source / "badge.png").read_bytes()
    for invalid in (b"bad", png((1, 2, 3, 4), 4)):
        (source / "badge.png").write_bytes(invalid)
        failed = call("asset.build", dict(base=plan["base"]))
        require(not failed["ok"] and failed["edits"] == [], "Invalid image produced an edit")
    (source / "badge.png").write_bytes(png((100, 140, 253, 128)))
    call("asset.build", dict(base=plan["base"], fingerprint=plan["fingerprint"]), reject=True)
    (source / "badge.png").write_bytes(initial)


def demonstrate(studio: Path, root: Path, data: Path | None):
    project = root / "Mods" / "EngineLab"
    shutil.copytree(ROOT / "examples" / "gameplay" / "EngineLab", project)
    source, manifest = setup(project)
    baseline = hashes(project)
    with connect(studio, data or root, project) as call:
        inputs = call("asset.list")["items"]
        require(len(inputs) == 8, inputs)
        selected = call("asset.plan", dict(targets=["texture"]))
        require(selected["rebuild"] == ["tint", "badge", "texture"], selected)
        first = call("asset.plan")
        require(first["ok"] and len(first["missing"]) == 8, first)
        invalid_cases(call, source, manifest, first)
        require(hashes(project) == baseline, "Bad inputs leaked into managed files")
        badge = call("asset.inspect", dict(id="badge"))["details"]
        require(badge["art"]["PictureSize"] == [4, 4] and badge["pixelsPerGamePixel"] == 2, badge)
        rig = call("asset.inspect", dict(id="rig"))["details"]
        require(rig["body"]["length"] == 2 and rig["muzzleOffsets"]["main"] == [0, 2, 4], rig)
        unit = call("asset.inspect", dict(id="unit"))["details"]
        require(unit["voxels"] == 2 and unit["frames"] == 2, unit)
        args = dict(base=first["base"], fingerprint=first["fingerprint"])
        built = call("asset.build", args)
        require(built["ok"] and len(built["rebuild"]) == len(inputs), built)
        again = call("asset.build", args)
        require(not again["rebuild"] and len(again["reused"]) == len(inputs), again)
        require(built["edits"] == again["edits"], "Cache changed the candidate")
        require(all(row["reusedDecode"] for row in again["items"]), "Expected warm per-service metadata")
        with connect(studio, data or root, project) as cold:
            restart = cold("asset.plan")
            require(all(r["cached"] and not r["reusedDecode"] for r in restart["items"]),
                    "A different service trusted unverified data")
            require(restart["fingerprint"] == first["fingerprint"], "Decoding differs after restart")
        cache = root / "StudioOutput" / "Forge" / project.name / "asset-cache"
        slot = cache / (sha256(b"texture").hexdigest() + ".bin")
        good = slot.read_bytes()
        slot.write_bytes(good[:-1] + bytes([good[-1] ^ 1]))
        repaired = call("asset.build", args)
        require(repaired["rebuild"] == ["texture"] and slot.read_bytes() == good, repaired)
        # Replacing both a stored pixel and its local digest still cannot
        # substitute the wrong artwork for the declared source.
        altered = good[136:-1] + bytes([good[-1] ^ 1])
        slot.write_bytes(good[:72] + sha256(altered).hexdigest().encode() + altered)
        recovered = call("asset.build", args)
        require(recovered["rebuild"] == ["texture"] and slot.read_bytes() == good, recovered)

        proposal = dict(base=built["base"], edits=built["edits"])
        candidate = call("project.plan", proposal)["candidate"]
        edit = dict(proposal, candidate=candidate)
        preview = call("project.probe", dict(edit, method="asset.audit"))
        require(preview["ok"] and preview["result"]["current"], preview)
        if data:
            checked = call("project.verify", proposal)
            require(checked.get("ok") and checked["candidate"] == candidate, checked)
        icon = source / "badge.png"
        previous = icon.read_bytes()
        alternate = png((192, 0, 254, 128))
        icon.write_bytes(alternate)
        call("project.apply", edit, reject=True)
        icon.write_bytes(previous)
        # A later ordinary edit cannot replace a checked output during commit.
        override = dict(op="asset", name="badge.png", plugin="lab.arc",
                        expected=sha256(previous).hexdigest(),
                        base64=base64.b64encode(alternate).decode())
        mixed = dict(proposal, edits=proposal["edits"] + [override])
        inconsistent = call("project.plan", mixed)
        call("project.apply", dict(mixed, candidate=inconsistent["candidate"]), reject=True)
        require(hashes(project) == baseline, "Staging or stale commit changed project")
        saved = call("project.apply", dict(edit, verify=bool(data)))["transaction"]
        require(call("asset.audit")["ok"], "Installed files failed validation")
        # Simulate a missing managed resource and a missing source at once.
        # Use a private project and restore both immediately after diagnosis.
        deployed, palette = project / "tile.dds", source / "colors.pal"
        deployed.rename(root / "restore.dds")
        palette.rename(root / "restore.pal")
        try:
            call("project.index", reject=True)
            problem = call("asset.diagnose")
            require(not problem["ok"] and problem["missing"] == ["tile.dds"]
                    and problem["sourceMissing"] == ["src/colors.pal"], problem)
        finally:
            (root / "restore.dds").rename(deployed)
            (root / "restore.pal").rename(palette)
        empty = call("asset.build", dict(base=saved["revision"]))
        require(empty["edits"] == [] and empty["current"], empty)
        package = call("pack.build", dict(base=saved["revision"]))
        checked = call("pack.verify", dict(id=package["id"]))
        files = checked["files"]
        require(checked["verified"] and not any(k.startswith("Assets/") for k in files), files)
        for entry in built["items"]:
            require(files[entry["output"]]["sha256"] == entry["sha256"], entry)
        icon.write_bytes(alternate)
        audit = call("asset.audit")
        require(not audit["ok"] and set(audit["stale"]) == {"badge.png", "tile.dds"}, audit)
        changed = call("asset.build", dict(base=saved["revision"]))
        require(set(changed["rebuild"]) == {"badge", "rig", "texture"}, changed)
        require(len(changed["reused"]) == 5 and set(changed["changed"]) == set(audit["stale"]), changed)
        step = dict(base=saved["revision"], edits=changed["edits"])
        second = call("project.plan", step)
        require({f["path"] for f in second["files"]} == set(changed["changed"]), second)
        receipt = call("project.apply", dict(step, candidate=second["candidate"]))["transaction"]
        require(call("asset.audit")["ok"], "Rebuild did not restore asset consistency")
        for tx in (receipt, saved):
            call("project.undo", dict(base=tx["revision"], undo=tx["undo"]))
        icon.write_bytes(previous)
        require(hashes(project) == baseline, "Undo failed to restore project")
    return dict(ok=True, outputs=len(inputs), initialCacheHits=len(again["reused"]),
                repaired=repaired["rebuild"], rebuiltAfterSourceChange=changed["rebuild"],
                changedFiles=changed["changed"], unchangedCacheHits=len(changed["reused"]),
                isolatedAudit=True, missingFilesDiagnosed=True, overrideRejected=True,
                headlessVerified=bool(data), undo=True, package=package["id"])


def main():
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("--studio", type=Path, required=True)
    cli.add_argument("--data", type=Path, help="Also verify the EngineLab headless suite")
    args = cli.parse_args()
    with tempfile.TemporaryDirectory(prefix="ForgeAssets-") as folder:
        result = demonstrate(args.studio.resolve(strict=True), Path(folder),
                             args.data.resolve(strict=True) if args.data else None)
    print(json.dumps(result, ensure_ascii=False, indent=2))


if __name__ == "__main__":
    main()
