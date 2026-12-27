# 用工坊追查规则、伤害、素材和画面

`provenance.describe` 列出入口和证据范围。模拟查询和实机查询各自读取对应那次运行的数据。比较两次运行前先对齐地图摘要、种子、插件、规则哈希、输入和采样时钟。涉及成品时同时记下 `package`。

## 跑一遍受控案例

在仓库根目录执行。`--work` 必须指向新目录，`--data` 指向本地游戏资源。传入与工坊同次构建的完整游戏套件中的 `Oreo.exe` 可执行实机验证。

```powershell
python -m tools.forge_examples.provenance --studio D:\Kit\OreoStudio.exe --data D:\GameData --game D:\Kit\Oreo.exe --work D:\Trials\Beacon01
```

[测试脚本](../../tools/forge_examples/provenance.py) 复制[信标模板](../../examples/forge/Provenance)，生成两张地图和图标，并在启动前检查隔离目录内 `RA2MD.ini`、`VERA.INI` 的音效、语音和音乐均为 0。省略 `--game` 时只验证无画面模拟、资源、事务和成品内的绑定。

先看 `Evidence/result.json`，再按问题打开证据。

| 现象 | 查阅文件 | 核对内容 |
| --- | --- | --- |
| 成品里有 DDS，按钮没有图标 | `orphan.json`、`binding-plan.json`、`bound-binding.json` | 配方、注册、实际引用、成品、图集提交和最终像素 |
| 技能改名后仍能看到旧包中的同一图标 | `fixed.json`、`renamed-skill.json` | 比较技能名、命令、按钮和 `skill.packageGameplay`。例中把 `Pulse` 改为 `NewPulse`，保留 `lamp` 命令和 DDS |
| 武器声明伤害 90，实际扣血 59 | `beacon-laser-rules.json`、`beacon-laser-sim.json`、`beam-frame.json` | 地图将伤害改成 79，AP 对 light 的倍率为 0.75，实际从 200 扣至 141 |
| 建筑边缘的电弧有一段消失 | `bound-frame.json`、`moved-frame.json`、`beam-frame.json` | 同坐标的电弧经深度判定受阻，移开建筑后通过。L 键另测前景激光 |
| 光束末端不见了 | `endpoint-frame.json` | 在宽屏视口对齐光束目标与实际弹体落点，再核对末端前一逻辑像素的动画、单位、深度与爆炸遮罩 |
| 爆炸附近的建筑过亮 | `midday-frame.json`、`night-frame.json`、`no-blast-frame.json` | 保持目标、基础色、帧和模拟状态一致，仅在隔离副本调整滤镜参数，再读取 GPU 颜色 |
| 单位沿用归档中的图像名 | `material-frame.json` 及对应 VXL、HVA 报告 | 按游戏实际选择的模型名生成小型替代素材，在副本中核对两个文件的来源、摘要和绘制页 |

C 键触发技能电弧及独立的脚本伤害 29。L 键命令单位实际开火。F 键单独触发 `TWLT070`。两张地图同时改变了电厂位置和武器伤害，C 键不读武器伤害，因此用它复核遮挡。L 键用于验证同一个武器的规则和真实弹体命中。脚本还会关闭追踪重复模拟、从检查点回放、测试过期修订和错误包、撤销改动并逐文件核对原项目。

## 找到真正生效的规则

以下示例中的 `call` 是[本地 JSON-RPC 客户端](../../tools/forge_examples/workflow.py) 返回的函数。`sim.open` 默认开启追踪。设 `trace=false` 后，规则和事件追查会明确返回未采样。实战和联机无需启动这些诊断。

```python
call("sim.open", {"map": "project/beacon.map", "seed": 1592590337})
call("sim.step", {"frames": 3})
actor = call("sim.query", {"type": "APOC"})["entities"][0]["id"]
slot = call("provenance.rules", {"entity": actor, "key": "Primary"})
weapon = slot["fields"]["Primary"]["effective"]
rule = call("provenance.rules", {"section": weapon, "key": "Damage"})
print(rule["sources"], rule["fields"]["Damage"])
call("sim.step", {"frames": 32, "orders": [
    {"op": "command", "plugin": "test.beacon", "name": "laser"}
]})
hits = call("provenance.trace", {"entity": actor, "kind": "damage", "from": 4, "through": 35})
call("sim.close")
```

- `provenance.rules` 的 `entity` 和 `section` 二选一。前者查询当前实例的注册类型。`sources` 记录这次装载选择的数据源，`processedIni` 和 `artIni` 是读取到的文本。`typed=true` 表示 `effective` 取自已加载规则对象。支持的单位、武器或弹头可省略 `key` 获取已接入字段。其他节请指定键。
- 武器 `Damage`、`Speed` 和 `Range` 另外记录每次装载后的注册表数值。`Range` 换算为 leptons。读 `passes[].afterPass`、`lastChange` 及 `matchesLastPass`。后层写入同值或解析后回退都可能保持原值，`same-value-or-reader-fallback` 保留这种不确定性。重复注册、尚未注册和类型读取缺失各自标注。文本最长展示 512 个字符。
- `provenance.trace` 支持 `frame` 或闭区间 `from/through`，可叠加 `entity`、`cell:[x,y]`、`kind`。按顺序读取 `order.receipt`、`sdk`、`AttackedBy`、`detonation`、`damage`、`TakeDamage` 和 `view` 等记录。`order` 行内的 `receipt` 按发令下标配对。`AttackedBy` 与 `detonation` 有同一个非零 `projectile` 时可追到弹体。`detonation` 含实际武器值、载荷、范围伤害及落点。溅射时还应核对各受击者。
- `damage` 记录进包、护甲倍率、盾、距离和核心计算值。`writeObserved=true` 时再读取写回的血量、实际损失和溢出。字段为空表示没有观察到该阶段。`view.changes` 仅覆盖全局 scope 0，格式为 `[旧值,新值]`。同帧同格只能说明事件接近，不能据此给多发、溅射或脚本伤害指派武器。
- `receiverTick` 位于写回前，`clock.frame` 是模拟器已提交进度。`visit` 计入可能没有提交的终局调用。恢复检查点会经校验重建对应观察历史。每房间保留最近 8192 行且至多 4 MiB，每次最多返回最近 256 行且至多 512 KiB。检查 `limited`、`evicted`、`omitted` 和 `viewLimited` 后再判断“未发生”。

## 区分已入包、已绑定和实际提交

`provenance.assets` 可按 `id` 查配方，或按 `file` 查项目根目录的资源。省略两者可列出文件。查询和绑定时文件名允许 ASCII 大小写差异，`requestedFile`、`file` 与 `packageFile` 分别保留请求、工程和包内的实际拼写。加入 `target` 时必须指定其中之一。`files[].registered` 表明在插件 `files` 中声明，`references` 给出已识别的使用位置，`hints` 给出逻辑名等线索。`status` 中 `bound` 表示找到明确使用者，`runtime-catalog` 表示在采样时命中模型目录且资源摘要和提交页符合，`unresolved` 表示只有线索，`unbound` 表示当前范围内没找到使用者。Lua、皮肤、水面和归档回退都可能影响实际选择，不能仅凭此状态清理文件。

```python
request = {"file": "beacon.dds",
           "target": {"kind": "ui", "plugin": "test.beacon", "widget": "lamp"}}
base = call("project.index")["revision"]
before = call("provenance.assets", request)
proposal = call("provenance.bind", dict(request, base=base))
edit = {k: proposal[k] for k in ("base", "candidate", "edits")}
probe = call("project.probe", dict(edit, method="provenance.assets", params=request))
assert probe["result"]["binding"]["matched"]
tx = call("project.apply", edit)["transaction"]
package = call("pack.build", {"base": tx["revision"]})["id"]
after = call("provenance.assets", dict(request, package=package))
assert after["binding"]["packageMatched"]
```

`provenance.bind` 只返回候选。它要求修订匹配、文件存在且已注册，并复用资源格式检查。冲突后重新读项目并创建候选。三种 `target` 的适用范围如下。

| 用途 | 字段 | 限制 |
| --- | --- | --- |
| UI | `kind=ui, plugin, widget` | 绑定 image 或 button 的 PNG、WebP、DDS。按钮在文字左侧绘制图标 |
| 技能 | `kind=skill, plugin, ability, widget?` | 按技能的 command 定位按钮。多个匹配时指定 widget。只修改按钮图像 |
| 单位 | `kind=unit, section, modelSize?` | 项目自有的 rulesmd.ini 与 artmd.ini。SHP 需要已有兼容 ART 节。VXL 需同名且部件名和顺序一致的已注册 HVA。GLB 需指定长度 modelSize，单位为 leptons，范围 1 到 1536。拒绝改写冲突的共享 ART 节 |

`binding.actual` 是当前项目的槽位，`matched` 同时考虑文件、声明和槽位。`packageActual` 与 `packageMatched` 核对指定成品的槽位及项目文件摘要，VXL 同时检查 `companion`，可按 HVA 文件名反查 `unit-pose` 所属单位。项目后续变动会影响比较基准。只检查旧包时务必保留其对应项目修订。

查询 `kind=skill` 时，工坊先从指定插件的 `data.abilities` 查找技能及其命令。指定成品后，可在 `binding.skill` 查看解析出的 `ability`、`command`、`widget` 和 `packageGameplay`。成品的 HUD 仅记录按钮与命令，工坊还需比对整个 `Gameplay.ogc` 才能确认技能身份。

- `identical` 表示当前工程生成的规则记录与包内记录逐字节相同。工坊继续核对包内同一插件的按钮 ID、控件类型、命令、图像名和文件摘要。
- `different` 表示规则记录不同，其他技能的改动也可能导致这种结果。`unavailable` 表示无法从当前工程生成可比较的规则记录。这两种情况下，`packageActual`、`packageMatched` 和 `packageDrawn` 均为 `null`。即使 `drawn=true`，也只能确认该按钮提交过这张图像。若只关心按钮，可改用 `kind=ui` 查询。

技能图像和成品都匹配后，工坊还会查这一帧的 `hud.hits`，确认 Lua 是否改动了按钮类型或命令。若 `binding.skill.frameCommand` 为 `different`，则 `packageDrawn=false`。若缺少该控件的交互记录，例如采样被截断，结果为 `unavailable` 和 `packageDrawn=null`。这项核对不能证明玩家已施放技能。

传入 `trial` 和 `frame` 后，HUD 的 `submission` 包含目标、提交矩形和图像摘要。`drawn=true` 表示图集上传记录及该控件的绘制提交均匹配，最终可见性还要查看像素。`packageDrawn` 同时要求这次采样实际运行指定成品。缺少证据会返回 `null`，包与采样冲突会被拒绝。模型使用独立的 `modelEvidence`，核对游戏已选主体、实机查到的文件、提交页类别和对象覆盖像素。覆盖值可能包含炮塔等部件，无法据此拆分每种材质的可见像素。主体未解析、水面换模、SHP 等情况按已有证据报告，模型不会借用 HUD 上传结论。

## 在同一绘制帧上查证

```python
shot = call("provenance.capture", {
    "package": package, "map": "project/beacon.map", "seed": 1592590337, "frame": 13,
    "player": {"plugin": "test.beacon", "size": [1280, 720], "inputs": [
        {"frame": 5, "op": "click", "point": [516, 325]},
        {"frame": 10, "op": "key", "widget": "lamp", "key": "C", "command": "lamp", "arg": 0}
    ]}
})
args = {"trial": shot["trial"], "frame": 13}
frame = call("provenance.frame", args)
xy = frame["lines"]["examples"]["buildingBlocked"]["point"]
pixel = call("provenance.frame", dict(args, point=xy))["pixel"]
layer = call("visual.inspect", dict(args, layer="beamPath", point=xy))
receipt = call("provenance.assets", dict(request, package=package, **args))
# 完成实机采样后，可用原事务恢复
call("project.undo", {"base": tx["revision"], "undo": tx["undo"]})
```

`provenance.capture` 通过校验过的成品启动隔离试玩，每次指定一个 1 到 3598 之间的模拟帧。源项目可用 `trial.run` 的 `visual=true` 和 `captures`。`provenance.frame` 按试玩 ID 校验采样记录与读取的图层。`entity` 接受字符串形式的 Display ID，`point` 使用最终画面的像素坐标。`owners` 默认最多列 256 个对象，模型观测也限制为前 256 个对象及 64 MiB 摘要预算。另查 `missing`、`limited`、`omittedStores` 和 `pathsLimited`。

1. `clock.basis` 为 `simulation-tick` 时，成品按 `simulationTick` 截图。`scenario-probe` 则采用源项目用例发布的帧号。`capture`、`externalProgress`、`simulationTick` 和 `binaryFrame` 可能不同，外部进度落后一帧时保留原始读数。`runtime.inputs` 记录实际输入与发送结果，`runtime.records` 按 `visit` 和 `sequence` 排序。该处的 `damage`、`decision`、`health` 分开保留。`published` 是全局字段快照。后续真实状态要结合接收、写回及事件记录判断。
2. `lines.paths` 记录光束起止和寿命。端点使用合成图层坐标，`examples.*.point` 已换算为最终画面坐标。`pixel.beamPath` 的 `zRejected` 表示深度拒绝，`foreground` 表示走前景逻辑，`zPassed` 表示通过深度测试。爆炸遮罩可独立削弱光束。`batchColorDelta` 是整批战术线条绘制前后的最大颜色差，不能归功于某一条重叠的光束。`visual.inspect` 的 `beamPath` 层以红色标识深度拒绝、琥珀色表示冲击遮罩、青色表示前景、绿色表示通过，紫色表示混合。
3. `lightSources.filter` 记录启用的滤镜、参数与渲染选项。`liveGrid` 记录视口剔除和容量回退后的实际上传数据。`matchingEntries` 可能是同一光源出现在多个网格，`overlappingCandidates` 标识参数相同的候选数量。`receiver`、`base`、`lit`、`beam` 和 `final` 要分开读。光束受遮挡与建筑收到局部光照是两个独立问题。

进一步参阅[素材配方](forge-assets.md)、[真实输入](forge-player.md)、[图层检查](forge-visual.md)和[发布验证](forge-quality.md)。
