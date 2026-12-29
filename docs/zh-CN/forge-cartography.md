# Forge 局部改图与通行试玩

从 [Harbor 双桥试验场](../../examples/forge/maps/harbor.json) 入手，先看一遍可复现的完整流程。地图有两处出生点、两片矿、一条海峡、两座低桥、一辆坦克和一门用来轰桥的车载武器。示例使用工程内的地图和游戏规则，进程只通过标准输入输出与 Studio 通信。

## 先跑一遍

在仓库根目录运行，`OREO_STUDIO` 指向编译好的 OreoStudio 可执行文件，`OREO_DATA` 指向本人已有的游戏数据目录。`--artifacts` 要求全新目录，省略时会在退出前清除临时样例。

```powershell
python -m tools.forge_examples.cartography --studio "$env:OREO_STUDIO" --data "$env:OREO_DATA" --artifacts ".\CartographyResults"
```

[示例程序](../../tools/forge_examples/cartography.py) 建立专用测试工程，运行七项正常用例和四项故障用例，检验局部编辑、区域外保护、种子复现、候选地图试玩、提交和撤销。它还在这个新工程内制作两份合成的旧格式样本，分别检查 `.mpr` 和 `.yrm` 转存时的自定义预览、旧编码字节、Windows 换行、单位扩展字段与行尾注释。样本由试验场变换而来，真实第三方地图仍需单独验证。

- `--simulate-only` 只跑原图的通行、采矿、造船和断桥用例。
- `--edit-only` 只跑导入与局部编辑相关用例，包含修改后真实移动和双次撤销。
- `--quick` 省去成功用例的独立二次回放。所有试玩仍执行引擎帧。
- 执行失败时脚本以非零状态退出。保留产物目录便于查看故障发生前生成的证据。

| 产物 | 核对内容 |
| --- | --- |
| `report.json` | 起始项目版本，原图及修改后哈希，成功、拒绝和撤销结果 |
| `playability.json`、`obstructions.json` | 分项命令、接收回执、失败阶段、状态哈希和成功用例回放记录 |
| `patch.*`、`decorated.*` | 对应的 JSON 报告、PNG 分析图和可重新载入的完整地图 |
| `staged-movement.json` | 坦克移位之后，从新起点过桥的候选工程实测 |
| `staged-bridge.json` | 低桥中线或边线压住舰艇时的两次拒绝记录，以及平移两格后铺桥、移车并通过新桥的实际轨迹 |
| `imports.json`、`rejections.json` | 合成旧图的转存结果和预期拦截记录 |
| `Mods/ChartLab/Maps` | 测试结束后已撤销局部改动的工程地图，便于与快照对照 |

## 预览后再提交

调用 `map.describe` 可查配方、示例和参数。新建整图请先阅读[地图构建与检查](forge-maps.md)。下面的 Python 片段可直接放在仓库根目录执行，使用上一步生成的测试工程。它只在预览和候选试玩都通过后才写入，最后立即撤销并核对所有文件。

```python
from pathlib import Path
import os
from tools.forge_examples.workflow import connect, hashes, plan, require

project = Path("CartographyResults/Mods/ChartLab").resolve()
studio = Path(os.environ["OREO_STUDIO"]).resolve()
data = Path(os.environ["OREO_DATA"]).resolve()
before = hashes(project)
with connect(studio, data, project) as call:
    base = call("project.index")["revision"]
    edit = call("map.patch", {
        "map": "project/Harbor.map",
        "base": base,
        "expected": before["Maps/Harbor.map"],
        "region": [44, 68, 36, 42],
        "changes": {
            "terrain": [{"kind": "green", "rect": [51, 80, 7, 6]}],
            "deposits": [{"at": [59, 90], "radius": 2, "density": 6}],
            "objects": [{"kind": "building", "type": "CAOILD", "at": [66, 88]},
                        {"kind": "tree", "type": "TREE03", "at": [50, 88]}],
            "relocate": [{"kind": "unit", "type": "MTNK",
                          "from": [74, 78], "to": [75, 78]}]
        }
    })
    require(edit["ok"], edit["report"]["issues"])
    print(edit["report"]["changes"]["layers"])
    tx = plan(call, edit["base"], [edit["edit"]])
    probe = call("project.probe", dict(tx, method="map.playability", params={
        "map": edit["map"], "expected": edit["sha256"], "verifyReplay": True,
        "checks": [{"kind": "move", "unit": "MTNK", "from": [75, 78],
                    "to": [109, 78], "frames": 1300}]
    }))
    trial = probe["result"]
    require(probe["ok"] and trial["ok"] and trial["cases"][0]["replayVerified"], trial)
    require(hashes(project) == before, "预览期间工程文件已变化")
    receipt = call("project.apply", tx)["transaction"]
    try:
        disk = call("map.analyze", {"map": edit["map"]})
        require(disk["sha256"] == edit["sha256"], "提交内容与预览不一致")
    finally:
        call("project.undo", {"base": receipt["revision"], "undo": receipt["undo"]})
    require(hashes(project) == before, "工程没有完整恢复")
```

正常使用时可以保留成功的提交，并保存 `transaction.revision` 和 `transaction.undo`。撤销要求工程仍匹配该次提交。分多次提交时，先撤销最后一次。

## 选地图与限定改动范围

`map.patch` 和 `map.decorate` 都是只读预览，接受同一套来源和保护参数。

| 参数 | 取值与限制 |
| --- | --- |
| `map` 或 `spec` | 二选一。前者是工程内的 `project/…` 地图 ID，包括 `.map`、`.mpr`、`.yrm`。后者是完整 v1 配方，先生成并复读源地图 |
| `name` | 新地图名，不含后缀。顶层 `.map` 省略时原位生成修改提案。子目录、其他扩展名和配方需要显式新名。不会覆盖另一幅图 |
| `region` | 必填 `[x,y,宽,高]`，左上原点包含在内，宽高为正，最多 65,536 格。坐标是游戏单元格，沿用 v1 配方坐标轴。实际变更还要处于可玩菱形内 |
| `seed` | 0 至 65,535，默认取源配方种子，读取已有地图时默认 0 |
| `constraints` | 可选。与 v1 同名，包括 `minBaseCells`、`minOre`、`maxOreSpread`、`minRoutes`、`sharedSea`、`paths`。不传时继承源配方约束，已有地图用默认约束。显式传入会替换整组约束 |
| `base`、`expected` | 可选，分别固定项目版本和源地图 SHA-256。建议从同一份快照获取两者 |
| `includeBase64` | 默认关闭。开启时返回地图完整字节，适合独立保存并通过 `map.analyze` 复读。大型配方或响应超限时关闭 |

返回值 `saved` 恒为假。先看 `ok`、`report.issues`、`report.warnings`，再检查 `report.changes` 中的实际影响格数、边界、分层数量和样例。样例最多 128 条，范围检查覆盖所有实际变化。移动单位的起止位置都计入格数，建筑按整个占地计入。预览的 `report.preview.pngBase64` 是分析图，地图中原有自定义缩略图可以与它不同。

约束不满足、安全位置不足或没有改动时，返回 `ok=false` 与 `edit=null`。参数错误、版本冲突、越界和无法保证保真的输入返回 RPC 错误。成功后直接使用返回的 `base` 与 `edit` 调用 `project.plan`。其中的 v2 提案保存操作、源以及源图和结果的哈希。计划和提交会从工程快照重新计算。手工改变来源、预览结果或基线会触发冲突。不要把 v2 提案嵌进另一个 v2 提案。

需要在同一轮评估多种方案时，从同一份基线独立预览，比较报告后提交选中的提案。要在已改过的区域继续装饰，先提交补丁，再用新版本和新地图哈希预览装饰。

## 指定地形、对象和清理范围

`map.patch` 的 `changes` 接受下列数组。清理先执行，其后依次处理地表和路桥、移动、新增对象、矿区。

| 字段 | 内容 |
| --- | --- |
| `removeTrees` | 矩形数组，如 `[[50,88,1,1]]`。只清除 `TREE01` 至 `TREE25` |
| `removeOre` | 矩形数组，只清除矿石和宝石覆盖层。清理矩形必须完全位于区域内，每层最多 64 个 |
| `terrain` | 最多 128 个 v1 地形操作。包括 `water`、`green`、`rough`、`sand`、`pave`、`hill`、`plateau`、`crag`、`massif`、`template` |
| `roads` | 最多 128 条 v1 直线道路。使用 `from`、`to`，跨越一条水道时加 `bridge=true` |
| `relocate` | 最多 256 个对象。用 `kind`、`type`、`from`、`to` 唯一匹配。保留原行的属主、任务、触发器、队伍和扩展列。禁止交换或重叠搬移 |
| `objects` | 最多 512 个 v1 对象。类别包括 `building`、`unit`、`infantry`、`aircraft`、`ship`、`shipyard`、`tree`。使用已登记的原版类型，不支持 `transferToSlot` 和自定义 `footprint`。树只支持标准树种，移动树可组合清理与重植 |
| `deposits` | 最多 128 个圆形矿区。中心 `at`，半径 `radius` 与密度 `density` 各 1 至 12。可选 `gems=true` |

建议始终提供 `--data`，以便读取剧场地块、实际建筑占地和类型登记表。地形及道路、新增或搬移非树对象均需要这些数据。配方示例中的道路和水面也需要。地形操作只接受可安全修改的平地，自动接边、岸线和坡道要留足空间。若错误显示某格超出 `region`，先看该格和原始相邻地形，再决定是否扩大范围。保留区包括出生点周围 5×5 格、路径点、单元格标签和已解析的地表污迹。

低桥有三条车道，桥面写在覆盖层。示例中的额外测试先把一艘驱逐舰放在 `[90,84]`。桥中线取 `y=84` 或 `y=85` 都会压住舰艇，因此两次请求均被拒绝。将中线移到 `y=86` 后，补丁同时修路、铺桥并将坦克移到新桥入口。候选工程试玩要求坦克实际经过新桥的 `[90,86]` 并到达对岸。

## 自动装饰

以下请求在左岸布局 14 棵树。可把 `style` 换成 `scatter` 做散布，或在道路附近使用 `verge` 做路边绿化。

```json
{
  "map": "project/Harbor.map",
  "region": [48, 75, 21, 23],
  "style": "grove",
  "count": 14,
  "spacing": 2,
  "seed": 321
}
```

`grove` 是默认的成片树林。树种和位置由种子及坐标确定，独立于游戏随机序列。`count` 默认 16，范围 1 至 512。`spacing` 默认 2，范围 1 至 8，取两格横纵距离中的较大者。路边模式只选离道路 2 至 4 格的位置。

程序避开出生点周围 10 格、坡地、水岸、道路及相邻格、已有占地和矿区，预留出生点之间、邻近矿区及 `constraints.paths` 的静态路线。查看 `report.decoration` 下的 `examined`、`eligibleBeforeSpacing`、`protectedPathCells`、`placed` 与 `trees` 可以复查布置。位置不足时不会自动缩减要求并提交。可以减小数量、降低间距或换一个区域。要求具体车辆能通过时，还应进行下节的引擎试玩。

## 用实际玩家命令验证地图

`map.playability` 接受工作区可解析的 `map` ID，以及 1 至 16 项 `checks`。最简单的调用只给出 `kind=move` 和目标 `to`，此时使用本方开局基地车。下例展示四种用法。

```json
{
  "map": "project/Harbor.map",
  "seed": 487,
  "verifyReplay": true,
  "includeReplay": true,
  "checks": [
    {"kind": "move", "unit": "MTNK", "from": [74, 78], "to": [109, 78]},
    {"kind": "mine", "country": "Russia", "start": 1, "near": [106, 95]},
    {"kind": "shipyard", "country": "Yuri", "near": [84, 89], "to": [94, 99],
     "scout": {"unit": "MTNK", "to": [82, 89]}, "frames": 8000},
    {"kind": "bridge", "unit": "MTNK", "from": [74, 78], "to": [109, 78],
     "at": [84, 78], "gun": "APOC", "gunAt": [81, 76], "frames": 14000}
  ]
}
```

每项从相同地图和种子新开一局，验证完即释放。双方各一人，人类对简单电脑，初始资金 10,000，科技 10，开局无附加部队，保留初始黑幕，探明区域持续可见，关闭短局和超级武器。工程的规则与地图预置对象仍生效。测试不接管当前暂停的玩家会话，不修改源地图，不开游戏窗口，也不启动联机连接。

- 顶层 `expected` 固定被测地图的 SHA-256，`base` 固定当前被测工程版本。通过 `project.probe` 测候选工程时，外层使用原计划的 `base` 与 `candidate`，内层填候选地图的 `expected`，无需重复传旧工程版本。
- 试玩种子为 1 至 2,147,483,647，默认 487。每项 `frames` 为 1 至 15,000，默认 6,000。整批预算不超过 96,000 帧。超时按该项失败返回。
- `country` 默认为 `America`，还支持 `Russia` 和 `Yuri`。`start` 为地图实际存在的 0 至 29 号出生点，默认 0。普通 `player.open` 的 `battle` 也可显式指定不同的 `start` 和 `opponentStart`。指定不存在的点会报错。
- `verifyReplay=true` 对通过的检查在新世界重放输入并核验最终状态。`includeReplay=true` 附带可交给 `sim.replay` 的 `record`。两项默认都关闭。重放使用同一工程版本、规则与地图。

### 如何判断通过

每条已发出的操作都需要同一帧的接收结果，且操作必须成功执行。缺少回执或接收器拒绝指令时，这次试走会失败。

**移动**。用 `unit` 和可选 `from` 唯一定位当前玩家的普通步兵、履带或轮式单位。必须观察到该实体逐格移动，最终准确抵达 `to`。已经位于目标格、跳格、失去单位或超时都不算通过。`evidence.movement` 记录末格、帧和过格次数。长轨迹最多返回 256 个采样点，判定仍检查全部过格记录。

**采矿**。基地车展开后按顺序造电厂和矿场。盟军使用 `CMIN`，苏军使用 `HARV`。尤里的奴隶采矿机制暂不适用此项。`near` 是放置矿场的搜索中心，`ore` 指定实际采矿格。省略 `ore` 时搜索附近已探明的可采矿区。必须观察到矿车载货增加、返回仍有效的矿场附近卸空，且卸货时资金增加。显式指定 `ore` 还要求在该格观察到载货增长。查看 `evidence.miner.changes`、`harvestFrame`、`peakCargo`、`unload` 和 `incomeDuringUnload`。资金是同帧余额差，脚本发款或并发消费可能影响数值。

**造船与驶出**。可用 `scout` 先让己方地面单位走到海岸开视野。正常生产并放置前置建筑和船厂，要求唯一有效造船设施是新建的那一座。`near` 是船厂搜索中心，搜索半径 16 格。默认组合依次为 `GAYARD/DEST`、`NAYARD/SUB`、`YAYARD/BSUB`。尤里默认组合还会建造 `NAPSIS`。可用 `ship` 指定可生产的纯水面移动舰艇。检查生产队列持有实体与出厂舰艇的 ID 一致，观察舰艇在船厂附近水面出现，再沿水面驶到 `to`。目标离厂址至少 7 格、离出厂位置至少 4 格。证据位于 `construction`、`ship` 和 `sailing`。

**断桥再寻路**。`at` 选择一段完好低桥的中间车道，`gun` 与可选 `gunAt` 指向己方另一台能破坏桥梁的武器单位。先让测试单位从起点穿过指定桥段并返回，再按玩家强制攻击命令轰桥。确认三个车道覆盖物全部成为破坏状态后停火，给同一单位重新下达相同目的地的移动命令。新路线必须绕开整段断桥并成功抵达，抵达时桥仍处于断裂状态。查看 `bridge.changes`、`collapsedAt`、`bypass` 和 `detour`。这项验证断桥后重新下达命令的寻路，未覆盖车辆在桥上时坍塌或行军途中自动改线。

### 从基地车开始测试六个起点

[《暮色边境》自动实测](../../tools/forge_examples/dusk.py) 包含四个起点的矿车回款、跨河移动、三阵营船厂出港、三座桥被毁后的绕路与两处坡口的逐格检查。命令与输出见[暮色边境全流程](forge-landscape.md#暮色边境全流程)。

[《翡翠河谷》自动实测](../../tools/forge_examples/emerald.py) 针对六名玩家分别开局。下面的 `checks` 节选用了两个可选生产步骤，完整调用与输出说明见[全流程](forge-landscape.md#翡翠河谷全流程)。

```json
[
  {
    "kind":"shipyard","country":"Russia","start":1,"frames":8000,
    "scout":{"unit":"SMCV","to":[431,215]},
    "survey":{"facility":"NAHAND","unit":"DOG","to":[433,222]},
    "near":[436,214],"to":[447,237]
  },
  {
    "kind":"bridge","country":"Russia","start":0,"frames":15000,
    "mobilize":["NAHAND","NAWEAP"],
    "unit":"HTNK","from":[290,247],"to":[326,247],
    "gun":"HTNK","gunAt":[299,246],"at":[304,247]
  }
]
```

- `shipyard.survey` 让测试在展开基地、建好电厂和矿场后，再建造指定兵营，训练一名步兵并移动到 `to`。等待视野刷新后再选船厂位置。`scout` 仍可先移动已有单位，包括尚未展开的基地车。
- `bridge.mobilize` 填写 1 至 6 个前置建筑 ID。测试按顺序生产建筑，再分别生产射击车和试走车。此时必须给出 `unit`、`from`、`gun` 和 `gunAt`。两辆车从工厂开到各自集结点，之后执行过桥、折返、拆桥和绕行。省略该列表可选用地图中原有的载具。
- 对手仍会行动。检查失败时先看发令回执、单位 ID 和 `stage`。从试走车开始过桥到桥面塌陷，`evidence.bridge.shooterHistory` 只记录射击车位置、血量发生变化的帧。超过 32 条时保留最初 31 条和最近一条，并标记 `shooterHistoryTruncated`。射击车提前不可用时，`unavailableAt` 给出首次观察到此状态的帧。此字段本身无法判定伤害来源。
- 可在调试时打开 `includeReplay`。将包含 `battle` 的 `record.setup` 传给 `player.open`，用 `sim.step` 推进，在 `inputs` 标注的帧提交同样的 `orders`，再用 `sim.query` 检查单位血量、位置与在途弹头。最后将 `sim.status.hash` 与 `record.expected.stateHash` 比对。

### 读取失败信息

先判断整批 `ok` 和 `passed/total`。逐项查看 `cases[i].stage`、`error`、`commands`、`evidence` 和 `frames`。请求字段、地图版本或起点错误会拒绝整次 RPC。合法请求中的游戏失败按项保留诊断，其余项继续执行。下列故障都包含在示例程序内。

| 失败阶段 | 可复现条件 | 排查方法 |
| --- | --- | --- |
| `move` | 普通坦克驶向水面 `[92,92]` | 看单位速度类型、末格和轨迹，再检查目标格地表 |
| `ore` | 指定水格 `[92,92]` 为采矿点 | 核对已探明矿物覆盖层、具体目标格与矿车命令 |
| `inspectBridge` | 选用普通水面作为桥段 | 核对低桥朝向和三个连续车道，避免选到岸边或高桥 |
| `shipyard` | 盟军在该样例中未先侦察就尝试靠岸建船厂 | 核对放置候选、初始黑幕和基地范围，安排己方单位先开视野 |

本地样例在种子 487 下曾观察到盟军和苏军分别在卸矿期间增加 500 和 1,000 资金。低桥三个车道在第 1,499 帧受损，第 2,097 帧完全断裂。坦克绕到 `[84,64]`，比原路线多走 9 格，于第 2,672 帧到达。这些数值供定位差异，变更规则、地图或引擎版本后要重新采集。以上均是离线游戏逻辑实测，不覆盖画面、音效、真人操作或网络同步。

## 旧图保真边界

可修改的来源限于未封装的 `NewINIFormat=4` 多人地图，2 至 30 个起点，文件最大 8 MiB。当前支持温带、雪地、城市、沙漠和新城市。要求文件无 BOM、以换行结束，托管段名称与数字键无歧义。带摘要、包含指令、重定义覆盖层或地形对象表、重复托管段及无法完整解包的地图会拒绝修改。建筑占地无法解析、地图重定义建筑贴图或地基、隧道地图试图重绘地形时也会拒绝。

写入器仅替换实际需要更新的段，其他内容直接保留原字节。地块顺序与冰面字节、矿物覆盖层及其独立数据平面、对象与触发器引用、出生点都经过复读检查。`report.preservation.sections` 给出实际重写的段。`preview=updated` 表明已识别并更新标准缩略图，`unchanged` 表示标准图无需改动，`retained-custom` 或 `retained-unavailable` 表示保留自定义或不可解码的原有内容。保留自定义预览时需自行核对图像是否仍与新布局相符。

静态通路、建筑占地和资源报告用于筛选方案。模板覆盖、脚本发款、地图附加规则、玩家视野和单位移动方式都可能影响真正结果。最终应对准备提交的地图哈希执行所需要的 `map.playability` 检查。
