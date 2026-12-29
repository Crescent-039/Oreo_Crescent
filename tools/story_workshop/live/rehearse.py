"""Oreo Story Lab. Double-click the launcher, or use --check / --export."""
from __future__ import annotations
import argparse
import contextlib
from collections import OrderedDict
import json
import os
from pathlib import Path
import re
import secrets
import sys
import threading
import time
import webbrowser
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

HERE = Path(__file__).resolve().parent
if str(HERE) not in sys.path:
    sys.path.insert(0, str(HERE))
from authoring import Problem, encode, need, normal_file, compile_draft, snapshot
from control import Lab, readable
from studio import write

MIME = {"index.html": "text/html; charset=utf-8", "panel.css": "text/css; charset=utf-8",
        "panel.js": "text/javascript; charset=utf-8", "campaign-editor.js": "text/javascript; charset=utf-8", "manual.html": "text/html; charset=utf-8"}


class Service(ThreadingHTTPServer):
    daemon_threads = True
    allow_reuse_address = False

    def __init__(self, lab):
        self.lab = lab
        self.quit = threading.Event()
        self.key = secrets.token_urlsafe(32)
        self.media = OrderedDict()
        self.media_bytes = 0
        self.ping = time.monotonic()
        self.left = None
        super().__init__(("127.0.0.1", 0), Request)
        self.authority = "127.0.0.1:" + str(self.server_port)
        self.origin = "http://" + self.authority
        self.path = "/" + self.key + "/"

    def remember(self, key, data):
        # Media bytes are shared by hash; only the current few chapters stay resident.
        if key in self.media:
            self.media.move_to_end(key)
            return
        while self.media and self.media_bytes + len(data) > 160 << 20:
            self.media_bytes -= len(self.media.popitem(last=False)[1])
        self.media[key] = data
        self.media_bytes += len(data)

    def watch(self):
        while not self.quit.wait(.22):
            self.lab.observe()
            now = time.monotonic()
            if self.lab.testing:
                continue
            # Leave time for a page refresh. If a browser was terminated,
            # do not abandon a running playtest merely because it is hidden.
            if self.left and now - self.left > 12 and self.ping <= self.left:
                self.quit.set()
            elif now - self.ping > 1800 and not self.lab.player.running:
                self.quit.set()


class Request(BaseHTTPRequestHandler):
    server: Service

    def log_message(self, *args):
        # Keep the private page URL out of HTTP logs.
        pass

    def reply(self, data, code=200, mime="application/json; charset=utf-8", editor=False):
        if not isinstance(data, bytes):
            data = encode(data)
        self.send_response(code)
        self.send_header("Content-Type", mime)
        self.send_header("Content-Length", str(len(data)))
        self.send_header("Cache-Control", "no-store")
        self.send_header("X-Content-Type-Options", "nosniff")
        self.send_header("Referrer-Policy", "no-referrer")
        self.send_header("Cross-Origin-Resource-Policy", "same-origin")
        self.send_header("X-Frame-Options", "DENY")
        scripts = "'unsafe-inline' " if editor else ""
        self.send_header("Content-Security-Policy",
                         "default-src 'none'; script-src " + scripts + "'self'; style-src 'self' 'unsafe-inline'; "
                         "img-src 'self' blob: data:; media-src 'self' blob: data:; font-src 'self' data:; "
                         "connect-src 'self'; frame-ancestors 'none'; form-action 'none'; base-uri 'none'")
        self.end_headers()
        with contextlib.suppress(ConnectionError):
            self.wfile.write(data)

    def allowed(self):
        srv = self.server
        return (self.client_address[0] == "127.0.0.1" and self.headers.get("Host") == srv.authority
                and self.headers.get("Origin", srv.origin) == srv.origin and self.path.startswith(srv.path))

    def do_GET(self):
        if not self.allowed():
            return self.reply({}, 403)
        srv = self.server
        name = self.path[len(srv.path):] or "index.html"
        extra = {"editor": srv.lab.kit / "02-剧情工坊.html"}
        if name == "chapter":
            try:
                from inspection import page
                with srv.lab.lock:
                    lab = srv.lab
                    source = snapshot(lab.project, lab.cache)[1]
                    chapter = compile_draft(source, lab.stage, lab.difficulty, single=True)
                    data = page(extra["editor"], chapter, lab.project.name, srv.remember, source)
                return self.reply(data, 200, MIME["index.html"], True)
            except Exception as exc:
                return self.reply({"error": readable(exc)}, 400)
        if re.fullmatch(r"chapter-media/[a-f0-9]{64}\.(png|wav)", name):
            with srv.lab.lock:
                asset = srv.media.get(name.split("/")[1])
            if asset is None:
                return self.reply({}, 404)
            return self.reply(asset, 200, "image/png" if name.endswith(".png") else "audio/wav")
        if name in ("report.html", "report.json") or re.fullmatch(r"matches/[0-9]{4}\.json", name):
            with srv.lab.lock:
                job = srv.lab.test
                if not job or job.busy:
                    return self.reply({}, 404)
                path = job.folder / name
                try:
                    if name == "report.html":
                        from results import render
                        return self.reply(render(job.report), 200, MIME["index.html"])
                    normal_file(path)
                    need(path.resolve().is_relative_to(job.folder.resolve()), "报告路径无效")
                    return self.reply(path.read_bytes(), 200, "application/json; charset=utf-8")
                except (Problem, OSError):
                    return self.reply({}, 404)
        if name.startswith("art/"):
            with srv.lab.lock:
                draft = srv.lab.active or srv.lab.pending
                file = name[4:]
                if (draft and file in draft.files and file.endswith(".png") and
                        any(p.get("portrait") == file for p in draft.meta["pages"])):
                    data = draft.files[file]
                else:
                    return self.reply({}, 404)
            return self.reply(data, 200, "image/png")
        if name not in MIME and name not in extra:
            return self.reply({}, 404)
        try:
            path = extra.get(name, HERE / name)
            normal_file(path)
            content = path.read_bytes()
        except (Problem, OSError):
            return self.reply({"error": "工具文件不存在，请解压完整工具包。"}, 404)
        self.reply(content, 200, MIME.get(name, MIME["index.html"]), name == "editor")

    def do_POST(self):
        srv = self.server
        if not self.allowed() or self.path != srv.path + "call" or self.headers.get("X-Story-Editor") != "1" or (
                self.headers.get_content_type() != "application/json" or self.headers.get("Transfer-Encoding")):
            return self.reply({}, 403)
        try:
            size = int(self.headers.get("Content-Length", "0"))
            need(0 < size <= 1024 * 1024, "请求大小超限")
            body = json.loads(self.rfile.read(size))
            need(isinstance(body, dict), "请求应为对象")
            if body.get("action") == "leave":
                srv.left = time.monotonic()
                return self.reply({"ok": True})
            srv.ping = time.monotonic()
            srv.left = None
            if body.get("action") == "exit":
                if srv.lab.testing:
                    srv.lab.test.cancel()
                self.reply({"ok": True})
                srv.quit.set()
                return
            result = srv.lab.command(body)
            return self.reply({"ok": True, "result": result})
        except Exception as exc:
            return self.reply({"ok": False, "error": readable(exc)}, 400)


def serve(lab, args):
    with Service(lab) as server:
        addr = server.origin + server.path
        thread = threading.Thread(target=server.serve_forever, kwargs={"poll_interval": .2}, daemon=True)
        thread.start()
        threading.Thread(target=server.watch, daemon=True).start()
        try:
            if args.url_file:
                write(args.url_file, addr.encode("ascii"))
            if sys.stdout:
                print("Oreo · 本机排练台 " + addr, flush=True)
            if not args.no_open:
                webbrowser.open(addr)
            while not server.quit.wait(.45):
                pass
        except KeyboardInterrupt:
            pass
        finally:
            server.quit.set()
            server.shutdown()
            with lab.lock:
                lab.stop()
                if lab.testing:
                    lab.test.cancel()
            thread.join(timeout=2)
            if args.url_file and args.url_file.is_file() and args.url_file.read_bytes() == addr.encode("ascii"):
                args.url_file.unlink()


def main():
    for f in (sys.stdout, sys.stderr):
        if f and hasattr(f, "reconfigure"):
            f.reconfigure(encoding="utf-8", errors="replace")
    p = argparse.ArgumentParser(description="Oreo 剧情排练台")
    p.add_argument("--kit", type=Path, default=HERE.parent.parent)
    p.add_argument("--project", default="Storywatch")
    group = p.add_mutually_exclusive_group()
    group.add_argument("--export", action="store_true", help="导出并验证 .oreopak，打印完整文件名")
    group.add_argument("--check", action="store_true", help="检查所有关卡")
    group.add_argument("--test-campaign", action="store_true", help="后台静音实测战役分支，保存报告")
    p.add_argument("--no-open", action="store_true")
    p.add_argument("--hidden", action="store_true", help="游戏窗口保持隐藏")
    p.add_argument("--url-file", type=Path, help=argparse.SUPPRESS)
    args = p.parse_args()
    lab = Lab(args.kit, args.project, args.hidden)
    if args.test_campaign:
        from qa import Job
        from authoring import snapshot
        result = Job(lab.kit, lab.project, snapshot(lab.project)[1], logger=lambda s: print(s, flush=True)).run()
        if result["status"] != "passed":
            sys.exit(2)
    elif args.check:
        print(lab.command({"action": "check"}))
    elif args.export:
        lab.export()
        print(lab.last_build["file"])
    else:
        serve(lab, args)


if __name__ == "__main__":
    try:
        main()
    except Exception as exc:
        if sys.stderr:
            print(readable(exc), file=sys.stderr)
        elif os.name == "nt":
            try:
                write(HERE.parent.parent / "StudioOutput" / "startup-error.txt", readable(exc).encode("utf8"))
            except OSError:
                pass
        sys.exit(1)
