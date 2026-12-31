---
name: oreo-battle-fx
description: Use for Oreo battlefield presentations, superweapon visuals, projectiles, unit and GLB sockets, scene distortion and WGSL materials. Author, test, compare and pack an Oreo mod via the local BattleFX Forge MCP.
---

# 在 Oreo 里做可换包的战场演出

先看 [工坊手册](../../../docs/zh-CN/forge-battle-fx.md) 和 [示例库](../../../examples/gameplay/BattleFX/README.md)。目的是让下一次修改只涉及模组。用户有现成工程时先读取它，保留范围外的素材、逻辑、声明和入口。不要把每个武器的名称或演出时序写进引擎。

## 准备

- 为一个受信任的工程启动一个本地 stdio 服务。`OreoStudio.exe --mod D:\Oreo\Mods\Field --game D:\Oreo\Oreo.exe --fx-mcp`。按实际路径替换。未指定 `--game` 时仍可制作与打包，不能声称完成实机验收。工作区另有启动、静音和联机目录规则时遵循这些规则。
- 调用 `fx_describe` 与 `fx_inspect`。保存版本、`revision`、插件 ID 和 `expected` 中的旧摘要。按 `direct`、`approximate` 和 `requiresEngine` 列出关键能力。需要视觉近似时先说明差别。只有玩法 SDK 缺少判定或渲染器缺少必要输入时再考虑改引擎。
- 先确定真实事件、可见主体、坐标、开始帧、结束条件和失去目标的行为。伤害、保护、位移与随机流只由同步逻辑处理。照片、视频和离线动画仅作为参考。

## 编排

| 目标 | 首选做法 |
| --- | --- |
| 两点传送 | `preview` 做选择球，`depart` 与 `arrive` 让两端光束同帧，`transport` 按真实到达者显形。验收取消、源点、目的地与可操作时刻 |
| 风暴、铁幕、核爆 | `launch` 控制主体，`strike` 叠原生命中，`shield` 吸附保护对象，`detonate` 与 `animation` 区分地面与独立动画。显式核对原画是否保留 |
| 炮口、灯、尾迹 | `fire`、`projectile`、`object`。用 `socket` 的节点或偏移、方向片段和 `history`。检查模型姿态缺失、转向、传送断线和目标死亡 |
| 过场与地图 | `start` 或 HUD 的 `FX.spawn`、`FX.signal`、`FX.update`、`FX.stop`。需要改变规则时调用同步脚本，画面通过可见状态或信号消费 |
| 水、烟、热浪 | 用 Oreo FX 制作透明素材、方向序列、密度与辅助图集，工坊合图。需要当前背景时使用 `fx_scene` 和后续 `pass`。低档先保留关键轮廓与命中点 |

每个镜头先做一个可证实的变化。分开控制进场、峰值和退场。强闪、震动和折射层标记 `sensitivity`。有真实音效时检查原声重复和冷却。先让 `fx_validate` 在内存中编译。`fx_sample` 检查峰值、方向、首尾和断点，`fx_profile` 检查可能同时播放的实例预算。

## 修改与验收

1. 独立新增优先 `mode="extend"`。修改已有定义时传完整 `spec`、改动文件和已检查的旧 SHA-256。`fx_plan` 传 `base` 和 `plugin`，核对结果后 `fx_apply` 原样重发并带 `candidate`。冲突时重读，不能盲目覆盖。记录 `transaction.undo`，需要撤销时在同一会话用最新 `base` 和 `undo`。
2. 重新调用 `fx_inspect`。用 `fx_maps` 选地图。真实玩家操作优先用 `fx_player`，从 `fx_describe.player` 读取格式，提交 `base`、内联 `case` 与 `checks`。一次只测一个分辨率，指定 1–4 个截图帧，核对 `input.steps`。用例禁用直接 `actions`，最后一次输入后检查实际状态。无需输入或需要直接布置状态时，`fx_trial` 指定最新 `base`、一个工坊场景和 1–4 个截图帧。`checks` 的帧必须在 `captures` 内。至少检查一次出现、一次清理和真实玩法条件。把长演出分几轮复现。
3. 阅读 `ok`、`gameplayOk`、`runtimeOk`、各项断言及 `battleFX`。检查 `dropped`、`degraded`、遮罩、挂点和替换计数。`fx_frame` 读取画面，`fx_compare` 在同一会话做局部对照。`drawn` 不能证明像素可见。状态或画面不对时修正并重跑。
4. 在相同地图和操作下切换画质及 `off` 复测。实测取消、刷新、遮挡和退场等与任务有关的分支。涉及联机时单独验证状态与随机流。静音时只报告音效请求。
5. 用 `fx_build` 和 `fx_verify` 验证包，在全新目录用 `OreoStudio.exe --unpack 文件.oreopak --mod 新目录` 复测。交付可编辑源工程、包、可运行入口与实机证据。注明程序版本、需要的游戏数据、局限与是否改过引擎。发布动作另按用户授权执行。

## 高质量画面与回归

- 有源序列时保留锚点、裁边、时间轴和直通透明度原片。用工作台的 `battlefx_plan`、`battlefx_bake`、`battlefx_check`、`battlefx_frame` 生成、检查和抽帧。加入 `material.detail` 前先确认工坊 `fx_describe` 声明支持它。页间重叠一帧，着色器调用 `fx_smooth_image`。冷启动和远景也要有完整基础图。
- 离场用 `object.when.departing` 和随车遮罩。取背景用 `fx_underlay`，只能放在 `body` 或 `world`。首点、移动、遮挡、取消、到达与失去视野分别检查。局部光照、热浪、裂缝和装饰闪电均不改变真实结算。
- 核对同一场景各档的模拟摘要与关键对象。数字相同仍需看图。逐层关闭前，把缺省 `stream` 固定为原始层索引。关闭层后复核粒子序列、战场区和界面区的像素差。脚本输入与回放都要有清理时刻。
- 制作连续回放时使用受信任的本地 `pack.play` 和一次性子进程变量 `OREO_STUDIO_REEL`，明确选择单机节拍或回放工具时钟。单机 `GameSpeed=2` 每刻 32 毫秒，逐刻图序按 `125/4` 帧每秒编码。回放工具以文件头 `tick_hz` 为准。单独测关闭录制时的 GPU 时间和显存，占用数据注明采样口径。详见手册的「长序列与分档」和「在本机导出一段实机连续回放」。
- 程序树随波前响应要有地图地表、战痕和弹头的 `TerrainImpact.WaveFrames`。要保留炭化倒木再开启 `TerrainImpact.CharredTimber=yes`。用图层探针核对受热、倒地、回弹数量，近景检查树根、枝干方向与阴影。
- 联机至少比较两种画质的状态、发射数量、真实目标、落点和画面回调。逻辑中途发射和队列末端发射都要验证一次。未验证网络输入、跨机或公网服务时如实说明。
