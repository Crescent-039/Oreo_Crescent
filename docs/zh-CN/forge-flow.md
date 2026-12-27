# 从主菜单到下一关

[余波行动](../../examples/gameplay/SignalRun) 是包含三张地图的单机玩法示例。第一次建议用「港湾初讯」熟悉中继车。进入「山脊干扰」后试一次不操作，再购买稳压器并重试。两次对局的地图和难度相同，可以直接对照升级效果。第三关建议装备定向天线。

## 启动和复测

把整个 `SignalRun` 目录复制到程序目录的 `Mods` 下。按 [工坊开发指南](forge.md) 配好游戏数据。打开工程的游戏流程，选择已解锁的关卡、难度和装备，点击主按钮进入对局。完成后回到工坊查看战报、首通奖励和下一关。工坊可以在战斗期间关闭，独立的本机进程会继续等候结算。重新打开同一个工程即可看到状态。

直接试玩一张地图、F5、场景和 `pack.play` 使用示例的教学预设，均不会改动进度。只有从游戏流程启动的对局会获得本局的关卡、难度和装备参数。`pack.play` 用于单张地图的发布校验。

### 只拿成品包玩战役

在「构建产物」选择包，等待校验后点击「打开战役菜单」。工坊另开一个原生窗口，读入这个版本自己的关卡和难度。也可以将 `pack.build` 输出的 `.oreopak` 文件改名为 `SignalRun.oreopak`，放到配套客户端的 `Campaigns` 目录。以下命令从程序目录运行，适合没有源工程和 `Mods` 文件夹的机器。

```powershell
.\OreoStudio.exe --campaign .\Campaigns\SignalRun.oreopak
.\OreoStudio.exe --campaign .\Campaigns\SignalRun.oreopak --json
.\OreoStudio.exe --campaign .\Campaigns\SignalRun.oreopak --serve
```

第一条打开战役菜单。第二条输出默认档位，第三条通过标准输入输出提供 `flow.describe`、`flow.slots`、`flow.status`、`flow.change`、`flow.play` 和 `system.shutdown`。成品包入口不启动网络监听，也不提供工程和任务操作。游戏程序和工坊须放在同一个目录，保留客户端运行库、资源与指向本机游戏数据的 `config.toml`。菜单支持 `1–4` 切换页面、`Esc` 返回关卡、`F5` 刷新状态。

点击战役菜单右上角、档位左侧的「分辨率」可设置下一局的窗口尺寸，首次默认 1920 × 1080。工坊和独立战役会在本机[记住分辨率](forge-workbench.md#选择游戏分辨率)，切换档位不影响选择。后台 `flow.play` 仍使用 1280 × 720。

成品包只包含编译规则、界面、流程定义及玩法资源。开局时将已验证的本局参数放入规则中该插件专用的预留位置，临时副本只服务这一局。启动和结算时重新核对包摘要。请只运行可信来源的玩法包，摘要验证不鉴定作者身份。

### 复测示例工程

在仓库根目录运行下列命令，可以在临时工程复测，原工程、正式客户端和已有进度保持不变。

```powershell
python -m tools.forge_examples.flow --studio D:/Oreo/OreoStudio.exe --data D:/GameData
python -m tools.forge_examples.flow --studio D:/Oreo/OreoStudio.exe --data D:/GameData --graphics
python -m tools.forge_examples.flow --studio D:/Oreo/OreoStudio.exe --data D:/GameData --package
python -m tools.forge_examples.flow --studio D:/Oreo/OreoStudio.exe --data D:/GameData --compare
python -m tools.forge_examples.flow --studio D:/Oreo/OreoStudio.exe --data D:/GameData --write-maps D:/NewMaps
```

- 第一条复建两张地图并比较内容，验证难度参数、冲突拒绝、档位隔离、场景和发布包。
- `--graphics` 需要图形设备和同目录的 `Oreo.exe`，也可以用 `--game` 指定配套游戏程序。它还会在两个分辨率检查鼠标和快捷键，用真实的隐藏静音单机验证退出、首通、重复挑战、进程重启、失败重试、升级和换装。检查输出中的 `playthrough.receipts` 和 `playthrough.controls`。
- `--package` 额外准备没有源工程的运行目录，使用编译包重复同一条战役路线。逐局核验包摘要、跨进程恢复、档位锁和奖励，并测试包被替换的情形。
- `--compare` 依次在源工程和只有成品包的目录中完成同一套测试。它先比较工程版本、地图和成品包，再比对每局的胜负、结束帧、奖励与实际输入记录。先检查每条输入记录是否属于正确的对局，再忽略两边各自生成的票据和运行时版本标记。失败时会给出首个差异所在字段。
- `--write-maps` 用 [map.generate](forge-maps.md) 复建 `ridge.map` 和 `polar.map` 到不存在的新目录。两张图的地形、单位、路径约束和种子见 [map_recipe](../../tools/forge_examples/flow.py)。首关复用工坊自带的 `sample/breakwater.map`。

## 让 AI 操作

在 [Forge 服务](forge.md) 中调用 `flow.describe` 可读取最小工程定义、可用操作和上限。以下示例使用 JSON-RPC 的 `method` 和 `params`，省略了请求序号和外层协议。建议为每次端到端试验选一个新的测试档位。对同一个档位，每一次修改都要使用上一步响应里的 `version`。

| 方法 | 参数示例 | 作用 |
| --- | --- | --- |
| `flow.slots` | `{}` | 读取三个菜单档位的进度摘要。损坏档位返回自己的 `error`，其他档位仍可选 |
| `flow.status` | `{"slot":"smoke1"}` | 读取选择、可用操作、解锁条件和最后一次结算 |
| `flow.change` | `{"slot":"smoke1","version":"…","action":"continue"}` | 显示当前关卡的教学或简报 |
| `flow.change` | `{"slot":"smoke1","version":"…","action":"difficulty","id":"standard"}` | 选择难度 |
| `flow.play` | `{"slot":"smoke1","version":"…","frames":600}` | 在私有目录启动隐藏静音对局，等待真实退出并结算 |
| `flow.change` | `{"slot":"smoke1","version":"…","action":"buy","id":"buffer"}` | 确认购买，扣除实际价格，升级立即生效 |
| `flow.change` | `{"slot":"smoke1","version":"…","action":"next"}` | 首通后选择第一个已解锁、未通关的站点 |

`flow.status` 在没有定义的工程返回 `available=false`。配置完成后，`screen` 会取 `menu`、`tutorial`、`briefing`、`battle`、`result` 或 `complete`。`stage` 与 `difficulty` 给出本次选择，`stats` 是下一局实际参数。界面可直接读取 `canPlay`、`playLabel`、`canRetry`、`canAdvance` 和 `items[].canBuy`。`flow.change` 另支持 `select` 和 `equip`，各需要一个 `id`，以及不带 `id` 的 `unequip`、`retry` 和 `menu`。选择和购买均可在发起对局前完成。

`flow.play` 的帧数上限为 3600，默认 600。自然结束可以提前退出。`settled=true` 表示已确认胜负或平局，胜利要另外检查 `last.outcome == "won"`。`last` 包括票据、版本、关卡、难度、结果、实际帧数、首通标志、奖励和原因。未决、失败和中断分别是 `quit`、`failed`、`interrupted`，都不会获得奖励。

### 验证真实操控

测试输入可通过 `flow.play` 的 `inputs` 传入。下面是示例工程「白桥撤离」在风暴难度、已升级稳压器且装备定向天线时的一种打法。

```json
{
  "slot": "smoke1",
  "version": "<上一步的 version>",
  "frames": 600,
  "inputs": [
    {"frame": 5, "op": "key", "key": "Z", "widget": "surge", "command": "surge", "arg": 0},
    {"frame": 65, "op": "click", "widget": "surge", "command": "surge", "arg": 0}
  ]
}
```

步骤通过游戏自己的输入处理和 HUD 执行。`command` 和 `arg` 用来核对发出的指令。`player.passed`、`player.steps` 和 `player.size` 记录实际输入结果，和 `last.outcome` 分开判断。一个任务可能在最后一步执行前结束。此时仍按真实战果结算，自动化应同时检查 `inputsPassed`。只有实际分辨率、每一步和步骤总数都匹配时，此项才为真。没有指定输入脚本时不返回此项。

- 分辨率固定为 1280×720，支持 1 至 64 个步骤，帧号严格递增，必须在 1 和 `frames - 1` 之间。
- 可用 `check`、`key`、`click`、`move`、`drag`。按键限单个英文字母或数字。可以核对按钮、可见性、启用状态和文案。更多示例见 [鼠标用例](../../examples/gameplay/SignalRun/Acceptance/panel.json) 和 [快捷键用例](../../examples/gameplay/SignalRun/Acceptance/keys.json)。
- `acceptance.suite` 适合检测不同分辨率和逐帧属性。它的观测过程不会生成流程战报或发放奖励。

## 给新玩法接入流程

在工程根目录创建 `flow.json`。可直接参考 [完整定义](../../examples/gameplay/SignalRun/flow.json)。下面的最小定义要求工程已安装 ID 为 `signal.run` 的玩法插件。

```json
{
  "schema": 1,
  "id": "relay",
  "season": 1,
  "title": "中继车",
  "subtitle": "恢复海岸通信",
  "menu": {"start": "发车", "tutorial": "开始训练", "retry": "重新连线", "replay": "再次挑战"},
  "plugin": "signal.run",
  "difficulties": [{"id": "normal", "title": "标准"}],
  "stages": [
    {
      "id": "intro",
      "title": "起点",
      "tutorial": true,
      "map": "sample/breakwater.map",
      "objective": "守住电站，上传 100 单位信号。",
      "reward": 60,
      "stats": {"sector": 1, "capacity": 100, "strain": 2, "rate": 10, "goal": 100}
    }
  ],
  "items": [
    {"id": "buffer", "title": "稳压器", "kind": "upgrade", "cost": 60, "requires": ["intro"], "stats": {"capacity": 50}}
  ]
}
```

- `id`、各关卡、难度、物品、属性键和档位使用 `[a-z][a-z0-9_-]{0,47}`。`plugin` 单独采用工程内已有插件 ID。`menu` 的四种启动文案均可省略，每条至多 12 个字符。
- 第一个关卡和第一个难度是初始选择。每个关卡至少提供 `id`、`title`、`map` 和 `objective`。可加 `briefing` 说明操作。地图引用 `project/名称.map` 对应 `Maps/名称.map`，也支持 `mpr` 和 `yrm`，并要求有 0、1 号起点。每个地图都要具备其逻辑脚本依赖的单位和建筑。
- `requires` 指定必须已完成的关卡列表。关卡省略时沿用线性顺序，要求上一关已通关。显式 `[]` 表示独立起点。关卡只能引用已声明的关卡。分支汇合时列出全部前置条件。`next` 按声明顺序寻找首个未完成且可玩的关卡，也可直接用 `select` 选择。
- 物品的 `requires` 和 `needs` 默认为空，前者引用已通关的关卡，后者引用已购买的前置物品。`upgrade` 购买即生效，`gear` 需要购买后再装备。全流程有一个共享装备位，换装不重复扣钱。
- `stats` 取关卡、难度、已购升级和当前装备的逐键加总。每项最多 32 个整数键，单个值在 ±1,000,000 以内，整份定义最多 64 种不同的键。具体效果由脚本实现。脚本应校验各个组合仍满足玩法的取值范围。示例中的 `strain` 表示每次干扰降低的稳定度，`rate` 表示每次成功上传的信号量。
- 流程文件至多 256 KiB，支持 1 至 128 个关卡、1 至 16 个难度和至多 64 件物品。首通奖励上限为 1,000,000，价格上限为 128,000,000。调整价格和奖励不会追溯修改过去的收支记录。
- 玩法插件需要 `simulation` 与对象类型 `data`。在插件数据顶层保留空闲的 `flow` 键。启动时工坊只在本局副本中写入参数，示例 [logic.lua](../../examples/gameplay/SignalRun/Plugins/Signal/logic.lua) 同时支持独立试玩。

```lua
local profile = Plugin.data("flow")
local cfg = profile and profile.stats or Plugin.data("standalone")
local hasBuffer = profile and profile.owned.buffer
local equipped = profile and profile.equipped
```

`profile` 还提供 `campaign`、`season`、`stage`、`difficulty`、`tutorial`、`level`、`credits`、`completed`。等级从 1 开始，每首次通关一个站点升一级。`completed` 和 `owned` 是以 ID 为键的布尔表。未装备时没有 `equipped` 字段。脚本使用常规的游戏胜负逻辑，例如 `Mode.finish(winner)`，没有写入档案或直接发奖接口。

### 结构化修改

在 `project.index` 查询目标 `flow.json`，响应包括当前 `spec`、文件 `sha256` 和工程 `revision`。新建时使用 `{"op":"flow","spec":{…}}`。整体替换已有文件时还要把当前文件摘要传给 `expected`。只修改一个数值时可以直接指定稳定的目标 ID。

```json
{
  "op": "set",
  "target": "flow.json/ridge",
  "path": "/reward",
  "expected": 120,
  "value": 140
}
```

难度和物品使用 `flow.json/difficulties/storm` 与 `flow.json/items/antenna` 一类的目标。走 `project.plan`、`project.verify`、`project.apply`，并用单独档位复跑需要确认的战役路径。测试过程中修改工程会改变版本，影响正在结算的任务。

## 进度与恢复

- 窗口提供 `default`、`second` 和 `third` 三个档位。切换成功后，界面在该工程或成品包的输出目录用 `menu-slot.txt` 记住选择。接口调用不读取此偏好，自动化可以另外指定测试档位。
- 缺省档位为 `default`。工程通常把进度保存到 `StudioOutput/Forge/<工程名>/Flows/flow-<id>-v<season>/slot-<slot>/progress.json`，特殊工程名会使用 `ForgeById` 目录。只查询新档位不会创建进度文件。`season` 默认 1，修改不兼容的关卡或物品 ID 时可增加 `season` 建新档。
- 在 `--campaign` 下进度位于程序旁的 `StudioOutput/Players/<包摘要>/Flows/flow-<id>-v<season>/slot-<slot>/progress.json`。同一文件改名不会丢失进度。换成不同内容的新包会建立独立进度。某个档位损坏时可以直接切到其他档位，原始文件会保留。
- 每局启动前校验工程和档位版本，保存唯一票据并独占该档位。另一个工坊进程可以查看进度，不能同时修改同一个档位。收到 `-32009` 或等待超时后先查询 `flow.status`。持续查看运行中状态需用另一个工坊进程，同一服务上的请求串行处理。
- 只有关联的单机进程、地图、战报、脚本健康状态、退出码和启动时的工程版本都通过检查时才结算。每个站点首次胜利发一次奖励，换难度、重复试玩和重复提交同一版本都不会重复领钱。中途退出或异常中断不会继续推演比赛。协调进程丢失后，重新查询会提示中断，可以重试。
- 档案属于本地开发数据。多人不共享进度，也不提供防止本机用户直接改文件的保证。`pack.build` 与工程导出携带流程定义，排除个人档案、输入日志和测试用例。分发时请使用导出内容，保留自己的 `StudioOutput` 在本机。
