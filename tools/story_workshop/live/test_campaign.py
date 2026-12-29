"""Offline campaign authoring and QA tests. No running game or network."""
from __future__ import annotations
import copy
import json
import os
from pathlib import Path
import sys
import tempfile
import unittest

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import audit
from authoring import LAB, OWNER, RADIO, Problem, compile_draft, snapshot, signature
from chapters import story_fields, match, whole_flow
from journey import policy, remaining, Budget, Journey
from qa import Job
from records import history, Record
from control import preflight
from make_campaign import make as chronicle
from starter import chapter, make, pretty

SOURCE = Path(os.environ.get("STORY_FIXTURE", HERE.parents[2] / "examples/gameplay/Storywatch"))


def large(fixture, count=16, lines=64):
    """Generate chapters sharing node names and a map, with a different cast per chapter."""
    files = make(fixture, "many", "远站联络")
    previous = "first"
    cast = json.loads(files["Library/characters.json"])
    for i in range(1, count):
        sid = f"relay{i:02}"
        files.update(chapter(files, sid, "第" + str(i) + "中继站", previous, "冰原" if i < count // 2 else "远海"))
        previous = sid
        folder = f"Missions/{sid}/"
        speaker = f"p{i:02}"
        cast[speaker] = {"name": "信使" + str(i), "role": "通信士", "color": "#98DAD8"}
        pages = [{"id": sid + ".intro" if not j else "phrase" + str(j), "who": speaker, "text": "通信校验 " + str(j),
                  "frames": 60, "next": "phrase" + str(j + 1) if j + 1 < lines else "final"} for j in range(lines)]
        pages.append({"id": "final", "op": "end"})
        files[folder + "dialogue.json"] = pretty(pages)
    files["Library/characters.json"] = pretty(cast)
    return files


class Campaign(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.original = snapshot(SOURCE)[1]
        cls.base = make(cls.original, "march", "风雪夜")
        cls.files = chronicle(cls.original)
        cls.flow = json.loads(cls.files["flow.json"])
        cls.second = "Missions/relay/"

    def test_visual_inspection_selected_chapter_only(self):
        from inspection import seed, page
        for sid, count, custom in [("station", 37, False), ("relay", 13, True), ("dawn", 12, True)]:
            draft = compile_draft(self.files, sid, single=True)
            media = {}
            data = seed(draft, "Test", media.__setitem__, self.files)
            scene = data["project"]
            self.assertEqual(data["inspection"]["scripted"], custom)
            self.assertEqual([s["id"] for s in scene["flow"]["stages"]], [sid])
            self.assertEqual(len(scene["radio"]["hud"]["nodes"]), count)
            self.assertGreaterEqual(len(data["waypoints"]), 20)
            self.assertEqual(sum(k.endswith(".wav") for k in media), 0 if custom else 16)
            if sid == "relay":
                self.assertIn("doctor", data["inspection"]["entries"])
            with tempfile.TemporaryDirectory() as root:
                template = Path(root) / "template.html"
                template.write_bytes(b'<script id="seed" type="application/json">{}</script>boot.inspection')
                payload = page(template, draft, "x</script>", media.__setitem__, self.files)
                self.assertEqual(payload.count(b"</script>"), 1)

    def test_story_and_conditions(self):
        spec, values = story_fields(self.flow)
        self.assertEqual(len(spec), 8)
        self.assertIs(values["doctorSaved"], False)
        self.assertFalse(match(self.flow["stages"][1]["when"], values))
        _, live = story_fields(self.flow, {"doctorSaved": True, "trucks": 2})
        self.assertTrue(match(self.flow["stages"][1]["when"], live))
        self.assertEqual(next(e["id"] for e in self.flow["story"]["endings"] if match(e.get("when", []), live)), "names")

    def test_bad_inputs(self):
        for change in ({"doctorSaved": 1}, {"doctorSaved": "true"}, {"trucks": False},
                       {"trucks": 4}, {"_": 1}, {"trucks": -1}, {"decoder": None}):
            with self.subTest(change=change), self.assertRaises(Problem):
                story_fields(self.flow, change)
        for row in [{"key": "doctorSaved", "op": "lt", "value": True},
                    {"key": "unknown", "value": 1}, {"key": "trucks", "value": True}]:
            flow = copy.deepcopy(self.flow)
            flow["stages"][1]["when"] = [row]
            with self.assertRaises(Problem):
                story_fields(flow)
        flow = copy.deepcopy(self.flow)
        flow["story"]["endings"].reverse()
        with self.assertRaises(Problem):
            story_fields(flow)

    def test_prerequisites(self):
        flow = copy.deepcopy(self.flow)
        flow["stages"][1]["requires"] = ["dawn"]
        with self.assertRaises(Problem):
            story_fields(flow)
        flow = copy.deepcopy(self.flow)
        flow["stages"][0]["finale"] = True
        result = audit.inspect({**self.files, "flow.json": pretty(flow)})
        self.assertIn("after-finale", {i["code"] for i in result["issues"]})
        with self.assertRaisesRegex(Problem, "终章"):
            chapter(self.files, "epilogue", "余波", "dawn")

    def test_studio_only(self):
        dev = compile_draft(self.files, "relay", dev=True, story={"trucks": 1})
        self.assertEqual(dev.meta["story"]["trucks"], 1)
        with self.assertRaises(Problem):
            compile_draft(self.files, "relay", single=True, story={"trucks": 1})
        path = self.second + "chapter.json"
        changed = {**self.files, path: pretty(dict(json.loads(self.files[path]), previewStory={"trucks": 0}))}
        public = compile_draft(self.files, "relay", single=True)
        self.assertEqual(public.files, compile_draft(changed, "relay", single=True).files)
        self.assertNotIn("QA.json", public.files)
        self.assertNotIn(LAB + "/logic.lua", public.files)
        self.assertNotIn(b"testLoss", b"".join(public.files.values()))
        self.assertNotIn("flow", json.loads(public.files[OWNER + "/game.json"]))
        self.assertNotIn("Library/characters.json", public.files)
        self.assertNotIn("previewStory", public.files[OWNER + "/game.json"].decode())
        self.assertNotIn("station", json.loads(public.files["flow.json"])["stages"][0]["requires"])

    def test_isolation(self):
        files = large(self.original)
        info = audit.inspect(files)
        self.assertTrue(info["ok"], info["issues"][:4])
        self.assertEqual(info["counts"]["stages"], 16)
        self.assertGreater(info["counts"]["nodes"], 512)
        self.assertEqual(info["counts"]["actors"], 17)
        self.assertEqual(info["stages"][-1]["roles"], ["p15"])
        self.assertEqual(info["stages"][1]["roles"], ["p01"])
        for sid in ["relay01", "relay15"]:
            draft = compile_draft(files, sid, single=True)
            self.assertEqual(len(draft.meta["pages"]), 65)
            self.assertNotIn("signal-lu.png", draft.files)
        edited = {**files, "Missions/relay01/mission.lua": files["Missions/relay01/mission.lua"] + b"\n-- new\n"}
        self.assertEqual(signature(draft.files), signature(compile_draft(edited, "relay15", single=True).files))

    def test_media_sources(self):
        files = {**self.files, "Library/Media/local.png": b"shared", "Library/Media/free.png": b"unused",
                 self.second + "Media/local.png": b"private"}
        files["Story.json"] = pretty(dict(json.loads(files["Story.json"]), include=["local.png"]))
        a = compile_draft(files, "station", single=True)
        b = compile_draft(files, "relay", single=True)
        self.assertEqual(a.files["local.png"], b"shared")
        self.assertEqual(b.files["local.png"], b"private")
        self.assertNotIn("free.png", b.files)
        self.assertTrue(any("free.png" in r["file"] for r in audit.inspect(files)["unused"]))
        files["Story.json"] = pretty(dict(json.loads(files["Story.json"]), include=["missing.png"]))
        result = audit.inspect(files)
        self.assertFalse(result["ok"])
        self.assertIn("missing.png", result["issues"][0]["message"])

    def test_broken_targets(self):
        file = RADIO + "/game.json"
        book = json.loads(self.base[file])
        book["hud"]["nodes"][1]["options"][0]["to"] = "missing"
        result = audit.inspect({**self.base, file: pretty(book)})
        problem = next(i for i in result["issues"] if i["code"] == "target")
        self.assertEqual(problem["node"], "choose")
        self.assertEqual(problem["file"], file)
        self.assertGreater(problem["line"], 1)

    def test_signal_and_no_exit(self):
        file = RADIO + "/game.json"
        book = json.loads(self.base[file])
        book["hud"]["nodes"] = [{"id": "intro", "op": "await", "signal": "missing", "next": "choose"},
                                {"id": "choose", "op": "set", "var": "answer", "value": 1, "next": "choose"}]
        result = audit.inspect({**self.base, file: pretty(book)})
        self.assertIn("signal", {i["code"] for i in result["issues"]})
        self.assertIn("no-exit", {i["code"] for i in result["issues"]})

    def test_selection_prefixes(self):
        stage = {"choices": {"a": ["x", "y"], "b": ["m", "n"]}}
        plan = {"stage": "ice", "answers": {"a": 2}}
        self.assertEqual(list(remaining(plan, {"a": 2, "b": 1}, stage)), [{"stage": "ice", "answers": {"a": 2, "b": 2}}])
        self.assertEqual(list(remaining(plan, {"a": 2}, stage)), [])

    def test_plan(self):
        self.assertEqual(policy(self.files)["stages"]["relay"]["delay"], 22)
        for bad in ({"maxRuns": 1025}, {"frames": 0}, {"advance": 0}, {"difficulty": "unknown"}, {"stages": {"bad": {}}}):
            with self.subTest(bad=bad), self.assertRaises(Problem):
                policy({**self.files, "QA.json": pretty(bad)})

    def test_local_shared_scripts(self):
        first = compile_draft(self.files, "station", single=True)
        last = compile_draft(self.files, "dawn", single=True)
        token = b"function Story.stormOver()"
        self.assertNotIn(token, first.files[OWNER + "/logic.lua"])
        self.assertIn(token, last.files[OWNER + "/logic.lua"])
        bad = {**self.files, "Story.json": pretty({"shared": ["IceRoad.lua"]})}
        with self.assertRaisesRegex(Problem, "全局引入"):
            compile_draft(bad, "dawn", single=True)
        changed = dict(self.files)
        changed.pop("Shared/IceRoad.lua")
        a = audit.inspect(changed)
        self.assertFalse(a["ok"])
        self.assertEqual({i["stage"] for i in a["issues"] if i["severity"] == "error"}, {"relay", "dawn"})
        self.assertIn("Shared/IceRoad.lua", a["issues"][0]["message"])

    def test_one_stage_limited_cast(self):
        sample = large(self.original)
        people = list(json.loads(sample["Library/characters.json"]))
        path = "Missions/relay02/radio.json"
        updated = dict(json.loads(sample[path]), characters=people)
        sample[path] = pretty(updated)
        with self.assertRaisesRegex(Problem, "12"):
            compile_draft(sample, "relay02", dev=True)
        self.assertEqual(len(compile_draft(sample, "relay03", dev=True).meta["roles"]), 1)

    def test_preflight_bound_to_actual_ids(self):
        with tempfile.TemporaryDirectory() as name:
            kit = Path(name)
            for bad_case in [
                {"story": {"order": True}}, {"answers": {"choose": 3}}, {"answers": {"choose": 0}},
                {"answers": {"gone": 1}}, {"ending": "missing"},
            ]:
                bad_case.update(stage="first")
                plan = dict(cases=[dict(title="未通过", steps=[bad_case])])
                with self.subTest(plan=plan), self.assertRaisesRegex(Problem, "QA.json"):
                    preflight(kit, {**self.base, "QA.json": pretty(plan)}, plan=True)
            incident = dict(stage="first", actor="lost", node="intro", expect="hold")
            with self.assertRaisesRegex(Problem, "阵亡角色"):
                preflight(kit, {**self.base, "QA.json": pretty(dict(incidents=[incident]))}, plan=True)
            x = audit.inspect(self.files, kit)
            self.assertTrue(any(i["code"] == "filter" for i in x["issues"]))
            self.assertFalse(x["ok"])

    def test_failed_report_and_cancel(self):
        with tempfile.TemporaryDirectory() as name:
            root, proj = Path(name), Path("Demo")
            bad = {**self.base, "flow.json": b"not JSON"}
            job = Job(root, proj, bad)
            r = job.run()
            self.assertEqual(r["status"], "failed")
            self.assertEqual(r["issues"][0]["file"], "flow.json")
            self.assertFalse(r["battles"])
            self.assertEqual(Record(root, proj, r["id"]).state()["id"], r["id"])
            self.assertEqual(history(root, proj)[0]["id"], r["id"])
            self.assertEqual(history(root, Path("Another")), [])
            for wrong in ["../" + r["id"], "/", "invalid"]:
                with self.assertRaises(Problem):
                    Record(root, proj, wrong)
            with self.assertRaises(Problem):
                Record(root, Path("Another"), r["id"])
            j = Job(root, proj, {**self.base, "flow.json": b"\xff\xfe"})
            self.assertEqual(j.run()["status"], "failed")
            stopped = Job(root, proj, self.base)
            stopped.cancel()
            self.assertEqual(stopped.run()["status"], "stopped")

    def test_skip_comparison_requires_an_observed_successful_skip(self):
        class Trial(Journey):
            def route(self, plan, label, *, compare=False, **kwargs):
                self.tests.append(dict(index=len(self.tests) + 1, buttons=self.buttons if compare else []))
                return [dict(stage="station", answers={})]

        with tempfile.TemporaryDirectory() as root:
            for widget, passed, expected in [("advance", True, False), ("skip", False, False), ("skip", True, True)]:
                with self.subTest(widget=widget, passed=passed):
                    job = Job(Path(root), Path("Demo"), self.files)
                    job.report["build"] = {"file": "fixture.oreopak"}
                    runner = Trial(job, {}, {}, dict(compareSkip=True, replay=False, cases=[]))
                    runner.buttons = [dict(widget=widget, passed=passed)]
                    runner.exercise()
                    self.assertIs(job.report["skipCompared"], expected)
                    pair = job.report["comparisons"][0]
                    self.assertEqual((pair["ok"], pair["presses"]), (expected, int(expected)))
                    self.assertEqual([i["code"] for i in job.report["issues"]],
                                     [] if expected else ["skip-unobserved"])

    def test_qa_budget_does_not_imply_success(self):
        with tempfile.TemporaryDirectory() as name:
            class Limited(Job):
                def execute(self):
                    raise Budget("测试额度用尽")
            report = Limited(Path(name), Path("Demo"), self.base).run()
            self.assertEqual(report["status"], "partial")
            self.assertEqual(report["issues"][0]["code"], "budget")

    def test_failed_route_takes_priority_over_budget_and_warnings(self):
        with tempfile.TemporaryDirectory() as root:
            class Blocked(Job):
                def execute(self):
                    for n in range(100):
                        self.issue("warning", "unused", str(n), {})
                    self.issue("error", "dead-end", "终章未解锁", {"file": "flow.json", "line": 27})
                    raise Budget("额度用尽")

            job = Blocked(Path(root), Path("Demo"), self.files)
            report = job.run()
            self.assertEqual(report["status"], "failed")
            self.assertIn("终章未解锁", report["message"])
            self.assertIn("27", report["message"])
            self.assertEqual(job.state()["issues"][0]["code"], "dead-end")
            self.assertIn("budget", {i["code"] for i in report["issues"]})

    def test_large_incomplete_report_preserves_all_gaps_without_one_flush_per_option(self):
        with tempfile.TemporaryDirectory() as root:
            class Incomplete(Job):
                def execute(self):
                    self.report["build"] = {"file": "fixture.oreopak"}
                    stages = {}
                    for i in range(128):
                        levels = {f"choice{j}": ["yes", "no"] for j in range(100)}
                        stages[str(i)] = {"choices": levels, "source": {k: {} for k in levels}}
                    runner = Journey(self, {"story": {}}, stages, {})
                    self.report.pop("build")
                    runner.visited = set(stages)
                    runner.coverage()

                def flush(self):
                    self.writes = getattr(self, "writes", 0) + 1
                    super().flush()

            job = Incomplete(Path(root), Path("Demo"), self.files)
            result = job.run()
            self.assertEqual(result["status"], "partial")
            self.assertLessEqual(job.writes, 3)
            self.assertEqual(len(result["coverage"]["missingChoices"]), 25600)
            self.assertNotIn("missingChoices", job.state()["coverage"])
            self.assertEqual(len(result["issues"]), 257)

    def test_story_write_diagnostics(self):
        path = self.second + "mission.lua"
        for case, key in [('Campaign.get("missing")', "unknown-variable"), ('Campaign.add("decoder",1)', "wrong-type")]:
            raw = {**self.files, path: (case+"\n").encode() + self.files[path]}
            a = audit.inspect(raw)
            err = next(i for i in a["issues"] if i["code"] == key)
            self.assertEqual((err["file"], err["line"]), (path, 1))

    def test_independent_project(self):
        original = signature(self.base)
        files = {**self.base, **chapter(self.base, "cliff", "断崖", "first", "海岸")}
        self.assertEqual(whole_flow(files)["stages"][1]["volume"], "海岸")
        self.assertIn("cliff.intro", compile_draft(files, "cliff", dev=True).meta["ids"]["nodes"])
        self.assertEqual(signature(self.base), original)
        self.assertTrue(audit.inspect(files)["ok"])


if __name__ == "__main__":
    unittest.main()
