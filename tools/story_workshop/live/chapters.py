"""Project library and the boundary between a campaign and a single mission."""
from __future__ import annotations
import copy
import re
from authoring import (RADIO, KEY, STAGE, defaults,
                       encode, key, need, plain_name, read_config, stage_map)

LIBRARY = "Library/characters.json"
KEY_NAME = re.compile(r"[A-Za-z][A-Za-z0-9_]{0,31}\Z")
SEPARATE = ("radio.json", "tactics.json", "goals.json")
GRAPH = {"eq": lambda a, b: a == b, "ne": lambda a, b: a != b, "ge": lambda a, b: a >= b,
         "le": lambda a, b: a <= b, "gt": lambda a, b: a > b, "lt": lambda a, b: a < b}


def match(conditions, values):
    return all(GRAPH[c.get("op", "eq")](values[c["key"]], c["value"]) for c in conditions)


def story_fields(flow, override=None):
    story = flow.get("story", {})
    need(isinstance(story, dict) and not set(story) - {"variables", "endings"}, "flow.json · story 字段无效")
    spec, values = {}, {}
    variables = story.get("variables", {})
    need(isinstance(variables, dict) and len(variables) <= 64, "flow.json · 战役变量最多 64 个")
    for name, v in variables.items():
        label = "flow.json · story.variables." + name
        need(KEY_NAME.fullmatch(name) and isinstance(v, dict) and not set(v) - {"title", "default", "min", "max"}
             and isinstance(v.get("title"), str) and 1 <= len(v["title"].strip()) <= 64, label + " · 名称或标题无效")
        x = v.get("default")
        if isinstance(x, bool):
            need(not {"min", "max"}.intersection(v), label + " · 布尔值没有上下限")
            spec[name] = {"default": x}
        else:
            lo, hi = v.get("min", -1000000), v.get("max", 1000000)
            need(all(type(z) is int for z in (lo, hi, x)) and -1000000 <= lo <= x <= hi <= 1000000,
                 label + " · 需要范围内的整数或布尔值")
            spec[name] = {"default": x, "min": lo, "max": hi}
        values[name] = x

    def valid(k, v):
        return k in spec and type(v) is type(values[k]) and (type(v) is bool or spec[k]["min"] <= v <= spec[k]["max"])

    def check(rows, location):
        need(isinstance(rows, list) and len(rows) <= 64, location + " · when 需要条件数组")
        for row in rows:
            need(isinstance(row, dict) and not set(row) - {"key", "op", "value"}
                 and isinstance(row.get("key"), str) and valid(row["key"], row.get("value"))
                 and isinstance(row.get("op", "eq"), str) and row.get("op", "eq") in GRAPH
                 and (type(row["value"]) is int or row.get("op", "eq") in ("eq", "ne")),
                 location + " · 未声明变量或类型、范围、比较符不匹配 " + str(row))

    endings = story.get("endings", [])
    need(isinstance(endings, list) and len(endings) <= 32, "flow.json · 最多 32 种结局")
    seen = set()
    for i, ending in enumerate(endings):
        need(isinstance(ending, dict) and isinstance(ending.get("id"), str) and STAGE.fullmatch(ending["id"])
             and ending["id"] not in seen and isinstance(ending.get("title"), str) and ending["title"].strip()
             and not set(ending) - {"id", "title", "when"}, "flow.json · 结局标识、标题或字段无效")
        seen.add(ending["id"])
        check(ending.get("when", []), "flow.json · " + ending["id"])
        need(bool(ending.get("when")) == (i + 1 < len(endings)), "flow.json · 仅最后一条结局应为无条件兜底")
    earlier = set()
    for level in flow["stages"]:
        sid = level["id"]
        need(isinstance(level.get("volume", ""), str) and len(level.get("volume", "")) <= 48
             and all(x.isprintable() for x in level.get("volume", "")), f"flow.json · {sid} 卷名无效")
        need(all(type(level.get(k, False)) is bool for k in ("hidden", "finale")),
             f"flow.json · {sid} 的 hidden 和 finale 应为布尔值")
        check(level.get("when", []), "flow.json · " + sid)
        need(earlier or match(level.get("when", []), values), "flow.json · 首关不能被初始剧情值锁住")
        req = level.get("requires", [])
        need(isinstance(req, list) and all(type(k) is str and k in earlier for k in req)
             and len(req) == len(set(req)), f"flow.json · {sid} 的前置关卡缺失、重复或指向后方")
        earlier.add(sid)
    if override is not None:
        need(isinstance(override, dict), "排练变量应为键值表")
        for name, value in override.items():
            need(valid(name, value), f"排练变量 {name} 未声明、类型不符或越界")
            values[name] = value
    return spec, values


def segmented(files):
    return len(defaults(files)[1]) > 1 or read_config(files, "Story.json", {}).get("partitioned") is True


def whole_flow(files):
    flow, levels, _ = defaults(files)
    story_fields(flow)
    projected = {k: v for k, v in files.items() if k.startswith("Maps/")}
    for sid, spec in levels.items():
        stage_map(files, projected, sid, spec)
    need(len(encode(flow)) <= 256 << 10, "flow.json 超过 256 KiB")
    return flow


def one_flow(flow, sid):
    # This intermediate v1 package is never the campaign directory. Cross-stage
    # prerequisites are checked in the original definition by the native loader.
    one = copy.deepcopy(flow)
    row = next(s for s in one["stages"] if s["id"] == sid)
    row.update(requires=[], when=[], hidden=False)
    one["stages"] = [row]
    for item in one.get("items", []):
        item["requires"] = []
    return one


def configure(files, stage, radio, goals, tactics):
    folder = "Missions/" + stage + "/"
    book = read_config(files, folder + "radio.json", {})
    fields = {"inheritNodes", "inheritBubbles", "cast", "start", "auto", "typingMs", "flags", "frameMs",
              "skies", "bubbles", "include", "characters"}
    need(not set(book) - fields, folder + "radio.json · 未知字段 " + ", ".join(sorted(set(book) - fields)))
    for name in ("inheritNodes", "inheritBubbles"):
        need(type(book.get(name, True)) is bool, folder + name + " 应为布尔值")
    hud = radio["hud"]
    if not book.get("inheritNodes", True):
        hud["nodes"] = []
        hud.pop("start", None)
    if not book.get("inheritBubbles", True):
        hud["bubbles"] = []
    for k in ("start", "auto", "typingMs", "flags", "frameMs", "skies", "bubbles"):
        if k in book:
            hud[k] = book[k]
    if folder + "goals.json" in files:
        goals["hud"] = read_config(files, folder + "goals.json", {})
    if folder + "tactics.json" in files:
        plan = read_config(files, folder + "tactics.json", {})
        need(set(plan) <= {"sheet", "cast", "tracks", "events"} and isinstance(plan.get("sheet"), dict),
             folder + "tactics.json · 需要 sheet、cast、tracks、events")
        need(plan["sheet"].get("id", stage) == stage, folder + "tactics.json · 关卡编号不符")
        tactics["hud"]["sheets"] = [dict(plan["sheet"], id=stage)]
        tactics["act_" + stage] = {k: plan.get(k, []) for k in ("cast", "tracks")}
        tactics["events_" + stage] = plan.get("events", [])
    return book


def people(files):
    rows = read_config(files, LIBRARY, {})
    need(len(rows) <= 512, f"{LIBRARY} · 最多 512 个角色")
    for k, row in rows.items():
        key(k, LIBRARY)
        need(isinstance(row, dict) and not set(row) - {"name", "role", "color", "image", "portrait", "notes"}
             and isinstance(row.get("name"), str) and 1 <= len(row["name"]) <= 6
             and isinstance(row.get("role"), str) and 1 <= len(row["role"]) <= 16,
             f"{LIBRARY} · {k} 的名字或身份无效")
        need("image" not in row or ("portrait" not in row and plain_name(row["image"], ".png")),
             f"{LIBRARY} · {k} 头像应为 PNG 文件名")
    return rows


def select_cast(files, dest, radio, opts, sheet, origins):
    hud = radio["hud"]
    pages = hud["nodes"]
    need(pages, "请至少编写一个对白或结束节点")
    hud.setdefault("start", sheet.get("entry") or pages[0]["id"])
    available = dict(hud.get("cast", {}))
    library = people(files)
    need(isinstance(opts.get("cast", {}), dict), "radio.json · cast 应为角色表")
    available.update(library)
    available.update(opts.get("cast", {}))
    using = opts.get("characters", [])
    need(isinstance(using, list) and all(type(k) is str for k in using), "characters 应为角色编号数组")
    keep = {row["who"] for row in pages if row.get("who")} | set(using)
    if not keep and available:
        keep.add(next(iter(available)))
    need(1 <= len(keep) <= 12, "本关同时出场角色应为 1 到 12 人，其余角色可保留在 Library")
    path = RADIO + "/ui.json"
    ui = read_config(files, path, [], list)
    old = {c["portrait"] for c in hud.get("cast", {}).values() if "portrait" in c}
    used, active = {}, set()
    for i, k in enumerate(sorted(keep)):
        if k not in available:
            page = next((p["id"] for p in pages if p.get("who") == k), None)
            source = origins.get("node:" + page, RADIO + "/game.json") if page else "radio.json"
            need(False, f"{source} · {page or 'characters'} 引用了未登记的角色 {k}")
        need(isinstance(available[k], dict), f"角色资料 {k} 应为对象")
        row = dict(available[k])
        row.pop("notes", None)
        image = row.pop("image", None)
        if image:
            need(plain_name(image, ".png"), f"{k} 的头像必须是 PNG 文件名")
            face = "libFace" + str(i + 1)
            row["portrait"] = face
            ui.append(dict(id=face, kind="image", anchor="bottom", x=-289, y=30, w=164, h=164, image=image, hidden=True))
        if row.get("portrait"):
            need(row["portrait"] not in active, f"{k} 的头像控件已用于其他角色，请用 image 复用图片")
            active.add(row["portrait"])
        used[k] = row
    ui = [r for r in ui if r["id"] not in old - active]
    need(active <= {r["id"] for r in ui if r.get("image")}, "角色引用了缺失的头像控件")
    dest[path] = encode(ui)
    hud["cast"] = used
    radio["files"] = sorted({r["voice"] for r in pages if r.get("voice")})
    return used


# Only explicitly selectable media are pruned. MIX, rules, palettes, paired
# voxel/HVA files and dynamic terrain remain intact unless scoped by folder.
MEDIA = (".wav", ".png", ".ogg", ".webp", ".opus", ".wgsl")


def choose_media(files, dest, stage, opts):
    folder = "Missions/" + stage + "/Media/"
    shared = read_config(files, "Story.json", {}).get("include", [])
    include = set()
    for items in (shared, opts.get("include", [])):
        need(isinstance(items, list) and all(isinstance(n, str) and KEY.fullmatch(n) for n in items),
             "include 应为不含路径的素材文件名数组")
        include.update(items)
    # Literal references in both SDK layout/config and authored Lua. Files
    # resolved by computed names can be explicitly pinned with include.
    refs = b"\n".join(v for k, v in dest.items() if k.startswith("Plugins/") and k.endswith((".json", ".lua", ".toml")))
    wanted = {s.decode("ascii") for s in re.findall(
        rb"""["']([a-zA-Z0-9_.-]+\.(?:wav|png|ogg|webp|opus|wgsl))["']""", refs, re.I)}
    sources = {}
    for path in files:
        if "/" not in path and path.lower().endswith(MEDIA):
            sources[path] = path
            dest.pop(path, None)
    for prefix in ("Library/Media/", folder):
        for path in files:
            if path.startswith(prefix):
                name = path[len(prefix):]
                need(plain_name(name, MEDIA), f"{path} · 仅允许平铺的图片、声音与 WGSL")
                sources[name] = path
    used = []
    for name in sorted(wanted | include):
        if name.endswith(".wgsl") and name not in sources and name not in include:
            continue  # Game-owned RenderFilters are checked against the selected player kit.
        need(name in sources, f"Missions/{stage} · 缺少素材 {name}，请检查本关 Media、Library/Media 和工程根目录")
        path = sources[name]
        dest[name] = files[path]
        used.append(path)
    need(len(dest) <= 2048 and sum(map(len, dest.values())) <= 512 << 20, f"{stage} 单关超过 2048 个文件或 512 MiB")
    return used
