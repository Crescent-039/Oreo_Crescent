# 在工坊里制作战场特效

一次安装带 BattleFX 的桌面版 Oreo 和同版本工坊。之后把演出放在模组里，换工程、打包、试玩都用这两个程序。游戏在打击、保护、位移等判定完成后提供本地可见的结果。工坊定义时间、位置、材质和数量。伤害、冷却、胜负和真实传送仍交给规则、[玩法扩展](forge.md)和同步脚本。

## 十分钟上手

1. 复制 [BattleFX 示例](../../examples/gameplay/BattleFX) 到游戏旁的 `Mods/Field`。已有工程可直接选中原工程。保留数据根目录的 `mod.ini` 与插件声明。
2. 让 AI 通过工坊的 stdio MCP 接入。先调用 `fx_describe` 和 `fx_inspect`，确认方案、素材、插件 ID 与修订。只在受信任的本机测试工程使用 `--game`。不传它时只开放十个编辑、校验与制包工具。
3. 在 `BattleFX.json` 里声明材质和图层。把清单、每个 `.fx.wgsl` 和贴图登记到同一插件 `game.json` 的 `files`。工坊的 `fx_plan` 和 `fx_apply` 可以代劳。
4. 先编译候选，再用 `fx_sample` 和 `fx_profile` 看曲线与预算。[按真实玩家输入验收](forge-acceptance.md)，用 `fx_trial` 运行静音场景或用 `fx_player` 走实际玩家输入。通过 `fx_frame` 看图、`fx_compare` 比较。用 `fx_build` 制作 `.oreopak`，`fx_verify` 回读成品。最终在空目录解包后再复测一次。

```toml
[mcp_servers.oreo_battle_fx]
command = 'D:\Oreo\OreoStudio.exe'
args = ['--mod','D:\Oreo\Mods\Field','--game','D:\Oreo\Oreo.exe','--fx-mcp']
tool_timeout_sec = 180
```

示例中的路径按实际安装位置填写。一个进程只绑定一个项目。有 `--game` 时，工程放在该程序旁的 `Mods` 下，工坊提供 `fx_maps` 返回的地图标识。命令行还可走 [Forge RPC](forge.md) 的 `fx.describe`、`fx.inspect`、`fx.validate`、`fx.sample`、`fx.profile` 和 `project.plan`、`project.apply` 的 `op="fx"`。完整示例可查 [AI 工作流程](../../.agents/skills/oreo-battle-fx/SKILL.md)。

## 加一层命中折射

下列是 `fx_validate` 可接受的参数。着色器使用已经绘制好的地面和物体。半径按现场缩放，传入的是输出像素坐标。换成已有工程时先查同名项。

```json
{
  "mode": "extend",
  "spec": {
    "schema": "oreo.fx/1",
    "materials": {"localWarp": {"shader":"localWarp.fx.wgsl","stage":"world","pass":1}},
    "effects": {
      "HeatPulse": {
        "radius": 4, "duration": 24,
        "layers": [
          {"material":"localWarp","sensitivity":"distortion",
           "tracks":{"opacity":[[0,0],[0.1,1],[0.62,0.66],[1,0]]}}
        ]
      }
    },
    "bindings": [{"event":"weapon","name":"120mm","effect":"HeatPulse"}]
  },
  "shaders": {
    "localWarp.fx.wgsl": "fn shade(f:Fx)->vec4f {let d=length(f.local); let a=fx_ring(d,0.06+0.85*f.phase,0.08); let c=fx_scene(f.pixel-f.local*(14.*f.zoom*a)); return vec4f(c.rgb,a*c.a);}"
  }
}
```

`mode="extend"` 追加名字不同的定义，允许引用现有材质。完全相同的定义和绑定只保留一份。同名异值、大小写冲突或替换已有着色器内容会被拦住。调整已有定义时用默认的 `replace`，提交完整清单及改动的资源。提交前先重新检查修订，不能以空白工程覆盖已有模组。

| 工具 | 重要输入和返回 |
| --- | --- |
| `fx_inspect` | 不传参数读清单、插件、资源摘要和 `revision`。传 `shader` 读取已声明着色器 |
| `fx_validate` | 空参检查当前工程。传 `spec`、可选 `mode`、`shaders`、`atlases` 在内存中预检 |
| `fx_plan` | 预检参数加 `plugin`、`base=revision`、`expected`。替换现有文件必须带旧 SHA-256。返回 `candidate` |
| `fx_apply` | 原样重发计划参数，加 `candidate`。素材、候选或基线变化时先重做计划 |
| `fx_undo` | 同一连接中传最新 `base` 和本次 `transaction.undo`。保留计划前的源素材备份 |
| `fx_sample` | `effect`、从 0 起的 `frame`、`subframe` 取 0–999，可选 `seed`、`target`、`viewport`、`facing`、`path`。离线采样不装载 GLB |
| `fx_profile` | 传 `effect` 与可选的 `quality`、同时施放数 `copies`。返回静态成本估算，真实 GPU 开销在游戏里测 |
| `fx_trial` | 传 `base`、标准 `scenario` 与可选 `checks`。要求 1–4 个截图帧。检查 `gameplayOk`、`runtimeOk`、`checks` 和总结果 `ok` |
| `fx_player` | 传 `base`、一个内联 `case` 与可选 `checks`。实际游戏处理点击、按键与拖动。返回截图编号、`input`、`mapDigest`、`assertions` 与 `firstFailure` |
| `fx_frame`、`fx_compare` | 传当前连接取得的 `trial`、`frame`。可选图层 `layer` 和矩形 `rect=[左,上,宽,高]`。比较时再传 `other`、`otherFrame` |
| `fx_build`、`fx_verify` | 传 `base` 获得本地包与 ID，再传 `id` 复验。没有联网发布步骤 |

## 触发、跟随与回收

| 事件 | 名称与位置 |
| --- | --- |
| `start` | 一次性开场。提供 `cell=[x,y]` 或 `waypoint`，全屏层可省略 |
| `launch` | 超武段名。以实际释放位置为起点 |
| `preview`、`depart`、`arrive` | 超时空首次选点、确认后的起点、终点。取消会清掉本地预览。只有可见的另一端才会提供 |
| `transport` | 单位实际到达后逐个触发，目标为可见单位 |
| `strike` | 原生风暴命中。额外云内放电可以写成纯画面层 |
| `shield` | 超武段名。起点为可见施放中心，终点为获得保护的单位。刷新同目标同效果时替换旧实例 |
| `fire`、`projectile`、`weapon` | 武器段名。分别取真实开火坐标、弹体、命中点。无装载武器的弹体用弹体类型匹配 |
| `detonate`、`wreck` | 弹头名、被毁类型，使用可见的爆点或残骸位置 |
| `animation` | 指定独立动画名。可选 `replaceNative=true`。只有对应替代层进入当前绘制队列才略过原图，保留规则效果、伤害和寿命 |
| `object` | 指定类型。可按 `when.health=[0,0.4]`、`when.moving`、`when.protected` 组合筛选。进入条件时触发，离开后按 `onLost` 回收 |
| `signal` | HUD 发出自定义信号。多个绑定可以有各自的 `delay`、参数和种子 |

`name` 在可选时省略会扩大匹配范围。一个命中可能同时产生武器、弹头和动画事件。让每个可见层只有一个触发源。对已有项目先检查 `ChronoFold`、`StormFront` 等旧表现选项，避免重复叠画。绑定可覆盖 `radius`、`duration`、`strength`、`seed` 和 `params`。高 `priority` 优先获得绘制额度，绘制前后关系用材质阶段、通道和层 `order` 控制。

## 动画与资源

`duration` 是每个循环的逻辑帧数，默认 45，最长 54,000。每次渲染时会采样已提交帧的插值。位置、粒子随机数和曲线不依赖渲染次数。默认只播一轮。设 `cycles=0` 可持续播放，绑定仅允许开场、预览、保护、弹体、物件或原生动画，HUD 也可显式创建再停止。丢失目标时 `onLost` 选 `stop`、`fade` 或 `detach`。脱离后以最后可见点播完，持续循环的效果会淡出。

- `start`、`span`、`stagger` 为一个周期内的相对起点、单粒子寿命、整组错开量，和不能超过 1。轨道键为 `[相对进度,值]`，按时间严格递增。`curve` 用 `linear`、`smooth`、`hold`。可调 `x y angle size width height spread progress opacity strength frame p0…p7`。
- `parameters` 按声明顺序映射到着色器的 `f.p`、`f.q`。用名字覆盖。角度为度，传入 WGSL 后为弧度。半径单位是地格，每单位用 30 个未缩放像素。层 `size` 是横纵半尺寸的倍率。`offset`、`drift`、`arc` 以未缩放像素计。
- `motion` 支持 `static burst orbit fly trail beam`。可组合 `count sector scatter spread variation turbulence bounce acceleration spin align`。跨层共享 `stream` 和数量可配对烟、火、闪电。连接真实轨迹用 `motion="beam"` 和 `history=1…64`，静态轨迹会留下离散印迹。短暂丢失、不可见和大幅跳跃会切断旧路径。历史层不能同时用挂点。
- `anchor` 取 `origin`、`target` 或 `screen`。全屏战场层用 `anchor="screen"` 与 `fitScreen=true`，不会盖住战术侧栏。遮罩 `mask` 可选 `none ground object target`。主体覆盖按可见投影取得，可做轮廓、显形、受损、隐身边缘。对象遮罩只用于 `body` 与 `world` 阶段。
- 材质分别在 `ground`、`body`、`world` 合成，每阶段四个 `pass`，编号 0–3。`blend` 可选 `alpha`、`add`、`multiply`。`fx_scene` 读取当前通道开始时的战场副本。需要扭曲上一层时分到后续通道。用 `order` 调整同阶段同通道重叠顺序。
- PNG 与 APNG 序列放在工程 `Assets/` 下。工坊按给定顺序生成一张 PNG 图集并在提交前核对源文件。材质 `texture`、可选 `auxiliary` 共用 `atlas=[列,行]` 和 `frames`。每边最多 4096。例子中的 `divisor` 表示按宽、高分别缩小，取 1–8。

```json
{
  "atlases":[{"output":"Mist.png","sources":["Mist/000.png","Mist/001.png"],"divisor":2}]
}
```

用 `playback={"fps":30,"ticksPerSecond":15,"first":0,"length":24,"repeat":true}` 指定片段。这里的 15 是作者选择的演出速度。需要非均匀抽帧时可改用归一化的 `frame` 轨道。两者不能同时用。体积密度可烘成切片，用 `fx_volume` 三线性取样，或用 `fx_integrate` 做固定八步的前向累积。可搭配法线或遮光贴图。运行端没有通用实时流体求解器。

### 离场、遮挡与地表

替换独立原生动画时，至少保留一个锚定原点、不依赖对象覆盖图、在单位或世界阶段绘制的基础层。即使没有显式遮罩，使用 `fx_target` 或 `fx_object` 的材料仍依赖覆盖图。只有依赖层时，运行端会保留原生动画。可将微弱底光和被车身挡住的高亮分为两层，避免覆盖图不足时两者同时消失。

做两点传送时，把本地选点球绑定到 `preview`。`depart`、`arrive` 表示两端光束开始，单位实际出现后才有 `transport`。单个对象进入传送状态时，可以用 `{"event":"object","name":"MTNK","effect":"Vacate","when":{"departing":true}}` 触发离场效果。要跟随本车轮廓，图层选 `mask="target"`。切记把示例单位 ID 换成模组中的真实节名。

在 `body` 或 `world` 着色器里，`fx_underlay(f.pixel)` 读取本帧地表特效合成后、单位绘制前的底图。用同一个像素的 `fx_scene` 混合底图即可实现车身透明化。这个底图按需创建，受当前战术窗口和迷雾限制。使用 `ground` 时禁止读取它。地面起伏可用 `fx_terrain` 的第二、第三分量做高度修正和覆盖判定。高度按层级量化，斜坡、桥面和重叠精灵仍需逐帧检查。

```wgsl
fn shade(f: Fx) -> vec4f {
    let ground = fx_underlay(f.pixel);
    let inside = fx_target(f, f.pixel);
    let alpha = smoothstep(0.0, 0.82, f.phase);
    return vec4f(ground.rgb, inside * ground.a * alpha);
}
```

联机时，客户端会等到逻辑帧提交再向表现层提供这帧分批产生的发射、射击和附着通知。声音仍按各自原来的边界投递。可见性按本地视角检查，对手私有的首个选择点也不能通过通用 `launch` 读取。同一目标被取消、移出视野、发生碰撞或消失时，请检验尾迹与绑定回收。脚本直接触发技能时可能没有玩家选点阶段。

### 长序列与分档

普通 PNG 图集始终提供基础画面。高画质可加 `detail`，以较高分辨率或帧密度替换当前页。所有页仍须在工坊工程和插件文件表中登记。下面的材质使用 4 帧基础图集，高清序列共 7 帧，第二页的首帧复用第一页末帧。

```json
{
  "shader": "Cloud.fx.wgsl",
  "texture": "CloudBase.png",
  "atlas": [2, 2],
  "frames": 4,
  "stage": "world",
  "detail": {
    "atlas": [2, 2],
    "rate": 2,
    "pages": ["Cloud00.png", "Cloud01.png"]
  }
}
```

- 着色器用 `fx_smooth_image(f, f.uv)`。相邻帧先预乘透明度再插值。素材应保存为直通透明度 RGBA PNG。方向分段和辅助采样器不要与高清页共用同一材质。
- 至少两帧基础图集。`rate` 取 1 到 4，表示每对基础帧之间的细分数。页数为 `ceil((基础帧数 - 1) × rate / (列数 × 行数 - 1))`。保留相同裁边、锚点和归一化时间轴。每页大小相同，行列必须整除。尾页的空格可用末帧填充。
- 单张 PNG 最多 16 MiB，工程的 PNG 编码总量上限 120 MiB。常驻图集合计不超过 24 × 1024² 像素。高清页单页不超过 4 × 1024² 像素，合计不超过 96 × 1024² 像素和 96 页。单场景最多常驻 4 个高清页。这个页数不包括基础图、临时解码缓冲或场景快照。
- 固定低、中档跳过高清文件。高档按投影面积排序，后台解码、预取并共享页面。页面未就绪或读取失败时按同一时间采基础图。高清路径仍有预读压缩 PNG 的成本。基础图缺失会拒绝自定义包。热更新、制包与离线校验要求文件齐全。
- `detailFallbacks` 反映载入时回退的材质数。用 `detail` 中的命中、解码错误、上传与常驻字节核对播放过程。`snapshotBytes` 反映场景快照开销。观察高低档时也要核对 `dropped`、`degraded` 和具体丢失层。设备的进程专用显存须另测。

逐层取证时先把所有未显式设置的 `stream` 固定为原来从 0 开始的图层索引，再从副本移除待检查的层。否则后面粒子的随机分布也会改变。

### 在单位上定位

```json
{"material":"lamp","anchor":"target","socket":{"node":"Lamp.L","pivot":"body","flh":[92,-28,35],"required":false,"orient":true}}
```

`node` 精确匹配实际绘制的 GLB 车辆或飞机部件树里的唯一名称，空节点也可以。跟随当前机体、已选炮塔或炮管的姿态和模型动画。方向沿节点局部 +Z。没有此节点时，默认用车体 `body` 或炮塔 `turret` 的 FLH 偏移量，单位是 lepton，256 为一格。设 `required=true` 则不画。离线采样只能算出偏移回退，实机用 `glbMarkers`、`flatMarkers`、`unavailablePoses`、`missingMarkers` 区分。

预烘焙方向用 `socket={"pivot":"turret","directions":8,"firstFacing":224}`。支持 8、16、32 面。每面先放完自己的全部帧，再放下一面。按朝向字节顺时针，逆序设 `reverse=true`。示例朝向 224 对应等距画面正上方。先选方向，再在本段里播片，固定光照来自每面素材。不能同时开 `orient`。开火取已经计算好的炮口坐标，附加偏移会再移一次。

### WGSL 输入

只写有界函数，入口固定为 `fn shade(f:Fx)->vec4f`。按直通透明度返回显示色 RGB 和 alpha。引擎负责颜色转换、图层透明度、迷雾和合成。禁止自定义入口、循环、全局状态、原始纹理、任意存储与计算着色器。预检会解析和验证 WGSL，最终须在目标显卡回读画面。

| 函数 | 用途 |
| --- | --- |
| `fx_scene`、`fx_world`、`fx_visibility` | 当前战场颜色、投影后的世界像素、可见程度 |
| `fx_depth`、`fx_soft`、`fx_object`、`fx_target` | 当前深度、交界柔化、可见物件和本实例主体的覆盖。深度没有完整三维几何信息 |
| `fx_terrain` | 水面、地势和有效覆盖，第三项为 0 时用普通地表回退 |
| `fx_frame`、`fx_image`、`fx_smooth_image`、`fx_aux`、`fx_aux_frame` | 选帧、普通或平滑采样、辅助图集 |
| `fx_noise`、`fx_hash`、`fx_ring` | 程序噪声、视觉随机数和环形衰减 |

## HUD 时间轴

在插件的 `plugin.toml` 的 `[runtime]` 下登记 `presentation="hud.lua"`。下例调用示例库中的时空折叠与水面放电。地图需要在当前玩家视野中有相应地格。

```lua
local field
UI.onChange("frame",function(t)
    if t==10 then
        field=FX.spawn("Fold",{cell={48,48},radius=4,seed=301})
    elseif t==32 then
        FX.update(field,{radius=5,params={green=0.87,warp=21}})
    elseif t==47 then
        FX.stop(field,12)
        FX.signal("surge",{cell={48,48},seed=284})
    end
end)
```

`FX.signal` 返回的句柄一起管理该信号产生的全部分支。一个插件不能操作另一个插件的句柄。回调在客户端生成请求，下一次提交的逻辑帧处理。可用 `follow`、`target` 指定可见对象 ID，或提供 `position`、`destination` 的世界坐标三元组。更新时指定的参数要在受影响的每个效果中声明。靶点进入迷雾、装载、死亡或换代时会停止取它的新位置。需要玩法的动作走同步规则，不能用本机回调推算伤害或让粒子抵达决定生效。

每个效果可有最多八条 `sounds`，例如 `[{"at":6,"sound":"TeslaTankAttack","anchor":"origin","cooldown":10}]`。填游戏已注册的声音 ID，首次循环的相对逻辑帧触发。每个提交帧最多发出八个请求。相同 ID 共享冷却，实际播放仍遵守游戏音量和位置衰减。原生音效保持原有播放逻辑，注意重复。

## 降级与调试

`fx_describe` 会分别列出当前能直接做、需要近似、需要新增能力的项目。先把能在现有规则与渲染通道内完成的部分写成模组。需要近似时在预览旁写明差异。这里的阶段名、限制与参数以该指令返回的运行时版本为准。

清单上限 256 KiB。单个着色器最多 16 KiB。每张 PNG 至多 16 MiB，宽高各不超过 4096，全部纹理共用 25,165,824 像素预算。按完整画布估算，透明像素也占空间。每个效果最多 32 层、8 个命名参数，单轨最多 32 个键。全局最多 512 个施放实例。大量烟雾与水花先烘成分层素材，粒子波和目标挂件在战场上生成。

| 环境变量 | 使用方式 |
| --- | --- |
| `OREO_FX_QUALITY` | `low`、`medium`、`high` 对应 0、1、2 档，每帧分别最多 512、1536、4096 个绘制实例。默认高档。`off` 关闭整套 BattleFX。`auto` 在支持计时的程序地表场景跟随已有 GPU 预算 |
| `OREO_FX_WATCH=1` | 仅离线，每 15 个逻辑帧检查一次当前模组的清单、着色器与贴图。改坏时留用上一份可用版本。修正依赖文件后重新检查。热更只用于调试，最终重启复测 |
| `OREO_FX_TRACE=1` | 在 `logs/ra2.log` 查 `BattleFX` 的加载结果、施放编号、触发、帧和声音请求 |
| `OREO_FX_FLASH`、`OREO_FX_SHAKE`、`OREO_FX_DISTORTION` | 0 到 1，分别衰减标记了 `sensitivity` 为 `flash`、`shake`、`distortion` 的层。默认 1。它们只影响打过标记的新图层，原生闪光和未标记层仍可能明亮 |
| `OREO_FX_AUDIO=0` | 关闭新增的声音请求。原生声音和全局音量单独设置 |
| `OREO_TERRAIN_PROFILE=1` | 在支持的设备上检查日志中 `BattleFX GPU sorted ms` 的阶段耗时。`OREO_TERRAIN_TARGET_MS` 是程序地表共用预算，不能当作特效专用时限 |

为关键效果设置更高的 `priority` 并在低档实测。层的 `order` 只改变绘制顺序。`minQuality` 不达标的层可用 `fallback` 指向更简单的材质。没有回退则跳过。即使低于数量上限，采样预算、屏幕覆盖、可见性和深度仍然会影响绘制。真实命中提示和游戏判定应独立于此通道。

### 用 MCP 把视觉要求写成验收条件

例如在跨河过场工程里，调用 `fx_trial` 时，`scenario.captures` 包含 44、83、118、184，`checks` 可用下面的数组。每次测试最多 64 条。指定 `effect` 时只能核对该效果的 `active`、`playing`、`stopping`、`drawn`、`historySamples`。`audioCues` 为累计发出的请求，静音时仍可检查。

```json
[
  {"frame":83,"effect":"Bridge","metric":"drawn","op":"ge","value":1},
  {"frame":118,"metric":"audioCues","op":"eq","value":2},
  {"frame":184,"metric":"active","op":"eq","value":0}
]
```

### 让 AI 通过游戏界面释放技能

指定 `--game` 后一共开放 15 个工具。`fx_describe.player` 提供玩家用例格式和示例。`fx_player` 复用工坊的玩家验收入口。每次传一个内联用例、一个分辨率和 1–4 个截图帧。省略 `resolutions` 时为 1280×720。地图 ID 来自 `fx_maps`。`inputs` 至少含一次点击、拖动或按键。禁止直接执行 `actions`，最后一个输入后需要至少一条模拟断言。目标坐标按该机位的客户端像素填写。按钮位置随分辨率、侧栏和视野变化，先看实机截图再写点位。

下面是配套 Refraction 地图的一段。外层 `base` 取当前 `fx_inspect.revision`。场景已有一辆位于 (46,54) 的 MTNK，在 (54,46) 附近有足够的落地空间。依次检查预览、两端光束、五辆车抵达、退场。换地图时同时替换对象、坐标、时间和预期数量。

```json
{
  "base": "<revision>",
  "case": {
    "version": 1, "goal": "测试传送选择与到达",
    "targets": ["prism.lab/BattleFX.json"],
    "plugin": "prism.lab", "map": "project/Showcase.map",
    "frames": 182, "captures": [52,75,148,177],
    "actors": {"lead":{"owner":"human","type":"MTNK"}},
    "inputs": [
      {"op":"click","frame":12,"point":[1106,379],"button":"left"},
      {"op":"click","frame":20,"point":[214,411],"button":"left"},
      {"op":"click","frame":67,"point":[814,411],"button":"left"}
    ],
    "assertions": [
      {"frame":148,"actor":"lead","metric":"x","value":54},
      {"frame":148,"actor":"lead","metric":"y","value":46}
    ]
  },
  "checks": [
    {"frame":52,"effect":"Fold","metric":"active","op":"eq","value":1},
    {"frame":75,"effect":"Lift","metric":"drawn","op":"ge","value":1},
    {"frame":75,"effect":"Land","metric":"drawn","op":"ge","value":1},
    {"frame":148,"effect":"Rebuild","metric":"active","op":"eq","value":5},
    {"frame":177,"metric":"active","op":"eq","value":0}
  ]
}
```

按 `input.steps` 核对实际操作。用 `fx_frame` 在当前连接中打开返回的 `trial`，同样可用 `fx_compare`。`firstFailure` 标注玩家操作或状态失败，视觉计数的失败看 `checks`。换个分辨率时发起新用例。对于不用点击的过场和需要人为布置伤害、修复或移动的受控场景，使用 `fx_trial`。

### 诊断

| 现象 | 排查顺序 |
| --- | --- |
| 没出现 | 检查 `runtimeOk`、声明、事件名、`event`、`subject`、起止帧和 `active`。加载失败先查资源路径和 WGSL 验证消息 |
| 数量对但看不见 | `drawn` 只表示进入绘制队列。用 `fx_frame` 看最终画面，核对 `culled`、`missingCoverage`、遮罩、视野、深度、透明度和阶段。用同机位开关对照避免被地形动画误导 |
| 低档丢层或耗时异常 | 查 `degraded`、`dropped`、`castDrops`、`copies`、`passes` 与 `batches`。先缩小屏幕覆盖和减少读回战场的通道，再降低远景实例数 |
| 轨迹断开、灯没跟上 | 查 `historySamples` 和挂点计数。核对节点大小写、炮塔编号、目标可见性与帧内姿态。传送时断开轨迹是正常行为 |
| 有两个爆炸 | 查独立动画绑定与 `nativeReplacements`，检查是否同时使用了整片与分层，另查原生专用演出开关。关闭 BattleFX 后验证原生动画仍可播放 |
| 大范围冲击没有推动树 | 检查地图 `[OreoTerrain]` 的 `Enabled=yes`、`Scars=yes`、弹头冲击强度与有效地表。用 [TerrainImpact.WaveFrames](terrain-impact.md) 设置到达外圈的帧数。强热冲击可启用 `TerrainImpact.CharredTimber=yes` 保留焦枝。普通地图树与程序树分开检查 |

### 在本机导出一段实机连续回放

工坊本地 `--rpc -` 的 `pack.play` 接受已有的编译包、地图和玩家输入。只向这一次工坊子进程传 `OREO_STUDIO_REEL=66`，同时令请求的 `frames` 为 77，可录制第 66 至 77 帧共 12 张。首尾均包含。不要持久设置全局环境变量。与此开关无关的普通播放保持原行为。

这条路径仅支持本地 1280 × 720 有脚本输入的单人试跑。一次最多 900 帧，结束帧后为读取图片预留两帧。输入在请求结束前完成。`result.reel.directory` 和 `result.reel.manifest` 提供保存路径、每帧 PNG 摘要及模拟状态摘要。源码场景使用同一开关时，`captures` 必须非空并落在录制区间内。源码与正式包使用各自的帧时钟，比较前先对齐事件。盲测、图层探针、性能测试分开执行。

导出前先确定播放时钟。要还原单机 `GameSpeed=2` 的画面，每个逻辑帧用两个 16 毫秒节拍，连续图序按 `125/4` 帧每秒播放。要匹配内置回放视频工具，读回放头的 `tick_hz`。两者可能不同。不要用录制进程的耗时推算帧率。

图层探针的 `geometry.battleFX.vegetation` 中，`charredFallingTrees`、`charredSettledTrees`、`swayingTrees` 统计地图明示的程序树按根部记录处于受热倒伏、落地保留和弯曲回弹的数量。根部总计还包括地被等位置。它们只用来检查演出时序，屏幕上的可见性要另看截图。

做开关对照要固定地图、游戏文件清单、输入与镜头，先比较模拟状态和事件，再看画面。磁盘写入和 GPU 读回会改变耗时，性能数据应从关闭录制的独立试跑采集。

### 交付边界

目标是支持该接口的桌面引擎。程序烟雾使用固定采样或预烘焙切片，地表投影与目标覆盖取自当前视图。实时三维流体求解、任意计算或存储着色器、逐骨骼表面采样、规则接口没有提供的碰撞与新同步玩法，仍需另行扩展。读档、跳转或热重载后不要假定之前的 HUD 句柄仍有效。持久状态应保存在同步规则中，再按可见状态重建表现。

最终报告写清执行程序、资源包、画质、真实输入、命中名单、截帧、结束清理和降级项。联机单独比较两端逐帧状态，允许客户端视野与画质不同。工坊验收不会自动证明联机同步或目标显卡性能。
