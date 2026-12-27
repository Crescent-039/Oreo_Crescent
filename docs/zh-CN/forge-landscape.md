# Oreo 程序化地形

想从空地图开始，打开工坊的 **制作与验收 → 地形与地图 → 生成地形**。已有地图可以选择 **地表换肤**。两条路径都先给预览和检查结果，点击「检查并写入」并确认后才会修改工程。使用同一版本工坊开启项目，在 `config.toml` 指向可用的游戏数据。命令行服务传入 `--data`。

| 要做的事 | 设置 | 对游戏的影响 |
| --- | --- | --- |
| 生成可打的地图 | `landform` | 编译出真实地块、高度、坡面、河桥、矿区和起点。坡道、桥与实体布景参与游戏规则 |
| 改地表质感和季节 | `surface` 或地图内的 `[OreoTerrain]` | 渲染地表材质、积雪、湿度和痕迹。保留原有行走成本、高度、建筑占地及视野规则 |
| 让 AI 找出合适的图 | `map.search`、`project.probe` | 先比较静态报告，再用实际单机命令和回放验证选定的候选 |

## 用双桥河谷开始

1. 打开「生成地形」，在「调整参数」输入起始种子 `1742`。地图宽高各设 `112`，玩家数 `2`，跨河桥梁 `2`。候选数设 `1` 可固定种子，设 `3` 会依次比较三个候选。
2. 在风格页点击草甸河谷、积雪苔原、浅滩海岸、风蚀荒原或熔岩山地。新建地图时，苔原使用雪地地块，其余使用温带地块。工坊默认是晴天。点击「天气」切换，或到参数页输入周期和湿度。
3. 核对候选数量、选中种子、资源差、可建范围、坡面和起点示意图。点图可放大。示意图用于查看布局，实机材质请在游戏中检查。没有通过检查的候选时，查看明细，按原因调宽地图、减少高台或更换种子。
4. 确认写入 `Maps/Watershed01.map` 等新文件。按 `F5` 或点击「试玩」，选中写入的地图和分辨率进入隔离单机。默认分辨率是 1920×1080，已保存的偏好优先。
5. 若要只换外观，回到「地形与地图」，选中项目地图，点击「地表换肤」。这里切换风格会保留地图原来的战区、地形、实体和任务。选择关闭可停用此地图的程序地表。保存关闭状态后，重新打开再选择原风格会恢复原有参数与 DDS 名称。同一会话内可撤销最后一次未被后续编辑覆盖的写入。

[双桥河谷配方](../../examples/forge/maps/watershed.json) 预设四季循环。`landform` 和 `surface` 可单独使用。常规地图省略这两项，已存在的地图省略 `[OreoTerrain]` 或设置 `Enabled=no` 后使用原有绘制路径。

## 地貌参数

`landform` 适用于版本 1 地图配方。需要 2 至 8 名玩家，`size` 两维各 64 至 224 格。与 `random` 互斥。使用同一工坊、同一战区数据、同一配方和种子可重建地图。生成结果会重新解码并接受 [地图约束](forge-maps.md) 检查。

| JSON 参数 | 默认值或范围 | 用途 |
| --- | --- | --- |
| `height` | 默认 4，0–8 | 自然起伏最高等级。0 保留平地和单独配置的高台 |
| `wavelength` | 默认 28，12–80 | 丘陵尺度，单位为格 |
| `erosion` | 默认 8，0–24 | 按坡降做固定次数的泥沙搬运。最终使用共享角点生成引擎坡面 |
| `baseRadius` | 默认 13，8–16 | 出生区保留的平地半径 |
| `cliffs` | 默认 1，0–8 | 高台数量。每座高台留两条相对的坡道，放不下会拒绝该候选 |
| `river` | 默认不设 | 启用时地图两维至少 96 格。省略或填 `null` 可生成陆图，界面中将桥梁设为 0 |
| `river.width`、`river.bend`、`river.bridges` | 默认 9、8、2 | 河宽 5–16 格，弯幅 0–12 格，低桥 1–3 座。桥头保留直岸和平地 |
| `trees`、`rocks`、`spacing` | 默认 96、0、2 | 树木 0–512，实体岩石 0–256，布景间距 1–8 格。实体岩石限 TEMPERATE |
| `constraints` | 地图顶层 | 可检查出生区可建格、矿量和独立通道等。布景会避开起点、保护路线及已占用区域 |

检查 `report.scenery` 的 `requested` 和 `placed`。可用位置不足时，实际布景可能少于请求值。`surface.gravel` 控制可见小石粒，和 `landform.rocks` 的实体岩石分别调整。

## 在现有地图上开启材质

将下段放在地图 INI。地图中已有同名段时直接修改其参数。选用自定义 DDS 时，另在同一段设置 `BaseDDS`、`SoilDDS`、`RockDDS`、`SnowDDS` 中的一项或多项。

```ini
[OreoTerrain]
Enabled=yes
Biome=Tundra
Seed=1742
Strength=100
Scale=100
Variation=65
Gravel=22
Moisture=35
Weather=Seasons
Period=5400
Tracks=yes
Scars=yes
```

| INI 标签 | `surface` 字段 | 说明 |
| --- | --- | --- |
| `Biome` | `biome` | `meadow`、`tundra`、`coast`、`badlands`、`volcanic`。JSON 枚举使用小写 |
| `Seed` | `seed` | 0–65535。生成地图时默认继承地图种子，直接使用 INI 时默认 0 |
| `Strength` | `strength` | 0–100，默认 100。0 停用材质渲染 |
| `Scale` | `scale` | 20–400，默认 100。50 把纹理特征尺寸缩至一半 |
| `Variation`、`Gravel` | `variation`、`gravel` | 0–100，默认 65 和 30。控制边缘扰动与材质变化、可见石粒密度 |
| `Snow`、`Moisture` | `snow`、`moisture` | 0–100。苔原默认积雪 74，其他风格默认 0。湿度默认 35 |
| `Weather` | `weather` | `clear` 固定初值。`rain` 逐渐变湿和化雪，`snow` 逐渐积雪。`seasons` 循环经过干燥、湿润、积雪和融雪 |
| `Period` | `period` | 240–216000 模拟帧，默认 5400。雨雪模式控制达到峰值所需时间，四季模式控制整轮时长 |
| `Tracks`、`Scars` | `tracks`、`scars` | 默认开启，可分别关闭载具轨迹和着地爆炸、火焰焦痕 |
| `BaseDDS` 等 | `layers.base`、`layers.soil`、`layers.rock`、`layers.snow` | 当前 Mod 根目录的松散 DDS 文件名。例如 `grass.dds`，单层缺失或解码失败时该层使用生成材质 |

四层颜色在世界坐标中采样。控制网格的宽高各限 512 格，设备纹理上限不足时跳过该渲染。地表按高差、土质和距道路、岸线的距离混合，保留真正的水面和桥面。DDS 取 RGB，按层缩放到 512×512 并生成多级纹理。建议使用无缝方图，边长各 16–4096，单文件不超过 24 MiB。文件名限 ASCII 字母、数字、下划线和连字符，含 `.dds` 最多 64 字节。文件路径或越界的配方数值会使该配方失效。

天气作用于地表外观。水体流动、屏幕雨雪粒子和单位移动规则由各自系统控制。痕迹只根据当前可见的地面接触积累，越过桥面、空爆或未观察到的单位不会从幕后补画轨迹。随时间和天气淡化的本地绘制记录不写进存档，不用于模拟或同步判定。

## AI 生成与验收

打开一个独立项目，调用 `map.describe` 获取 `examples.watershed`。两项新增方法均可在本地服务中调用，预览本身不会写入项目。

- `map.search` 传入 `name`、`spec`，可指定 `base` 和 `attempts`，候选数为 1–8，默认 3。文件名不带扩展名。每次用 16 位种子加 40503 并回绕。通过约束的候选按不连通的玩家对数、缺少可达矿的起点数、矿量差、建造格差与矿距差之和、路线长度差依次从小到大比较，同分取第一份。无合格候选时查看 `attempts[].error`。
- `map.surface` 指定 `map` 或 `spec` 之一，另传完整 `surface` 对象。`surface: null` 仅关闭材质。`map.analyze` 用 `pausedSurface` 返回暂停的有效参数。原地重复套用相同配置时，`ok` 为 `false`，`report.unchanged` 为 `true` 且 `edit` 为空，请跳过提交。源为配方、子目录或非 `.map` 文件时还需给新的 `name`。原地换肤建议同时绑定 `base` 和地图 `expected` 摘要。可用 `includeBase64: true` 获取实际地图字节。只重写地表设置段，原始正文、地块包、单位和触发器保留。
- 使用 `project.plan` 绑定返回的 `base` 和 `edit`，用 `project.probe` 在候选上执行 `map.playability`。检查每条命令的 `ok`、`replayVerified` 和地图摘要。通过后再 `project.apply`，保留 `transaction.undo` 供 `project.undo` 使用。地图或工程变化后需重做预览。

换肤和区域编辑复用严格的文本检查。带签名段、外部包含、重复受控段、未知地表标签、带 BOM、未以换行结尾或无法安全改写的地图会返回错误。读写范围和实际通行验证见[局部改图与实测](forge-cartography.md)。

### 运行可复验的示例

在仓库根目录或安装后的 `Forge` 目录运行 [landscape.py](../../tools/forge_examples/landscape.py)。将参数替换为当前工坊程序、游戏数据和可新建的输出目录。

```powershell
python -m tools.forge_examples.landscape --studio ..\OreoStudio.exe --data D:\GameData --artifacts ..\StudioOutput\RiverCheck01
```

示例创建独立空项目，先拒绝不可行的限步路线，再从三个候选中选择地图。两辆坦克分别过桥，基地车跨岸，两方各自采矿，最后摧毁一座桥并绕行。六项均执行单机模拟和回放验证。随后写入地图、换肤、关闭并重读配置、核对重启用的预览、依次撤销三次，最后检查项目逐文件摘要。输出的 `BothBanks.map`、`recipe.json`、`terrain.png`、`search.json`、`playability.json` 和 `summary.json` 独立保留。这里验证实际玩家指令及其重放，画面效果仍需通过工坊试玩或图形测试验证。
