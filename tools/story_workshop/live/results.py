"""A standalone, escaped HTML receipt next to the detailed JSON evidence."""
from __future__ import annotations
from html import escape
import re


def h(value):
    return escape(str(value if value is not None else "—"), quote=True)


def badge(value, ok):
    return '<span class="' + ("good" if ok else "bad") + '">' + h(value) + '</span>'


def render(r):
    statuses = {"running": "测试中", "passed": "已通过", "partial": "覆盖不完整", "failed": "发现问题", "stopped": "已停止"}
    outcomes = {"won": "胜利", "lost": "失败", "quit": "未决", "draw": "平局", "failed": "异常", "interrupted": "中断"}
    book = r.get("audit", {})
    build = r.get("build", {})
    cov = r.get("coverage", {})
    endings = {item["id"]: item["title"] for item in book.get("endings", [])}
    stages = {s["stage"]: s for s in book.get("stages", [])}
    fields = book.get("variables", {})
    counts = book.get("counts", {})

    def level(s):
        return stages.get(s, {}).get("title", s)

    def label(k, v):
        val = "是" if v is True else "否" if v is False else str(v)
        return fields.get(k, {}).get("title", k) + " " + val

    def choices(stage, answers):
        table = stages.get(stage, {}).get("choices", {})
        return " → ".join(table[k][a - 1] if k in table and type(a) is int and 1 <= a <= len(table[k]) else f"{k} #{a}"
                          for k, a in answers.items())

    def metric(n, t):
        return '<div><b>' + h(n) + '</b>' + h(t) + '</div>'
    stats = [(str(sum(bool(b.get("ok")) for b in r["battles"])) + " / " + str(len(r["battles"])), "实机断言通过"),
             (str(len(cov.get("played", []))) + " / " + str(counts.get("stages", 0)), "关卡通关"),
             (str(cov.get("verifiedChoices", 0)) + " / " + str(cov.get("choices", 0)), "选项已点选"),
             (str(len(cov.get("endings", []))) + " / " + str(len(endings)), "结局见证"),
             (len(r["routes"]), "完整路线"), (str(round(r["elapsed"])) + " s", "用时")]
    heading = "指定路线复测" if r.get("mode") == "reproduce" else "全战役测试"
    out = ['''<!doctype html><html lang="zh-CN"><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<style>
*{box-sizing:border-box}body{margin:auto;max-width:1160px;font:15px/1.7 "Segoe UI","Microsoft YaHei",sans-serif;color:#182f37;background:#f5f7f7;padding:48px 4vw 70px}
h1{font-size:32px;line-height:1.25;letter-spacing:1px;margin:10px 0 15px}header{border-top:4px solid #067873;padding:19px 0}h2{font-size:19px;margin:34px 0 11px}
sub,small,p{color:#536b73}p{margin:7px 0}.stats{display:grid;grid-template-columns:repeat(auto-fit,minmax(116px,1fr));background:white;border:1px solid #cfdddd;border-radius:8px}
.stats div{padding:19px;color:#526970;font-size:13px}.stats b{display:block;color:#164c4a;font-size:23px;font-weight:600}
table{border-collapse:collapse;width:100%;background:white;border-top:2px solid #bfd2d1}td,th{padding:10px 13px;text-align:left;border-bottom:1px solid #dfe6e6}th{font-size:13px;color:#47626a}
details{background:white;border-bottom:1px solid #d5e0e0;padding:12px 15px}summary{cursor:pointer}details div{font-size:14px;margin:10px 0}
a,.good{color:#06745e}.bad{color:#b24127}.warn{color:#92570e}code{font-size:13px;overflow-wrap:anywhere}span{font-weight:600}.id{letter-spacing:1px;font-weight:700;color:#0a6869;font-size:13px}a{text-underline-offset:3px}
@media(max-width:700px){body{padding:20px 12px}td,th{padding:8px;font-size:13px}h1{font-size:24px}.table{overflow-x:auto}}@media print{body{padding:0;background:white}.stats,details,tr{break-inside:avoid}}
</style>''',
           '<title>' + h(book.get("name", r["project"])) + ' · ' + heading + '</title><header><div class="id">OREO　/　' + heading + '</div>',
           '<h1>' + h(book.get("name", r["project"])) + '　' + badge(statuses[r["status"]], r["status"] == "passed") + '</h1>',
           '<div>' + h(r["message"]) + '</div><p>' + h(r["created"]) + '　·　后台静音　·　独立测试档位　·　' +
           '<a href="report.json">查看完整 JSON</a></p></header><section class="stats">',
           "".join(metric(n, t) for n, t in stats), '</section>']
    out.append('<p>选项按关卡、节点和序号计数。断言通过包含预期失败和正常重试。实际执行范围受难度、场数、帧数和动态脚本影响。</p>')
    if r.get("source"):
        out.append('<p>原报告　' + h(r["source"]) + '　第 ' + h(r.get("sourceBattle")) + ' 场　' +
                   ('使用修改后的工程复测' if r.get("changed") else '工程版本相同') + '</p>')
    if r["issues"]:
        out.append("<h2>需要核对</h2>")
        for issue in r["issues"]:
            severity = {"error": "错误", "warning": "提示", "risk": "未验证"}.get(issue["severity"], "提示")
            out.append('<p>' + badge(severity, False) + '　' + h(issue["message"]) + '<br><code>' + h(issue.get("file")) + "　L" +
                       h(issue.get("line")) + '　' + h(issue.get("node", "")) + '</code></p>')
    if r["routes"]:
        out.append('<h2>路线与结局</h2><div class="table"><table><tr><th>路线</th><th>实际选择</th><th>结局</th></tr>')
        for route in r["routes"]:
            steps = [choices(s["stage"], s.get("answers", {})) for s in route["steps"]]
            out.append('<tr><td>' + h(route["label"]) + '</td><td>' + h(" → ".join(filter(None, steps)) or "无选择") +
                       '</td><td>' + h(endings.get(route["ending"], "通关")) + '</td></tr>')
        out.append('</table></div>')
    if r.get("comparisons"):
        out.append('<h2>跳读对照</h2><div class="table"><table><tr><th>路线</th><th>正常播放场次</th><th>跳读场次</th><th>成功跳读次数</th><th>选择、变量、奖励、结局</th></tr>')
        for pair in r["comparisons"]:
            ids = lambda key: "、".join(str(i) for i in pair[key])
            out.append('<tr><td>' + h(pair["label"]) + '</td><td>' + h(ids("normal")) + '</td><td>' + h(ids("skipped")) +
                       '</td><td>' + h(str(pair.get("presses", "未记录"))) +
                       '</td><td>' + badge("一致" if pair["ok"] else "未通过", pair["ok"]) + '</td></tr>')
        out.append('</table></div>')
    if r["checks"]:
        out.append("<h2>检查点与角色</h2>")
        for c in r["checks"]:
            detail = ("检查点恢复并复跑　" + str(c.get("frame", "?")) + " → " + str(c.get("repeated", "?")) + " 帧　" +
                      str(c.get("fields", 0)) + " 个字段" if c["kind"] == "save" else
                      "提前失去 " + str(c.get("actor", "")) + "　→　" + str(c.get("node", "")))
            out.append('<p>' + badge("通过" if c["ok"] else "失败", c["ok"]) + '　' + h(level(c["stage"])) + '　' + h(c.get("error", detail)) + '</p>')
    if r["battles"]:
        out.append("<h2>实机记录</h2><p>展开查看剧情差异、节点时序与独立战报。帧号使用模拟时钟。</p>")
    for b in r["battles"]:
        outcome = outcomes.get(b.get("outcome"), "未完成")
        out.append('<details><summary>' + badge("通过" if b.get("ok") else "失败", b.get("ok")) + '　' + h(b["index"]) + '　' +
                   h(b["label"]) + '　·　' + h(level(b["stage"])) + '　·　' + outcome + '　·　' + h(b.get("frames", 0)) + ' 帧</summary>')
        if b.get("error"):
            out.append('<p class="bad">' + h(b["error"]) + '</p>')
        diff = [label(k, v) for k, v in b.get("story", {}).items() if v != b.get("before", {}).get(k)]
        out.append('<div>' + h("　·　".join(diff) or "剧情变量无变化") + '</div>')
        out.append('<div>' + h("　→　".join(str(p["frame"]) + " / " + p["node"] for p in b.get("visits", []))) + '</div>')
        if re.fullmatch(r"matches/[0-9]+\.json", b.get("artifact", "")):
            out.append('<a href="' + h(b["artifact"]) + '">原始按钮与结算回执</a>')
        out.append('</details>')
    if build:
        out.append('<h2>构建核对</h2><p>' + h(build["stages"]) + ' 关，复用 ' + h(build["reused"]) + ' 关，合并重复数据 ' +
                   h(round(build["deduplicated"] / 1048576, 2)) + ' MiB。工程中报告的未引用项目均未删除。</p><code>SHA-256　' + h(build["sha"]) + '</code>')
    return "".join(out + ["</html>"]).encode("utf-8")
