"""Validate local generation without starting ComfyUI, a GPU or a listener."""
from __future__ import annotations

import json
import struct
import unittest

from . import klein


SPEC = dict(version=1, text="Ground surface", seed=100, size=512)


class TilingTests(unittest.TestCase):
    def test_submissions_are_limited_to_one_explicit_local_graph(self):
        for bad in ({"host": "elsewhere"}, {"class_type": "Other"}, {"size": 8192},
                    {"seed": -1}, {"text": None}, {"version": True}):
            with self.assertRaises(ValueError):
                klein.recipe(json.dumps(dict(SPEC, **bad)).encode())
        for port in [0, 65536, True, "8080"]:
            with self.assertRaises(ValueError):
                klein.local_client(port, 12)
        graph = klein.graph(SPEC, "prefix")
        self.assertEqual(graph["12"]["inputs"]["batch_size"], 1)
        self.assertEqual(graph["15"]["inputs"]["images"], ["14", 0])
        self.assertEqual(graph["14"]["class_type"], "AdvancedTilingVAEDecode")

    def test_busy_server_does_not_receive_a_prompt(self):
        calls = []

        def busy(*args):
            calls.append(args)
            return {"exec_info": {"queue_remaining": 2}}

        with self.assertRaises(ValueError):
            klein.generate(busy, SPEC)
        self.assertEqual(calls, [("/prompt",)])

    def test_exact_history_image_and_size_required(self):
        for mode in ("ok", "wrong-prefix", "subfolder", "wrong-size", "malformed", "failed"):
            calls = []
            prefix = None
            key = "1" * 32

            def reply(path, payload=None, *, image=False):
                nonlocal prefix
                calls.append(path)
                if path == "/prompt":
                    if payload is None:
                        return {"exec_info": {"queue_remaining": 0}}
                    prefix = payload["prompt"]["15"]["inputs"]["filename_prefix"]
                    return {"prompt_id": key, "node_errors": {}}
                if path == "/history/" + key:
                    data = dict(filename=f"{prefix}_00001_.png", subfolder="", type="output")
                    if mode == "wrong-prefix":
                        data["filename"] = "another_job_00001_.png"
                    if mode == "subfolder":
                        data["subfolder"] = "../queue"
                    if mode == "malformed":
                        return {key: {"status": None}}
                    return {key: dict(status=dict(completed=mode != "failed", status_str="success"),
                                      outputs={"15": {"images": [data]}})}
                self.assertTrue(image)
                self.assertIn(prefix, path)
                return b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR" + struct.pack(
                    ">II", 768 if mode == "wrong-size" else 512, 512)

            if mode == "ok":
                data, origin = klein.generate(reply, SPEC)
                self.assertEqual(origin["job"], key)
                self.assertEqual(origin["imageSha256"], klein.sha(data))
            else:
                with self.assertRaises(ValueError):
                    klein.generate(reply, SPEC)
                if mode != "wrong-size":
                    self.assertFalse(any(path.startswith("/view") for path in calls))


if __name__ == "__main__":
    unittest.main()
