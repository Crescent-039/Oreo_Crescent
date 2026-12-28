# 工坊地表细节与痕迹

按弹头配置弹坑大小、翻土和烧蚀时，请参阅[程序地形与战斗痕迹](terrain-impact.md)。

## 给已有地图换一套地表细节

1. 在「地形与地图」选择工程中的地图，进入「地表换肤」。地图尚未启用程序地表时，先选一种地表风格。新建地图可以从「生成地形」直接开始。
2. 点击上方的「地表细节」。列表顶部有四套预设，点击即可套用。向下滚动可单独切换车辆轨迹、弹坑与焦痕，或输入七项细节的数值。
3. 用右侧「预览地表方案」或「生成并比较」重新检查地图。修改数值会清掉上一次的写入计划。检查通过后点击「检查并写入」，再按 F5 选图试玩。示意图用于检查布局，实际光照、浅滩和弹坑需要在对局中查看。

预设只更新下表中的七个值。地图布局、天气、DDS 贴图、种子和两个痕迹开关沿用当前草稿。调整数值后，工坊会显示匹配的预设名称或「自定义」。

| 工坊项目 | JSON 字段 | INI 标签 | 默认值 | 效果 |
| --- | --- | --- | ---: | --- |
| 地表凹凸 | `relief` | `Relief` | 72 | 调整地表材质的受光明暗 |
| 林下与岸滩 | `ecology` | `Ecology` | 65 | 调整林下、河岸和草石细节 |
| 坡面风化 | `erosion` | `Erosion` | 70 | 调整岩壁和斜坡纹理，地形高度保持不变 |
| 浅滩折射 | `shoreDetail` | `ShoreDetail` | 75 | 调整浅水区和水底折射 |
| 天气磨损 | `weathering` | `Weathering` | 80 | 调整天气引起的积水和磨损 |
| 弹坑深浅 | `craters` | `Craters` | 85 | 调整弹坑视觉深度，需开启「弹坑与焦痕」 |
| 痕迹保留帧数 | `retention` | `Retention` | 0 | `-1` 整局保留，`0` 按痕迹种类使用默认时长，`1–216000` 按指定逻辑帧数保留 |

前六项接受 0 到 100 的整数。写入地图时，工坊会省略与默认值相同的新增标签，保留手动设置的零强度。标签放在 `[OreoTerrain]` 段内，需要 `Enabled=yes` 且 `Strength` 大于 0。配方中的 `landform.erosion` 仍控制生成高度图的侵蚀次数，范围为 0 到 24。

| 预设 | AI 键 | 调整重点 | 痕迹保留 |
| --- | --- | --- | --- |
| 自然均衡 | `balanced` | 恢复七项默认值 | 按类别 |
| 繁茂湿地 | `wetlands` | 岸边植被、浅滩和积水 | 900 帧 |
| 战场遗迹 | `battlefield` | 弹坑与坡面风化 | 整局 |
| 清淡地表 | `subtle` | 减弱纹理与明暗 | 300 帧 |

## 用 AI 接口调整细节

`map.describe` 的 `surfacePresets` 返回[四套预设](../../examples/forge/surface-details.json)。新建地图时，将所选预设合入 `spec.surface`，再调用 `map.search` 或 `map.generate`。编辑已有地图时，`map.surface` 接收完整的地表设置。先用 `map.analyze` 读回配置，合并预设，再提交预览。

以下代码使用[工坊示例](../../tools/forge_examples/landscape.py)中已建立连接的 `call`，仅生成预览。

```python
map_id = "project/BothBanks.map"
base = call("project.index")["revision"]
survey = call("map.analyze", {"map": map_id})
style = dict(survey.get("surface") or survey.get("pausedSurface") or {})
style.update(call("map.describe")["surfacePresets"]["wetlands"])
style["retention"] = -1
preview = call("map.surface", {
    "map": map_id, "base": base, "expected": survey["sha256"], "surface": style
})
```

检查 `preview.ok` 和 `preview.edit` 后，按[地图工作流](forge-landscape.md)规划变更、验证候选并写入。若 `report.unchanged` 为真，跳过本次提交。需要暂时关闭时，提交 `surface: null` 的预览。写入后重新分析地图，可从 `pausedSurface` 取回完整参数。

下列离线示例在新目录创建独立项目，验证湿地方案的搜索与读回、六项实战指令及回放、战场遗迹换肤、停用后恢复预览和三次撤销。请将路径替换为本地工坊程序、游戏数据目录和不存在的输出目录。

```powershell
python -m tools.forge_examples.landscape --studio .\OreoStudio.exe --data D:\GameData --artifacts ..\DetailCheck01
```
