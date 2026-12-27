# 首次试玩与回放

首次试玩要回答玩家能看懂什么、会尝试什么，以及在哪一步停下。已知路线仍由[输入验收](forge-acceptance.md)和[成品质量计划](forge-quality.md)执行。每局从成品包启动，盲测策略与验收脚本分别运行。测试不会改变伤害、经济、难度或工程内容。

## 快速复现

```powershell
python -B -m tools.forge_examples.blind --studio D:\Oreo\OreoStudio.exe --game D:\Oreo\Oreo.exe --data D:\GameData --work D:\QA\Blind
```

请从仓库根目录执行，指定同次构建的两个程序、完整外部游戏数据和一个新目录。[脚本](../../tools/forge_examples/blind.py)在四个静音副本运行标准关、去掉绕行指引、遮住风险提示、封死目的地。缺字版只移除选路前的绕行说明，保留抢修倒计时、全程耗时、敌哨警告和其他按键说明。遮挡版让面板跟随风险提示显隐，复盘时会检查它有没有误挡同一位置后续出现的敌哨距离和交接目标。封路版只在交接区外围新增 50 个占地物。生成后逐段核对，保留原有地形、树木、路灯、车队和事件。每个副本分别跑新手、谨慎探索、抢时间，再运行修桥和绕行两条对照路线。默认还会回放第一个策略。可指定 `--variant covered`、`--policy cautious`，或在只需快速检查时用 `--no-replay`。

工坊「研发验证」里可查看盲测记录并对指定地图发起试玩或复盘。结果保存在项目的工坊输出目录。可以在开发工程的 `Quality.json` 内配置 `blindSurveys`，以地图名为键。值与下例相同，去掉 `id`、`map` 和 `policy`。工坊按所选地图读取采样设置。`quality.plan` 返回这些值，供外部调用方使用。最多配置 12 张地图。此项不允许预置策略、操作序列或答案，不会进入成品或自动改变成品验收等级。对照组和外部参加者通过下列服务接口单独运行。

## 创建一局

`blind.describe` 返回调用约束。用 `pack.build` 生成成品，将其 `id` 填入下例。`blind.run` 可选择 `novice`、`cautious` 和 `rush`。这些是按可见文字、按钮与操作历史作决定的可重复策略。它们适用于中英文语义明确的按钮界面，不代表真实玩家或通用语言模型。

```json
{
  "id": "<pack.build.id>",
  "map": "project/pass.map",
  "seed": 906,
  "size": [1280, 720],
  "frames": 1860,
  "start": 12,
  "interval": 50,
  "policy": "cautious",
  "markers": ["补给已交接", "大桥已修复", "绕行中"],
  "focus": ["TRUCKB"],
  "destination": [80, 65, 88, 67]
}
```

- `frames` 范围 16 至 3600，`interval` 为 5 至 600 帧，每局最多 64 个决策时刻。`seed` 必须是 1 到 2147483647。反复重绘不会改变已提交的模拟帧。
- `markers`、`focus`、`destination` 用于结束后的评估。策略看不到这些字段、隐藏的实体列表、敌人坐标、脚本、调试操作、命令参数或标准路线。交互依据是屏幕内可读且未被覆盖的文字、按钮序号、能否点击和当时帧号。世界坐标标记、无文字图标、任意点地移动和音频识别不在本接口内。依赖语音的规则应另提供能在画面看到的字幕。
- 实际操作经过游戏的鼠标移动、按下、松开和普通命令队列。点击点必须仍是该按钮最上层的有效命中点。以 `limited` 标明截断的画面。没有读到提示时要核对截断、裁切与遮挡。

## 请独立的 AI 试玩

使用[主持脚本](../../tools/forge_examples/host.py)可以一次准备全新的静音副本、构建、临时访客和赛后回放。`--work` 与 `--visitor` 选两个独立的新目录。只向首次玩家提供后一个目录。默认运行《断桥撤离》。主持人也可以指定 `--project` 和 `--map`，或针对《断桥撤离》做 `--variant missing`、`covered`、`blocked` 的单因素测试。访客界面不说明做了哪项变化。

```powershell
python -B -m tools.forge_examples.host --studio D:\Oreo\OreoStudio.exe --game D:\Oreo\Oreo.exe --data D:\GameData --work D:\QA\Run01 --visitor D:\QA\Seat01
```

输出 `Guest ready` 后，访客在单独的 Seat01 目录执行 `python guest.py session.json`。操作后，访客脚本会自动经过最多四次无按钮的画面，并把可见文字附在 `observed` 中。加 `--step-empty` 可以逐次停留。会话结束后主持人目录内的 `visitor.json`、`analysis.json`、`replay.json` 保留本次观察和复盘，访客临时令牌会被收回。单独一局的失败不能证明没有路线。需要对照路线时再使用同一工程的 `blind.control`。

手动接入时，由主持人启动只监听本机的常驻工坊，保管控制令牌。请新开没有读过关卡资料的会话，仅交给它隔离的访客接口和一条中性的游玩任务。访问者不需要源文件、攻略、项目路径或验收标准。

1. 主持人以同一参数调用 `blind.open`，去掉 `policy`。为访客新建只含 `port` 和返回的临时 `token` 的 `session.json`。与[访客工具](../../tools/forge_examples/guest.py)一起置于单独的可访问目录。令牌约束本地 RPC 权限，无法限制同一操作系统账号读取磁盘，严格隔离需由调用方限制外部工具。
2. 访客可调用 `blind.observe`，或运行 `python guest.py session.json`。等待 `state=decision`，从 `buttons` 选择可用序号，以 `blind.act` 传回 `turn`、`choice` 和可选的 `wait`。例子 `python guest.py session.json --turn 3 --choice 2 --wait 2` 表示当前选第二项，间隔两次观察再决定。省略 `choice` 就等待，`wait` 范围 1 至 64。过期回合、越界序号、不可用按钮、额外命令、管理接口都被拒绝。超时或丢失应答时只重新读取当前画面。
3. 玩家决策有时间上限。收到 `state=ended` 后，主持人调用 `blind.finish` 保存记录并结束访客权限。移除临时连接文件。若其他会话要独立测试，须另开一局，不能共享先前的判断。

## 判读结果

`blind.list` 列出记录。用 `blind.report` 加 `id, trace:true` 查看逐次观测、选择、实际提交、己方对象和遮挡原因。完整记录只供主持人事后诊断。`blind.replay` 重新启动同一包，复用实际选择，比较画面和观测摘要、时长与结果。摘要不包含人的思考时间。复盘通过不意味着 GPU 每一个像素相同。

| 指标 | 含义与边界 |
| --- | --- |
| `firstCommand` | 首次真正提交指令的帧。提交与规则执行分别核查。 |
| `firstObjective` | 第一个指定标记首次可见的帧。与首个任意标记 `firstMarker` 和最终胜利 `wonAt` 分开。未出现时为空。请用实际完成后才显示的文案。 |
| `observedThrough`、`limited` | 逐帧字幕时钟观测到的位置及容量限制。后续对照可用实体和实际交付记录核验。 |
| `unsubmitted`、`repeatedUnsubmitted` | 操作却未提交指令，以及同一点连续重复未提交的次数。有些按钮只切换界面。 |
| `longestStationarySample` | 在连续采样中同一车辆停在同格的最长区间。指定 `focus` 时含从未移动的目标，不指定时只跟踪曾经移动过的单位。排除送达矩形内的停留。主动停车也会被记录。 |
| `coveredSamples`、`hiddenWidgets` | 决策时刻因裁切或遮盖不可读的控件样本与名称。`hints` 另外区分文字缺失、被遮挡、可见与未观测。 |

主持人可用 `blind.control` 提供同包的普通按键或鼠标输入作为对照。`blind.assess` 传 `ids`、可选的 `hints`（`widget` 与 `contains`）和 `route`（`from`、`to`，可加 `destination`）。对照必须使用相同的包、地图、插件、分辨率、种子和时长。`reference` 不计入玩家人数。

`destination` 用 `[左, 上, 右, 下]` 表示含边界的目标区域。各局和 `route` 可以省略该字段，填写时必须一致。评估会从所有记录中取得已声明的区域，`to` 必须在区域内。`wheelSteps` 只计算到 `to` 的步数，封路检查则覆盖整个区域。只要能进入其中任意一格，即使 `to` 被围住，也不会判定封路。仅当所有记录和 `route` 都未声明区域时，才只检查 `to` 一格。

区分路线时另传 `alternatives`。每项由 `name`、`command`、`arg`、`widget` 和 `text` 组成。`command + arg` 指当局实际发出的选路指令，`widget + text` 指此后在画面中验明的独特路线标志。每条对照需在指令后用 `check` 验证可读的非交互标志，例如「大桥已修复    驶向东岸」。多切一次灯不会变成另一条路线。未声明分支、指令冲突、缺少标志或标志被遮挡均不计作已证实的路线。`controlWins` 和 `controlLosses` 统计对照局数，`wonRoutes` 和 `lostRoutes` 按验明的路线去重。只有声明的全部路线都已验证失败，才可能根据静态占地认为道路中断。

若对照可通关而访客没有完成，报告 `route_exists_not_completed`，不能由此认定玩家没有理解规则。只有受支持的固定建筑占地在乐观通行图上仍封闭目标，且至少两种不同的对照路线都失败时，才报告 `blocked_under_static_footprints`。该结论有静态占地假设，不能外推到拆墙、传送或动态地形。证据不足与证据冲突单独返回。最后仍需要人类根据实际画面和目标判断是否调整玩法。
