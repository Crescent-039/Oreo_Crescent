"""Isolated save/load and casualty checks. Never stage these hooks for publication."""
from __future__ import annotations
from authoring import compile_draft, need, encode
from studio import Player, checked, write


def state_for_test(current):
    return {"frame": current["frame"], "fields": {
        k: v for k, v in current["vars"].items()
        if k.startswith(("story.radio:", "ice.beacon:", "story.goals:", "story.tactics:", "story.lab:"))}}


def difference(a, b):
    fields = sorted(set(a["fields"]) | set(b["fields"]))
    changes = [k + " " + str(a["fields"].get(k)) + " → " + str(b["fields"].get(k)) for k in fields
               if a["fields"].get(k) != b["fields"].get(k)]
    return f'帧 {a["frame"]}/{b["frame"]} ' + " · ".join(changes[:6])


def rehearsal(job, sid, cfg, seeds, incident=None):
    spec = cfg["stages"][sid]
    initial = (incident or {}).get("story", seeds.get(sid))
    draft = compile_draft(job.files, sid, cfg["difficulty"], dev=True, story=initial)
    checked(job.kit, draft)
    player = Player(job.kit, hidden=True)

    def snap(test, seconds=12):
        s = player.until(lambda v: v["faults"] or test(v), seconds)
        need(not s["faults"], draft.explain(str(s["faults"])))
        return s

    def wait_frame(at):
        return snap(lambda v: v["paused"] and v["frame"] >= at, max(20, at // 10))

    def goto(at):
        player.ask("break", points=[{"key": "frame", "value": at}])
        player.ask("play")
        return wait_frame(at)

    def index(kind, name):
        names = draft.meta["ids"][kind]
        need(name in names, "没有这个测试对象 " + str(name))
        return names.index(name) + 1

    def node(snapshot):
        i = snapshot["vars"].get("story.lab:node", 0)
        return draft.meta["ids"]["nodes"][i - 1] if i else ""
    tag = "casualty" if incident else "save"
    row = {"stage": sid, "kind": tag, "ok": False}
    job.report["checks"].append(row)
    job.progress(("阵亡分支 · " if incident else "存读档 · ") + sid)
    try:
        first = incident.get("at", 10) if incident else spec["checkpoint"]
        player.start(draft, points=[dict(key="frame", value=first)])
        current = wait_frame(first)
        job.guard()
        if incident:
            player.ask("send", name="jump", arg=index("nodes", incident["node"]))
            if incident.get("choice"):
                player.ask("send", name="choice", arg=incident["choice"])
            actor = index("actors", incident["actor"])
            player.ask("send", name="testLoss", arg=actor)
            expected = index("nodes", incident["expect"])
            cur = player.poll()
            target = cur["frame"] + incident.get("frames", 500)
            player.ask("break", points=[dict(key="story.radio:visit" + str(expected), value=1), dict(key="frame", value=target)])
            if node(cur) != incident["expect"]:
                player.ask("play")
                cur = snap(lambda v: v["paused"] and v["frame"] > cur["frame"], 90)
            row.update(actor=incident["actor"], expected=incident["expect"], node=node(cur), frame=cur["frame"])
            need(node(cur) == incident["expect"], "角色提前阵亡后未进入预期节点 " + incident["expect"])
        else:
            before = state_for_test(current)
            player.ask("capture", arg=1)
            advance = spec.get("repeatFrames", 4)
            after = state_for_test(goto(current["frame"] + advance))
            restored = player.ask("restore", arg=1)
            need(restored["paused"], "读取检查点后没有暂停")
            recovered = state_for_test(restored)
            need(before == recovered, "读取检查点后关卡、剧情变量或目标不一致 · " + difference(before, recovered))
            again = state_for_test(goto(current["frame"] + advance))
            need(after == again, "检查点恢复后执行同样帧数，剧情没有复现 · " + difference(after, again))
            row.update(frame=before["frame"], node=node(current), fields=len(before["fields"]), repeated=after["frame"])
            write(job.folder / "snapshots" / (sid + ".json"), encode(dict(before=before, recovered=recovered, after=after, again=again)))
        row["ok"] = True
    except Exception as exc:
        row["error"] = draft.explain(str(exc))[:900]
        raise
    finally:
        player.close()
        job.flush()
