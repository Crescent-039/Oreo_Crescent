# 实体挂载、反制弹、混编机槽与激光材质

这些选项直接由桌面引擎读取。追踪与转换记录会改变快照布局，请用相同版本存读档和联机。以下是独立片段，用模组里已经注册的名称替换示例名称。原有的效果开关、阵营过滤与武器注册规则仍然生效。

## 三维实体挂点

```ini
[Carrier]
AttachEffectTypes=LeftPod,RightPod

[LeftPod]
Stand.Type=Pod
Stand.LocalFLH=yes
Stand.Offset=90,-100,450
Stand.SameTarget=no
Stand.OnTurret=no

[RightPod]
Stand.Type=Pod
Stand.LocalFLH=yes
Stand.Offset=90,100,450
Stand.SameTarget=yes
Stand.OnTurret=yes
```

每个挂点使用一个 Kratos 附加效果。LocalFLH 开启后，三个数分别表示前向、横向和高度偏移，单位为 lepton，每格 256。按母体当前坐标和 FLH 方向表计算，也可选择母体炮塔方向。找不到炮塔时回到车体方向。每个效果更新时重定位真实子单位，受原有生成许可、地图边界和实体占格影响。请用静止且无需独立寻路的子单位，避免与其移动任务争夺位置。未开 LocalFLH 的 Stand 保留整格跟随。

此功能不模拟关节牵引、车辆碰撞约束、俯仰横滚或双向伤害转发。母体入运输舱、子体被俘及跨桥移动需按项目规则另测。

## 拦截与载荷交换

```ini
[Defender]
AntiMissile.Enable=yes
AntiMissile.Range=8
AntiMissile.ScanAll=yes
AntiMissile.Rate=10
AntiMissile.InterceptWeapon=CounterRound
AntiMissile.ContactRadius=64
AntiMissile.FlightLimit=180

[CounterRound]
Damage=0
ROF=10
Range=10
Speed=80
Projectile=CounterProjectile
Warhead=QuietWH
```

通过已注册单位的武器引用注册反制武器，启用 Ares 规则处理时也可使用 [WeaponTypes]。使用零伤害的常规飞行弹、无副作用弹头，禁用瞬发、抛物线与空爆。反制弹由效果发射，使用首个名字，按扫描间隔选择一个目标。每个目标至多有一个在途反制弹。接触半径为 1 到 4096 lepton，追踪时限为 1 到 3600 逻辑帧。引擎检查两枚弹在相邻采样间的相对运动。先自行引爆、丢失或超时的反制弹不会触发交换。原生开火目标仍是格子，发射后按反制弹速度直追空中的采样坐标，替代原有转弯、加速和对地格的接近引信。无需将飞弹纳入玩家可选目标。

可单独增加以下两项。

```ini
AntiMissile.PayloadWeapon=Replacement
AntiMissile.ReturnToSender=yes
```

PayloadWeapon 取已注册武器的伤害、弹头、弹体类型和亮度，保留在途对象的 ID、原发射者、飞行积分方式与引信。ReturnToSender 在原发射者仍有效时将来弹导回。同一枚来弹最多转换一次，转换后仍可被直接摧毁。只想删除来弹时省略这两项。省略 InterceptWeapon 时仍在扫描时直接结算。不要将有额外范围伤害的武器当作反制弹。替换不会重新执行武器开火事件。

## 混编飞机

```ini
[Carrier]
Spawns=Scout
SpawnsNumber=5
Spawns.Types=Scout,Scout,Scout,Bomber
SpawnRegenRate=150
```

从第一个槽开始按列表循环。例中的第五槽回到 Scout。初始填充和再生按相同槽号选机。保留有效的 Spawns 作为默认机型。候选机型须在 AircraftTypes 注册且 Spawned=yes。无效候选与导弹回退到默认机型，整个导弹池保持原有逻辑。这里不重写原有出击任务、队形和返航条件。

## 激光材质

```ini
[Beam]
IsLaser=yes
Laser.Tracking=yes
LaserTexture=Ribbon.png
LaserTextureThickness=40
LaserTextureSpeed=0.1
LaserTextureNoStretch=yes
LaserTextureFilter=2
LaserTextureFades=yes
LaserDistortion=Ripple.png
```

将散装 PNG 放在设置目录或安装目录的 RenderFilters/Core/Lasers 下。使用本版 RenderFilters/Core/reshade_preset.wgsl，开启桌面战场滤镜中的激光效果并重启。安装级资源会对其他模组可见，建议使用项目专有文件名。读取时忽略 ASCII 大小写，同名时设置目录优先。最多载入 128 张，单张上限 8 MiB，单边上限 4096，归一到 256 × 64。文件键冲突时禁用冲突项并记录警告。缺少两种贴图时仍使用原有折射。

纹理宽度为缩放前像素，最大 512。速度以每秒纹理像素计，保留三位小数，支持负值。NoStretch 以四倍宽度为一个周期。Filter 为 1 时使用最近邻，其他值线性采样。Fades 使用已有的光束衰减，持续跟踪的光束遵循原有亮度包络。折射使用扭曲纹理红通道和透明度。该通道叠加在战场画面上，后续原生激光线仍会绘制。此实现不执行外部 HLSL。
