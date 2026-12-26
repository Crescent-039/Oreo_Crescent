# 车队行驶验收

从仓库或工具包根目录执行 [convoy.py](../../../tools/forge_examples/convoy.py)。本目录是模板，脚本在独立副本中生成平地地图、逻辑场景和验收策略。保留副本后，可从工坊打开 `<结果目录>/<数量>/Lab/Mods/ConvoyTest`。

```powershell
python -B -m tools.forge_examples.convoy --studio .\OreoStudio.exe --game .\Oreo.exe --data D:\RA2 --artifacts D:\Results\Convoy01 --keep-lab
```

默认测试 512 和 2048 辆卡车。`--units 512` 只选一档。`--repeats` 控制成品性能采样次数，取 1 到 5，默认 3。Windows 可选 `--check-vram` 要求显存采样。`--logic-only` 仅执行两组逻辑检查，无实机性能结论。每次指定新的结果目录。

## 如何读结果

脚本先让车辆原地等待。随后仅改变允许发令的开关，在相同地图、种子和出生点重测同一组断言。观察每一辆原车在地图上的真实格坐标。地图由 [road.json](road.json) 生成，布阵、发令和结算写在 [logic.lua](Plugins/Column/logic.lua)。

| 观察帧 | 字段 | 意义 |
| --- | --- | --- |
| 110 | `orders` | 核实车辆仍在起点后向每个原始对象发一次移动任务，统计返回成功的命令数。 |
| 516 | `advanced` | 在第 480 至 511 帧间每帧最多检查 64 辆车，统计沿路线至少前进 12 格的车辆数。 |
| 836 | `arrived` | 在第 800 至 831 帧间再次检查所有原车，统计确实处于各自终点格的车辆数。终点为起点沿 X 轴前进 36 格，Y 坐标保持不变。 |

`stationary.json` 要求三项均已观测、数值为零且断言未通过。运行错误、遗漏样本或超时都会使对照无效。`driving.json` 要求三项全部达到本档车辆数。用 `summary.json` 查看计数。

完整运行还在成品里对车队截图，采集第 110 帧预热后的性能，并另起一局实际结算。第 840 帧脚本检查命令数和最后一轮实测结果，只有所有车辆达标才判定胜利。进程提前退出或只到达帧数上限均不能通过。记录见 `quality.json` 和 `rolling.png`。

车辆在平地同向行驶，便于稳定复测调度和寻路。每辆车都有自己的终点。此场景未覆盖交火、狭路堵塞和大规模同时死亡。另见[静止车队](../../gameplay/ScaleTest/README.md)和[成品验收](../../../docs/zh-CN/forge-quality.md)。
