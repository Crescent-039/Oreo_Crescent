# Oreo 剧情排练台

从一段通讯开始，走到能存进度、能解锁下一关的战役。日常创作只用改工程里的 JSON、Lua、地图和素材。随包的 Oreo 与 OreoStudio 已包含排练接口，不需要另外安装 Rust 或 Python。

## 第一次排练

1. 将工具包完整解压到可写目录。检查 `config.toml` 中的 `ra2_dir` 是否指向本机原版《尤里的复仇》数据。路径建议用正斜杠。工具包不含零售游戏数据。
2. 双击 `00-启动排练台.cmd`，保持启动窗口开启。浏览器只连接本机。若浏览器没有自动弹出，复制窗口打印的本机地址。关闭服务后该地址失效。
3. 默认工程为 **PolarChronicle**。在第一关 **十七站的来电**，把排练入口改成 **第一次抉择 · 点灯或静默**。搜索 `route`，点击该节点左侧的圆点，再点 **从源文件启动**。
4. 命中断点后点 **一帧**，在 **场景检查点** 保存到 01。选择第一条回复，观察后续剧情。还原 01 后选第二条，比较不同的路线和目标。
5. 选中一个节点，点 **编辑文本**。只改台词，按 **Ctrl+S**。回到排练页检查字幕，暂停时游戏帧号应保持原值。需要找别的节点时点 **定位当前** 回到正在播放的位置。
6. 到 **战场** 页，必要时先 **停播当前通话**。执行 `approach` 观察风雪、镜头、北门喊话与变量 `parallelDone`。结束后点 **退出**，关闭本机服务和它启动的这一局。

排练始终静音，使用独立的单机临时目录，不读写正式战役档位。F8 暂停或继续，F10 前进一个逻辑帧。快捷键在排练台页面获得焦点时生效。要试听配音，请使用剧情工坊的试听功能或有声战役入口。

## 四种起点

| 工程 | 适合做什么 |
| --- | --- |
| `PolarChronicle` · 零号回声 | 三关两卷。沿用十七站，接入通用脚本、跨关车队与救援结果，最终依次判定三个结局。首关有中文配音，后两关使用文字演出。 |
| `Storywatch` · 十七站原型 | 看完整的南极第十七站开局、两次抉择、车队、医生支线、战斗与胜负。使用专用守站逻辑。 |
| `first-call` · 第一次呼叫 | 学通用脚本战役。先看 `Missions/first/mission.lua`，再看 `chapter.json`。第一关的两条回复和对白在 `Plugins/Radio/game.json`。 |
| `PolarBranch` | 学四关分线结构。首关之后可进东西两条线，最终关要求两线都完成。用于练习编排，沿用示例玩法。 |

**自己开新战役**。排练结束后点右上角 **＋ 新建**，选择 **独立战役**。填入战役名称和唯一的英文编号，例如 `polar-night`。工具会在 `Mods` 下建立独立目录，生成可通关的第一关，沿用示例地图和两位角色。使用新编号，避免与现有战役进度混用。保留 `Mods/Storywatch` 作为模板来源。

**再增加一关**。再次点 **＋ 新建**，改选 **为当前战役增加一关**。选前置关卡，填写关名和编号，例如 `east`。工具会更新战役目录和战场编排，打开 `Missions/east/mission.lua`。新关使用前置关卡的地图，默认播完一句话再等一秒就胜利，便于先验证解锁。正式发布前务必替换示例胜利条件。需要独立地图时，把地图放在新关目录，命名为 `map.map`。卷名可自定。多前置条件在「战役 → 关卡与结局」调整。要在终章后续写，请先取消该关的终章设置并调整结局。

**编辑和试读**。在排练台的「战役」页修改解锁关系、变量、结局、角色和测试方案。「源文件」可改各关 JSON 与 Lua。切换关卡后点「本关试读」，用分支图、战场编排和对白试读查看本关组装结果。试读页只导出临时 JSON 副本，改动不会写回源文件。保存源文件后刷新试读页。独立的 02 剧情工坊适合维护共享插件和旧工程，打开目录时请选择相同的 `Mods/工程名`。手动增加的文件用 UTF-8 保存。

## 工程放在哪里

```text
Mods/polar-night/
  Story.json                 组装版本、共享模块顺序和默认玩法
  flow.json                  战役编号、顺序、难度、地图、奖励、解锁关系
  QA.json                    难度、帧数、分支预算和异常场景
  Library/characters.json    跨关角色表
  Library/Media/             全战役可用的媒体
  Shared/common.lua          可复用的剧情段落
  Maps/polar.map             共享地图
  Plugins/                   Radio、Goals、Tactics、Beacon 四个常驻插件
  Missions/east/
    chapter.json             开场、排练预设、地点、编队、镜头与环境
    mission.lua              这关的剧情和胜负逻辑
    radio.json               可选的独立对白配置
    goals.json               可选的独立目标表
    tactics.json             可选的独立战场编排
    Media/                   本关专用媒体
    dialogue.json            本关新增的对白与选择节点
    timeline.json            按本关对白编号索引的分镜和天气
    events.json              本关的附加事件
    actors.json              本关的附加演员
    actions.json             本关的附加动作组
    marks.json               本关的附加标记
    map.map                  可选的独立地图
```

- `flow.json` 里的 `stages[].id`、战场编排表的关卡编号、`Missions` 下的文件夹名必须一致。关卡编号用小写英文开头，随后使用小写英文、数字、短横线或下划线。
- `Story.json` 可以写成 `{"schema":1,"defaultMode":"script","shared":["common.lua"]}`。声明的文件从 `Shared` 加载，按顺序注册，然后只运行选定关卡的模块。每个文件有自己的局部作用域，通过 `Story.scene` 共享命名段落。无需 `require` 或访问磁盘。
- `script` 使用通用脚本。默认取第一位人类玩家，以找到的敌方单位所属阵营作为对手。可用 `enemyType` 指明用于选敌的单位类型。需要敌军增援或失败结算时，请在地图上放置可匹配的敌方单位。
- `station` 使用十七站专用玩法，依赖这张地图的指挥部、车队和路径点。保留该模式可继续使用旧的示例，独立项目推荐 `script`。
- `Plugins/Radio/game.json` 的节点默认由所有关卡共享。关卡的 `dialogue.json` 在组装时追加，不能覆盖重名节点。建议以关卡编号加点号开头，如 `east.intro`。只写一条普通对白且不写 `next` 时，会自动接到一个结束节点。保持编号稳定，改台词无需改连接。
- `timeline.json` 只引用本关新增的对白。共享节点的镜头请直接在剧情工坊里编辑。`events`、`actors`、`actions`、`marks` 与工坊中同关配置相加，同类编号不能重名。空表分别用 `[]` 或 `{}`，以模板为准。

## 保存、重载与回退

| 改动 | 排练台怎么处理 |
| --- | --- |
| 台词、选项文字、目标提示、角色显示信息、镜头和逐帧天气、UI 脚本 | 先检查，在当前帧刷新表现层。更换整份媒体文件需要重开。 |
| 任务 Lua、已声明的共享 Lua、时长、条件和其他规则 | 尝试根据本局已执行的输入重建规则。历史结果或指令开销不一致时保留旧局，提示重开。 |
| 地图、文件增删、素材、插件结构、节点或指令索引变化 | 保留当前局，选择预设重新开局。改动不会自动破坏现场。 |
| 其他关卡或解锁表 | 用「预检」检查整个工程，切换到目标关卡排练。正式菜单、结算和进度需要重新导出。 |

内置编辑器使用 **检查并保存**。注册失败的改动保留在编辑框，磁盘保留上一版。已保存的源文件即使不能热替换，也会保留供下次开局使用。使用外部编辑器时，排练台等待文件写入稳定后再检查，发现错误会继续运行上个可用版本。批量改动多个文件时，可以先取消「保存即重载」，全部保存后再点「重载」。

排练台写回前检查文件版本，外部改动会阻止覆盖。先复制未保存的草稿，再点「重新读取」。内置保存及新增关卡会把将要改动的原件备份在 `StudioOutput/StoryBackups/工程名/内容摘要/`。外部编辑器直接保存的改动由外部编辑器自行管理。

**定位错误**。出现问题时点「查看源文件」。Lua 语法错误会尽量映射回文件和行号。未知镜头、说话人、缺失节点等会给出对应文件或编号。若只有 SDK 报错，先查「运行记录」和报错中出现的对象名。注册检查不会替你实际走完每条分支。

## 排练台怎么用

**选入口**。从开场运行可检查真正的触发顺序。试播节点会直接跳到指定内容，沿途未执行的派兵、目标和变量不会自动补齐。要验证中段逻辑，请用带前置步骤的预设，或从本局检查点还原。

| 《零号回声》入口 | 用来检查 |
| --- | --- |
| 第一次抉择 · 点灯或静默 | 两条接应路线、限时选择和分支台词 |
| 车队出发 · 点亮引导灯 | 车队行动、喊话和路线标记 |
| 第二次抉择 · 救援或增援 | 剩余电力的支线选择 |
| 医生上车 · 救援车折返 | 救援目标进度和定位 |
| 守住北门 · 调来增援 | 防守阶段和援军 |
| 备用通讯 · 分关对白 | 独立对白、镜头与风雪插值 |

**断点**。最多同时设置 24 个，任一条件从不满足变为满足时，在逻辑帧边界停下。帧号使用大于等于，变量和引擎字段使用等于。字段可以在「运行记录」中查找并按当前值设置。瞬间执行的事件节点也可以命中，此时画面可能已经是同一帧的下一句。

**检查点**。同一局有 8 个槽位，还原后暂停。静态字幕改动可以继续用原检查点。成功替换规则后，旧规则的检查点不可还原。结束、重开或退出会清掉本局检查点。要在下次排练复现某个场景，请把入口写成预设。

**改状态**。在「变量监视」输入整数，按回车或点「写入」。修改的是剧本变量，已派出的部队和已结算的事件不会自动倒带。要重走一条分支，请还原选择前的检查点。在暂停时执行改变剧情的指令会继续运行。要停在特定状态，可先设断点。

**战场**。可以单独执行段落、试镜、触发事件、发信号、运行动作组、切换手动标记、播放气泡、模拟目标结果。跟随目标的标记由目标状态管理。演员的坐标和血量每 12 帧采样一次。模拟完成目标或触发事件是在测试反馈链路，仍需完整开局验证真正的触发条件。

**预设**。在本关 `chapter.json` 的 `presets` 中，各预设先写 `flags`，按数组顺序执行 `steps`，最后转入 `node`。下面是《零号回声》可用的例子。可将 `beforeGate` 整项放入 `presets`，不需要再嵌套一层。

```json
{
  "beforeGate": {
    "title": "车队出发 · 点亮引导灯",
    "flags": {"route": 1},
    "steps": [{"op": "jump", "id": "ignite"}],
    "node": "open"
  }
}
```

预设步骤支持 `jump`、`done`、`fail`、`restart`、`hide`、`bubble`、`track`、`cancelTrack`、`mark`、`unmark`、`signal`、`clip` 和 `run`。每项用 `id` 指向本关已有的对象。预设、断点和调试命令列表只用于排练。常用的初始断点也可以放在 `chapter.json` 的 `breakpoints` 数组里，例如 `[{"kind":"node","id":"route"},{"kind":"frame","value":180}]`。

## 从一段 Lua 开始

以下三处改动可以直接在 **新建的独立战役** 第一关练习。保留原来的 `Plugins/Radio/game.json`。其中的 `intro` 会进入选择，并把 `answer` 设为 1 或 2。

**第一步**，查看 `Missions/first/chapter.json`。确认 `mode` 为 `script`、`autoEntry` 为 `false`、`startup` 为 `opening`。新工程已预设了这三个值。关闭自动入场后，由开场脚本决定何时播放第一句。

**第二步**，将 `Missions/first/dialogue.json` 改成下面的数组，保存。这里没有设置 `next`，每句会在播放完毕后返回调用它的段落。

```json
[
  {"id":"first.hold","who":"qi","text":"收到。我们在铁门后等你。","frames":94},
  {"id":"first.back","who":"qi","text":"明白。撤离路线已经标出。","frames":94}
]
```

**第三步**，将 `Missions/first/mission.lua` 改成下面的脚本。保存后从头开局，分别试两条回复。

```lua
Story.scene("hold", function()
    Story.say("first.hold")
end)

Story.scene("withdraw", function()
    Story.say("first.back")
end)

Story.scene("opening", function()
    Story.objective("respond", "restart")
    Story.weather("snow")
    Story.say("intro", true)
    Story.branch(function()
        return Story.get("answer") == 1
    end, "hold", "withdraw")
    Story.objective("respond", "done")
    Story.run("quietSky")
    Story.finish(true)
end)
```

`quietSky` 来自 `Shared/common.lua`。两个回答都能过关。想让撤离失败时，可以把失败结算移到撤离分支，并把成功结算移到坚守分支，去掉公共末尾的胜利调用。新写的段落若要在「战场」里单独运行，请把名字列入 `chapter.json` 的 `commands`。

**运行时判断**。定义 `Story.scene` 时是在登记指令顺序。把读取实时状态的判断放入 `Story.branch`、`Story.waitUntil` 或 `Story.call` 的函数中。在段落外直接使用普通 Lua 的 `if` 会在注册时就求值。

## Lua 指令速查

每段 `Story.scene` 默认按顺序执行。名字引用必须指向本关或共用文件中已经登记的对象。注册时可以引用稍后定义的段落。时间按模拟逻辑帧计算，暂停时停止计时。

| 场景控制 | 用法 |
| --- | --- |
| `Story.scene(id, fn)` | 注册一段可复用的演出。 |
| `Story.on(kind, key, scene)` | 按事件启动段落。类型有 `page`、`choice`、`cue`、`ended`、`signal`、`track`、`goal`。分别匹配节点、选择节点、事件名、通话起始编号、信号、动作组、目标。 |
| `Story.run(id)` / `Story.play(id)` | 前者等子段落执行结束，后者排队启动，当前段落继续。 |
| `Story.branch(fn, yes, no)` | 运行时判断，执行选中的子段落并等待其结束。可省略否分支。 |
| `Story.parallel(fn1, fn2, …)` | 同时推进各分支，全部走完后再向下执行。两个并行分支不能同时独占同一条通话或镜头。 |
| `Story.wait(2)` / `Story.frames(15)` | 等整数秒或指定逻辑帧数。样例的每逻辑帧按 32 毫秒换算，不依赖显示帧率。 |
| `Story.waitUntil(condition, seconds, fallback)` | 条件可为函数或信号名。超时后停止这一条执行序列，另行排队执行后备段落。并行中的其他分支继续运行。 |
| `Story.call(fn, essential)` | 执行函数，参数为触发事件的数据。第二个参数为真时，跳过演出也要执行。 |
| `Story.skip(id)` / `Story.cancel(id)` | 跳过会保留状态、命令和结算步骤。取消会终止余下步骤。省略编号会作用于所有已排队或执行中的任务。均不撤销已经发生的状态变化。 |
| `Story.finish(true)` / `Story.finish(false)` | 以玩家获胜或对手获胜结算，正式进度由战役系统保存。 |

| 表现与任务 | 用法 |
| --- | --- |
| `Story.say(node, interrupt)` | 从节点开始播放并等待通话结束。第二个参数为真时打断当前通话。 |
| `Story.bubble(id, role, priority)` | 触发已有气泡。可以指定演员，优先级为 0 到 9。 |
| `Story.camera(at, speed)` | 按路径点编号或地点名对准镜头，速度 0 为立即跳转，1 到 4 为移动。 |
| `Story.shot(id)` / `Story.weather(id)` | 使用 `chapter.json` 的 `scenes` 预设。二者共用画面通道，需要同时改变镜头和天气时写进同一预设。指令发出后立即继续，需要等待时显式加帧数。详见[天气关键帧](dynamic-weather.md)。 |
| `Story.objective(id, op, value)` | 操作包括 `start`、`restart`、`hide`、`failed`、`done`、`set` 和 `add`。后两项使用整数进度值。 |
| `Story.mark(id, show)` | 开关手动标记。目标关联标记跟随目标，纯触发区域不显示。 |
| `Story.set(key, value)` / `Story.get(key)` | 写入或读取本关整数变量。希望在排练台监视的变量列入 `variables`。 |
| `Story.signal(name)` | 同时通知对白、战场和脚本。相同信号同帧合并。已经在等待这一信号的并行分支可以一起继续。 |
| `Story.track(id)` | 启动已定义的动作组。需要跟随完成事件时，用 `Story.on("track", id, scene)`。 |
| `Story.spawn(group)` / `Story.move(group, at)` | 按表生成一组单位并向目标下达移动指令。移动也可指定单个演员。下令后不会自动等待抵达。 |
| `Story.members(group)` / `Story.alive(group)` | 读取最近一次生成的该组成员列表副本或存活数量。重复生成不会自动删除之前的单位。 |
| `Story.actor(id)` / `Story.goal(id)` | 查询演员绑定或目标状态。 |
| `Story.stage`、`Story.difficulty`、`Story.profile` | 当前关卡、难度和战役上下文。排练使用独立的初始进度，正式包才有真实的通关记录和奖励。 |

### 在《零号回声》验证并行和超时

「战场」中先执行 `standby`。12 个模拟秒内执行 `arrival`，或直接发送 `docked`。等待中的段落继续执行，`scriptResult` 变成 1。还原到发送信号以前，重新执行并等到超时，观察 `timeoutTaken`。发送过的信号可能保留到被消费，做超时对照时用发送前的检查点。

`approach` 的两条并行分支分别等待 35 帧和 14 帧。两者汇合后才写入 `parallelDone`。为它设置等于 1 的变量断点，可以核对顺序。

```lua
Story.scene("approach", function()
    Story.parallel(function()
        Story.camera("north", 3)
        Story.weather("overcast")
        Story.frames(35)
    end, function()
        Story.bubble("gate", "hq", 8)
        Story.frames(14)
    end)
    Story.set("parallelDone", 1)
    Story.signal("ready")
end)
```

`resupply` 演示了编队。地点取自地图路径点，`north` 是 4，`road` 是 21。组内每一项代表一个单位，例如 `{"side":"us","type":"LTNK","at":"north"}`。阵营可用 `us` 或 `enemy`。可选的 `role` 将生成的单位绑定到已有演员。实际单位是否生成、能否到达，需要在目标地图上验证。

## 让上一关改变下一关

第一次可以在「战役」切到 **静默走廊**，把「跨关变量」里的「抵达十七站的车辆」分别设为 2 和 3，先关闭再打开「林医生抵达」。每次点 **应用到本关排练** 并重新开场，对比车队和医生的对话。点「恢复预设」可回到 `chapter.json` 的 `previewStory`。这里设置的是排练起点，实际游玩取自当前档位。

### 定义变量和结局

点「定义变量」添加变量。在「关卡与结局」指定前置关、卷名和条件，预览判定顺序。下例是可合并到 `flow.json` 的 `story` 字段片段，完整示例见 `Mods/PolarChronicle/flow.json`。

```json
{
  "story": {
    "variables": {
      "doctorSaved": {"title":"林医生抵达","default":false},
      "survivors": {"title":"通过走廊的车辆","default":0,"min":0,"max":3}
    },
    "endings": [
      {"id":"rescue","title":"全员撤离","when":[
        {"key":"doctorSaved","value":true},
        {"key":"survivors","op":"ge","value":3}
      ]},
      {"id":"home","title":"归航"}
    ]
  }
}
```

- 最多 64 个变量。键名以英文字母开头，由英文字母、数字或下划线组成，最长 32 位。布尔变量写 `true` 或 `false`，整数范围限于负一百万到一百万。建议直接给出上下界。
- 每关省略 `requires` 时默认要求上一关。`[]` 可另开起点。非空列表只能写已经排在前面的关卡，列表内所有关卡都要通关。附加 `when` 条件也要全部满足。默认用 `eq` 相等，`ne` 表示不等。整数还支持 `ge` 大于等于、`gt` 大于、`le` 小于等于和 `lt` 小于。
- 例子中第三关的关卡条目有 `"requires":["relay"],"when":[{"key":"survivors","op":"ge","value":1}],"hidden":true,"finale":true`。未解锁时隐藏。首胜后终止这一条路线，允许重演已完成的关卡。分支相互排斥时，要为每条可行路线设置终章，避免无法通关。
- 完成终章或全部关卡后，按顺序选取首个符合条件的结局。最多 32 个，最后一个为无条件兜底。把较严格的条件排在前面。

### 在脚本里接续部队和科技

```lua
Story.scene("transfer", function()
    Campaign.deploy("trucks","fleet")
    Story.move("fleet","shelter")
    Story.frames(120)
    Campaign.keep("survivors","fleet")
end)
```

先在 `chapter.json` 中配置 `groups.fleet` 和 `locations.shelter`。上例按 `trucks` 从编队模板中依次生成单位，120 帧后把编队存活数写入 `survivors`。这只演示人数继承。需要按实际抵达数结算时，可参考第二关的 `Campaign.set("survivors",Story.parked)`，它在执行时才统计停进西库的存活车辆。跨关时重新生成单位，不传递前一张地图的单位编号、血量或命令队列。

| Lua 接口 | 在什么时候用 |
| --- | --- |
| `Campaign.has(key)`、`Campaign.initial(key)` | 检查是否声明、读取本关入场值。布尔值为假也会保留。 |
| `Campaign.get(key)`、`Campaign.replaying()` | 读取当前值、判断是否重演。譬如第三关按 `decoder` 决定是否调来装甲支援。 |
| `Campaign.set(key,value)`、`Campaign.add(key,n)` | 按声明类型赋值、给整数加减。在段落内按时间线执行。超出上下界会报错。 |
| `Campaign.set("evacuated",function() return Story.alive("fleet") end)` | 延迟到指令执行时取值。直接传入 `Story.alive("fleet")` 会在编排该段落时取值。 |

**进度规则**。只在正式战役验证本关首次胜利后写入变量、解锁和奖励。失败、退出和重演都不能改写这条剧情记录。重演从该关首次进入时的剧情变量起步，当前装备等其他进度仍可能不同。要改写早先的决定，请使用新档位或重置进度。玩家进度按战役包摘要、战役编号、赛季和档位隔离。重新发布产生不同摘要时不会自动迁移旧档，保留旧包可继续原进度。

## 大型战役的分工方式

把「战役」目录按卷筛选。每关的对白、战场脚本和素材都可单独维护。推荐先从 `Missions/relay` 复制文件结构，用「＋ 新建」生成新编号，再替换具体内容。

### 独立一关

在该关文件夹里放入 `radio.json`，关闭默认继承。下面的 `ice` 必须是这关 `dialogue.json` 中的真实节点。`characters` 用于补入没有直接发言但需要保留的角色。

```json
{
  "inheritNodes": false,
  "inheritBubbles": false,
  "start": "ice",
  "characters": ["lu","qi"],
  "flags": {"grid":0},
  "skies": {},
  "bubbles": []
}
```

- `goals.json` 直接写目标插件的 `hud` 内容。`tactics.json` 写 `sheet`、`cast`、`tracks`、`events`，分别定义本关标记和入口、演员、动作组和事件。此后仍会合入本关的额外事件、演员、动作组和标记。
- `Story.json` 的 `shared` 列出所有关卡都需要的公共脚本。只供部分关卡使用的脚本仍放在 `Shared`，在相应关卡的 `chapter.json` 填 `"shared":["IceRoad.lua"]`。脚本按声明顺序装入。修改这类共享逻辑只影响引用它的关卡。
- 「角色库」写入 `Library/characters.json`，最多登记 512 人。工具会按台词中的 `who` 和 `characters` 把角色选入本关。姓名、职务、颜色可以复用，`radio.json` 的 `cast` 可以在本关覆盖。头像选 `image` 指向 PNG 文件名，或用 `portrait` 绑定现有控件。两者选其一。
- 图片、声音和过滤器统一按文件名引用。同名文件优先使用 `Missions/关卡/Media`，其次 `Library/Media`，最后才是工程根目录。目录内平铺文件，名称用英文字母、数字、点、短横线或下划线。工具识别带引号的 WAV、PNG、OGG、Opus、WebP 和 WGSL 文件名。动态拼出的文件名请在 `radio.json` 的 `include` 手动列出。全局保留的文件放到 `Story.json` 的 `include`。
- 「资源检查」列出引用情况和未使用项。动态路径或条件装载可能无法从文本推断，先核实再删，排练台不会清理源文件。

### 按关打包

多关工程组装为一个分关战役包。进入关卡时按需载入，重复的地图与媒体只保存一次。首次导出会逐关验证，重复导出按内容校验 `StudioOutput/StoryCache` 里的缓存，最后校验整个包。改变共用的脚本、配置或编译器，可能需要重建多关。删除缓存不会丢失源文件。

播放器可以直接读取上一版主线工坊导出的单关战役包，也支持《零号回声》的初版、分镜版和战场标注版。更早的实验包如提示版本不兼容，请用源工程重新导出。新格式需要匹配的 Oreo 与 OreoStudio，请把本套程序和脚本作为一个版本使用。给玩家发包时保留必要的游戏配置和过滤器，创作源工程和开发工具请另存。

## 全战役测试

1. 结束当前排练，保存源文件。点 **预检**。在「战役 → 测试方案」选难度、对局预算和跳读对照方式。第一次可选「第一次呼叫」小工程熟悉流程。
2. 点 **全战役测试**。排练台按开始时的源文件快照打包，隐藏窗口、静音，用独立测试档位从头玩。它读取实际出现的选项，走完一条路线后回到新档尝试其他选择和已解锁关卡。逐关重开战役管理程序，检查存盘后的变量、通关记录、解锁和奖励。
3. 选择「本场后停止」可中断后续测试。发现错误、达到预算、存在未覆盖分支或人工停止，都不会声称全部通过。报告写在 `StudioOutput/StoryQA/Reports/批次/`。可离线打开 `report.html`，每场详细记录在 `matches` 下。
4. 点击问题回到相应关卡和源文件，查看节点与行号。修复后从「过往测试记录」读取同工程最近 50 份报告之一，选「按场次复测」。复测会用当前源文件从路线起点重新执行到指定场次。改过脚本后需核对差异，其他路线仍应重新全测。

### 设置测试方案

`QA.json` 可以只写需要的字段。下面的示例适用于《零号回声》，覆盖主线、跳读、重演、退出和指挥部被提前摧毁。完整示例另含极夜失败及重试。

```json
{
  "schema": 1,
  "difficulty": "story",
  "maxRuns": 64,
  "frames": 3100,
  "compareSkip": "all",
  "replay": true,
  "checkpoints": true,
  "stages": {"station":{"checkpoint":250,"repeatFrames":52}},
  "cases": [
    {"title":"退出不结算","steps":[
      {"stage":"station","frames":32,"outcome":"quit","story":{"trucks":0}}
    ]}
  ],
  "incidents": [
    {"stage":"station","node":"route","choice":1,"actor":"hq","expect":"lost","frames":480}
  ]
}
```

| 字段 | 作用 |
| --- | --- |
| `maxRuns`、`frames` | 最多 1024 场正式包测试，每场 15 至 18000 逻辑帧。可在 `stages` 按关覆盖帧数。选择数量多时，先用短路线找问题。 |
| `delay`、`advance` | 对话操作间隔 2 至 120 帧。默认 15 帧并自动继续。关闭自动继续可检查依赖计时器的场景。 |
| `compareSkip` | `true` 对照第一条成功路线，`"all"` 对照每条成功路线，`false` 关闭。比较实际选项、剧情值、奖励和结局，播放时长可以不同。对照路线至少要有一次成功的跳读操作。若整条路线都未触发跳读，报告会提示覆盖不足。 |
| `replay` | 重演第一条成功路线的第一关，有可选回复时尝试改选，验证已保存的记录不被改写。 |
| `cases` | 逐步指定关卡、`answers`、难度、预期结果或部分变量。答案按选项出现的顺序从 1 起算。精确帧输入 `inputs` 不能和 `answers` 或跳读混用。 |
| `checkpoints` | 单独在排练环境保存战斗中间状态，推进、还原并再次推进，比较剧情、目标和所监控的战场字段。`checkpoint` 指保存帧，`repeatFrames` 指前进帧数。 |
| `incidents` | 在独立排练中模拟指定演员提前阵亡，检查能否进入预期后备节点。写明演员、起始节点和预期结果。 |

自动探索限于能被实际触发的对话和关卡选择。涉及带队绕路、限时站位或特定战斗操作时，补充用例或安排人工试玩。静态检查能找出明确的断链、丢失素材、目标和部分可疑信号，动态拼接名称仍要手动核实。检查点对照只覆盖所记录的字段。画面、配音、节奏、难度和平衡性请单独验收。

## 发行和验收

1. 保存全部源文件，执行 **预检**。检查各关的注册、分镜、依赖、目标和脚本引用。先修复错误，再用 **全战役测试** 验证游戏内行为。
2. 点 **导出战役包**。结果保存在 `Builds/工程名-摘要.oreopak`。摘要和完整路径会显示在界面里。导出不包含排练插件、源目录结构和断点。不会替换 `Campaigns/PolarEcho.oreopak`。
3. 从工具包根目录的 PowerShell 运行下面最后一行，将路径替换成实际生成的文件。前三行分别示范检查、导出和运行全战役测试。不需要建立 Rust 工程。

```powershell
.\Tools\runtime\python.exe -I -S -B .\Tools\live\rehearse.py --project first-call --check
.\Tools\runtime\python.exe -I -S -B .\Tools\live\rehearse.py --project first-call --export
.\Tools\runtime\python.exe -I -S -B .\Tools\live\rehearse.py --project PolarChronicle --test-campaign
.\OreoStudio.exe --campaign ".\Builds\实际文件名.oreopak" --game ".\Oreo.exe"
```

4. 回到战役菜单，从头验证正常播放、长按 Esc 跳过、限时不操作、失败重试、不同选项、下一关解锁、重开进度和首次通关奖励。把 `Mods/工程名` 全目录留作源工程，发布文件和源工程分别备份。

**现有快捷入口**。01 和 05 运行随包的《零号回声》，分别为有声和静音。02 是离线剧情工坊。03 和 06 对 PolarChronicle 重新组装并试玩或导出。07 和 08 对双线模板做同样操作。04 是原生工坊入口，仅查看基础插件，含分关 Lua 的工程请从 00 排练和导出。09 在后台静音执行 PolarChronicle 的测试方案，完成后在窗口中打印报告位置。

### 容量和适用范围

- 一部战役共用 128 关和 16 种难度的上限。卷名用来组织目录。每关组装后最多 512 个剧本节点、12 位对白角色和 256 个指令镜头预设。各插件的 Lua 或 JSON 文件仍有 256 KiB 上限。单关最多 2048 个文件，合计 512 MiB。
- 每关最多追加到 96 个事件、32 个演员、32 个动作组、24 个战场标记。排练入口最多 64 个，每个最多 32 步。可监视变量最多 96 个，信号最多 128 个。
- 脚本最多同时运行 16 个任务，排队 48 项，每帧最多推进 24 条新指令。每条序列最多 128 步，每次并行最多 8 条支路，嵌套最多 6 层。避免无限互相启动的段落。给等待加超时，为失败和跳过分别安排收尾。
- 当前工具面向四个示例插件接口和单人战役。地图数据、Lua、对白、镜头、分支、目标和已支持的素材可以独立制作。新增底层渲染能力、引擎动作或 SDK 没有开放的模拟状态，仍需扩展引擎。排练接口不在正常游戏、联机或回放中启用。
