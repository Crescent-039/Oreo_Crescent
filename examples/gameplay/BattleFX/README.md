# BattleFX 示例库

这里有一个可独立校验的模组。用 16 个不依赖外部贴图的 WGSL 文件实现 19 个演出效果。复制目录到 `Mods/Field` 即可用同版工坊打开。它只提供绑定和材质，测试时选用含对应部队、武器与超武的地图。完整接入方法见 [制作战场特效](../../../docs/zh-CN/forge-battle-fx.md)。

| 观察目标 | 在 [BattleFX.json](BattleFX.json) 查找 |
| --- | --- |
| 选择两个点、折射、传送双束与显形 | `Fold`、`Lift`、`Land`、`Rebuild` |
| 一次施放、逐车吸附 | `Obsidian`、`Lock` |
| 分散云团和真实雷击 | `Weather`、`Bolt`。云内分支共用随机流，额外电光没有伤害 |
| 原生核爆替换、冲击波与残留 | `Fireball`、`Flash`、`Dust`、`Afterglow`。独立动画的规则与寿命由原系统管理 |
| 水面与放电 | `Tidal`。在 HUD 调 `FX.signal("surge",{cell={48,48}})`。地格要可见，示例自身不主动发信号 |
| 普通武器、移动与受损 | `Muzzle`、`Fired`、`Impact`、`Wake`、`Overheat`。先把通用绑定缩小到需要的武器与单位 |

`Plugins/Prism/game.json` 列举进入包的文件。`logic.lua` 只记录施放事件以便调试。它不创建单位、赋予玩家超武或改伤害。混入已有项目时保留原插件的玩法逻辑，只合并选用的绑定、效果、依赖材质与资源。避免让两个演出系统同时响应同一件事。

## 两个练习

1. 在 `Fold.parameters` 降低 `warp`，在 `lens.fx.wgsl` 中查看背景采样。选择起点、取消、再选两个点，比较球体边缘与被传送的单位。
2. 在 `Weather.layers` 同时调整共用随机流的三组 `count`。核对 `strike` 的真实命中次数和位置。低画质检查保留的云与真实落点。

启用 `OREO_FX_WATCH=1` 后可在离线测试中重读文件。发给别人之前关掉热更，重新打包，并用成品再跑一遍。
