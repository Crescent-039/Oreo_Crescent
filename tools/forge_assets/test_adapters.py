"""Offline adapter tests. No executable, model, or external libraries needed."""
from __future__ import annotations

import json
from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import patch

from . import adapters
from .__main__ import parser
from .project import load_manifest, register, sha


class ImportTests(unittest.TestCase):
    def setUp(self):
        td = tempfile.TemporaryDirectory()
        self.addCleanup(td.cleanup)
        self.root = Path(td.name)
        self.mod = self.root / "Mod"
        self.mod.mkdir()
        self.src = self.root / "fixture.pal"
        self.src.write_bytes(bytes(i % 64 for i in range(768)))
        self.manifest = self.mod / "Assets" / "recipes.json"

    def call(self, cmd="import", source=None, output="deck.pal", *extra):
        args = parser().parse_args([cmd, "--project", str(self.mod), "--plugin", "local.lab",
                                    "--id", "deck", "--input", str(source or self.src),
                                    "--output", output, *map(str, extra)])
        return args.handler(args)

    def test_repeat_and_guarded_update(self):
        initial = self.call()
        self.assertEqual(initial, self.call())
        before = self.manifest.read_bytes()
        original = self.src.read_bytes()
        saved = self.mod / "Assets" / initial["recipes"][0]["source"]
        self.assertEqual(saved.read_bytes(), original)
        self.assertNotIn(str(self.root), self.manifest.read_text())
        self.assertFalse((self.mod / "deck.pal").exists())
        self.src.write_bytes(original[::-1])
        with self.assertRaisesRegex(ValueError, "--replace"):
            self.call()
        self.assertEqual(before, self.manifest.read_bytes())
        current = self.call("import", self.src, "deck.pal", "--replace", initial["manifestSha256"])
        self.assertEqual(load_manifest(self.manifest)[0], current["manifestSha256"])
        self.assertEqual(saved.read_bytes(), original)
        with self.assertRaisesRegex(ValueError, "revision changed"):
            self.call("import", self.src, "deck.pal", "--replace", initial["manifestSha256"])

    def test_replace_refreshes_detected_metadata_before_explicit_overrides(self):
        args = parser().parse_args(["import", "--project", str(self.mod), "--plugin", "local.lab",
                                    "--id", "fire", "--input", str(self.src), "--output", "fire.png"])
        args.meta = self.root / "meta.json"
        args.meta.write_text('{"pictureSize":[32,32]}', "utf8")
        old = register(args, "png", b"first", {}, defaults=dict(frames=5, fps=24, size=[32, 32]))
        args.replace, args.meta = old["manifestSha256"], None
        new = register(args, "png", b"second", {}, defaults=dict(frames=7, fps=30, size=[64, 64]))
        self.assertEqual(new["recipes"][0]["meta"], dict(frames=7, fps=30, size=[64, 64],
                                                       pictureSize=[32, 32]))
        args.replace, args.meta = new["manifestSha256"], self.root / "meta.json"
        args.meta.write_text('{"fps":18}', "utf8")
        again = register(args, "png", b"third", {}, defaults=dict(frames=9, fps=25))
        self.assertEqual(again["recipes"][0]["meta"]["fps"], 18)
        self.assertEqual(again["recipes"][0]["meta"]["frames"], 9)

    def test_failed_commit_releases_lock_and_preserves_manifest(self):
        initial = self.call()
        src = self.mod / "Assets" / initial["recipes"][0]["source"]
        src.write_bytes(b"damaged")
        with self.assertRaisesRegex(ValueError, "Corrupt"):
            self.call()
        self.assertEqual(sha(self.manifest.read_bytes()), initial["manifestSha256"])
        self.assertFalse((self.mod / "Assets" / ".import.lock").exists())

    def test_reject_paths_and_ambiguous_json(self):
        for output in ["../file.pal", "X:/file.pal", "NUL.pal", "a.pal:stream", "x.exe"]:
            with self.subTest(output=output), self.assertRaises(ValueError):
                self.call("import", self.src, output)
        self.manifest.parent.mkdir(exist_ok=True)
        original = b'{"version":1,"recipes":[],"recipes":[]}'
        self.manifest.write_bytes(original)
        with self.assertRaisesRegex(ValueError, "Duplicate JSON key"):
            self.call()
        self.assertEqual(self.manifest.read_bytes(), original)
        with self.assertRaisesRegex(ValueError, "relative"):
            self.call("sonniss", "../outside.wav", "deck.wav", "--library", self.root)

    def test_graph_is_only_metadata(self):
        raw = self.root / "input.png"
        raw.write_bytes(b"\x89PNG\r\n\x1a\n")  # Native plan rejects this truncated source.
        graph = self.root / "workflow.json"
        for doc in ({"nodes": [{"type": "OreoTerrainMixDDS", "widgets_values": ["private"]}]},
                    {"4": {"class_type": "OreoTerrainMixDDS", "inputs": {"text": "private"}}}):
            graph.write_text(json.dumps(doc))
            with patch("subprocess.run", side_effect=AssertionError("Unexpected execution")):
                report = self.call("comfy", raw, "deck.dds", "--workflow", graph)
            self.assertEqual(report["origin"]["writers"], ["OreoTerrainMixDDS"])
            self.assertNotIn("private", (self.mod / report["receipt"]).read_text())

    def test_exec_is_explicit_and_constrained(self):
        with patch("subprocess.run", side_effect=AssertionError("Unexpected execution")):
            with self.assertRaisesRegex(ValueError, "Expected"):
                adapters._batch(Path(sys.executable), {"blender", "blender.exe"}, [], self.root, 1)
            tmp = self.root / "project.json"
            tmp.write_text('{"frames":8}')
            with self.assertRaisesRegex(ValueError, "--oreofx"):
                self.call("oreofx", tmp, "deck.png")

    def test_block_linked_storage(self):
        outside = self.root / "foreign"
        outside.mkdir()
        try:
            self.manifest.parent.symlink_to(outside, target_is_directory=True)
        except OSError:
            self.skipTest("No symlink permission")
        with self.assertRaisesRegex(ValueError, "link"):
            self.call()
        self.assertFalse(list(outside.iterdir()))


if __name__ == "__main__":
    unittest.main()
