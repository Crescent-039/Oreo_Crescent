# 从玩家操作验收玩法

把玩家要达成的目标放在 `Acceptance/<id>.json`。同目录的 `Scenarios` 仍然适合验证数值、技能和 AI 行为。玩家验收会在独立静音图形客户端里走现有输入分发、控件命中和命令提交路径，再查实际模拟状态。它不会替你调用技能。

先看两个使用同一辆车的目标。

- [点反射按钮](../../examples/gameplay/AegisLab/Acceptance/mirror.json)在 1280×720 和 1600×900 下运行。第 3 帧按可见控件 `mirror` 的实际位置点击，检查按钮文字与提交的插件、命令和参数。第 7 至 9 帧检查单位名、反射冷却条和不应显示的过载状态，第 10 帧检查反射按钮不可用。模拟断言还要求能量 100 → 75、反射状态生效、第 14 帧的冷却剩余 136 帧、反射施法恰好一次、没有触发过载。
- [按 Z 键](../../examples/gameplay/AegisLab/Acceptance/mirror-key.json)单独启动。快捷键绑定到同一控件。若字符键与游戏本身的快捷键冲突，在控件上显式设置 `capture_hotkey`。此选项只对当前可见、匹配的普通字符键生效，保留组合键和文字输入路径。

## 最短验证路径

在有配套游戏和数据的程序目录运行。若服务尚未启动，先用 `.\forge.ps1 start -Project AegisLab`。

```powershell
.\forge.ps1 call acceptance.describe
.\forge.ps1 call acceptance.list
.\forge.ps1 call acceptance.run '{"case":"mirror.json"}'
.\forge.ps1 call acceptance.suite
```

持续集成和多任务开发建议用 [后台任务](forge-jobs.md)。`acceptance.run` 可传文件名或临时用例对象，`acceptance.suite` 只使用已保存的目标。没有用例时应显示未测。校验返回的项目版本，逐项查看每个分辨率下的首个失败点、实际命令、状态断言与截图。工坊「测试中心 → 玩家验收」也能提交单项，点后台任务中的报告可以放大图片。

## 写一个用例

1. 填入 `version: 1`、`goal` 和稳定的 `targets`。目标关联用例与内容索引，建议同时列出控件、命令和技能。
2. 指定插件、地图、种子、帧数和角色。`actors`、`assertions`、`captures` 复用 [场景格式](gameplay-sdk.md)。玩家用例禁止直接 `actions`。在环境准备阶段创建角色，在最后一次输入之后至少安排一条模拟断言。
3. `resolutions` 可列 1 到 4 种不同分辨率，宽度范围 800 到 3840，高度范围 600 到 2160。每种分辨率从新局开始。`inputs` 最多 64 步，按帧严格递增，输入发生在该帧 HUD 生成后。计划的帧数须覆盖效果和取证。每个分辨率实际启动的地图必须与本次验收使用的地图一致。验收或工程提交期间若替换了被测试的外部地图，请重新验证。
4. `check` 检查控件的可见性、启用状态、文本或命令。`click`、`key` 和 `drag` 带 `command` 时，要求一次符合目标的命令提交。指定 `enabled: false` 时只检查控件绑定的 `command` 和没有发送命令，不能同时填写 `arg`。`move` 只移动指针。按坐标操作时用客户区像素 `point: [x,y]`，右击加 `button: "right"`。框选用 `drag`、`point`、`to` 和 `minSelected`。列表或网格可用 `item` 与 `toItem` 指定格子。优先使用 `widget` 以适应分辨率与布局变化。
   支持检查标签、图像、面板、指示条和冷却条。可见性以当前帧实际生成的界面绘制项为准。文本只读取该控件自身的内容，无法推断像素与背景的对比度。指针遮挡依据游戏命中规则，穿透面板和纯显示项不会拦截鼠标。绑定在世界坐标的标记不支持屏幕控件断言。键盘验收使用游戏相同的快捷键优先级，禁用中的显式捕获键仍会保留。
5. 用 `project.plan` 的 `{"op":"acceptance","name":"mirror","spec":{…}}` 增加独立用例。已有用例不能通过同一接口覆盖。修改验收标准时单独审查文件变更，重新获取 `project.index` 和验收摘要。`targets` 不能替代断言，测试设计仍然需要独立检查。

## 结果怎么解释

| 现象 | 首先查什么 |
| --- | --- |
| `widget_not_visible` 或 `widget_occluded` | 控件 ID、可见表达式、层次、命中点与覆盖控件。透明控件也可能吞掉输入。 |
| `hotkey_binding_mismatch` 或 `hotkey_shadowed` | 声明的按键和当前实际接收按键的控件。 |
| `command_not_submitted`、`command_mismatch` 或 `unexpected_command_count` | 检查启用条件、命令路由、绑定与重复提交。 |
| 输入通过，状态断言失败 | 查看扣费、冷却、事件数量、实际作用对象和效果持续时间。配合 `test.suite` 定位。 |
| 无法加载、分辨率不符或漏帧 | 先看启动和帧记录。不要直接改低断言要求。 |

`project.verify` 以候选快照做验证。项目有玩家用例时，`project.apply` 在提交前会运行这些用例及现有逻辑场景，传 `verify: false` 也不会跳过玩家验收。失败时检查 `saved`，原项目应保持不变。普通编辑器保存、手动文件编辑和快速构建没有这层提交保障。

`pack.verify` 校验包结构和摘要。`pack.inputs` 使用原验收种子、地图、分辨率与真实输入检查已编译包的界面和命令路径，不注入测试角色、断言脚本或改写包。只有适合包内自然开局状态的用例才能在这里复用。它不能替代源工程里的状态断言，也不涉及公网联机、系统键盘布局或人手感受。

## 可复现实验

在仓库根目录执行 `python -m tools.forge_examples.acceptance --studio <OreoStudio.exe> --game <Oreo.exe> --data <数据目录> --artifacts <新目录>`。脚本在独立项目中对比正常版本和 8 种异常，覆盖冷却、文字、可见条件、错绑、缺失、透明遮挡、失去快捷键及错误扣费，并检查错误候选未写回。报告保留正确包和错绑包的输入差异。
