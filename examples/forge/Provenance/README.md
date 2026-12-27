# 信标诊断模板

本目录只保存源模板。请从仓库根目录执行以下命令，让脚本在新目录生成地图、信标原图和已注册但未绑定的 DDS。不要直接用模板启动游戏。

```powershell
python -m tools.forge_examples.provenance --studio D:\Kit\OreoStudio.exe --game D:\Kit\Oreo.exe --data D:\GameData --work D:\Trials\Beacon01
```

只需故障起点时，可以单独调用 `tools.forge_examples.provenance.build_fixture(root, studio, data, game)`，四个参数使用 `pathlib.Path`。返回隔离工坊路径和工程目录。`BINDING` 指向 `beacon.dds` 与 `test.beacon` 的 `lamp` 按钮，`SKILL` 可通过技能 `Pulse` 指向同一个按钮。

[验证流程和解释](../../../docs/zh-CN/forge-provenance.md)
