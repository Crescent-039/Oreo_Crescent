# 剧情工坊与动态任务

《零号回声》是一部三关单人战役，源工程为 `Mods/PolarChronicle`。南极第十七站刚刚切断中继，三辆运输车请求进站。指挥官要先决定如何接应，再决定把剩余的电力交给谁。后两关会用到车队和林医生的去向。本文用保留的十七站单关工程 `Mods/Storywatch` 讲解基础插件和共享编辑。

制作新战役请先读[排练台与 Lua 指令手册](forge-story-live.md)。运行 `00-启动排练台.cmd` 能直接从源文件开局、设断点和导出分关脚本。以下指南继续说明基础对白、动态任务和战场编排。

## 先走一遍

- 试玩包里运行 `01-开始战役.cmd`。选「剧情」难度，启动第一关。第一次可试「静默接应」和「派车折返」。对白会自动播放，限时选项要亲自点。
- 仓库里的工程位于 `examples/gameplay/Storywatch`。使用支持这些接口的 Oreo 工坊打开工程，或用下文命令打开成品。普通单图试玩适合调试，按难度玩和验证结算请经过战役菜单。
- 单独使用 `.oreopak` 需要配套的 Oreo 工坊、游戏程序、运行库及本机原版《尤里的复仇》数据。地图使用原版雪地地块与物件编号。剧本工程没有附带游戏数据。

| 操作 | 效果 |
| --- | --- |
| J、继续、进入 | 继续当前对白或越过可跳过的场景字幕。决策时直接点选答案。 |
| 自动、手动 | 切换对白的推进方式。重新开启自动后，当前句从完整停留时长开始计时。 |
| 逐字、整句 | 切换文字出现的方式。只影响本地显示。 |
| 长按 Esc 约 0.65 秒 | 电影模式下跳过当前段。提前松开或切出窗口会取消。也可点右上角的跳过按钮。 |
| 跳读 | 走过中间的非必读内容，执行沿途事件和变量修改。遇到选择、未收到的信号或必读内容停下。 |
| 记录、通讯记录 | 查最近六条发言和已发送指令。可翻阅、重听、返回。新来电会把界面带回现场。 |
| 目标栏的减号、加号、页码 | 折叠、展开或翻页。把鼠标放在目标名上可看提示。折叠时仍会收到新目标和结果通知。 |
| 主线、支线标签 | 点击带边框的标签，镜头定位到当前己方目标或预设地点。护送任务跟随未进站的车辆，医生支线在派车后指向救援车。进入坚守阶段时镜头会回到防线一次，之后可自由卷屏。 |
| 首关 K · 脉冲 | 消耗 45 电力，打击北门附近的追兵。冷却 120 个逻辑帧。 |
| 首关 L · 检修 | 消耗 30 电力，修复指挥部和北门附近的己方单位。冷却 90 个逻辑帧。 |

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
6. 从 `00-启动排练台.cmd` 进入排练台，选择刚才修改的 `Storywatch`，点击「从源文件启动」查看改动。可在同一页面「导出战役包」。`04-打开原生工坊.cmd` 用于查看基础插件。
7. 三关工程 `PolarChronicle` 有独立的源文件。用排练台的「源文件」修改，在「战役 → 本关试读」查看本关分支和文字。`03-构建并试玩.cmd` 和 `06-导出战役包.cmd` 都针对三关工程。新包保存在 `Builds`，名称带内容摘要。`05-静音试玩.cmd` 打开随包的固定成品。

浏览器没有目录写权限时，使用「导入导出」逐一保存对应的 JSON。本例的完整副本包含五份编辑文档（旧工程未装战场编排时仍是四份），其余头像、语音、地图和 Lua 仍保存在项目文件夹。迁移整个项目时请复制完整的工程文件夹。

## 工程分工

| 文件或目录 | 由谁读取 | 可改内容 |
| --- | --- | --- |
| `flow.json` | 原生工坊 | 战役名、难度、关卡简报、地图与菜单。首页编辑第一关，战场编排的「关卡设置」可切换其他关。 |
| `Maps/polar.map` | 游戏 | 雪地基地、道路、哨所、照明、初始单位、路径点。 |
| `Plugins/Radio/game.json` | `story.radio` | 角色、语音清单、起点、变量、演出节点和气泡。 |
| `Plugins/Radio/ui.json` | 本地 HUD | 控件布局、头像文件、按键。编辑器会维护头像控件。 |
| `Plugins/Goals/game.json` | `story.goals` | 目标名、说明、顺序、进度、计时方式和战场标记。 |
| `Plugins/Tactics/game.json` | `story.tactics` | 各关的区域、路线、演员、动作、事件与开场节点。 |
| `Plugins/Beacon/logic.lua` | `ice.beacon` | 十七站专用的开局、刷兵、资源、路线、救援和结算。 |
| `Acceptance/*.json` | 原生工坊 | 玩家输入、控件和属性检查、分辨率、抓帧点。 |

复用整套演出时复制 `Radio`、`Goals`、`Tactics` 三个插件目录，以及它们用到的根目录媒体。只用原有对白和目标时可省略 `Tactics` 和对应依赖。在你的关卡插件声明依赖。把地图相关行为留在关卡插件。要为另一关改写战斗逻辑，请同时调整 `flow.json` 的 `plugin` 和依赖关系。

```toml
[dependencies]
"story.radio" = "^1.0"
"story.goals" = "^1.0"
"story.tactics" = "^1.0"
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

## 给一段对白加分镜

在「剧本」点中祁远的第一句对白，向下滚到「分镜与环境」。镜头轨上的 0、109、222 是相对这句对白开始的逻辑帧。点 109，把「横向偏移」改为 −80，再把「进入此帧」改为「减速」。切到环境轨的 105，把降雪密度改为 80。保存后，在排练台选择刚修改的 `Storywatch` 并从源文件启动，即可查看车队居中方式和雪势的变化。

- 「＋ 添加」在当前键和下一键之间插入，末尾有余量会先补到末尾。「删除」移除选中键。起点始终为第 0 帧。
- 「匹配时长」根据配音决定对白的停留时间。「适配时长」按比例拉伸两条轨道的关键帧。显示红色错误时，先检查轨道是否超出时长。
- 关卡中的时间由模拟帧驱动。样例按每帧 32 毫秒编排，约每秒 31.25 帧。手动停留超过轨道时长时，镜头和天气会自动退出，对白仍可继续。
- 节点的播放模式可以在「单次定位」「电影演出」「战场引导」「无线电」间切换。改回单次定位会移除两条轨道，切到无线电会移除镜头轨。误切可用 Ctrl+Z 恢复。

| 模式 | 玩家看到的内容 |
| --- | --- |
| 单次定位 | 沿用原来的 `camera`，只定位一次。 |
| 电影演出 `movie` | 全幅画面保留演出控件，暂时隐藏普通侧栏和任务栏，拦截战场指令。用于对白和场景字幕。 |
| 战场引导 `guide` | 保留战场与任务操作。玩家主动卷屏或缩放就交还镜头，环境轨可继续。用于回到北门、提示支线位置。 |
| 无线电 `radio` | 保留当前视角，可单独设置环境变化。适合战斗中的紧急插播。 |

### 《零号回声》的开场节奏

| 时间 | 节点 | 调度 |
| --- | --- | --- |
| 0–4.03 秒 | `polar` | 黑场出地名，穿过风雪抵近心灵中继。紫色灯光衰减，信号出现短时错位、震动和闪光。 |
| 4.03–11.14 秒 | `contact` | 跟随车队第二辆运输车，祁远报告耳边的声音消失。 |
| 11.14–18.40 秒 | `silence` | 切到十七站指挥部，镜头向外拉，陆霁核对人数。 |
| 18.40–26.24 秒 | `manifest` | 从运输车转向北门。撤下黑边，恢复进入演出前的缩放。 |
| 26.24 秒起 | `route` | 显示「点灯引路」和「静默接应」。按选择执行关卡事件，天气逐步恢复。 |

中继熄灯是局部色彩效果，画面上的断电不消耗玩家电力。单位移动、路线选择、资源与任务判定仍由 `ice.beacon` 和其他逻辑插件负责。片头跳读只走到第一处选择。

### 轨道格式

在 `Plugins/Radio/game.json` 的可见节点上设置 `shot`。单次定位和分镜轨道二选一。下面的片段申请 120 帧的引导镜头，先看目标，再平移回北门。镜头和雪势各自使用一条轨道。

```json
{
  "mode": "guide",
  "frames": 120,
  "keep": true,
  "camera": [
    {"at": 0, "waypoint": 2, "subject": 1, "zoom": 140},
    {"at": 110, "waypoint": 4, "playerZoom": true, "curve": "out"}
  ],
  "filter": "polar-signal.wgsl",
  "weather": [
    {"at": 0, "ambient": 80, "snow": 120, "wind": 45, "args": {"veil": 65}},
    {"at": 118, "ambient": 100, "snow": 0, "args": {"veil": 0}}
  ]
}
```

每条轨道可省略，填写时支持 1 到 64 个关键帧。相对帧 `at` 从 0 开始，严格递增，不超过分镜时长。时长取 `shot.frames`，未填写则沿用节点时长，再缺省取 90，范围 1 到 5400。过渡由到达的关键帧决定，`smooth` 平滑、`linear` 匀速、`in` 加速、`out` 减速、`cut` 直切。要停住可以再插一个同值键。

| 镜头字段 | 意义 |
| --- | --- |
| `waypoint` | 每个镜头键必填。跟随单位缺失时回到这个路径点。 |
| `subject` | 可选 1–4。关卡逻辑在播放前用 `radio.subject{slot=1,unit=unitId}` 绑定。使用 0 作为 unit 解除绑定，下个分镜生效。 |
| `x`、`y` | 相对于跟随点的世界像素偏移，右、下为正，范围 −4096 到 4096。 |
| `zoom`、`playerZoom` | 50–400%，默认 100%。勾选玩家缩放后，插值至演出前的本机缩放。 |
| `keep` | 分镜级开关。结束时保留落点，缩放仍恢复。未勾选会恢复进入前视角。 |

环境键留空的字段沿用上一键。第一键未填时使用中性值。可用 `hud.skies` 给一组环境值命名，键内以 `sky` 选择，再用同名字段逐项覆盖。例子有 `returning` 和 `clear`。给其他节点复用时要同时选择相应滤镜。

| 环境字段 | 范围与含义 |
| --- | --- |
| `ambient`、`tint` | 画面亮度 0–200%，色调 −100 到 100。负值偏冷，正值偏暖。 |
| `fade`、`bars` | −100 全黑、0 正常、100 全白。上下黑边分别占画面高度的 0–220‰，只用于电影。 |
| `snow`、`speed`、`wind`、`size` | 雪量 0–200%，速度 0–300%，方向 −180 到 180 度，大小 25–200%。 |
| `shake` | 震动幅度 0–32 像素。需要短促冲击时，前后各放一个 0。 |
| `args` | 一条轨道最多控制 7 个参数。0–100 表示在各自滑条范围内的百分比。极夜失联提供 `veil` 风雪雾幕、`power` 中继熄灯、`pulse` 信号干扰、`vignette` 暗角。 |

`filter` 只接受本地 `RenderFilters` 下的 WGSL 文件名。文件名最多 96 个 ASCII 字符，不能含路径、连续的点或以点开头。战役包不会把任意着色器写入游戏目录。分发示例时请连同配套程序和 `RenderFilters` 目录一起复制。可选滤镜缺失时保留对白、任务与镜头。演出独立使用临时参数，不保存到玩家图形预设。

自写 HUD 可在 `UI.onChange` 或 `UI.onUpdate` 里调用 `UI.scene(shot)`，以 `follow` 传入单位编号，预先把环境预设展开成数值。可选的 `start` 使用逻辑层发出节点时的 `vera.frame()`。HUD 在这一帧提交后刷新，如果要在界面里逐帧对齐，使用 `max(0, ctx.frame - 1)` 对比起点。相邻的电影镜头会延续正在按住的 Esc。`skip` 填可见的跳过按钮编号，`UI.scene{mode="stop"}` 让出当前轨道。当前样例用于单机战役，录像回放、观察者和联机均不接管镜头。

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
| `radio.subject{slot=1,unit=unitId}` | 绑定下一镜的跟随目标，支持 4 个槽位。 |
| `radio.play(id)` | 从给定节点开始一段演出。省略编号用默认起点。忙时加入队列，最多排 16 段，队列满返回假。 |
| `radio.interrupt(id)` | 终止当前段并清空原队列。传入编号可立即切换到紧急演出。处理当前转换时拒绝重入，在后续逻辑帧调用。 |
| `radio.signal(name)` | 置位一次对应信号。 |
| `radio.set{var="saved",value=1}`、`radio.get("saved")` | 在战斗与剧本之间交换整数状态。 |
| `radio.status()` | 返回 `node`、`scene`、`serial`、`busy`、`queued`。 |

通过 `Events.listen("story.radio", 事件名, 回调)` 订阅。`page` 有当前编号、场景、发言者及序号。`choice` 有决策编号、从 1 开始的 `slot` 和下一节点 `to`。`cue` 有 `name`、`data`、`id`、`scene`、`frame`、`skipped`。`ended` 有场景与结束原因 `complete` 或 `interrupted`。

长跳读按每个逻辑帧最多 16 次转换处理。连续转换超过 2048 步会报错，给循环加入明确的等待、选择或结束出口。玩家提交继续和选择时会核对发言序号和指挥席，防止旧按钮误触下一页。

### 动态目标

在「任务 → 战场定位」勾选镜头并选择地图路径点，会把编号存入目标的 `waypoint` 字段。去掉这个字段后，分类标签只显示文字。开启标记会同时开启战场定位。点击分类标签优先定位到关卡绑定的己方单位，否则定位到该路径点。关闭战场定位也会移除标记。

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

## 战场气泡对白

打开「气泡」，选「北门哨兵」修改短句和强调色，右侧直接看样式。切到「剧本」选 `route`，在「战场气泡」选择刚才的短句。点击旁边的「编辑」可回到它的发言位置和时长，右侧的「关联节点」可以跳回剧本。

- 选「跟随单位」时，气泡随说话人移动。示例的 1 号槽是第二辆运输车，2 号槽是北门哨兵，3 号槽是救援车。未绑定时跳过。每次发言记下当时的单位，换绑不会把旧对白挪到新单位上。
- 选「固定路径点」时，适合给哨所、建筑附近或无线电信号配一句话。比如 `knock` 挂在 5 号路径点。
- 「对白」和「选择」可以边播电台边显示另一人的短句。「事件」可以立刻触发气泡并继续后续剧情。「等待」可以在无电台对白时让一条短句单独停留。等待长度控制下个节点何时开始，气泡时长控制文字何时消失。
- 气泡不会停止战斗、占用语音、写入电台历史或接收鼠标。电影过场、画面外或视野不可见时隐藏，时间仍在走。跳读时省略沿途的气泡，必读或需要选择的节点正常显示。
- 正文最多 48 字，程序自动换行。发言人可留空，最多 10 字。显示 1 到 5400 逻辑帧，默认 100 帧。样例每帧 32 毫秒，100 帧约 3.2 秒。`lift` 是优先上移的像素数，范围 0 到 180，空间不足会避让。

`Plugins/Radio/game.json` 的 `hud.bubbles` 可存 128 条。每个编号唯一，只填 `subject` 或 `waypoint` 之一。

```json
[
  {"id":"gate","subject":2,"speaker":"北门哨兵","text":"看见车灯了。开门吗？","frames":116,"lift":34,"color":"#84ECE2"},
  {"id":"knock","waypoint":5,"speaker":"冰隙哨所","text":"还有人听得见吗？","frames":92,"color":"#FFA48E"}
]
```

在节点加 `"bubble":"gate"`，或从关卡脚本调用。后者适合车辆到站、伤亡、进入警戒区等由游戏状态决定时机的情况。脚本里写死的气泡编号需要与库同步维护。

```lua
radio.subject{slot=2, unit=pilot}
radio.bubble("gate")
-- 任务结束或需要清场时
radio.bubble("")
```

每次发言只更新展示数据。同一个单位或同一个点的新句替换旧句，最多四处并发，满额后优先替换最早到期的一句。未找到编号时返回 `false`。不要每帧重复触发同一句。

## 战场目标标记

「任务 → 战场标记」里可选前往、防守、护送、救援、攻击、通讯六种图标。打开「离开屏幕后在边缘指引方向」可显示八方向箭头。若选择数值或计时任务，还能勾选进度。简称默认取任务名，普通标记最多 14 字，带进度时最多 5 字。

```json
{"id":"convoy","title":"护送车辆进站","kind":"main","waypoint":4,"max":3,"manual":true,
 "marker":{"icon":"escort","text":"护送","color":"#FFD38F","progress":true,"edge":true,"lift":32}}
```

```lua
goals.change{id="convoy", op="start"}
goals.track{id="convoy", unit=leadTruck}
-- 换领队时再调用一次 track。解除绑定，恢复到固定路径点
goals.track{id="convoy", unit=0}
```

只有进行中的任务显示标记。任务栏折叠、翻页不会隐藏标记。标记跟着单位移动，单位不可见或失效时，标记和方向箭头都会暂时消失。显式清空绑定后才回到预设路径点。完成、失败或隐藏后自动撤下。点击任务栏的分类标签可以定位，直接点标记仍把鼠标操作交给战场。

### 在自己的界面插件里画标注

`UI.callouts` 仅供 `UI.onChange` 或 `UI.onUpdate` 的表现回调使用。一次替换本插件的完整列表，传空表清除。没有调用时保留原列表，按逻辑帧判断是否过期。发言与标记都不允许携带指令。

```lua
UI.onChange("global.active",function(value)
    if value==0 then UI.callouts{} return end
    UI.callouts{
        {id="line1",kind="bubble",waypoint=4,speaker="北门哨兵",
         text="看见车灯了。开门吗？",color="#84ECE2",frames=116,lift=34},
        {id="lead",kind="marker",waypoint=4,bind="global.vehicle",text="护送",
         icon="escort",color="#FFD38F",edge=true,lift=32}
    }
end)
```

每个 HUD 一次最多提交 24 条，编号在列表内唯一。可用 `object` 直接指定单位，或用 `bind` 读本插件的 `global.*` 绑定。后者可同时指定绑定为 0 时的路径点。若传 `start`，它对应 `vera.frame()` 的发言时刻。未指定时由主机记录本次提交帧。标记默认持续，气泡默认 100 帧。多插件同时提交时，最多取前 48 个有效候选，绘制最多 24 条可见标注，空间不足时优先保留气泡。可见性和屏幕坐标只由本机渲染时计算。

单次定位可在界面观察回调中调用 `UI.scene{mode="focus",camera={{at=0,waypoint=4,follow=unitId}}}`。它使用当前玩家的存活单位，失效时回到路径点，电影过场中忽略请求。不要额外设置帧长、轨道或滤镜。

## 按关卡编排战场

从「战场编排」进入。顶部切关，左边选标绘、演员、动作或事件，右边编辑。中间读取当前地图的路径点，拖动平移、滚轮缩放。「定位」可以框住正在编辑的区域、路线、动作落点或事件关联范围。关掉「全部标绘」能单独检查选中项。下方可跳到关联的演员、动作、目标和气泡。

### 从一关扩展成战役

1. 在「关卡设置」点「复制为后续关卡」，输入新编号，如 `ridge`。这会复制战场配置，保留原关引用的地图、剧本节点、角色媒体和目标库。两个关卡可以分别改动战场配置。要做不同开场，先在剧本里建新节点，再给新关指定开场节点。十七站脚本会在所有采用它的关卡中引用同一组关键演员、动作和接应区，编辑器会保护这些编号。
2. 新地图放进工程的 `Maps` 目录，重新打开工程。在「地图」中选择它，更新简报、战役目标和奖励。检查标绘与移动动作使用的路径点，再核对初始单位、所属方和关卡脚本。复制关卡不会自动生成新地图、刷兵和胜负逻辑。
3. 「通过上一关」按战役顺序开放。「直接开放」适合教程或支线。「完成指定关卡」需要勾选的前置关卡全部完成。例如第二、三关都要求完成第一关，第四关同时要求完成第二、三关。前置只能选排列在当前关之前的关卡。复制末关默认跟随上一关，从中间某关复制则默认把来源关卡设为前置，适合添加支线。
   多关战役进入「关卡设置」会显示解锁关系图。沿箭头向下看，金色是当前关，绿色是本关前置，蓝色是后续关。点卡片切换，滚轮缩放，拖动空白处平移，点「定位」回到所选关。超过 384 条关联时仅画本关的直接连线，可按左侧搜索结果跳转。点「查看地图」核对本关路径点。
4. 从「查看开场对白」跳转到剧本时，路径点参考地图自动切到对应关。共享段落可在右侧选参考地图，这项只切换预览。编辑器按每关开场和可到达的分支核对分镜、镜头与气泡。关卡 Lua 直接唤起的独立段落仍需自行核对。
5. 保存时重读磁盘、检查引用和容量。新地图还应实际试玩，尤其检查建筑占用、寻路、桥梁和视野。中间的示意图只按格坐标投影，未读取地形高度和障碍。关卡通关、重开和奖励需要通过战役菜单验收。
6. 关卡编号请使用小写字母开头，后续只用小写字母、数字、下划线或短横线。其他编排编号以英文字母开头，最长 48 个字符，后续可用字母、数字、下划线、点或短横线。已在外部 Lua 中使用的编号要保持稳定。编辑器能更新结构化引用，无法识别外部脚本拼出的任意字符串。

`flow.json` 记录关卡顺序和开放条件。`Tactics/game.json` 的 `hud.sheets` 按关卡编号存放开场节点与标绘。`act_关卡编号` 存演员和动作，`events_关卡编号` 存事件。可以在不同关重复使用 `lead` 等内部编号。加载时只取本关所需的逻辑配置。剧本、气泡、目标和关卡脚本仍为工程共享资源，修改共享内容会影响所有引用它的关卡。

### 区域与引导路线

- 圆形区域用一个路径点作圆心，半径 1 到 24 格。矩形用两个对角点，包含两侧边界，每边最多 48 格。`intake` 使用 42、43 号点，运输车和医生共用这一个交接区做进站判定。调整这两个点就能一起改显示和判定。
- 选引导路线后依次点图上的路径点，每条 2 到 16 个。选中右侧序号再点图可替换，支持调序、追加和反转。`inbound` 指引运输车从外哨进站。路线只提示行进方向，实际寻路由移动命令和游戏引擎处理。
- 「目标进行时显示」在接到任务时亮起，完成、失败或离开激活状态时撤下。「手动或事件控制」适合救援车启程后才显示的 `return`。「只做判定，不绘制」适合伏击线，如 `fence`。隐藏判定只有圆形和矩形可用。
- 可改颜色、不透明度和动态效果。地面标绘随镜头、缩放和坡地投影，按本地视野裁剪。图层是否绘出不参与到达、触发或胜负判断。

### 编排单位动作

1. 在「演员」定义角色。开局单位可按类型、所属范围和序号查找。`second` 表示第一位人类玩家的第二辆 `TRUCKA`。动态生成单位请选脚本绑定，创建后调用 `tactics.bind`。单位换主、阵亡和换绑会使旧引用失效。不要用两个名字绑定同一辆车。
2. 在「动作」加入演员，按顺序添加步骤。移动、攻击移动和撤往安全点可选同一点、沿 X 展开、沿 Y 展开、对角纵列或楔形。选中移动步骤可看各车落点。间距 1 到 5 格，演员次序决定站位。撤退要显式指定安全点。
3. 移动等待仍有效的成员到达各自落点，横纵分别允许偏差 0 到 8 格。默认容差 1 格、超时 900 帧，默认在每 90 帧的检查点补发未到达者的命令。重发填 0 可交还更多操作权。转向、警戒和指定攻击只下令，下一步不等攻击目标死亡。需要停留时加「原地等待」，它延迟下一步，若要停止先下警戒。
4. 每位演员同一时刻只执行一组脚本动作。新组接手会中断旧组的后续步骤。中途损失部分成员，其余人员继续。无人可用或超时会发出中断事件。为护送、撤离等关键动作同时配置完成和中断两条出口。
5. 「发送信号」既能驱动战场事件，也能唤醒电台等待节点。`march` 在到达后发出 `parked`。把行动和对白用信号衔接，可减少固定秒数与实际行军时间不符的情况。跳读、阵亡或道路被挡时仍应留超时出口。

### 事件对白

例子可在「事件」里选「二号车驶过外哨」。当护送任务 `convoy` 进行中，`second` 首次进入隐藏矩形 `fence` 时，`outer` 让二号车喊出「跟紧前车，别掉队！」。点右侧短句可以直接编辑气泡。再看「指挥部危急」，生命降到 35% 及以下时会发出优先级 9 的警报，最多两次，冷却 300 帧。

| 触发来源 | 用途 |
| --- | --- |
| 关卡开始、关卡信号、对白页出现、演出事件 | 衔接过场、刷兵或援军。跳过的演出事件不触发附带反应。 |
| 目标开始、完成、失败 | 切换路线、播报战况。完成或失败时不要再限定同一个目标必须处于进行中。 |
| 进入、离开、靠近、受伤、生命告急、阵亡或失控 | 每 5 个逻辑帧只检查指定演员。进入、靠近和低生命按条件从不满足变为满足触发。持续停留不会重复喊话。极短暂的过境和两次采样间恢复的伤害可能被略过。 |
| 动作完成、动作中断 | 执行下一段行动、通知玩家或改用备用方案。 |

每条事件可以同时请求气泡、启动动作和切换手动标绘。延迟和冷却可各设 0 到 18000 帧，最多触发 1 到 99 次，默认一次。附加「只在此目标进行中」后，目标结束会撤销其待发事件及排队短句。每条规则只保留一次待发请求。每帧最多处理 8 条到期规则，先按到期时间，再按优先级和表内次序执行。同一帧多个事件争用同一演员时，先启动的动作优先。

优先级为 1 到 9，默认 4。最多同时显示 4 条气泡，另可等待 16 条。更高优先级可打断同一发言位置的低优先级短句，满屏时可替换低优先级气泡。同级按请求顺序等待。等待期限默认 120 帧，可填 1 到 1800 帧。过期、失效的短句会被丢弃。显示时长由气泡自身控制。电台对白与战场短句单独调度，重要的关键信息请同时写在目标或剧本里。

### 关卡脚本接口

在关卡插件的 `plugin.toml` 中按前文声明三个依赖。示例关卡在 `on_start` 时先选当前关，绑定动态演员，再开始电台。以下片段按十七站的编号编写，移到其他关时请相应调整。

```lua
local tactics = Plugin.require("story.tactics")
local radio = Plugin.require("story.radio")
local flow = Plugin.data("flow")

function on_start()
    tactics.begin(flow and flow.stage or "station")
    radio.play(tactics.entry())
end

-- 创建救援车后由关卡逻辑调用，目标的激活和结算另行处理。
local function rescue(truck)
    assert(tactics.bind{id="doctor", unit=truck})
    tactics.play("bringHome")
    tactics.signal("rescueStarted")
end

Events.listen("story.tactics","finished",function(e)
    if e.id=="bringHome" and e.reason~="done" then
        tactics.show{id="return", show=false}
    end
end)
```

| 调用 | 作用 |
| --- | --- |
| `begin(stage)`、`entry()`、`endStage()` | 选关、取开场节点、清理编排。换关先清理旧动作、标绘、绑定、待发事件和气泡。原地图单位已收到的游戏命令仍会执行。 |
| `bind{id,unit}`、`release(id)`、`unit(id)` | 绑定、解除、按演员名取当前有效对象。找不到时返回 0。 |
| `play(id)`、`cancel(id)`、`signal(name)` | 请求动作、取消后续步骤、发战场信号。直接调用 `signal` 只发给战场事件。需要同时推进电台时另调 `radio.signal`。 |
| `contains{id,unit}`、`show{id,show}` | 按格子判断单位是否进区，或切换手动标绘。路线不参与进区判定。 |
| `status()` | 当前关、运行与排队数、触发次数、下令数、完成和中断数。 |
| `radio.say{id,priority,ttl,actor,tag}` | 请求排队发言。可用 `actor` 指定跟随单位，`tag` 供 `radio.withdraw(tag)` 取消待发短句。直接调用 `radio.bubble(id)` 沿用原有即时显示行为。 |

订阅 `story.tactics` 的 `finished` 可读 `stage`、`id`、`step`、`frame`、`reason`。完成为 `done`。`unbound` 无人可用，`target` 目标无效，`outside` 落点无效，`rejected` 命令被拒，`blocked` 行军超时，`replaced` 被其他动作接管，`cancelled` 主动取消。`reaction` 提供实际触发的规则编号、关卡和帧。重要判定请直接检查游戏对象和任务状态，动作完成只代表脚本步骤已执行。

### 容量与分卷

单份编排最多 128 关，每关最多 24 个标绘、32 名演员、32 组动作、96 条事件。每组 1 到 8 名演员、1 到 32 步。各项上限不能相乘估算实际容量。单个配置文件仍受 256 KiB 限制，每关标绘、演员与动作、事件分别受配置读取的 4096 项上限限制。分关模式下，每关组装后的剧本支持 512 个节点、128 条战场短句，按节点分开读取。编辑器会在保存前检查容量，带缩进的文件超限时先去除多余空白再检查。最后仍须用工坊试打包，编译后的逻辑脚本有 1 MiB 总限制。大工程可以把各关的对白、语音、地图和脚本放在自己的 `Missions/关卡名` 目录。卷名只用于组织目录，全战役合计最多 128 关。

自建插件可用 `Plugin.dataAt{"hud","sheets",i}` 只读出一个分支的副本。路径使用 1 到 16 段字符串键或从 1 开始的整数下标。`vera.get(vera.waypoint(id),"Cell")` 把地图路径点转为实际格子。地面表现插件在界面观察回调里调用 `UI.ground(list)`，用 `id`、`kind`、`points`、`color` 和可选的 `radius`、`opacity`、`animated` 整体替换本插件的标绘。空表清除。可参考 `Plugins/Tactics/ui.lua`。

### 修改十七站时保留的关系

- `contact` 开启回复任务。直接跳过片头时，`route` 补发同一任务并让车队前往会合点，只执行一次。`lost` 是失败时强制切入的段落。编辑器可调整图内连线，Lua 中直接写下的编号还需同步改。
- `light` 与 `patrol` 确定路线，`dispatch` 发车并启动战斗。发车 135 帧后关卡发出 `knock`。`rescue` 与 `reinforce` 消费选择结果，`stand` 开启坚守。胜利时关卡写入 `saved` 并发出 `clear`，剧本还会读取 `route`。最后由 `victory` 或 `defeat` 调用胜负结算。
- 五个任务编号为 `reply`、`hold`、`convoy`、`doctor`、`snow`。保留 `snow` 为到期成功的计时器，保留 `convoy` 的手动结算。`Plugins/Beacon/logic.lua` 负责技能、追兵、增援、接应计数与结算。运输车、护卫和救援车的动作与交接区由 `Plugins/Tactics/game.json` 提供。
- 自定义关卡可换掉整套 `ice.beacon` 逻辑。改完请同步调整 `Acceptance` 里依赖的台词、编号、按钮参数和时间点，先验收源工程，再检查成品的结算与重开。

## 配音、界面与运行边界

项目根目录放独立的 WAV 普通文件，文件名限英文、数字、下划线、点和短横线，最长 96 个字符，不能以点开头或含连续两点。不要使用子目录、绝对路径和符号链接。格式为 PCM 16 位、单或双声道、8–48 kHz，每句最长 30 秒、最大 4 MiB。插件 `files` 总计最多 256 项，另受工程总大小限制。配音未声明时不能被 `UI.voice` 播放。音频无法解码时仍可读字幕，演出按原时间推进。

工坊默认静音。交互启动时可在本次进程环境中设 `OREO_STUDIO_VOICE_VOLUME` 为 0 到 100 的整数。试玩包的前台入口默认 82。该设置控制游戏语音通道，声音和音乐音量仍为零。自动验收、后台测试均强制静音。重听或切换对白会替换当前剧情语音，其他 HUD 的停止请求不会切断正在播放的这句。

这套系统用现有的插件依赖、命令、事件、视图、资源、地图动作、行为树和战役进度。SDK 提供画面投影、可见性检查、镜头、音频和输入验收接口。发言的触发条件和任务状态仍由关卡插件管理。

| 接口 | 规则 |
| --- | --- |
| `UI.content` | 在表现脚本中读取本插件的 `game.json.hud` 副本。只放可公开给玩家的演出资料。 |
| `UI.onChange(binding, fn)` | 初始化时注册最多 24 个不重复的绑定。首次取值及后续变化时调用 `fn(value, previous, ctx)`。支持 `global.*`、`house.*`、`unit.*`、`frame`、`selection`、`health`、`strength`。 |
| `UI.onUpdate(ms, fn)` | 每个 HUD 只可注册一个计时器，间隔 20 至 60000 毫秒。`fn(ctx)` 得到 `ms`、`frame`、`house` 和 `selection`。 |
| `UI.scene(shot)` | 申请本地电影、引导、无线电轨道或单次目标定位。 |
| `UI.ground(list)` | 在观察回调中更新地面区域和引导路线。 |
| `UI.callouts(list)` | 在观察回调中整体替换战场气泡和目标标记。 |
| `UI.voice(file)` | 使用当前插件声明的本地语音。空字符串停止本 HUD 的对白。 |
| 验收输入的 `plugin` | 单个控件步骤可指定目标插件。一个脚本可以先点击对话框，再读任务和战斗状态。 |

表现回调可以更新已有控件、本地语音和镜头环境。真正的跳过命令仍由玩家操作已授权的按钮发出。逻辑计时、选择是否有效、任务与胜负全部由模拟插件处理。本例限定单人。测试覆盖的是关卡结束后的战役进度重开，不承诺对局中途存读档、多人同步或旧版客户端兼容。

## 开发与复测

在仓库根目录生成单文件编辑器并检查编辑模型。

```powershell
python -B tools/story_workshop/build.py --output story.html
python -B tools/story_workshop/live/test_authoring.py
python -B tools/story_workshop/live/test_campaign.py
node --test tools/story_workshop/test_model.cjs
python -B -m tools.forge_schema --check
```

构建游戏和工坊后，在准备好的独立单机目录放置两个程序、运行库、配置以及 `Mods/Storywatch`。`VERA.INI` 和 `RA2MD.ini` 中设 `VoiceVolume=0`、`SoundVolume=0`、`ScoreVolume=0`、`MusicVolume=0`、`InGameMusic=no`。在仓库根目录运行回归。将 `$install`、`$retail` 和 `$report` 分别指向单机隔离安装、原版数据和新的报告目录。

```powershell
python -B -m tools.story_workshop.verify_campaign --source examples/gameplay/Storywatch --install $install --data $retail --output $report
```

在命令末尾加 `--mode field`，可单独核对过场交接、车队跟随、镜头定位、气泡时长、地面标绘、任务撤标和不同窗口的避让。加 `--mode chapters` 会在输出目录生成独立三关测试副本，从同一张原始地图派生出带不同路径点的关卡，检查地图选择、开场、前置解锁、过关奖励和重玩。加 `--mode scale` 可另建带 128 份关卡配置和 512 个节点的边界测试，只运行最后一关，从最后一个节点开始直到结算。这两种模式都只修改副本，原工程不变。

加 `--mode events` 可在临时副本中单独检查对白打断、换关清理、演员争用、状态触发和 96 条事件同时到期。这些测试会注入专用的场景驱动和断言，不计入原样战役通关。每次请使用新输出目录。

在命令末尾加 `--mode opening`，可单独验证片头正常播放、标题跳过、车队特写跳过的镜头坐标、缩放、主体、环境和侧栏交接。额外检查每段最后一帧，捕捉镜头之间意外闪出的战场界面。加 `--mode reel` 会再运行一次 1280×720 的开场，输出 900 帧连续 PNG。回归默认不会录制。逐帧输出仅供本机开发使用，需要预留至少 4 GB 空间，文件位于工坊输出目录，命令会打印路径。

回归先检查工程里的九组 HUD 操作，再二次打包比对，并从成品运行标准、剧情、极夜和限时回退路线。每条路线使用独立测试档位，重开工坊核对进度。`Tools/Build-Story.ps1` 可在单独的试玩目录做一次打包，附加 `-Play` 打开前台战役菜单，附加 `-Export` 另存到 `Builds`。如果把工程另存到 `Mods/PolarBranch`，可在试玩包根目录运行以下命令，保留原示例。工程文件夹名使用 1 到 48 个英文字母、数字、下划线或短横线，首位用字母或数字。新战役请同时在 `flow.json` 设置独立的 `id`，避免与示例共用进度。

```powershell
.\Tools\Build-Story.ps1 -Project PolarBranch -Export
.\Tools\Build-Story.ps1 -Project PolarBranch -Play
```

### 本地排练工具的装配与回归

使用同一分支的游戏和工坊。示例命令假定 `$install` 已放置程序、运行库、`RenderFilters`、原版数据路径和一份干净的 `Mods/Storywatch`。首次装配可以在仓库根目录运行以下命令。请在新的工具目录运行，生成程序会保留同名的已有工程。只有制作便携工具包才需要准备本机的 Windows CPython。

```powershell
$workshop = "tools/story_workshop"
New-Item -ItemType Directory -Path "$install/Tools" -Force
Copy-Item "$workshop/live" "$install/Tools/live" -Recurse
Copy-Item "$workshop/Build-Story.ps1" "$install/Tools/"
Copy-Item "$workshop/Start-Lab.cmd" "$install/00-启动排练台.cmd"
Copy-Item "$workshop/Test-Campaign.cmd" "$install/09-全战役测试.cmd"
python -B "$workshop/portable.py" "$install/Tools/runtime"
python -B "$workshop/live/make_examples.py" --mods "$install/Mods"
python -B "$workshop/live/make_campaign.py" "$install/Mods/Storywatch" "$install/Mods/PolarChronicle"
python -B "$workshop/build.py" --project "$install/Mods/Storywatch" --output "$install/02-剧情工坊.html"
```

日常开发推荐直接使用随包的 00 入口。有完整 Python 3.10 或更新版本时，也可从仓库运行排练台。回归必须指向隔离的单机目录，不能与正在排练的游戏共用同一路径。

```powershell
python -B tools/story_workshop/live/rehearse.py --kit $install --project PolarChronicle --check
python -B tools/story_workshop/live/rehearse.py --kit $install --project PolarChronicle --export
python -B tools/story_workshop/live/rehearse.py --kit $install --project PolarChronicle --test-campaign
python -B tools/story_workshop/live/verify_scale.py --kit $install --output $scaleReport --stages 128
python -B tools/story_workshop/live/verify_live.py --kit $install --sources "$install/Mods" --output $liveReport
python -B -m tools.story_workshop.live.verify_starter --kit $install --data $retail --package $starterPackage --output $starterReport
```

`$scaleReport` 指向新的压力测试目录。压力工程验证跨关重复节点、角色库、缓存、按关增量重建和末关损坏检测，不启动对局。实机探索由 `--test-campaign` 执行。

`$starterPackage` 指向 first-call 的导出文件，或通过新建向导生成并追加一关编号为 east 的双关工程。报告目录都要独立。预览使用游戏内的独立单机入口，正式回归使用已打包的战役进度和实际 HUD 输入。不要直接把未组装的分关源目录当作可发布的原生插件包。
