# Forge 素材生产

用 `Assets/recipes.json` 说明项目需要哪些图像、模型和声音。工坊按配方检查源文件、构建依赖、生成可复核的编辑操作。正式资源通过[项目事务](forge.md#2-查询依赖规划写入和撤销)登记到插件的 `files`，能预检、回滚和打包。

## 先跑一个完整样例

在源码仓库执行。把 `$studio` 换成本地编译的工坊程序。

```powershell
python -m tools.forge_examples.assets --studio $studio
python -m unittest tools.forge_assets.test_adapters
```

[样例](../../tools/forge_examples/assets.py)把 EngineLab 复制到临时目录，构造 8 份小素材，启动独立的 `--serve` 进程。它检查队色遮罩、SHP/PAL、VXL/HVA、带动画的 GLB 和 PNG 转 DDS，故意破坏一份缓存，尝试过期提交，核对包内每个产物的摘要，再撤销两次写入。修改图标后，图标、纹理和引用图标的模型需要重新检查。模型原始字节未变，正式工程只改写两张图片。另外 5 项应当命中缓存。

默认不启动游戏，也不需要安装任何美术工具。加 `--data $gameData` 时，会额外在隔离候选上跑 EngineLab 无头场景。报告中的 `headlessVerified` 表示是否跑过这一步。

## 最小工程

以下示例用 EngineLab 的插件 ID `lab.arc`。把一张 128×128 静态 PNG 放到 `Mods/EngineLab/Assets/src/icon.png`，在同一工程的 `Assets/recipes.json` 保存以下内容。

```json
{
  "version": 1,
  "recipes": [
    {
      "id": "badge",
      "plugin": "lab.arc",
      "source": "src/icon.png",
      "output": "badge.png",
      "meta": {
        "size": [128, 128],
        "pictureSize": [64, 64],
        "anchor": [64, 112],
        "scale": 0.5,
        "muzzles": {"front": [64, 48]},
        "events": [{"name": "emit", "frame": 0, "muzzle": "front"}]
      }
    },
    {
      "id": "texture",
      "plugin": "lab.arc",
      "from": "badge",
      "output": "button.dds"
    }
  ]
}
```

调用 `asset.inspect {"id":"badge"}`，应能在 `details` 看到 2 倍图、炮口相对锚点的偏移 `[0,-32]` 和第 0 帧的事件。这个例子会同时发布 PNG 和 DDS。只想发布 DDS 时，去掉第一条配方，将第二条的 `from` 改成 `"source":"src/icon.png"`。

## 从规划到打包

下段 Python 里的 `call` 返回 JSON-RPC 响应中的 `result`，遇到 `error` 时抛出异常。完整调用器见 [workflow.py](../../tools/forge_examples/workflow.py)。使用 `--serve` 就能完成整个流程。运行 `project.verify` 需提供本机游戏数据。

```python
plan = call("asset.plan", {})
if not plan["ok"]:
    raise RuntimeError(plan["diagnostics"])
built = call("asset.build", {
    "base": plan["base"],
    "targets": plan["targets"],
    "fingerprint": plan["fingerprint"],
})
if not built["ok"]:
    raise RuntimeError(built["diagnostics"])

base = built["base"]
if built["edits"]:
    proposal = dict(base=base, edits=built["edits"])
    candidate = call("project.plan", proposal)["candidate"]
    edit = dict(proposal, candidate=candidate)
    audit = call("project.probe", dict(edit, method="asset.audit"))["result"]
    if not audit["ok"]:
        raise RuntimeError(audit)
    check = call("project.verify", proposal)
    if not check["ok"] or check["candidate"] != candidate:
        raise RuntimeError(check)
    saved = call("project.apply", dict(edit, verify=True))
    if not saved.get("saved"):
        raise RuntimeError(saved)
    tx = saved["transaction"]
    base = tx["revision"]  # 同时保留 tx["undo"] 供撤销使用

if not call("asset.audit", {})["ok"]:
    raise RuntimeError("Unresolved assets")
package = call("pack.build", dict(base=base))
assert call("pack.verify", dict(id=package["id"]))["verified"]
```

`asset.build` 只填充缓存。它返回的 `assetBuild` 操作只含目标 ID 和指纹，大文件不走 Base64。`project.plan`、`project.verify` 和 `project.apply` 都会重新核对输入。保存前再检查一次，防止运行长测试期间源文件变化。若出现冲突，重新规划并检查差异。`project.undo` 使用刚才保存的 `{"base":tx["revision"],"undo":tx["undo"]}`，只恢复正式资源及对应插件的变更。源文件和配方属于作者工作区，需要单独保存版本。

| 方法 | 参数 | 用途 |
| --- | --- | --- |
| `asset.describe` | 无 | 查询当前版本、格式、配方字段和限制 |
| `asset.list` | 无 | 查看 ID、来源、直接依赖、被引用项和正式文件摘要。没有配方文件时返回空列表 |
| `asset.inspect` | `id` | 在内存检查选中配方及依赖，返回 `recipe` 和实际解码的 `details` |
| `asset.plan` | `targets?` | 返回项目版本、依赖顺序、缓存状态、待安装或过期文件和指纹 |
| `asset.build` | `base targets? fingerprint?` | 核对版本和可选指纹，写入受检缓存并给出 `edits`。无变更时数组为空 |
| `asset.audit` | 无 | 对照整个受管工程，全部产物已安装且一致时通过。没有配方时 `declared=false` |
| `asset.diagnose` | `targets?` | 直接核对磁盘上的配方源和目标文件，跳过项目资源加载和缓存，不校验插件归属 |

`targets` 是非空且无重复的 ID 数组，省略时处理全部配方。只查 `["texture"]` 时也会检查它引用的 `badge`。输入变化后若要重建所有下游，省略 `targets`。无关分支会自行命中缓存。

- `ok` 表示选中的构建能通过检查。`current` 还要求产物已在工程中并且内容一致。`asset.audit` 将 `current` 作为是否通过的依据。
- `rebuild` 和 `reused` 是本次缓存未命中、命中的配方 ID。`changed` 是实际需要写入的文件名，分为 `missing` 和 `stale`。改动元数据也会影响依赖指纹，但相同字节不会重复写盘。
- `diagnostics` 给出严重程度、ID、源文件、输出名和 `Assets/recipes.json#/recipes/N`。结构错误、未知引用、循环和版本冲突会直接返回 RPC 错误。单个输入内容有误时，检查 `ok=false` 和每项诊断。任何一项失败时均不生成编辑操作。
- 如在工坊外误删了已经登记的正式文件，完整工程会拒绝加载。先用 `asset.diagnose` 读取 `sourceMissing`、`missing` 和 `stale`。从备份或版本库恢复缺失的受管文件，再规划更新。磁盘诊断不会写入占位文件。
- 需要查看实际像素或四方向模型投影时，在候选上用 `project.probe` 调 [visual.asset](forge-visual.md#回归与素材检查)。正式保存后可以直接传 `{"file":"badge.png","seam":true}`。预览有独立的图像预算。

## 配方与检查规则

每项需要唯一的 `id`、已有插件的 `plugin`、平铺在工程根目录的 `output`，以及 `source` 和 `from` 中的一个。源路径相对本项目 `Assets`，用 `/` 分隔。`from` 使用另一配方的产物作为输入。可选 `sha256` 是小写十六进制的输入摘要，适合固定外部导出结果。额外依赖用 `depends` 数组声明。大小写冲突的输出、绝对路径、设备名、目录跳转、符号链接和 Windows 重解析点会被拒绝。

| 类型 | 引擎验证与元数据 |
| --- | --- |
| PNG/APNG、WebP、DDS、PCX | 尺寸、帧数、空帧、接触边界的像素数、半透明像素数和 RGBA 摘要。DDS 读单张二维纹理的最高分辨率级别，PCX 不设透明索引 |
| SHP、PAL | SHP 帧偏移、画布、占用像素、16 至 31 号队色索引。PAL 长 768 字节，超过 6 位的分量给出警告 |
| VXL、HVA | 体素、部件、模型边界、法线和变换。配方输出同名时自动成对，检查部件数量、名称和顺序。HVA 必须有同名 VXL |
| GLB | 使用引擎读取网格、贴图、节点、UV、法线、刚体动画与 `body` 范围。默认时序跟随引擎为 `body` 选中的动画 |
| WAV | 单声道或双声道的 8/16 位整数 PCM、IMA ADPCM，检查数据长度和解码结果，报告采样率、时长、峰值与满量程样本数 |

同扩展名的产物直接保留原字节，包含图片注释或其他内嵌信息。发布前请检查这些信息是否适合分享。静态 PNG、WebP、DDS、PCX 可以转成 PNG 或 RGBA8 DDS。转码按引擎解码的 8 位直通 Alpha 像素核对。生成的 DDS 为单层、无压缩，不自动生成 mip 链。多帧输入不会隐式取第一帧。

`meta` 是制作与验收信息。保存资源会登记文件名，绑定单位、界面和技能仍需显式修改 ART、布局或脚本。

- `size`、`frames` 要与解码尺寸和帧数相等。`pictureSize` 是游戏画布尺寸，每边 1 到 4096，像素尺寸要按同一正整数倍放大。`modelSize` 为 GLB 的 `body` 前向长度，单位为 Lepton，范围 1 到 1536。检查通过后 `details.art` 给出相应 ART 字段。
- `anchor` 和 `muzzles` 的坐标系一致。图像用左上角为原点的二维像素，模型用本地三维坐标。GLB 的 +Y 向上、+Z 向前、+X 向左。`muzzleOffsets` 等于炮口坐标减锚点后乘 `scale`。省略时锚点取原点，比例取 1。
- `teamColor` 取 `indexed` 时检查 16 至 31 号索引，取 `none` 时禁止这些索引。也可以给出一条遮罩配方 ID，产物名应为同主文件名的 `.mask.png`、`.mask.webp` 或 `.mask.dds`，且至少一个像素的红通道不低于 128。图片遮罩需与图片同尺寸、同帧数。GLB 遮罩要求模型有 UV，遮罩为单帧。SHP 和 VXL 可以用 `palette` 指定 PAL 配方 ID。
- `events` 每项有事件名 `name` 和从 0 开始的 `frame`。可用 `clip` 选择 GLB 动画，用 `muzzle` 引用炮口，用 `asset` 引用其他配方。`details.events` 解析出对应文件名和偏移量。设置整数 `fps` 后还会给出该制作帧率下的毫秒时间。这些标记不会自动触发游戏事件。

## 本机工具

[导入工具](../../tools/forge_assets/)仅由本机命令行显式调用。以下 PowerShell 片段从源码仓库运行。令 `$project` 指向自己的 EngineLab 副本，其他变量指向本机已安装的程序、工作流或素材。每条命令独立执行。

```powershell
$owner = @("--project", $project, "--plugin", "lab.arc")

python -m tools.forge_assets import @owner --id hull --input .\art\unit.vxl --output unit.vxl
python -m tools.forge_assets import @owner --id pose --input .\art\unit.hva --output unit.hva

python -m tools.forge_assets blender @owner --id ship --input .\art\ship.blend --body Hull --blender $blender --output ship.glb

python -m tools.forge_assets oreofx @owner --id blast --input .\fx\blast.json --oreofx $fxMcp --output blast.png
python -m tools.forge_assets oreofx @owner --id spark --input .\fx\spark.shp --palette .\fx\spark.pal --output spark.shp

python -m tools.forge_assets workflows --root $workflowDir
python -m tools.forge_assets comfy @owner --id grass --workflow $workflow --input $pngResult --output grass.dds
python -m tools.forge_assets klein @owner --id ash --port 8188 --input examples/forge/assets/ash.json --output ash.dds

python -m tools.forge_assets sonniss @owner --id click --library $sonniss --input $relativeWav --output click.wav
```

- Blender 在后台离线打开可信工程，禁用自动脚本。`--body` 仅在内存中重命名指定物体，导出后不保存源场景。当前运行时使用刚体节点，贴图需要内嵌 PNG。带骨骼蒙皮或形态键的网格会被拒绝。
- Oreo FX 使用 `OreoFX-MCP.exe` 的独立 `--batch` 模式。传入源工程 JSON 时等待完成，并检查 `clipped`。主动接受触边可加 `--allow-clipped`。输出扩展名选择 `.png` 动画或 `.shp` 加自动生成的 `.pal`。也可以直接导入已渲染的 APNG 或 SHP/PAL。不会连接当前编辑器。
- `comfy` 读取本机编辑器或 API 格式的工作流 JSON，识别 `SaveImage`、`OreoTerrainDDS` 和 `OreoTerrainMixDDS`。手动选定对应的 PNG、WebP 或 DDS 结果，工坊在 `asset.build` 中生成 DDS。这条命令只登记工作流摘要及节点类型，不能证明某张图确由该工作流产生。
- `klein` 向本机正在运行的 ComfyUI 提交一次真实推理。需要 `flux-2-klein-4b-fp8.safetensors`、`qwen_3_4b.safetensors`、`flux2-vae.safetensors` 和 Advanced Tiling。修改[方形地块样本](../../examples/forge/assets/ash.json)的 `text`、`seed` 和 `size`（512、768 或 1024）。脚本只使用内置的双轴平铺流程，连接 `127.0.0.1` 的指定端口。提交前检查队列，拒绝已繁忙的服务。它校验本次任务编号、输出路径、文件类型和尺寸，登记 PNG、参数和来源摘要。运行前请确认本地节点和模型可信。超时不会清空队列或中断其他任务。执行后同样需要 `asset.plan` 和工程写入才能得到 DDS。`asset.build` 只处理现有输入，不会启动生成模型。
- Sonniss 的 `--input` 必须是所选本地库内的相对 WAV 路径。8/16 位普通 PCM 保留原字节。适配器遇到 24/32 位整数 PCM 会提示，只有显式加 `--pcm16` 才生成保留采样率和声道数的 16 位工作副本。检查授权后再分发使用了这些素材的包。

工具在 `Assets/sources` 以内容摘要保存输入，在 `Assets/receipts` 记录来源摘要，最后原子替换配方清单。重复导入相同素材不会重写清单。要更新同一 ID，传入上次导入返回的 `--replace <manifestSha256>`。更新时重新检测的帧数、帧率和尺寸优先于旧记录，保留无关的制作信息。本次显式传入的 `--meta` 拥有最高优先级。用 `--meta file.json` 合并制作信息，用若干 `--depends ID` 指定依赖。导入命令成功后继续执行 `asset.plan` 和项目事务，检查实际解码结果。

## 预算和缓存

每个清单最多 128 项、256 KiB。单个源或产物最多 96 MiB，单次输入和输出分别最多 256 MiB。GLB 自身上限为 64 MiB，HVA 为 8 MiB。每帧最多 16,777,216 像素，每边不超过 16,384，动画最多 8192 帧，画布乘帧数最多 134,217,728 像素。其他引擎格式限制仍然适用。

常规项目的缓存位于 `StudioOutput/Forge/<项目名>/asset-cache`，上限 1 GiB。每项的输入字节、配方、依赖指纹和依赖产物摘要共同决定缓存是否有效。直通素材只缓存凭据，转码素材另存输出字节。同一工作区服务最多记住 128 份小型解码结果。新会话首次使用时会独立解码核对，即使两个服务运行在同一线程中。写入和交付前会独立复核。命中时仍会重新计算输入与输出摘要，可通过 `items[].reusedDecode` 识别本次是否复用了解码结果。删除缓存后可按配方重建。缓存、收据、工作流和原始源目录不会随正式资源自动发布。
