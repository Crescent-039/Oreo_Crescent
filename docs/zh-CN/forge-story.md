# 剧情工坊与动态任务

《零号回声》是一关可从头玩到结算的单人样例。南极第十七站刚刚切断中继，三辆运输车请求进站。指挥官要先决定如何接应，再决定把最后一份电力交给谁。

## 先走一遍

- 试玩包里运行 `01-开始战役.cmd`。选「剧情」难度，点「接入电台」。第一次可试「静默接应」和「派车折返」。对白会自动播放，限时选项要亲自点。
- 仓库里的工程位于 `examples/gameplay/Storywatch`。使用支持这些接口的 Oreo 工坊打开工程，或用下文命令打开成品。普通单图试玩适合调试，按难度玩和验证结算请经过战役菜单。
- 单独使用 `.oreopak` 需要配套的 Oreo 工坊、游戏程序、运行库及本机原版《尤里的复仇》数据。地图使用原版雪地地块与物件编号。剧本工程没有附带游戏数据。

| 操作 | 效果 |
| --- | --- |
| J、继续、进入 | 继续当前对白或越过可跳过的场景字幕。决策时直接点选答案。 |
| 自动、手动 | 切换对白的推进方式。重新开启自动后，当前句从完整停留时长开始计时。 |
| 逐字、整句 | 切换文字出现的方式。只影响本地显示。 |
| 跳读 | 走过中间的非必读内容，执行沿途事件和变量修改。遇到选择、未收到的信号或必读内容停下。 |
| 记录、通讯记录 | 查最近六条发言和已发送指令。可翻阅、重听、返回。新来电会把界面带回现场。 |
| 目标栏的减号、加号、页码 | 折叠、展开或翻页。把鼠标放在目标名上可看提示。折叠时仍会收到新目标和结果通知。 |
| 主线、支线标签 | 点击带边框的标签，镜头直接跳到该目标的预设地点。车队目标指向北门，医生支线指向冰隙哨所。进入坚守阶段时镜头会回到防线一次，之后可自由卷屏。 |
| K · 脉冲 | 消耗 45 电力，打击北门附近的追兵。冷却 120 个逻辑帧。 |
| L · 检修 | 消耗 30 电力，修复指挥部和北门附近的己方单位。冷却 90 个逻辑帧。 |

第二次决策的时限是 375 帧，按样例时钟约 12 秒。超时自动加固北门。进入坚守阶段后，保持指挥部存活并归己方所有，至少两辆运输车在 36 秒倒计时结束前到站。林医生是支线，能否接回她会影响结局。手动模式、记录、重听都不会暂停战斗或延长选择时限。结束时请让对白和结局字幕播放完毕，或按提示继续，等工坊收到胜负。

| 难度 | 体验 |
| --- | --- |
| 剧情 | 缩减敌袭、自动检修，坚守阶段有护卫，适合先看剧情。 |
| 标准 | 接应方式决定护卫和追兵波数。合理使用脉冲和检修，保护车队。 |
| 极夜 | 追兵从更近的位置出发，附带重型装甲。可在失败后从战役菜单重试。 |

## 修改第一句对白

1. 用 Edge 或 Chrome 打开 `02-剧情工坊.html`。页面内置一份可试读的工程快照，离线运行。要保留上次的修改，每次打开页面后先点「打开工程」，选 `Mods/Storywatch`，选到含有 `Plugins`、`Maps` 和 `flow.json` 的这一层。
2. 在「剧本」中点第一条祁远的对白 `contact`。右侧是通讯预览。「分支图」会把相连的线性段落折在一起。点卡片看详情，点右侧任一条回到编辑。可拖动画布、切到全部节点、从下拉框定位，或沿着决策与超时箭头移动。
3. 修改文字或插入节点。修改对白后请同时换配音，或者取消该句的配音。保存文本不会合成人声。把自己的 WAV 和 PNG 放在工程根目录，重新打开工程即可选取。音频时长可用于换算对白帧数，自动预留 0.4 秒。
4. 用「从此试读」检查分支。在等信号时可以模拟变量、收到信号或超时。这里预览对话和路由，战斗、镜头、单位行动和结算需要在游戏中看。Ctrl+Z 撤销，Ctrl+Shift+Z 重做。
5. 看「检查剧本」。错误会阻止保存。提示用于指出未连接的节点、配音可能被截断、外部事件等情况。首次保存由浏览器请求文件夹写入权限。Ctrl+S 只写更改过的 JSON，保存时复查磁盘内容并回读。若文件被外部修改，先导出副本并比对，再重新打开工程。
6. 运行 `03-构建并试玩.cmd`。工坊将源工程编译、验包并打开新包。原来的 `Campaigns/PolarEcho.oreopak` 始终保留。`04-打开原生工坊.cmd` 打开源工程，`05-静音试玩.cmd` 打开原版示例并关闭声音。
7. 双击 `06-导出战役包.cmd` 可单独导出，不启动游戏。新包放在 `Builds`，名称带内容摘要。对方已有配套程序和原版游戏数据时，只需传这份文件。试玩包原有的战役不会被覆盖。

浏览器没有目录写权限时，使用「导入导出」逐一保存对应的 JSON。完整副本包含四份编辑文档，其余头像、语音、地图和 Lua 仍保存在项目文件夹。迁移整个项目时请复制完整的工程文件夹。

## 工程分工

| 文件或目录 | 由谁读取 | 可改内容 |
| --- | --- | --- |
| `flow.json` | 原生工坊 | 战役名、难度、关卡简报、地图与菜单。当前编辑页操作第一关。 |
| `Maps/polar.map` | 游戏 | 雪地基地、道路、哨所、照明、初始单位、路径点。 |
| `Plugins/Radio/game.json` | `story.radio` | 角色、语音清单、起点、变量、演出节点。 |
| `Plugins/Radio/ui.json` | 本地 HUD | 控件布局、头像文件、按键。编辑器会维护头像控件。 |
| `Plugins/Goals/game.json` | `story.goals` | 目标名、说明、顺序、进度及计时方式。 |
| `Plugins/Beacon/logic.lua` | `ice.beacon` | 十七站专用的开局、刷兵、资源、路线、救援和结算。 |
| `Acceptance/*.json` | 原生工坊 | 玩家输入、控件和属性检查、分辨率、抓帧点。 |

复用时复制 `Radio` 与 `Goals` 两个插件目录，以及它们用到的根目录媒体。在你的关卡插件声明依赖。把地图相关行为留在关卡插件。要为另一关改写战斗逻辑，请同时调整 `flow.json` 的 `plugin` 和依赖关系。

```toml
[dependencies]
"story.radio" = "^1.0"
"story.goals" = "^1.0"
```

## 剧本格式

`Plugins/Radio/game.json` 顶层 `files` 是根目录资源清单，`hud` 是演出数据。`hud.start` 指向首节点，`auto` 开启自动继续。样例用 `typingMs=42` 控制逐字间隔、`frameMs=32` 换算界面倒计时。目标插件的 `frameMs` 应与它相同。修改帧长数据不会改变引擎速度。实际用时受游戏速度影响。

`cast` 支持 1 到 12 名角色。姓名最多 6 字，身份最多 16 字。`portrait` 指向 `ui.json` 中图片控件的编号，无头像时显示呼号。`color` 使用六位十六进制颜色值。节点、信号、变量和角色的编号以英文字母开头，可包含数字、字母、点、下划线和短横线，最长 48 个字符。

节点可有 1 到 512 个。每一项有唯一 `id` 和 `op`。除选择与结束外，均有 `next`。列表上下移动只更改排列，执行顺序由连接决定。插入到已有单条后继的节点时会自动接线。对选择节点请直接修改各个选项的目标。

| op | 用途与字段 |
| --- | --- |
| `line` | 对白。`who` 对应角色，`text` 一句最多 60 字，不手动换行。`voice` 和 `frames` 可选。自动继续默认 90 帧。 |
| `choice` | 决策。字段与对白类似，`options` 含 2 或 3 组 `text` 和 `to`。两项时每项最多 10 字，三项时最多 7 字。限时要同时填 `frames` 与从 1 开始的 `default`。 |
| `card` | 场景字幕。`caption`、`title`、`text` 上限依次是 18、14、23 字，`frames` 为显示时长。 |
| `cue` | 广播 `name` 以及可选 `data`。关卡插件决定实际效果。跳读经过时照常发出。 |
| `set` | 把整数 `value` 写入 `var`。可在 `hud.flags` 预设初值。 |
| `branch` | `var` 等于 `value` 时走 `next`，否则走 `otherwise`。未设置的变量按 0 读取。 |
| `pause` | 等待 `frames` 个逻辑帧，隐藏对话框。 |
| `await` | 等待 `signal`，可设置 `frames` 与 `timeout`。先到的同名信号会保留一次，消费后清除。 |
| `end` | 结束当前演出，取下一段排队内容。战役胜负由关卡脚本另行提交。 |

`frames` 为 1 到 54000 的整数。对白、场景字幕、等待可设 `required=true`，使跳读在此停下。必读对白仍可手动继续。对白、决策和场景字幕可加 `camera`。例如 `{"waypoint":4}` 直接切到路径点 4，`{"waypoint":4,"speed":3}` 平移过去，速度范围 0 到 4。编辑器会读地图的 `[Waypoints]`。切换地图后要复查点位和关卡脚本内的实际坐标。

## 从头写一段演出

在独立工程中可以用下列内容替换 `Plugins/Radio/game.json`，再由自己的关卡插件调用 `radio.play()`。本段不依赖配音。角色没有指定头像时显示姓名。保留十七站原关卡时请勿整体覆盖原剧本，它还要接收战斗结果。

```json
{
  "files": [],
  "hud": {
    "start": "hail",
    "frameMs": 32,
    "typingMs": 42,
    "auto": true,
    "cast": { "duty": { "name": "值班员", "role": "电台", "color": "#82E5D4" } },
    "nodes": [
      { "id": "hail", "op": "line", "who": "duty", "text": "北门收到一串短波。", "frames": 100, "next": "ask" },
      { "id": "ask", "op": "choice", "who": "duty", "text": "需要应答吗？",
        "options": [{ "text": "接通", "to": "reply" }, { "text": "保持静默", "to": "end" }],
        "frames": 250, "default": 2 },
      { "id": "reply", "op": "cue", "name": "listen", "next": "wait" },
      { "id": "wait", "op": "await", "signal": "received", "frames": 300, "timeout": "end", "next": "answer" },
      { "id": "answer", "op": "line", "who": "duty", "text": "频道清晰。", "next": "end" },
      { "id": "end", "op": "end" }
    ]
  }
}
```

下面的关卡脚本示范一次延迟回执。使用示例任务表中的 `reply`。实际战斗可在检查到单位入区、触发器完成或建筑被占领时调用 `radio.signal`。同一插件已有 `on_start`、`on_frame` 时，把内容放进原回调，避免覆盖。

```lua
local radio = Plugin.require("story.radio")
local goals = Plugin.require("story.goals")
local replyAt

Events.listen("story.radio", "cue", function(event)
    if event.name == "listen" then
        goals.change{id="reply", op="start"}
        replyAt = event.frame + 60
    elseif event.name == "objective" then
        goals.change(event.data)
    end
end)

function on_start()
    radio.play()
end

function on_frame(t)
    if replyAt and t >= replyAt then
        replyAt = nil
        goals.change{id="reply", op="done"}
        radio.signal("received")
    end
end
```

### 关卡调用接口

| 调用 | 行为 |
| --- | --- |
| `radio.play(id)` | 从给定节点开始一段演出。省略编号用默认起点。忙时加入队列，最多排 16 段，队列满返回假。 |
| `radio.interrupt(id)` | 终止当前段并清空原队列。传入编号可立即切换到紧急演出。处理当前转换时拒绝重入，在后续逻辑帧调用。 |
| `radio.signal(name)` | 置位一次对应信号。 |
| `radio.set{var="saved",value=1}`、`radio.get("saved")` | 在战斗与剧本之间交换整数状态。 |
| `radio.status()` | 返回 `node`、`scene`、`serial`、`busy`、`queued`。 |

通过 `Events.listen("story.radio", 事件名, 回调)` 订阅。`page` 有当前编号、场景、发言者及序号。`choice` 有决策编号、从 1 开始的 `slot` 和下一节点 `to`。`cue` 有 `name`、`data`、`id`、`scene`、`frame`、`skipped`。`ended` 有场景与结束原因 `complete` 或 `interrupted`。

长跳读按每个逻辑帧最多 16 次转换处理。连续转换超过 2048 步会报错，给循环加入明确的等待、选择或结束出口。玩家提交继续和选择时会核对发言序号和指挥席，防止旧按钮误触下一页。

### 动态目标

在「任务 → 战场定位」勾选镜头并选择地图路径点，会把编号存入目标的 `waypoint` 字段。去掉这个字段后，分类标签只显示文字。定位采用固定地点，不能自动追踪移动中的单位。

`Plugins/Goals/game.json` 的 `hud.goals` 最多 20 项，每页显示 4 项。`kind` 填 `main` 或 `side`，`title` 最多 9 字。`hint` 是悬浮说明。普通计数任务设置 `max`，达到上限后自动完成。`manual=true` 保留实际进度，等待关卡逻辑明确提交完成或失败。计时任务设置 `timer=true` 与秒数 `max`，到期默认完成，`failOnTimeout=true` 改为失败。计时任务不能同时使用手动结算。

```lua
goals.change{id="convoy", op="start"}
goals.change{id="convoy", op="add", value=1}
local convoy = goals.get("convoy")
if convoy.state == "active" and convoy.value >= 2 then
    goals.change{id="convoy", op="done"}
end
```

`start` 只接收隐藏目标。`restart` 重置进度与时限。`hide` 清除显示和计时。`set` 与 `add` 只适合进行中的非计时任务。`done`、`failed` 结束目标。可查询 `hidden`、`active`、`done`、`failed` 四种状态。`Events.listen("story.goals","changed",fn)` 收到 `id`、`state`、`previous`、`value`、`max`、`frame`。

也可在剧本里插入 `cue`，设置 `name="objective"`，例如 `data={"id":"convoy","op":"add","value":1}`。上面示例与十七站脚本都包含事件转接。不要让两个位置重复统计同一辆到站的车。

### 修改十七站时保留的关系

- `contact` 开启回复任务，`lost` 是失败时强制切入的段落。编辑器可调整图内连线，Lua 中直接写下的编号还需同步改。
- `light` 与 `patrol` 确定路线，`dispatch` 发车并启动战斗。发车 135 帧后关卡发出 `knock`。`rescue` 与 `reinforce` 消费选择结果，`stand` 开启坚守。胜利时关卡写入 `saved` 并发出 `clear`，剧本还会读取 `route`。最后由 `victory` 或 `defeat` 调用胜负结算。
- 五个任务编号为 `reply`、`hold`、`convoy`、`doctor`、`snow`。保留 `snow` 为到期成功的计时器，保留 `convoy` 的手动结算。技能、追兵、护卫、三辆车和接应判定都在 `Plugins/Beacon/logic.lua`。
- 自定义关卡可换掉整套 `ice.beacon` 逻辑。改完请同步调整 `Acceptance` 里依赖的台词、编号、按钮参数和时间点，先验收源工程，再检查成品的结算与重开。

## 配音、界面与运行边界

项目根目录放独立的 WAV 普通文件，文件名限英文、数字、下划线、点和短横线，最长 96 个字符，不能以点开头或含连续两点。不要使用子目录、绝对路径和符号链接。格式为 PCM 16 位、单或双声道、8–48 kHz，每句最长 30 秒、最大 4 MiB。插件 `files` 总计最多 256 项，另受工程总大小限制。配音未声明时不能被 `UI.voice` 播放。音频无法解码时仍可读字幕，演出按原时间推进。

工坊默认静音。交互启动时可在本次进程环境中设 `OREO_STUDIO_VOICE_VOLUME` 为 0 到 100 的整数。试玩包的前台入口默认 82。该设置控制游戏语音通道，声音和音乐音量仍为零。自动验收、后台测试均强制静音。重听或切换对白会替换当前剧情语音，其他 HUD 的停止请求不会切断正在播放的这句。

这套系统用现有的插件依赖、命令、事件、视图、资源、地图动作、行为树和战役进度。SDK 的新增部分只解决界面需要随状态更新、读取展示数据、播放语音和跨插件验收的限制。

| 接口 | 规则 |
| --- | --- |
| `UI.content` | 在表现脚本中读取本插件的 `game.json.hud` 副本。只放可公开给玩家的演出资料。 |
| `UI.onChange(binding, fn)` | 初始化时注册最多 24 个不重复的绑定。首次取值及后续变化时调用 `fn(value, previous, ctx)`。支持 `global.*`、`house.*`、`unit.*`、`frame`、`selection`、`health`、`strength`。 |
| `UI.onUpdate(ms, fn)` | 每个 HUD 只可注册一个计时器，间隔 20 至 60000 毫秒。`fn(ctx)` 得到 `ms`、`frame`、`house` 和 `selection`。 |
| `UI.voice(file)` | 使用当前插件声明的本地语音。空字符串停止本 HUD 的对白。 |
| 验收输入的 `plugin` | 单个控件步骤可指定目标插件。一个脚本可以先点击对话框，再读任务和战斗状态。 |

表现回调只更新已有控件和本地语音，不能提交模拟命令。逻辑计时、选择是否有效、任务与胜负全部由模拟插件处理。本例限定单人。测试覆盖的是关卡结束后的战役进度重开，不承诺对局中途存读档、多人同步或旧版客户端兼容。

## 开发与复测

在仓库根目录生成单文件编辑器并检查编辑模型。

```powershell
python -B tools/story_workshop/build.py --output story.html
node --test tools/story_workshop/test_model.cjs
python -B -m tools.forge_schema --check
```

构建游戏和工坊后，在准备好的独立单机目录放置两个程序、运行库、配置以及 `Mods/Storywatch`。`VERA.INI` 和 `RA2MD.ini` 中设 `VoiceVolume=0`、`SoundVolume=0`、`ScoreVolume=0`、`MusicVolume=0`、`InGameMusic=no`。在仓库根目录运行回归。报告路径应为新的目录。

```powershell
python -B -m tools.story_workshop.verify_campaign --install "D:/GPT/GameTest/Oreo/StorySolo" --data "D:/GPT/GameTest/Oreo/StoryRetail" --output "D:/GPT/results/Oreo-Story/Reports/local-check"
```

回归先检查工程里的六组 HUD 操作，再二次打包比对，并从成品运行标准、剧情、极夜和限时回退路线。每条路线使用独立测试档位，重开工坊核对进度。`Tools/Build-Story.ps1` 可在单独的试玩目录做一次打包，附加 `-Play` 打开前台战役菜单，附加 `-Export` 另存到 `Builds`。
