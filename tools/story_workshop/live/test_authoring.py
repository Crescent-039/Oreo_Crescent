"""Offline unit tests for chapter assembly and safe authoring. No game needed."""
import hashlib
import json
import os
from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import patch

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
from authoring import (Problem, RADIO, LAB, OWNER, compile_draft, parse, encode,
                       signature, snapshot)
from control import Lab, editable, change_kind, points_for
from starter import make, chapter
from studio import materialize, write
sys.path.pop(0)

PROJECT = Path(os.environ.get("STORY_FIXTURE", HERE.parents[2] / "examples/gameplay/Storywatch"))
MISSION = "Missions/station/"
RADIO_FILE = RADIO + "/game.json"


class Assembly(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.files = snapshot(PROJECT)[1]
        cls.raw = signature(cls.files)
        cls.draft = compile_draft(cls.files, dev=True)
        cls.first = make(cls.files, "first-call", "冰原呼叫")

    def test_isolation(self):
        a = self.draft
        b = compile_draft(self.files)
        self.assertNotIn("flow.json", a.files)
        self.assertIn(LAB + "/logic.lua", a.files)
        self.assertIn("flow.json", b.files)
        for path, value in b.files.items():
            self.assertFalse(path.startswith(("Missions/", "Shared/", LAB + "/")))
            if path.startswith("Plugins/"):
                for token in (b"story.lab", b"S.rehearse(", b"inspectRehearsal", b"navigateRehearsal", b"testEvent"):
                    self.assertNotIn(token, value)
        self.assertEqual(self.raw, signature(self.files))
        self.assertEqual(signature(b.files), signature(compile_draft(dict(reversed(list(self.files.items())))).files))

    def test_locations(self):
        path = MISSION + "mission.lua"
        line = next(start for start, _, name in self.draft.lines if name == path)
        self.assertIn(path + " 第 8 行", self.draft.explain(f"ice.beacon: plugin:{line+7}: syntax error"))
        self.assertIn(MISSION + "timeline.json", self.draft.explain('story.radio / "station.ping" invalid shot'))

    def test_shared_modules(self):
        path = "Story.json"
        for name in ("../RadioWatch.lua", "missing.lua", "BAD.LUA", "C:/file.lua"):
            with self.assertRaises(Problem, msg=name):
                compile_draft({**self.files, path: encode({"shared": [name]})})
        with self.assertRaisesRegex(Problem, "重复"):
            compile_draft({**self.files, path: encode({"shared": ["RadioWatch.lua"] * 2})})

    def test_limits_and_diagnostics(self):
        for v in (b'{"a": 2, "a": 3}', b'{"bad":]', b'\xff'):
            with self.assertRaisesRegex(Problem, "story.example"):
                parse(v, "story.example")
        with self.assertRaisesRegex(Problem, "配置|关卡|未知字段"):
            compile_draft({**self.files, MISSION + "chapter.json": encode({"statrup": "bad"})})
        with self.assertRaisesRegex(Problem, "96"):
            compile_draft({**self.files, MISSION + "events.json": encode([{"id": "id" + str(i)} for i in range(97)])})
        with self.assertRaisesRegex(Problem, "timeline.json"):
            compile_draft({**self.files, MISSION + "timeline.json": encode({"wrong": {"mode": "movie"}})})
        with self.assertRaisesRegex(Problem, "重复编号"):
            compile_draft({**self.files, MISSION + "dialogue.json": encode([{"id": "n"}, {"id": "n"}])})

    def test_reload_decisions(self):
        def kind(path, value):
            b = compile_draft({**self.files, path: value}, dev=True)
            return change_kind(self.draft, b)[0]
        book = json.loads(self.files[RADIO_FILE])
        nodes = book["hud"]["nodes"]
        self.assertEqual(kind(RADIO_FILE, encode(book)), "same")
        nodes[1]["text"] = "北门在呼叫。"
        self.assertEqual(kind(RADIO_FILE, encode(book)), "ui")
        nodes[1]["frames"] = 800
        self.assertEqual(kind(RADIO_FILE, encode(book)), "logic")
        path = MISSION + "mission.lua"
        self.assertEqual(kind(path, self.files[path] + b"-- changed"), "logic")
        self.assertEqual(kind(MISSION + "map.map", self.files["Maps/polar.map"]), "restart")
        self.assertEqual(kind(MISSION + "dialogue.json", encode([{"id": "station.ping"}, {"id": "another"}])), "restart")

    def test_watch_limits(self):
        meta = self.draft.meta
        points = points_for(meta, [dict(kind="frame", value=35), dict(kind="node", id="route"),
                                   dict(kind="flag", id="saved", value=-2), dict(kind="field", id="ice.beacon:phase", value=3)])
        self.assertEqual(points[1], dict(key="story.radio:visit5", value=1))
        self.assertEqual(points[2]["value"], -2)
        for bad in [[dict(kind="frame", value=True)], [dict(kind="field", id="bad/path", value=1)],
                    [dict(kind="node", id="typo")], [dict(kind="frame", value=3)] * 25]:
            with self.assertRaises(Problem):
                points_for(meta, bad)

    def test_new_project(self):
        draft = compile_draft(self.first, dev=True)
        self.assertEqual(draft.meta["mode"], "script")
        self.assertNotIn(b"YACOMD", draft.files[OWNER + "/logic.lua"])
        for name in ("nul", "con", "..", "one/path", "first.call", "A" * 32, "2waves"):
            with self.assertRaises(Problem, msg=name):
                make(self.files, name, "示例")
        self.assertEqual(self.raw, signature(self.files))

    def test_chapter_extension(self):
        changes = chapter(self.first, "east", "东侧出口", "first")
        merged = {**self.first, **changes}
        draft = compile_draft(merged, "east", dev=True)
        self.assertEqual(draft.meta["stage"], "east")
        self.assertIn("east.intro", draft.meta["ids"]["nodes"])
        self.assertNotIn("east.intro", compile_draft(merged, "first", dev=True).meta["ids"]["nodes"])
        self.assertEqual(json.loads(changes["flow.json"])["stages"][-1]["requires"], ["first"])
        self.assertNotIn("Missions/east/mission.lua", compile_draft(merged).files)
        for name, prior in (("east", "first"), ("west", "missing"), ("nul", "first"), ("../bad", "east")):
            with self.assertRaises(Problem):
                chapter(merged, name, "废弃哨站", prior)

    def test_edit_allow_list(self):
        self.assertEqual(editable({"../story.lua": b"", MISSION + "mission.lua": b"", MISSION + "map.map": b"",
                                   "Missions/../mission.lua": b"", "Shared/fn.lua": b"", "Plugins/Radio/plugin.toml": b"",
                                   "Unlisted/a.lua": b""}), [MISSION + "mission.lua", "Shared/fn.lua"])

    def test_editor(self):
        with tempfile.TemporaryDirectory() as tmp:
            kit = Path(tmp).resolve()
            for f in ("Oreo.exe", "OreoStudio.exe", "config.toml"):
                (kit / f).touch()
            project = kit / "Mods" / "example"
            materialize(project, self.first)
            lab = Lab(kit, "example", True)
            name = "Missions/first/mission.lua"
            info = lab.source(name)
            with self.assertRaisesRegex(Problem, "外部"):
                lab.save(dict(file=name, text="bad", base="stale"))
            with patch("control.checked", return_value={"ok": True}):
                result = lab.save(dict(file=name, text="-- test", base=info["hash"]))
            self.assertEqual(result["hash"], hashlib.sha256(b"-- test").hexdigest())
            backup = kit / "StudioOutput" / "StoryBackups" / "example" / info["hash"] / name
            self.assertEqual(backup.read_bytes(), self.first[name])
            old = snapshot(project)[1]

            def conflict(path, data):
                if path == project / "flow.json":
                    raise PermissionError("file busy")
                write(path, data)
            with patch("control.checked", return_value={"ok": True}), patch("control.write", side_effect=conflict):
                with self.assertRaises(PermissionError):
                    lab.add_stage("east", "东门", "first")
            self.assertEqual(snapshot(project)[1], old)
            self.assertFalse((project / "Missions" / "east").exists())

    def test_root_limit(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp) / "source"
            with self.assertRaises(Problem):
                materialize(root, {"../wrong": b"x"})
            self.assertFalse((root.parent / "wrong").exists())


if __name__ == "__main__":
    unittest.main()
