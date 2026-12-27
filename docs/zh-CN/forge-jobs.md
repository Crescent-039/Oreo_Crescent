# 多个 AI 共用本地工坊

一个常驻进程绑定一个工程。用 `session.*` 保存各自的模拟现场，用 `job.*` 运行长任务。直接发给主服务的同步请求仍按顺序处理。需要多轮指令时用同一条 `--serve` 标准输入连接，或用 [forge.ps1](../../tools/forge.ps1) 连接 `--listen` 本地进程。每次单独启动 `--rpc` 都是一个新的服务进程。

## 保留两份独立现场

1. 用 `project.index` 取得 `revision`，作为所有候选共同的 `base`。`session.open` 传 `{"base":"…","label":"平衡"}`。另一份传不同的 `label`，记下各自的 `id` 和 `serial`。若要固定到候选，附上 `project.plan` 使用的 `edits` 和它返回的 `candidate`。
2. 用 `session.call` 传 `{"id":"…","serial":0,"method":"sim.open","params":{"map":"sample/breakwater.map","seed":13}}`。后续 `sim.step`、`sim.restore` 等都发给同一个 ID。成功时会返回下一次要用的 `serial`。通过预检并交给模拟器的请求即使执行失败，也会消耗序号，以免重复推进。序号冲突、权限不足或预检拒绝不会消耗序号。失败或超时先查 `session.list`。
3. `playerOnly: true` 的会话只接受 `player.*` 和 `sim.close`。它禁用调试查询和回放导出，适合用来执行[玩家规则](forge-player.md)内的策略。它限制本会话的方法，不能当作相同账户下隔离不受信任程序的权限机制。
4. 普通会话退出前调用 `session.save` 保存初始方案与可验证回放，并记录返回的 `checkpoint`。重启后用 `session.resume` 传 `{"checkpoint":"…"}`，读取新的 ID 和序号。若原工程、记录摘要或重放结果不一致，先检查来源。未保存的现场只在当前服务进程内。每个服务最多 6 个现场，用完调 `session.close`。
5. 要合并方案，用 `project.combine` 传同一 `base` 和 2 到 6 份 `plans`。每份带 `edits`、`candidate` 及对应基线。工坊校验每份计划、两两互换应用顺序，再校验整体正序与逆序。冲突时看 `conflicts`。合并只返回方案，仍须对合并结果做 `project.verify` 与 `project.apply`。这不会合并任何 Git 分支。

## 启动异步验证

以下是 `job.submit` 的参数。用 `project.index.revision` 换掉占位值。`key` 建议包含本次运行的版本和意图。同一请求在断线后重投会返回原编号，已有键不能换用其他参数。

```json
{
  "base": "<revision>",
  "key": "AegisLab-<revision>-input-01",
  "label": "验证棱镜重坦并测试成品",
  "steps": [
    {"method": "project.check"},
    {"method": "test.suite"},
    {"method": "acceptance.suite"},
    {"method": "pack.build"},
    {"method": "pack.verify", "params": {"id": "$build"}},
    {"method": "pack.inputs", "params": {"id": "$build"}}
  ]
}
```

- 在任务顶层加 `edits` 与 `candidate` 可在候选上执行，不会改动当前工程。固定版本的模拟会话和任务步骤拒绝 `draft` 与 `record.setup.draft`，避免把草稿结果计入已保存版本。主页只采信本次构建对应的完整成品包验收。拿到执行位置时才构造独立快照。排队期间工程发生变化，旧请求会因版本不符被拒绝。执行中继续编辑不会改变已拍下的快照。读结果时再次比较 `revision` 和现在的工程版本。
- 每个项目最多 12 个活动任务。每份配方 1 到 64 步，按顺序在同一子进程里执行。`keepGoing: true` 允许失败后继续收集其他独立结果。不要让失败之后的步骤依赖失败步骤的产物。
- 共享同一 `StudioOutput` 的任务最多同时使用两个无窗口模拟位置和一个图形位置。包含图形步骤的整份配方占用一个图形位置。直接同步调用、交互式 F5 或手动启动的程序不在这个队列里。`job.describe` 返回可用方法，禁止由配方执行工程写入、任意命令及嵌套任务。
- `job.status` 按 `id` 查询当前状态、进度和步骤摘要。用 `job.result` 传 `id` 与从 0 开始的 `step` 读取已完成步骤的结果。单步上限 16 MiB，一次任务累计上限 64 MiB。`job.list` 可跨客户端和服务重启查询。图形结果中的 `captures` 指向工程输出内的原图，工作台支持放大。
- `job.cancel` 只请求取消所选任务。标记 `coordinator=repair` 的子任务必须由协调者使用 `repair.cancel` 取消。修复和带自动续跑标记的协作任务通过所属流程恢复，不能直接调用 `job.retry`。未启用续跑的普通协作任务仍可按普通任务规则重试。执行器会在排队、步骤切换、分段模拟和等待本任务的游戏时检查。已经完成的步骤仍可查。`job.retry` 给终态任务创建新编号，重用原配方并再次核对工程。执行器异常退出后，工坊在确认没有进程持有锁时会把中断状态 `interrupted` 写入记录。单条记录缺失或破损时显示 `corrupt`，不会阻塞其他任务，保留原始文件供检查。关闭界面不会主动结束已启动的执行器，机器关机后没有自动恢复执行的后台程序。

## 选择复测范围与交接

对 `catalog.query` 返回的稳定标识读取 `impact`。`scenarios` 和 `acceptance` 给出建议测试集。可用 `sim.test` 搭配 `scenario`、`acceptance.run` 搭配 `case` 组成配方。工坊「内容索引」中的「复测关联用例」提供相同入口。未能静态解析的动态脚本仍需完整回归。

用 `handoff.add` 附上 `base`、`goal` 和 `next`，也可附 `decision`、`blocked`、`author`、`job`。下一位开发者用 `handoff.list` 读取，并核对任务证据的版本。配方、会话快照、记录和日志可能包含源码与工程路径，均只供本地开发使用。不要分享整个 `StudioOutput`。

可复现检查见 [parallel.py](../../tools/forge_examples/parallel.py)。加 `--graphics` 可检查排队、取消与后续任务继续运行。
