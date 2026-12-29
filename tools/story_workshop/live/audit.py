"""Read-only checks. Inferences about arbitrary Lua are warnings, never proof."""
from __future__ import annotations
import re
from collections import defaultdict
from pathlib import Path
from authoring import (FLOW, OWNER, RADIO, TACTICS, normal_file, text, read_config,
                       compile_draft, local_modules, Problem, need, defaults, signature, parse)
from chapters import MEDIA, LIBRARY, people, story_fields


def priority(issue):
    return {"error": 0, "risk": 1, "warning": 2}.get(issue["severity"], 3)


def location(files, path, token="", *, stage="", node="", line=None):
    if path not in files and " / " in path:
        path = path.split(" / ")[0]
    if path in files and path.endswith((".json", ".lua")) and not line:
        blob = files[path].decode("utf-8-sig", "replace")
        if node:
            hit = re.search(r'"id"\s*:\s*"' + re.escape(node) + r'"', blob)
        else:
            hit = None
        index = hit.start() if hit else blob.find(token) if token else 0
        line = blob.count("\n", 0, max(0, index)) + 1
    return dict(file=path, line=line or 1, stage=stage, node=node)


def diagnostic(files, problem, stage=""):
    msg = str(problem)
    candidates = [name for name in files if name in msg]
    name = max(candidates, key=len, default="Missions/" + stage + "/chapter.json" if stage else FLOW)
    item = re.search(r"第 (\d+) 行", msg)
    line = int(item[1]) if item else None
    if not item and stage:
        file = f"Missions/{stage}/dialogue.json"
        for src in (file, RADIO + "/game.json"):
            if src not in files:
                continue
            try:
                nodes = parse(files[src], src)
                if src != file:
                    nodes = nodes["hud"]["nodes"]
                for n in nodes:
                    if any(isinstance(n.get(k), str) and len(n[k]) > 3 and n[k] in msg
                           for k in ("voice", "id", "who")):
                        return location(files, src, stage=stage, node=n["id"])
            except (KeyError, TypeError, AttributeError, Problem):
                pass
    return location(files, name, stage=stage, line=line)


def walk(value):
    if isinstance(value, list):
        for child in value:
            yield from walk(child)
    elif isinstance(value, dict):
        yield value
        for child in value.values():
            yield from walk(child)


def edges(row):
    if row["op"] == "choice":
        return [v["to"] for v in row.get("options", [])]
    return [row[k] for k in ("next", "otherwise", "timeout") if row.get(k)]


def closure(start, graph):
    found, queue = set(), list(start)
    while queue:
        n = queue.pop()
        if n in found:
            continue
        found.add(n)
        queue.extend(graph.get(n, []))
    return found


def sources(files, stage):
    common = read_config(files, "Story.json", {})
    names = ["Shared/" + k for k in common.get("shared", [])]
    names.extend("Shared/" + k for k in local_modules(files, stage))
    names.append(f"Missions/{stage}/mission.lua")
    if read_config(files, f"Missions/{stage}/chapter.json", {}).get("mode", common.get("defaultMode")) != "script":
        names.append(OWNER + "/logic.lua")
    for path in names:
        if path not in files:
            continue
        for i, raw in enumerate(text(files[path], path).splitlines(), 1):
            line = raw.split("--", 1)[0]
            if line.strip():
                yield path, i, line


def entrypoints(line):
    return re.findall(r"""(?:Story\.say|radio\.(?:play|interrupt))\s*\(\s*["']([\w.-]+)""", line)


def board(kit, files, flow, stage, draft, issue):
    folder = "Missions/" + stage + "/"
    radio = parse(draft.files[RADIO + "/game.json"], "Radio")["hud"]
    tactics = parse(draft.files[TACTICS + "/game.json"], "Tactics")
    sheet = tactics["hud"]["sheets"][0]
    pages = {r["id"]: r for r in radio["nodes"]}
    src = {node: location(files, draft.origins.get("node:" + node, RADIO + "/game.json"), stage=stage, node=node)
           for node in pages}
    cfg = read_config(files, folder + "chapter.json", {})
    declared = flow.get("story", {}).get("variables", {})
    scripts = list(sources(files, stage))
    scene = set()
    waits, senders, actions, called = [], set(), set(), []
    roots = {x for x in (radio["start"], sheet.get("entry")) if x}
    for path, i, line in scripts:
        at = location(files, path, line=i, stage=stage)
        for cmd, key in re.findall(r"""Campaign\.(get|initial|add|set|keep|deploy)\s*\(\s*["']([\w_]+)["']""", line):
            if key not in declared:
                issue("error", "unknown-variable", f"{cmd} 引用了未声明的战役变量 {key}", at)
            elif cmd in ("add", "keep", "deploy") and type(declared[key]["default"]) is not int:
                issue("error", "wrong-type", f"{key} 是开关，不能作为数值使用", at)
        for node in re.findall(r"""Story\.say\s*\(\s*["']([\w.-]+)["']""", line):
            if node not in pages:
                issue("warning", "check-reference", f"本关没有对白节点 {node}，请核对脚本入口", at)
        for op, name in re.findall(r"""Campaign\.(deploy|keep)\s*\(\s*["'][\w_]+["']\s*,\s*["']([\w.-]+)["']""", line):
            if name not in draft.meta["groups"]:
                issue("warning", "group", f"{op} 缺少编组 {name}", at)
        for name in re.findall(r"""Story\.(?:play|run)\s*\(\s*["']([\w.-]+)["']""", line):
            called.append((name, at))
        roots.update(entrypoints(line))
        scene.update(re.findall(r"""Story\.scene\s*\(\s*["']([\w.-]+)""", line))
        senders.update(re.findall(r"""(?:Story|radio|actors|tactics)\.signal\s*\(\s*["']([\w.-]+)""", line))
        for signal in re.findall(r"""Story\.waitUntil\s*\(\s*["']([\w.-]+)""", line):
            waits.append((signal, at, True))
        for call, target in re.findall(r"""Story\.(shot|weather|track|bubble|spawn|actor|objective|mark)\s*\(\s*["']([\w.-]+)""", line):
            group = {"shot": "clips", "weather": "clips", "track": "tracks", "bubble": "bubbles",
                     "spawn": "groups", "actor": "actors", "objective": "goals", "mark": "marks"}[call]
            where = draft.meta["groups"] if group == "groups" else draft.meta["ids"][group]
            if target not in where:
                issue("warning", "check-reference", f"请核对 {call} 引用的 {target}，本关没有这个定义", at)
    if cfg.get("startup"):
        called.append((cfg["startup"], location(files, folder + "chapter.json", "startup", stage=stage)))
    for target, at in called:
        if target not in scene:
            issue("warning", "scene", f"找不到场景 {target} 的静态定义，请核对入口", at)
    for row in walk(tactics["events_" + stage]):
        if row.get("op") == "signal" or row.get("kind") == "signal":
            senders.add(row.get("id") or row.get("name"))
    graph = {key: edges(row) for key, row in pages.items()}
    reverse = defaultdict(set)
    for key, row in pages.items():
        for name in graph[key]:
            if name not in pages:
                issue("error", "target", f"{key} 跳转到缺失节点 {name}", src[key])
            else:
                reverse[name].add(key)
        if row["op"] == "await":
            waits.append((row["signal"], src[key], bool(row.get("timeout"))))
        if row["op"] == "choice":
            actions.add(key)
        if row.get("voice") and not draft.files.get(row["voice"]):
            issue("error", "voice", "缺少语音 " + row["voice"], src[key])
    exits = closure((k for k, row in pages.items() if row["op"] == "end"), reverse)
    # A dynamic interrupt can also exit a graph. Report a single witness
    # per closed region and let in-engine traversal verify it.
    closed = set(pages) - exits
    while closed:
        n = min(closed)
        region = closure([n], graph) & closed
        finite = all(pages[r]["op"] in ("cue", "set", "branch") for r in region)
        issue("error" if finite else "warning", "no-exit",
              f"{n} 没有通往结束节点的路径，涉及 {len(region)} 个节点", src[n])
        closed -= region
    unseen = set(pages) - closure(roots, graph)
    if unseen:
        issue("warning", "unused-nodes", "未找到静态入口 · " + "、".join(sorted(unseen)[:7]), src[min(unseen)])
    for signal, at, fallback in waits:
        if signal not in senders:
            issue("warning" if fallback else "risk", "signal",
                  "找不到信号发送处 " + str(signal) + ("，有超时分支或等待上限" if fallback else "，也没有超时分支"), at)
    filters = set()
    for name, obj in [(RADIO + "/game.json", radio), (folder + "chapter.json", cfg)]:
        for row in walk(obj):
            if row.get("filter"):
                filters.add(row["filter"])
    if kit is not None:
        for name in sorted(filters):
            srcfile = next((k for k in (folder + "timeline.json", folder + "chapter.json", folder + "dialogue.json", RADIO + "/game.json")
                            if name.encode() in files.get(k, b"")), RADIO + "/game.json")
            external = Path(kit) / "RenderFilters" / name
            try:
                need(Path(name).name == name and name.endswith(".wgsl") and ".." not in name, "无效的滤镜名")
                if name not in draft.files:
                    normal_file(external)
                    need(external.stat().st_size > 0, "空文件")
            except (OSError, Problem):
                issue("error", "filter", "找不到滤镜 " + name, location(files, srcfile, name, stage=stage))
    unresolved = {k for k in actions if not graph[k]}
    for key in sorted(unresolved):
        issue("error", "choice", "选项没有目标", src[key])
    return dict(stage=stage, map=draft.meta["map"], scenes=sorted(scene),
                volume=draft.meta["volume"], roles=sorted(draft.meta["roles"]),
                media=draft.meta.get("media", []), filters=sorted(filters), nodes=len(pages),
                choices={k: [v["text"] for v in pages[k]["options"]] for k in sorted(actions)},
                source=src, actors=draft.meta["ids"]["actors"], timeline=draft.meta["ids"]["nodes"])


def inspect(files, kit=None):
    issues, stages, seen, available = [], [], set(), set()

    def issue(severity, code, message, at):
        row = dict(at, severity=severity, code=code, message=str(message)[:1100])
        if len(issues) < 1024:
            if row not in issues:
                issues.append(row)
        elif severity == "error" and not any(i["severity"] == "error" for i in issues):
            issues[-1] = row
        elif len(issues) == 1024:
            issues.append(dict(at, severity="risk", code="truncated", message="检查条目过多，部分诊断已省略"))

    result = dict(schema=1, revision=signature(files), name="", stages=stages, issues=issues,
                  unused=[], cast={}, volumes=[], variables={}, endings=[], ok=False)
    try:
        flow, levels, _ = defaults(files)
        story_fields(flow)
        library = people(files)
        result.update(name=flow.get("title", ""), cast=library, variables=flow.get("story", {}).get("variables", {}),
                      volumes=list(dict.fromkeys(r.get("volume", "") for r in levels.values())),
                      endings=flow.get("story", {}).get("endings", []))
        # A finale cannot be a required predecessor: it freezes this timeline.
        previous = None
        for sid, spec in levels.items():
            deps = spec.get("requires", [] if previous is None else [previous])
            previous = sid
            for parent in deps:
                if levels[parent].get("finale"):
                    issue("error", "after-finale", f"前置关 {parent} 已是本路线的终章",
                          location(files, FLOW, stage=sid, node=sid))
            try:
                draft = compile_draft(files, sid, dev=True)
                item = board(kit, files, flow, sid, draft, issue)
                item.update(title=spec["title"], requires=deps, hidden=spec.get("hidden", False),
                            when=spec.get("when", []), finale=spec.get("finale", False))
                stages.append(item)
                seen.update(item["media"])
                seen.add("Maps/" + item["map"])
                seen.update("Shared/" + n for n in local_modules(files, sid))
                seen.add(f"Missions/{sid}/map.map")
                available.update(item["roles"])
            except Exception as exc:
                issue("error", "assembly", str(exc), diagnostic(files, exc, sid))
        for k in library:
            if k not in available:
                result["unused"].append({"type": "角色", "file": LIBRARY, "name": k})
        seen.update("Shared/" + name for name in read_config(files, "Story.json", {}).get("shared", []))
        for path in sorted(files):
            if path.startswith("Missions/") and path.split("/")[1] not in levels:
                result["unused"].append(dict(type="未登记关卡", file=path, name=path))
            elif path not in seen and (path.startswith(("Maps/", "Shared/", "Library/Media/"))
                                       or path.lower().endswith(MEDIA)):
                result["unused"].append(dict(type="未引用文件", file=path, name=path, bytes=len(files[path])))
        result["used"] = {path: [r["stage"] for r in stages if path in r["media"]]
                          for path in sorted(seen) if path.lower().endswith(MEDIA)}
        result["counts"] = dict(stages=len(stages), volumes=len(result["volumes"]),
                                nodes=sum(s["nodes"] for s in stages), actors=len(available),
                                choices=sum(len(s["choices"]) for s in stages),
                                media=len(result["used"]), unused=len(result["unused"]))
    except Exception as exc:
        issue("error", "flow", str(exc), diagnostic(files, exc))
    result["issues"].sort(key=priority)
    result["ok"] = not any(i["severity"] == "error" for i in issues)
    return result


def condensed(report):
    """Keep source indices and verbose lists on disk, not in every UI heartbeat."""
    return {**report, "stages": [{k: v for k, v in row.items() if k not in ("source", "timeline", "media", "actors", "scenes")}
                                 for row in report["stages"]], "unused": report["unused"][:120],
            "used": dict(list(report.get("used", {}).items())[:100]), "issues": report["issues"][:100]}
