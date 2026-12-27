# 把失败交给 AI 修复

本地工坊可以在对话关闭后继续复现故障、测试候选和整理证据。补丁由已分配的外部执行者提供。没有执行者时，队列停在 `waiting`，保留原工程和诊断结果。工坊的「研发验证 → 修复队列」用于查看，授权与写入经[开发服务](forge-director.md)完成。

## 在《断桥撤离》练习

使用同次构建的工坊和游戏。指定可用的游戏数据，两个输出目录必须全新。样例复制项目并关闭游戏音效、语音和音乐。命令在仓库根目录运行。

```powershell
$pair = @('--studio', 'D:\Oreo\OreoStudio.exe', '--game', 'D:\Oreo\Oreo.exe', '--data', 'D:\GameData')
python -B -m tools.forge_examples.repair @pair --work D:\QA\Repair
python -B -m tools.forge_examples.repair_guards @pair --work D:\QA\RepairLimits
```

[主脚本](../../tools/forge_examples/repair.py)分三次注入错误。近岸等待格写成起点，第一次错误补丁也要被拒绝。抢修按钮误发绕行，通过鼠标和按键确认。探照灯图片还在包内却失去引用，使用[素材绑定](forge-provenance.md)给出的改动计划修复。每例都断开会话、重新连接、核验工程未被提前写入、复核、写入再逐文件撤销。`--fault stuck`、`--fault button` 或 `--fault binding` 可单独执行。脚本用预置候选和三个测试身份验证协议。真实开发时需另请独立人员或 AI 阅读证据。

`repair` 示例加 `--check-baseline` 会在图片绑定案例注入故障之前封存质量记录。在该隔离副本中启用 `requireSameLogic`，检查无基线时拒绝建单。建单后分别临时移走和损坏该记录，确认两次都不消耗候选次数，再还原并使用原请求完成修复。

[停止条件脚本](../../tools/forge_examples/repair_guards.py)覆盖未复现、重复同错、次数用尽、超时、取消和工程漂移。一般队列里的 `job.cancel` 和 `job.retry` 不能控制修复任务。需要暂停这个尝试时，由协调者调用 `repair.cancel` 停止并保留证据。提交候选或重连修复时，使用与创建时相同的工坊、游戏程序和数据目录。进入测试前还会校验指定的质量基线。即使上一次进程停在两个任务之间，环境不一致也只拒绝本次接手，保留原版本和剩余次数。协调者仍可取消。复核和应用都会重新读取原始失败、确认和最终验证任务的请求文件并校验摘要。不要直接编辑 `StudioOutput` 中的任务记录。

## 接入本地执行者

1. 在同一项目用 `director.register` 注册协调者、实施者、复核者。各方各自保管 `agent, secret`。不要把服务口令、角色密钥或本地凭据写入日志、工单、场景或项目包。具备整个工作目录写权限的进程仍属于同一信任域。需要隔离时只给执行者故障简报、开发文件副本和缩减结果，由协调服务代交补丁。
2. 调用 `project.index` 读取工程 `revision`。协调者以稳定的 `key` 和该 `base` 创建 `repair.create`。完全相同的请求可重新取得原任务。变更参数需要换键。启用相对门槛时，`qualityBaseline` 可提供一份本工程已通过的质量记录编号。策略已固定基线时只能沿用，未指定必要基线时在建单前拒绝，不能用修复中的候选当作基线。下例省略协调者身份字段。
3. 再接手时先用 `repair.list` 找到工单，再用 `repair.status` 读取 `id, version, phase, next, jobs, current`。只读查询不会递交操作。每次写操作带当前 `id, version` 及相应身份。多个执行者并发时以最新回执为准，冲突后先重读。
4. 工坊用两个独立进程复现相同失败。场景还要验证缩减用例能重现同一处失败。根据 `diagnostic.minimal.job` 和 `step` 取 `job.result`。其余探针保留原输入、观测和错误，无需伪造缩减副本。
5. 有合适的实施者时由协调者用 `repair.assign` 指定 `executor`。执行者调用 `project.plan` 得到准确的 `candidate`，用 `repair.propose` 递交 `base` 和 `options`。每个方案包含 `hypothesis, edits, candidate`，均从同一故障版本派生。新的尝试需要新的候选。工坊不会把失败补丁层叠到源码上。
6. 依序复测原失败项、相关探针、工程已有测试与输入套件、成品构建和验证、指定的绑定检查、包内输入或短局。有 `Quality.json` 时继续执行成品质量计划。用 `job.status` 和 `job.result` 检查每步，留意覆盖范围。没有玩家输入用例时的短局仅证明可进入。
7. 通过后复核者从 `repair.plan` 读取指定 `id, candidate` 对应的文件和编辑，核对 `repair.status` 里的验收要求、测试结果和证据摘要。`repair.review` 必须提交相同的 `candidate, evidence`、按要求顺序逐项填写的布尔数组 `checks` 和 `reason`。不满足时写明原因并否决。实施者或协调者不能代替复核者。
8. 批准后只有协调者可以用 `repair.apply` 和相同的 `candidate, evidence` 写入当前本地工程。此操作不上传仓库，也不公开发布。可用 `repair.rollback` 加 `candidate, undo` 撤销。写入或撤销中断时用 `repair.resume` 按实际工程版本恢复。多个授权文件只替换一部分时，系统核对修复范围、日志、所有备份和整份工程的摘要，确认每个文件均为原始或候选内容才恢复到原始版本。中断写入后回到 `approved`，仍需重新显式应用并复核证据。中断撤销后为 `rolled_back`。出现无关修改、第三份内容或损坏的备份则停止，不会覆盖他人工作。

```json
{
  "key": "convoy-waiting-cell-01",
  "title": "首车没有离开起点",
  "base": "<project.index.revision>",
  "reviewer": "checker",
  "allow": ["Plugins/Convoy/logic.lua"],
  "primary": {"kind":"scenario","case":"bridge.json"},
  "related": [{"kind":"acceptance","case":"dispatch.json"}],
  "criteria": ["三辆车通过真实寻路到近岸待命", "保留抢修、绕行、灯光和结算规则"],
  "attempts": 3,
  "seconds": 1800
}
```

第三种探针形如 `{"kind":"binding","file":"light.png","target":{"kind":"ui","plugin":"pass.convoy","widget":"lamp"}}`。`repair.check` 接收单个 `probe`，便于重新验证当前工程。

## 什么时候停止

- `attempts` 可设 1 至 8，`seconds` 为 10 至 86400 秒，`minimize` 为 1 至 32，`related` 需 1 至 8 项。时间涵盖等待方案和测试，不计独立复核。活动任务的超时按工作进程检查点处理。`repair.cancel` 由协调者填写原因。
- `allow` 只列已有文件的精确项目路径。禁止改写用例、验收数据、质量计划、清单与编辑器元数据。检查依据是实际文件差异和前后验收摘要。通过测试后仍需复核是否存在针对用例硬编码或改变胜负条件的问题。
- 临时执行错误允许再试一次。缺少依赖、版本冲突、证据不确定、时间耗尽分别报告。连续两个不同候选出现相同故障会提前停止。`waiting` 时可查看已尝试的假设与失败步骤。队列满或进程异常退出时，确认前一任务状态后用 `repair.resume` 继续。
- `director.test` 默认也由工作进程推进。普通协作只自动重试临时故障，遇到可复现的内容问题后由协调者授权具体修复范围。`repair.create` 不会自动取得其他协作组的写入权限。
