# 工坊成品验收

一次验收回答三个问题。指定成品能不能在干净目录里运行，行为和画面有没有退步，复核时拿到的是否仍是同一份成品。工坊只在本机执行。导出验收包不会上传文件，验收记录也不代替代码评审或外部测试。

## 先试一个完整工程

在工坊打开 [Nightwatch](../../examples/gameplay/Nightwatch)，保存编辑器里的修改，进入「制作与验收 → 交付验收」。启动任务后，在「后台任务」查看执行进度。完成后回到验收页打开报告，选择具体检查项。失效的结论需要重跑。没有配方和联机要求的单机关卡会把这两项列为跳过。

使用同版引擎及工坊，以下脚本从仓库根目录或完整工具包启动。`--artifacts` 要指定一个新目录。示例使用自己的工程副本、静音配置和本机游戏数据，不写入日常项目。试验日志包括本机路径，请勿把结果目录整体公开。

```powershell
$argsLocal = @('--studio', 'D:\Oreo\OreoStudio.exe', '--game', 'D:\Oreo\Oreo.exe', '--data', 'D:\RA2')
python -B -m tools.forge_examples.nightwatch @argsLocal --artifacts D:\Results\Guard01
python -B -m tools.forge_examples.quality @argsLocal --artifacts D:\Results\Proof01 --negative --relative --keep-lab
python -B -m tools.forge_examples.load @argsLocal --artifacts D:\Results\Fleet01 --repeats 3 --against-self
python -B -m tools.forge_examples.convoy @argsLocal --artifacts D:\Results\Convoy01 --repeats 3 --keep-lab
```

- [守夜电站](../../tools/forge_examples/nightwatch.py) 从配方重建原图、对照树木和通路、按键与点击、亮度和对局结果。接着把封装过的战役装到另一份干净环境，依次测试失败、重启、胜利和再次启动。
- [协作验收](../../tools/forge_examples/quality.py) 让脚本扮演不同参与者，导入素材、局部修改地图和 HUD，跨进程交接，验证实际成品、故障归因和撤销。`--negative` 额外制造三个确定性错误。`--keep-lab` 保留可供复核的隔离环境。
- [调度压力](../../tools/forge_examples/load.py) 对 512 和 2048 辆原地运行行为树的卡车重复采样，覆盖 AI 调度和渲染。`--against-self` 对同一个包再测一轮，要求两轮各至少三次。Windows 上可加 `--check-vram` 把显存采样纳入必过条件。
- [行驶压力](../../tools/forge_examples/convoy.py) 按相同数量在另一张平地上逐车发令。命令是否受理、原车是否至少前进 12 格、是否到达向前 36 格的指定格分别核对。相同起点的对照组不发令，要求全部三项断言实际观测到零并判为失败。`--logic-only` 仅执行两种逻辑场景。完整运行还要求打包后真正在指定时间内赢得一局。详见[车队测试说明](../../examples/forge/ConvoyTest/README.md)。

`minMobile` 只限制场内可移动单位数量，不能证明它们正在行驶。两种压力场景使用不同地图和脚本，不可直接相减来估算寻路成本。它们都不包含大规模交火。

协作验收使用 `--relative` 时还会在独立目录把逻辑场景指向一张 `game/` 地图，验证同名地图被覆盖时旧回执不能放行。第二个协作目标通过 `qualityBaseline` 固定第一次的回执，按相同场景和画面重新验收，复核、落盘后再撤销。

## AI 如何使用

以 [workflow.connect](../../tools/forge_examples/workflow.py) 的 `call` 为例。`quality.run` 阻塞到整批结束，返回摘要。耗时的运行适合用[后台任务](forge-jobs.md)，断开对话后用任务编号重连。

```python
plan = call("quality.plan")
base = plan["revision"]
build = call("pack.build", {"base": base})
run = call("quality.run", {"base": base, "id": build["id"]})
key = {"receipt": run["receipt"]}
report = call("quality.report", key)
for check in report["checks"]:
    print(check["kind"], check["case"], check["state"])
if report["complete"]:
    call("quality.check", key)
    artifact = call("quality.seal", {**key, "base": base})
    print(artifact["path"])
```

提交后台任务时，使用下列两个步骤。`$build` 由工作进程解析成同一任务前一步生成的成品 ID。

```python
job = call("job.submit", {"base": base, "steps": [
    {"method": "pack.build"},
    {"method": "quality.run", "params": {"id": "$build"}}
]})
```

`quality.describe` 返回限制和可用指标。`quality.list` 提供最近报告的线索。`quality.report` 可用于读取失败和历史结果，`quality.check` 重新核对活跃工程、工具与本机材料。对照两个报告使用 `quality.compare` 并传入 `before`、`after` 两个回执 ID。对于失败的检查，读取 `checks[i].failure.code`，把 `failure.pointer` 当作 JSON Pointer 在该回执的 `quality.report` 中定位原始证据。比如 `missingBody` 会指向缺失本体的区域，`budget` 会指向超限的具体一次读数，`endFrame` 会指出结算过早或过晚。后台任务摘要和协作交接会保留同一指针。

先看地图和输入是否一致、运行环境有没有变化，再检查文件、规则、表现、逻辑轨迹、画面区域和性能中位数。对比能缩小检查范围，不能从两个不同环境的相关变化直接推断唯一根因。

## 设计项目的 Quality.json

完整文件见 [SignalRun](../../examples/gameplay/SignalRun/Quality.json) 和 [Nightwatch](../../examples/gameplay/Nightwatch/Quality.json)。项目根目录的 `Quality.json` 采用版本 1。它参与编辑版本检查，修改验收规则不会单独改变发布内容或联机输入。使用 `project.plan` 与 `project.apply` 时编辑形如 `{"op":"quality","spec":...}`，替换旧文件必须带上 `quality.plan` 返回的 `policySha256` 作为 `expected`。操作后使用最新版本重新构建和验收。

| 字段 | 检查内容 |
| --- | --- |
| `shots` | 1–8 个定帧画面。每个包括唯一 `id`、`map`、可选 `seed`、`frame` 及 1–12 个 `regions`。可附玩家输入。 |
| `benchmarks` | 1–6 个负载。填写 `frames`、`warmup`、可选 `repeats`（1–5），按项目指定 `budgets`。独立运行，排除截图读回造成的开销。 |
| `journeys` | 最多 12 场游戏。实际结果必须匹配 `won`、`lost` 或 `draw`。`frames` 是最大运行帧数，请为结算和退场预留时间。可用 `minEndFrame` 与 `maxEndFrame` 限制对局报告中的结束帧，含两端。仅跑到上限不会判为通关。 |
| `navigation` | 最多 8 组 [map.playability](forge-cartography.md) 请求，地图 ID 不重复。建议启用 `verifyReplay`。 |
| `requireNetwork` | 需要双端同步时设为 `true`。`network` 可选填 `map`、`seed`、`frames`，帧数限 30–7200。 |
| `baseline` | 可选的通过记录 ID。也可在 `quality.run` 显式传入。若两处都填，必须相同。 |
| `requireSameLogic` | 设为 `true` 时要求有逻辑场景和通过记录。逐场核对场景内容、地图摘要、操作与断言观测、种子、帧数、状态和事件轨迹。两边都必须完整，事件流发生遗漏时即使最终状态相同也会失败。仅从展示缓冲淘汰、已经计入事件摘要的记录不算遗漏。 |

地图使用 `project/文件名.map`、`.mpr`、`.yrm` 或 `sample/breakwater.map`。`player` 是 `plugin`、`size` 和按帧递增的 `inputs`，操作格式同[玩家验收](forge-acceptance.md)。输入工序对源工程跑状态断言，在解包的成品上重放实际按键与点击并核对命令。成品对局不注入 Lua 观察脚本。行为断言、输入核验和最终胜负分别列出，互相不能替代。

### 画面与遮挡

`rect` 为指定图层中的 `[左,上,宽,高]`，省略表示全图。图层定义、对象 ID 和限制见[画面检查](forge-visual.md)。每个指标至少提供 `min` 或 `max` 之一，边界含等号。

```json
[
  {"layer":"bodies","metric":"occupied","owner":"GAPOWR","min":256},
  {"layer":"objects","metric":"covered","owner":"GAPOWR","max":4096},
  {"layer":"world","metric":"meanLuma","rect":[851,476,156,128],"min":52,"max":100},
  {"layer":"uiDelta","metric":"lit","rect":[16,590,456,112],"min":1024}
]
```

`occupied` 数有效深度、材质、受光面或对象像素。`covered` 对照物体遮罩和本体遮罩，数指定本体被其他前景对象覆盖的像素。本体缺失会直接失败。`owner` 可以选类型、类别或展示标识。UI 可能额外盖住物体，需同时看 `uiDelta` 或最终合成图。`contrast` 为显示亮度极差，`meanLuma` 为包含黑色像素的平均亮度，均在 0–255 之间。`lit` 数非黑像素。`meanLuma` 可用来发现夜景灯光半径过大等单看模拟属性无法发现的问题。

如有审阅过的基准，可在区域加入 `maxChangedPermille`（0–1000，单位为千分之一）与可选的 `tolerance`。工坊在匹配的基准画面上核对改变的像素数。缺少基准、证据被替换或指定图层不可用时相应检查不能通过。不要在同一门槛下直接比较不同相机位置、不同输入或不同尺寸的画面。

### 性能

| 门槛 | 单位和读数 |
| --- | --- |
| `maxTickP99Ms` | 逻辑帧耗时 P99，毫秒 |
| `maxDrawP99Ms` | 绘制路径的墙钟耗时 P99，毫秒，包含等待 |
| `maxPresentP95Ms`、`maxPresentP99Ms` | 呈现间隔的 P95 和 P99，毫秒 |
| `maxWorkingSetMiB` | 进程峰值工作集，MiB |
| `maxGpuLocalMiB`、`maxGpuNonlocalMiB` | Windows DXGI 采样的本地、非本地显存用量峰值，MiB。短峰值可能漏采，不能用来推算整机显存占用 |
| `minPictures`、`minTicks`、`minMobile` | 最少呈现次数、模拟帧数和移动对象数量下限 |

绝对预算要求每次运行都达标。平台缺少读数时，声明了该项预算就不能通过。`maxIncreasePercent` 只用于最大值指标，如 `{"maxTickP99Ms":20}`。两份记录各要有至少 3 次有效运行，种子、地图、预热、运行时长和操作脚本应一致。该项用两轮中位数比较，缺少可比基准时不会放行。要校准预算，应固定分辨率、驱动、电源模式和渲染选项，避免并发运行其他重负载。

### 本机双端

仅在专用的空闲测试环境中，启动工坊前把进程环境变量 `OREO_STUDIO_PAIR_ROOT` 指向固定的绝对路径。两个角色复用其下的 `Host/Oreo.exe` 和 `Guest/Oreo.exe`。这会更新两个专用目录里的测试引擎与配置，不能指向日常客户端。工坊检查目录标记、独占锁和遗留文件。不要在客户端仍在运行时清理或伪造标记。

双端使用 `127.0.0.1`，同一成品与种子，分别以不同工作线程数运行。逐帧比对规则状态、随机调用、事件与校验值。发现脚本挂起时即使两端一致也会失败。日志保存在工坊输出目录中。客户端先把本轮记录移出两个角色目录。目标在不同磁盘时逐项复制和比对，确认一致后清除暂存副本。归档失败时查看错误中给出的专用目录下的 `.oreo-evidence-*` 位置和本轮输出，原始文件会保留。本机回环检查不证明公网隧道、跨机延迟或不同硬件表现。

## 交付边界

- `failed` 表示至少一个工序失败。先读失败项，修改后重测。`skipped` 指没有声明、未要求或不适用，不计入已通过数量。
- `smoke` 是通过的基础检查，不能生成已验收交付包。`playthrough` 还需要明确的 `Quality.json`、逻辑场景或玩家用例，以及至少一场真实胜局。应在策略里明确项目真正要求的每种检查。
- 复核绑定工程版本、配方源、成品哈希、引擎和工坊二进制、渲染资源、语言、相关配置、实际使用的场景地图和游戏数据顶层文件摘要（含 WebP 覆盖文件）。画面和双端记录仍需可读。移动工程或替换依赖后应复测。
- `quality.seal` 在本地生成 ZIP，只有 `.oreopak` 和删去私有日志等信息的 `Verification.json`。成品内可能包含作者提供的音频、贴图及元数据，请在分享前检查使用权限。收件人仍需安装相应版本的工坊、引擎和自己的游戏数据。回执用于本机追溯，不提供第三方身份担保。
