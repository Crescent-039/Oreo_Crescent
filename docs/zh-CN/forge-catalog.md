# 按对象编辑和追踪依赖

工坊提供 `catalog.describe` 和 `catalog.query`。前者返回稳定标识、字段示例和编辑范例。后者从当前工程生成目录、读取单个对象、解释字段并列出影响范围。普通查询、候选预览、验收和保存共用同一套对象标识。

## 试跑

在仓库根目录执行下面的命令，把 EXE 路径替换为本机工坊。

```powershell
python -B -m tools.forge_examples.catalog --studio D:\Oreo\OreoStudio.exe
```

示例在临时副本中运行，支持额外传入 `--data`。它按对象插入界面、调整热键与数值、核对 ANSI 注释、拒绝过期版本、逐字节撤销，并检查 `AegisLab` 的验收影响与 `SignalRun` 的关卡解锁关系。该脚本不启动游戏。实际点按、快捷键和游戏内结果应继续用 `acceptance.run` 或 `acceptance.suite` 检验。

## 发现对象

下面的 JSON 都是 [Forge](forge.md) 方法的 `params`。通过 `catalog.query` 分页查找控件时，`plugin`、`kind` 和 `search` 可以组合。`search` 匹配标识或简短标签，`limit` 默认 48，范围 1 到 256。

```json
{"kind":"widget","plugin":"lab.aegis","search":"反射","limit":12}
```

用返回的 `next` 作为下一页的 `after`，直到它为空。如果两次返回的 `revision` 不同，从第一页重新查询。通过 `target` 读取单个对象时不要附加列表筛选条件。

```json
{"target":"lab.aegis/@layout/mirror"}
```

| 目标 | 内容 |
| --- | --- |
| `lab.aegis/@layout/mirror` | 界面数组中 `id=mirror` 的控件 |
| `lab.aegis/commands/mirror`、`@hotkey/Z` | 推导出的命令绑定和快捷键使用方 |
| `lab.aegis/abilities/Mirror`、`lab.aegis/attributes/charge` | 技能和属性 |
| `lab.aegis/behaviors/Duel/nodes/close` | 行为树节点 |
| `lab.arc/tags/Jammed` | 当前存在的标签，值为 `true` |
| `rulesmd.ini/APOC`、`rulesmd.ini/ArcCannon`、`rulesmd.ini/AP` | 示例中本地声明的单位、武器和弹头 |
| `artmd.ini/HULL`、`hull.vxl` | 美术段和已纳入工程的素材文件 |
| `Scenarios/arc.json`、`Acceptance/mirror.json` | 结构化场景和玩家操作验收 |
| `flow.json/first`、`flow.json/items/buffer`、`flow.json/difficulties/storm` | 关卡、道具和难度 |

`value` 是对象当前值。`file`、`line` 和 `sha256` 在有来源时标明文件、行号和整份文件的摘要。`fields` 以字段路径为键，列出已知类型、边界、单位和引用类型。`write` 表示建议的写入方式。命令和热键是只读索引，调整它们时编辑对应控件、技能或脚本。只有按钮、网格、列表提供 `/capture_hotkey`。值默认为 `false`，设为 `true` 时必须同时具备单个字母或数字热键，适合确实需要优先接收原生快捷键的控件。

`uses` 列出对象使用的内容，`usedBy` 列出引用方。每条记录含 `object`、`paths` 和 `indexed`。`indexed=false` 表示当前工程没有可定位的定义。外部资源、游戏数据默认值以及依赖脚本动态解析的命令都可能出现这种情况。命令的 `binding=runtime` 表示需要结合脚本和实测确认。不会根据按钮和技能名称相似而推断为静态绑定。

`impact.affected` 沿反向引用遍历。`scenarios`、`acceptance`、`widgets`、`stages`、`items` 和 `difficulties` 分别列出受影响对象。关卡省略 `requires` 时继承前一关，显式 `[]` 建立独立入口。道具 `requires` 引用关卡，`needs` 引用先声明的道具。候选对比同时检查修改前后的引用关系，删除对象时也能找到旧调用方。`dynamicLua` 提示需要动态验证的脚本。`requireFullSuite` 提醒调用方发布前运行完整验收，静态分析不保证发现脚本内的每条依赖。

## 保持同一批修改指向正确的对象

先查询 `lab.arc/@layout/arc` 确认原值，把 `revision` 作为 `project.plan` 的 `base`。下面先插入一个标签，再按原控件 ID 改宽度并启用热键。每一步都会在最新的候选内容里重新查找控件。

```json
{
  "base":"<revision>",
  "edits":[
    {"op":"create","target":"lab.arc/@layout/note","before":"arc","value":{"id":"note","kind":"label","w":90,"h":18,"text":"放电准备"}},
    {"op":"set","target":"lab.arc/@layout/arc","path":"/w","expected":120,"value":121},
    {"op":"create","target":"lab.arc/@layout/arc","path":"/hotkey","value":"Z"},
    {"op":"create","target":"lab.arc/@layout/arc","path":"/capture_hotkey","value":true}
  ]
}
```

- `create` 只新增缺失项。具名数组支持 `before` 或 `after` 指定同级 ID，缺省时加到末尾。具名元素的 `value.id` 必须与目标一致。标签使用 `value:true`。
- `set` 更新已有值。`expected` 可要求与原值精确一致。`append` 向数组追加值，`remove` 删除已有对象或字段。直接修改具名元素的 `id` 会被拒绝。需要改名时，在同一计划中新增并迁移引用后再移除旧对象。
- `project.plan` 不写原工程。检查 `candidate`、`files`、`impact` 和联机影响。把 `base`、`edits`、`candidate` 连同 `method:"catalog.query"`、`params:{"target":"lab.arc/@layout/arc"}` 发给 `project.probe`，核对实际候选内容。
- `project.verify` 使用 `base` 和 `edits` 在隔离副本运行验收。保存时给 `project.apply` 传回 `base`、`edits`、`candidate` 和 `verify:true`。保留成功返回的 `transaction`，需要撤销时调用 `project.undo`，用 `transaction.revision` 作 `base` 并提供 `transaction.undo`。
- 冲突返回 `-32009`，应重新读取对象和版本。操作出错时，JSON-RPC 的 `error.data` 提供 `phase`、从 0 开始的 `index`、`target`、`path` 和 `reason` 等可用字段。整批候选验证失败时 `phase=validate`，可能只报告 `editCount`，避免将关联错误归咎于某个单独操作。

已有 `flow.json` 可直接按稳定标识编辑，如 `{"op":"set","target":"flow.json/first","path":"/reward","expected":100,"value":110}`。首次创建使用 `{"op":"flow","spec":{...}}`。整份替换还要用 `expected` 传入当前文件的 `sha256`。`{"op":"acceptance","name":"mirror","spec":{...}}` 只能新增验收，编辑器不会自动重写旧用例来适配新行为。

## INI 的范围和约束

只编辑项目中实际存在或明确新建的 `mod.ini`、`rulesmd.ini`、`artmd.ini`、`aimd.ini` 段。目录不会展开零售资源、合并继承链或代替游戏解释脚本。下例把本地武器伤害从 40 调为 43。

```json
{"op":"set","target":"rulesmd.ini/ArcCannon","path":"/Damage","expected":40,"value":43}
```

已知字段按 JSON 数字、整数、布尔或引用字符串写入，未知扩展字段按单行字符串写入。数值单位可查 `fields`，如 `Range` 使用地图格。修改单个值只替换原值所在的字节范围，保留缩进、行尾注释、其他段、原有换行以及无关 ANSI 内容。新建段使用 `create` 和键值对象。移除整段须携带完整的 `expected`，且段内值必须可无损读取。大小写冲突、重复声明、控制字符、超长行等风险会阻止对应写入。出现 `repairSource` 或 `diagnostics` 时先查看所在文件与行号。`truncated=true` 表示部分来源或诊断没有完整列出。

## 测试和运行时身份

正常的工坊测试只改变 `revision` 和验收摘要。散装工程在 SDK 项目加载后识别一级 `Scenarios/<文件名>.json` 和 `Acceptance/<SDK 标识>.json`，每份最多 128 KiB。目录和扩展名按 ASCII 大小写匹配，文件必须是普通文件，符合 v1 测试文档结构，并引用实际启用的插件。路径不匹配、嵌套文件、格式未知、非测试内容或扫描后发生变化的文件继续参与比对。

`recheckLooseMultiplayer` 和 `recheckPackMultiplayer` 分别给出散装工程和编译包的影响。正式发布包不携带场景与验收。手工放到编译包旁边的文件不适用散装测试例外。联机仍会检查引擎、地图、实际玩法依赖和 `flow.json` 等运行数据。
