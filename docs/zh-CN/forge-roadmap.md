# 工坊的整款游戏开发计划

从一个验收标准开始。玩家说「至少两辆车到达」，开发 AI 把这条要求登记为 `R-WIN`，写出成功、失败、边界条件和允许改动的对象。工坊将它交给[协作目标](forge-director.md)，追踪候选、独立复核、写入事务和实际测试结果。下次重开工坊，先看 `roadmap.next`，不用从聊天记录推断项目进展。

[《断桥撤离》示例计划](../../examples/forge/ProjectPlan/roadmap.json)包含两个里程碑、三个协作组、十三项任务。[端到端示例](../../tools/forge_examples/roadmap.py)在私有副本中创建上一版草案，恢复已审定的地图、胜负条件、教学、操作提示和战役目标，再验证「两辆改三辆」会影响什么。

## 第一次创建

1. 对同一个工程运行 `director.register`，分别登记协调者、编辑者和复核者。外部 AI 保管各自的 `secret`，切勿把密钥写进需求、版本库或交接描述。
2. 用 `project.index` 读取 `revision` 和实际对象编号。需要确定字段时查[内容索引](forge-catalog.md)。
3. 把用户目标拆成下面的结构。`roadmap.create` 接收该对象和 `agent`、`secret`、`reviewer`、`base` 四个字段。`base` 填当前工程版本。

```json
{
  "title": "断桥撤离",
  "goal": "把三辆补给车中的至少两辆送到东岸。",
  "milestones": [{"id": "play", "title": "可玩关卡"}],
  "groups": [{"id": "convoy", "title": "护送目标", "milestone": "play"}],
  "requirements": [
    {
      "id": "R-WIN",
      "group": "convoy",
      "title": "胜负判定",
      "target": "pass.convoy/mission",
      "success": "至少两辆补给车到达",
      "failure": "只有一辆到达时不能胜利",
      "boundary": "同一辆车只计一次",
      "watch": ["pass.convoy/@simulation"],
      "scenario": "bridge.json",
      "acceptance": "dispatch.json"
    }
  ]
}
```

每个编号以英文字母开头，最长 48 个 ASCII 字符，允许字母、数字、点、横线和下划线。每组含 1 至 6 项任务。一个项目计划最多包含 48 个里程碑、48 个组、288 项要求。每个里程碑至少一个组。工坊会验证重复编号、未知引用、组内循环和跨里程碑循环。

| 字段 | 用法 |
| --- | --- |
| `milestones[].after` | 前置里程碑编号。前面的所有组交付后，本里程碑才可启动。 |
| `groups[].after` | 前置组编号。允许一个里程碑内的多组并行规划。同一个计划一次只打开一个写入批次。 |
| `requirements[].after` | 前置要求编号。跨组时会附加组间依赖，组内转换为 `t1`、`t2` 等任务编号。上游要求变动还会触发下游重新复核。 |
| `target` | 一项任务只允许操作一个规范对象，如 `pass.convoy/@layout/objective`、`flow.json/pass` 或 `Maps/pass.map`。 |
| `watch` | 最多 16 个额外输入，适合声明动态 Lua 引用和跨文件约束。工坊还会追踪索引能解析的上游依赖。 |
| `scenario`、`acceptance` | 分别填写 `Scenarios`、`Acceptance` 目录内的文件名，保留 `.json`。至少绑定一个有效用例，两个都填则两个都必须通过。 |
| `quality` | 可选。`true` 要求完整的通关质量回执。已有 `Quality.json` 始终经过构建和质量检查。 |

组和里程碑的依赖规定先后顺序。需要将结果失效传递到其他任务时，用要求自身的 `after` 或 `watch`。索引能追踪结构化引用，无法穷举运行时拼接的 Lua 名称。完整测试仍然保留。

## 从计划走到已验证版本

`roadmap.status` 与 `roadmap.next` 都接收 `{"id":"计划编号"}`。前者提供各组、每项要求及证据，后者返回精简交接。`roadmap.list` 用于查找现有计划。只读查询不需要凭据。修改操作除创建外共用 `id`、`version`、`base`、`agent`、`secret`。`version` 取计划版本，`base` 取当前工程的 `revision`，两者独立变化。

| 调用 | 额外参数 | 行为 |
| --- | --- | --- |
| `roadmap.describe` | 无 | 读取机器可用的格式示例与上限。 |
| `roadmap.start` | `group` 和可选的 `templates`、`defer`、`baseline`、`qualityBaseline`、`retries` | 只为该组需要处理的要求创建一个新协作目标。 |
| `director.context` | `id` 填 `next.goal` | 读目标本身的版本、任务序号、负责人、候选和验证进度。 |
| `director.claim`、`director.submit` | 沿用协作接口 | 编辑者提交独立有效的候选，每次核对任务序号和租约。 |
| `director.combine`、`director.test`、`director.poll` | 沿用协作接口 | 双向检查成对编辑的合并次序，运行真实逻辑场景、玩家验收和工程要求的质量检查。 |
| `director.review`、`director.apply` | 沿用协作接口 | 复核者核对每条标准和证据，协调者写入已批准的候选。 |
| `roadmap.record` | `goal`、`evidence` | 核对已写入版本、任务绑定、事务、复核、作业步骤、运行时和质量回执。登记结果，不再次写工程。 |
| `roadmap.abandon` | `goal`、`reason` 和可选的 `withdraw`、`goalVersion` | 解除已失效或已回滚的目标关联，或由协调者明确撤回尚未写入的目标。 |
| `roadmap.reaffirm` | `requirement`、`goal`、`job`、`evidence`、`reason` | 仅原复核者可用。上游输入变化但实现与用例都未改动时，逐项确认新的完整测试证据。 |

`templates` 按要求编号指定当前批次的编辑。模板只传 `field` 或 `edits`。例如上一版门槛为一辆，可以用以下参数。已存在的测试不能通过普通编辑覆盖。新增用例须提供完整的 `scenario` 或 `acceptance` 创建操作。

```json
{
  "group": "convoy",
  "templates": {
    "R-WIN": {"field": {"path": "/required", "expected": 1, "value": 2}}
  }
}
```

`next.version` 属于项目计划。`next.goalVersion` 属于协作目标。`next.tasks` 给出已启动批次的要求编号到短任务编号的映射。编辑过程中使用最新的 `director.context`，不要混用这两种版本。

### 启动时中断

重开后先查 `roadmap.next`。工坊先暂存目标，再把目标编号和启动请求的摘要随计划一起保存，最后发布目标。只有发布后的目标才会出现在 `director.list` 中，编辑者才能领取。

| 读到的进度 | 如何接续 |
| --- | --- |
| 计划版本未变，仍提示普通的 `roadmap.start` | 计划尚未保存这次启动。按当前计划重新启动即可。 |
| `next.phase` 为 `starting`，提示 `roadmap.start` | 目标编号已经确定。由原协调者重送同一请求，使用原计划版本或最新的 `next.version` 均可。组、模板、暂缓项、基线、重试选项和工程版本都要保持原样。续发沿用原目标和计划版本，启动记录只写一次。 |
| `next.phase` 为 `starting`，提示 `roadmap.abandon` | 工程已经变化或暂存目标校验失败。由协调者按下方说明撤回，再核对当前工程。 |
| 已显示协作目标的任务或事务进度 | 目标已经发布。按 `next.goal` 和 `next.method` 继续，旧版启动请求会被拒绝。 |

若原参数丢失或确实要更改计划，协调者可在 `starting` 阶段调用 `roadmap.abandon`，传入最新公共写入字段、`next.goal` 对应的 `goal`、`reason`、`withdraw: true` 和 `goalVersion: 0`。版本 0 仅表示尚未发布。若另一进程已完成发布，请刷新后按实际目标版本处理。

## 接手和证据

| 状态 | 含义 |
| --- | --- |
| `ready` | 已排入可启动的批次。 |
| `blocked` | 等待前面的工作。 |
| `active` | 已有关联的协作目标。按 `next.method` 接续。 |
| `passed` | 独立复核与实施证据有效，当前工程的指定用例已通过。 |
| `retained` | 已实施的对象和相关输入未变，缺少当前版本或当前运行环境的完整复测。 |
| `stale` | 条件、对象、依赖或原始证据已变化。先看 `reason`。 |
| `uncovered` | 尚未绑定用例、缺少文件或缺乏要求的完整通关证据。 |

- 在 `director.apply` 后中断，下次读到 `roadmap.record` 就核对回执并登记。登记期间工坊会锁定同一个目标，避免与回滚同时改动状态。若工程版本已错开或目标已回滚，可用 `roadmap.abandon` 提供 `goal` 和 `reason` 解除关联。原始目标和事务继续保留。
- `roadmap.record` 会重新核对原始回执和验证环境。若更新了 Studio、更换了数据目录或更换了图形验收使用的游戏程序，请先恢复验证时的环境。证据无法找回时，不要重放编辑。协调者可核对原目标的候选和撤销编号，确认允许撤销后再执行 `director.rollback` 并解除关联。
- 写入或回滚尚未结束时，按 `roadmap.next` 的提示，将 `next.goal` 和 `next.goalVersion` 分别作为 `id` 和 `version` 交给 `director.recover`。若工坊可打开项目，但无法读完整工程或索引，交接仍会指出中断的目标，`revision` 和 `summary` 暂为 `null`。混合状态下只有原有文件的内容和备份均可核对时，才会恢复原版本。遇到第三方改动、清单不可读或涉及新建文件的部分写入时，请保留现场并按[协作目标说明](forge-director.md)检查事务日志。若项目无法打开，日志位于项目输出目录下的 `history`。
- 其他人编辑项目后，工坊按对象和关联输入确定失效项。已验证的相邻控件可继续沿用实施记录。只有整体版本变化时，用 `roadmap.retest` 提交隔离复测，按 `job.status` 查询，结束后用 `roadmap.collect` 加上 `job` 归档。失败和中断不会产生通过证据。原有任务没有被重新提交，也不会在玩家档案中结算奖励。
- `requirements[].evidence.job` 指向原始实施时的验证任务。`verifiedBy` 指向当前工程的验证任务。用 `job.result` 查实际观测，用 `quality.report` 查构建质量。回执中的用例名称能证明该用例执行过，具体是否覆盖自然语言里的每个条件仍由复核者核实。
- 数据位于工坊输出目录下各项目的 `roadmaps`、`director`、`jobs`、`history` 等子目录。要让另一进程接手，保持同一项目和同一工坊输出目录。计划文件使用校验和、项目写锁、版本比较与原子替换。它适用于互信的本地协作者。拥有系统写权限的人仍能改动本地文件。不要单独清理正在使用的验证目录。

## 临时改动计划

本轮任务已经启动，但需求需要调整时，先让编辑者释放租约和定向交接，等当前验证结束。协调者重新读取 `roadmap.next`，以最新的 `id`、`version`、`base` 和自己的身份调用 `roadmap.abandon`，另外传入 `goal`、`goalVersion`、`reason` 和 `withdraw: true`。已写入、已回滚或事务中的目标都不能这样撤回。

撤回后可以继续用 `director.context` 和 `director.plan` 查原候选、历史与证据。旧目标状态变成 `withdrawn`，不能领取、重新测试、写入或重新打开。协调者随后可修改要求或重新启动该组，新目标使用新编号。若与测试启动同时提交，只有先获得目标锁且通过版本校验的操作会生效。遇到冲突时先刷新状态。

若目标已记录撤回，而计划尚未解除关联时工坊中断，重开后 `next.method` 仍会指向 `roadmap.abandon`。继续该操作会沿用原撤回记录并完成解绑，不会重复写入目标历史。

## 只变了依赖，控件无需重写

假设要求 `R-TEACH` 使用 `global.required` 动态显示最低抵达辆数。现在要改动的只有 `R-WIN` 的数值。若 `roadmap.next` 在 `unchanged` 中列出 `R-TEACH`，可以在 `roadmap.start` 中将 `defer` 设为 `["R-TEACH"]`，本次只对 `R-WIN` 提交真实编辑。被暂缓的要求不会通过，也不会给其他依赖它的任务放行。不得暂缓首轮未实施的任务，或暂缓本批次其他任务必需的前置要求。

新候选通过验收并登记后，再次读取 `roadmap.next`。如果工程是从外部修改的，或上次验证早于设计变更，先按提示执行 `roadmap.retest` 和 `roadmap.collect`。仅当原实现、同一任务的全部验收条件和所用测试文件没有改变，并且能追溯原始独立复核时，才可执行 `roadmap.reaffirm`。复核者按 `next.goal` 查原任务，用 `next.job` 和 `next.evidence` 核对本轮实测，写明无需再次编辑的理由。协调者不能代替复核者确认。目标自身有改动、测试被替换、缺少原始实施证据或前置条件未满足时，继续走协作流程。

## 试改为三辆

先用 `roadmap.impact` 提供计划 `id`、当前 `base` 和下面的 `changes` 或 `edits`。两种输入可以合用。工坊会同时检查新要求、对象引用和候选差异，返回 `affected`、`tests` 及候选编号。预览不会保存方案或修改工程。

```json
{
  "changes": [
    {"id": "R-WIN", "success": "三辆补给车全部抵达东岸", "failure": "只有两辆抵达也不能胜利"}
  ],
  "edits": [
    {"op": "set", "target": "pass.convoy/mission", "path": "/required", "expected": 2, "value": 3}
  ]
}
```

确认设计后，`roadmap.revise` 传 `changes`、`reason` 和公共写入字段。现有编号保持在原组内，新要求可以加入尚有空位的组。示例里的 `R-WIN`、`R-TEACH`、`R-PROGRESS`、`R-TEST` 分别要求重新核对胜负、教学、进度和独立断言。要改变正式内容，需另走协作审核与验证。示例用 `project.probe` 隔离运行三辆候选，检查旧的两辆断言是否真的失败，并在正式内容中保留两辆条件。

还会另建两局无头对照，复用 `manifest.json` 的参战单位和伤害类型，按 `dispatch.json` 的帧数发送同一组抢修、探照灯和维修指令。让前两辆车先抵达，第 500 帧损失后车，核对其伤前、伤后状态。两轮仅撤离门槛不同，要求车辆编号、抵达和损失时刻完全相同，关卡脚本分别判胜和判负。`reports/quota-settlements.json` 保留命令、事件摘要、伤亡观测和两轮结果。

## 运行端到端示例

```powershell
python -m tools.forge_examples.roadmap --studio <OreoStudio.exe> --game <Oreo.exe> --data <游戏数据目录> --work <全新输出目录>
```

请替换尖括号中的参数。脚本会创建私有静音副本，拒绝要求联网的质量配置。它会在首组更新地图后用真实按键与点击完成一次战役，保留首次通关票据和奖励点数。每组落盘后关闭所有工坊进程，换新进程接手，核对票据和点数没有变化。脚本还会在独立输出目录检验损坏回执、补充用例后的只读复测、布局依赖变化后的原实现复核、修改门槛的失败观测和一条未配验收的要求。`reports/result.json` 汇总结果。多个本地身份由集成脚本驱动，盲测玩家的独立体验记录需另外查看。
