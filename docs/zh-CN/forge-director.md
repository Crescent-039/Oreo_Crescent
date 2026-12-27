# 多人和 AI 协作开发

`director.*` 在同一台电脑的多个工坊进程间保存目标、设计决定、编辑草稿、测试证据和评审结果。每个进程仍用 [Forge](forge.md) 的 `--serve` 绑定一个工程。关掉对话后，下一位开发者可以从 `director.list` 找回目标，再用 `director.context` 接手。

工坊只拆解结构化需求。标题、目标、设计决定和验收说明原样保留给协作者判断。工坊不会解析任意自然语言、调用远端模型、执行外部命令或替人批准交付。

## 先跑一次完整示例

在仓库根目录使用与当前代码配套的工坊程序和本机数据目录。指定的新输出目录会保留隔离工程、测试记录和 `summary.json`。省略 `--artifacts` 时，示例结束后清理临时副本。

```powershell
python -B -m tools.forge_examples.director --studio D:\Oreo\OreoStudio.exe --data D:\RA2 --artifacts D:\Results\ForgeDirector
```

[示例源码](../../tools/forge_examples/director.py) 启动两个独立的标准输入进程，共用一份新复制的 EngineLab。它会故意把电弧消耗从 30 改为 37，定位第 20 帧的扣费差异并缩减失败用例。接下来用新的目标演示并发认领、带草稿和模拟现场的交接、断线恢复、评审退回、重新验证、写入和撤销。脚本还在副本内模拟篡改证据和外部编辑，逐个文件校验最终还原结果。

最后一组测试会在另一份副本中生成训练地图、构建色板，检查素材源变动会不会使旧证据失效。它还会验证无法绕过已声明的质量策略。此例只跑无窗口模拟，不执行图形或发布质量测试。

## 一份需求怎样变成任务

协作者分别调用 `director.register`，传各自的 `agent`。名称以小写英文字母开头，可含小写字母、数字、点、短横线和下划线，最长 48 个字符。服务返回本机凭据 `{agent,secret}`。也可以先用 `secrets.token_hex(16)` 生成随机值作为 `secret`，同名重复登记只能使用相同凭据。不要把凭据写进目标、共享记录、截图或版本库。

以下 Python 片段假定 `call` 是 [workflow.connect](../../tools/forge_examples/workflow.py) 提供的本机调用函数。`lead` 是协调者自己的凭据，评审者已经独立登记为 `critic`。评审者不能同时担任此目标的协调者或编辑者。

```python
base = call("project.index")["revision"]
baseline = call("test.accept", {"base": base})["baseline"]
goal = call("director.create", {
    **lead, "base": base, "baseline": baseline, "reviewer": "critic",
    "goal": "更新电弧教学文案，保持战斗规则不变",
    "decisions": ["保留现有命令、热键和布局"],
    "criteria": ["标题与入口明确说明用途", "首行提示包含选车步骤"],
    "requirements": [
        {"title": "更新教学入口", "changes": [
            {"op": "set", "target": "lab.arc/@layout/title", "path": "/text", "value": "电弧训练场"},
            {"op": "set", "target": "lab.arc/@layout/guide", "path": "/text", "value": "教学"}
        ]},
        {"title": "统一首行提示", "after": ["t1"], "target": "lab.arc/@layout/step1",
         "field": {"path": "/text", "value": "选择天启坦克，点击连锁电弧，再选择靶车。"}}
    ],
    "retries": 1
})
```

| 需求写法 | 生成方式 |
| --- | --- |
| `title + changes` | 按实际编辑对象分组。同一对象的多个字段归入一个任务。对已知结构化引用，先安排被引用对象，再安排使用方。地图和素材编辑可从 `name` 自动得到目标。 |
| `title + edits` | 把一组 [Forge 编辑](forge-catalog.md) 保持为单个任务。新增插件、地图和引用它们的新用例若互相依赖，应采用这一写法。 |
| `title + target + field` | 为已知目标生成一条 `set`。字段含 `path`、`value` 和可选的 `expected`。 |
| `title + target` | 给编辑者指定已存在的内容对象，具体补丁留到 `submit` 提交，不能越过该对象。 |

`requirements` 展开后共有 1 到 6 个任务，编号为 `t1` 到 `t6`。可用 `after` 追加前置任务，只能引用更早的编号。任务的 `after` 含全部依赖，`inferred` 列出工坊推导的额外依赖，`impact` 摘录受影响对象、场景和玩家验收。动态 Lua 引用可能无法静态发现，因此静态结果不会缩减必跑套件。创建目标时返回的 `testPlan` 逐项说明需要什么测试、触发原因和缺失的覆盖。

素材配方使用 `asset.build` 返回的整条 `assetBuild` 编辑，包含目标列表和来源指纹。只有 `edits` 非空时才需要提交。地图使用 `map` 编辑。用 `changes` 组装两者时，工坊可把地图与素材分给不同协作者。合并、排队、评审和写入前会复核素材来源。新增场景、玩家验收、质量策略和素材配方的完整规格在本目标内锁定。如需修订这些条件，先创建新目标并重新验证。

依赖表示交接顺序。每份任务补丁都要能基于同一份原始 `base` 独立通过 `project.plan`。需要同一次编辑才成立的改动，请放进同一组 `edits`。合并总量上限为 160 个操作和 14 MiB 的编辑 JSON。

## 并行认领和交接

先读取 `director.context {id}`。协调操作用目标的 `version`，编辑操作用各自任务的 `serial`。首个版本和首个序号都为 1。同一任务的两位竞争者最多一位成功，其他任务的认领不会使自己的序号过时。收到冲突时重新读上下文，再决定是否继续。

```python
board = call("director.context", {"id": goal["id"]})
task = next(t for t in board["tasks"] if t["state"] == "ready")
work = {**editor, "id": board["id"], "task": task["id"]}
claimed = call("director.claim", {**work, "serial": task["serial"], "seconds": 900})
serial = next(t["serial"] for t in claimed["tasks"] if t["id"] == task["id"])
lease = claimed["lease"]
draft = call("director.plan", {"id": board["id"], "task": task["id"]})
edits = draft["edits"]
candidate = call("project.plan", {"base": board["base"], "edits": edits})["candidate"]
submitted = call("director.submit", {
    **work, "serial": serial, "lease": lease, "base": board["base"],
    "candidate": candidate, "edits": edits
})
```

`editor` 只表示当前编辑者自己的凭据。上例选择有模板的任务。仅给出 `target` 时，编辑者应自己构造 `edits`。有模板时允许修正取值，需保留操作、对象、顺序、字段路径和原有前置条件。若继续用已存草稿，`submit` 可省略 `edits`。

- `director.renew` 使用当前 `serial`、凭据和 `lease` 续约。租期 1 到 3600 秒，默认 900 秒。每次成功续约后都要读取新序号。过期者不能继续提交，下一位协作者可以用最新序号重新认领。
- `director.release` 还需填写 `next`。可加 `to` 指定已登记的接手人，并用 `seconds` 设置临时保留时长。超时后其他编辑者也可以认领。
- 要一起移交草稿，用 `release` 传入完整的 `base, edits, candidate`。可附上 [session.save](forge-jobs.md) 返回的 `checkpoint`。工坊核对断点摘要、原始版本、整份编辑和候选版本。接手者从任务读取 `draftCandidate` 和 `checkpoint`，用 `session.resume` 恢复并校验回放。移交草稿不会解除下游阻塞。
- `director.session {id,task?,candidate}` 在当前服务打开已移交的草稿、已提交任务或合并结果。可用 `playerOnly:true` 限制为玩家视角。会话不会改写工程。
- `director.note {id,version,agent,secret,decision}` 由协调者在合并前追加决定。最多 64 条决定、16 条不同的验收标准，每条上限 512 个可打印字符。

## 合并、验证和评审

下面带权限的调用都要加 `id, version, agent, secret`。每次采用最新返回值。轮询只传 `id, job`。

| 调用 | 额外参数与结果 |
| --- | --- |
| `director.combine` | 所有任务提交后，重新构造每个候选。多个候选调用 `project.combine`，检查两两正反顺序和整组逆序。冲突保存在 `diagnostic`，下标从 0 开始。 |
| `director.test` | 传合并后的 `candidate`。工坊从候选内容生成固定的后台任务，返回 `job`。 |
| `director.poll` | 默认由工作进程接续验证。重连后先读最新状态与 `job`，需要时再轮询。已结算的同一任务不会重复执行。 |
| `director.review` | 指定评审者传 `candidate, job, evidence, checks, reason`。`checks` 按 `criteria` 顺序逐项给布尔值。任何一项为假都会退回，缺项或值类型错误直接拒绝。 |
| `director.reopen` | 协调者指定 `task, reason`。撤销该任务及其所有下游任务的租约和提交状态，保留草稿供修订。合并结果、测试证据和旧评审立即失效。 |
| `director.apply` | 协调者传 `candidate, evidence`。复查通过后事务写入，返回当前工程版本和本次 `undo`。 |
| `director.rollback` | 协调者传 `candidate, undo`。仅当当前工程严格等于本次写入的完整结果时才允许撤销。 |

机器验收会运行候选已有的全部 `test.suite` 和 `acceptance.suite`，两类中至少要有一类。用户写的验收标准留给独立评审者逐项核对。评审者应查看 `director.plan {id}` 的完整编辑、`receipt.steps` 和对应 `job.result {id:job,step}`，必要时打开隔离会话确认实际表现。单个成功用例、静态检查、空套件和其他任务的回执都不能替代本次验收。

`director.create` 的 `qualityBaseline` 用于指定一份先前通过的 `quality.run` 回执编号。传入后，工坊会安排成品验收，把编号固定在任务、重试和复核证据中。若 `Quality.json` 已指定 `baseline`，两处必须一致。需要做相对性能、画面或逻辑对照时必须在其中一处给出基准。在 `director.context` 和 `testPlan` 里可以核对所用编号。它与下文的 `test.accept` 模拟基线可以同时使用。

需要保持完整模拟一致时，在创建目标时传入由当前工程 `test.accept` 封存的 `baseline`。工坊检查逻辑场景、玩家验收集合、地图摘要、状态哈希、事件轨迹和观测值。添加新用例会改变验收集合，必须建立新目标，不能沿用这个基线。若计划有意改变模拟，创建目标时可不指定该可选项，已有套件仍全部执行。

工程已有 `Quality.json` 或目标包含 `quality` 编辑时，工坊强制追加 `pack.build` 和 `quality.run`，拒绝 `quality:false`。其他工程也可传 `quality:true` 主动启用。质量检查使用紧邻的构建结果，评审和写入前会重新核对报告、构建包及其当前数据。请区分报告中的 `grade`、`complete` 和跳过项，基础检查通过不代表完整通关。

使用图形验收或质量检查时需要配套 `--game`，且模拟与图形客户端要指向同一游戏数据目录。普通模式记录工坊和所需游戏程序的内容摘要及安装路径标识，不对整个游戏安装目录逐文件计算摘要。验证回执时会重新核对地图摘要，按原始场景动作与断言复算观测是否通过，并检查玩家验收需要的分辨率与输入步数。

## 故障和接手

成品验收失败时，`diagnostic.receipt` 是该次 `quality.report` 的索引。`diagnostic.check` 和 `case` 说明卡在哪个工序，`failure.code` 表示首个可定位的问题，`failure.pointer` 直接指向原始回执中的证据。先读该检查及相邻证据再重开任务。没有生成回执的启动错误请查 `job.result`。

`director.context` 返回 `next`、目标、决策、验收标准、任务和依赖、当前基线、候选版本、证据、评审、诊断以及最近 12 条事件。时间戳采用 Unix 毫秒。把 `brief` 复制给下一次对话即可交接。这份纯文本最多 2400 个字符，保留工程与目标编号、当前版本、分工、下一步、任务、验收节选和最近两条决定。接手者应重新调用 `director.context` 核对完整标准和租约。上下文不包含凭据、租约明文和编辑正文。

- `failed` 时查看 `diagnostic.step`、场景名、首个失败帧或图形测试的尺寸和试验编号。可复现的模拟断言失败可用 `director.diagnose {id,candidate,attempts?}` 在隔离候选中缩减，默认 12 次，最多 64 次。
- `decisions` 保存设计决定，`issues` 从最近 64 条操作中提取最多 6 个交接、失败或退回记录。已处理的问题仍可用原来的任务编号查看，当前阻塞情况以 `state` 和 `diagnostic` 为准。
- `retries` 默认 0，最多 2。默认 `autonomous:true`，已授权的验证随后台任务完成而推进，只有临时执行故障可重试。内容错误、缺少依赖、冲突或证据不充分时保留现场。若要在演示中手动轮询并重试原方案，可在创建时用 `autonomous:false`。两者都不会自动改变候选或验收条件。内容故障按[隔离修复](forge-repair.md)单独授权。
- 断线后重新读取上下文。已有的隔离任务可以继续执行，`testing` 时可查询当前 `job`。若进程中断可通过 `director.poll` 按原记录接续。未保存的模拟会话随进程关闭。丢失租约时，可等待到期，或由协调者说明原因后重开任务。
- 重新连接时应使用相同的工坊、数据目录和需要的游戏程序。若升级后无法接收旧作业结果，可用 `job.status` 确认它已结束，再由协调者用 `director.reopen` 废弃这份未接收的结果，重新提交、合并和验证。即便候选内容相同，也要产生新证据。执行中的作业需等它结束，或先通过 `job.cancel` 取消并等到取消完成。
- `stale:true` 表示工作版本与当前工程不匹配或读取失败。先检查 `projectError` 和 `project.index`。若其他编辑已经落盘，应按新的工程版本建立目标并重新验证。工坊不会自动覆盖外部编辑。
- 写入开始前，工坊先持久保存精确的撤销日志编号。若中断后停在 `applying` 或 `reverting`，协调者可调用 `director.recover {id,version,agent,secret}`。若工程已经完整写入或撤销，系统只修正协作记录。替换多个已有文件时若中断，只有每个文件仍与写入前或写入后完全一致、备份完好、复原后能得到原工程摘要，才会把已写入的部分退回原版本。任何其他修改、清单无法读取或涉及新建文件的部分写入都会保留现场，需检查 `project.history` 和对应日志。
- 协作元数据、凭据摘要、草稿、回放与测试证据只保存在项目的 `StudioOutput` 下，不随模组导出。它们可能包含未发布的源码和本机路径，勿公开共享。协作身份用于本地分工和防止误操作。拥有工程和输出目录写权限的系统用户仍受信任，其他已授权的 `project.*` 编辑接口保持原有能力。
