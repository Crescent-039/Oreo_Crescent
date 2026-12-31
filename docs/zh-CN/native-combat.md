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

姿态、目标与生命关联见下文。母体入运输舱、子体被俘及跨桥移动需按项目规则另测。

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

## Lua 逐帧控制飞行弹

需要由项目创建一枚新弹体或累计拦截接触时，请先看[工坊发射与拦截](forge-projectile-flight.md)。

在工坊玩法插件的模拟脚本中订阅 `OnProjectileUpdate`。下面让指定类型的炮弹在飞行中先上升再下落。为它注册独立的弹种，避免接管其他武器。示例使用当前弹速并在第 60 次更新申请引爆。

```lua
function on_start()
    Events.on("OnProjectileUpdate", function(e)
        local id = e.subject
        local vx = vera.get(id, "VX") / 65536
        local vy = vera.get(id, "VY") / 65536
        local vz = vera.get(id, "VZ") / 65536
        if e.age == 0 then vz = 72 end
        return {
            velocity = {vx, vy, vz - 3},
            detonate = e.age >= 59
        }
    end, {projectile="MyShell"})
end
```

返回 nil 沿用已有决策。既有 "reflect" 仍受 e.canReflect 限制。同一帧有多个 Lua 监听器时，后续无效指令保留前一个有效结果，已接受的反射不能再被飞行控制表覆盖。也可返回包含下列字段的表。

|字段|作用|
|---|---|
|position|三个整数表示世界坐标 X、Y、Z，单位为 lepton。每轴相对当前坐标最多移动 2048。|
|velocity|三轴速度，单位为 lepton/帧，允许小数，每轴范围 ±2048。返回值转换成 16.16 定点。用 vera.get 读到的 VX、VY、VZ 为 16.16 原值。|
|target|存活且在地图中的单位引用或有效格子引用。换目标保留原发射者，和反射的归属不同。|
|data|两个有符号 64 位整数，在后续帧用 Data0 和 Data1 读取，随弹存档。|
|detonate|布尔值。为 true 时在本帧候选位置申请引爆。|

`e.subject` 是弹体引用，`e.age` 从首次订阅更新开始计逻辑帧。位置与速度同时返回时，位置决定本次候选点，速度保留到下一帧。仅返回目标或数据时仍由原生弹道推进。返回运动时由脚本负责这一步的转向、重力和加速度，仍经过引擎后续碰撞及引信判定。高速移动不会自动增加子步数。返回不完整的向量、超范围速度或无效目标时，整条控制指令不生效。不要在决策回调中直接改写模拟对象。

## 挂载联动

```ini
[PodLink]
Stand.Type=Pod
Stand.LocalFLH=yes
Stand.Offset=-256,0,128
Stand.InheritTilt=yes
Stand.InheritOwner=yes
Stand.TargetToMaster=yes
Stand.DamageToMaster=50%
Stand.KillMaster=no
Stand.DetachOnEnd=yes
Stand.DetachWarheads=UncoupleWH
AttachOnceInTechnoType=yes
Stand.DetachOnDeath=yes
```

这些联动默认关闭。每个需要独立解绑的挂点用单独的效果定义。

- InheritTilt 使局部挂点使用母体炮口的运动矩阵。复制车体摇摆和可用的 Drive/Ship 坡度过渡。飞行器的俯仰和侧倾影响挂点位置，子机仍由自己的飞行器绘制路径控制。
- InheritOwner 在效果跟随时将场上子单位交给母体当前所属方。不要依赖同帧内易主和下一次跟随之间的归属。
- TargetToMaster 在赋予攻击目标时将指向子单位的目标改为母体，也处理直接开火与效果武器。不会回溯改写已经发出的弹体。
- DamageToMaster 将子单位收到的普通正伤害按比例向下取整转给直接母体，剩余部分交给子单位。只分配一次，双方各自计算装甲和护盾。范围攻击命中多个实体时按独立受击记录处理。治疗、强制处决和调用者持有的共享伤害字段不拆分。
- KillMaster 在子单位死亡时安排母体死亡。DetachOnEnd 在效果结束时保留子单位，DetachOnDeath 在母体死亡或消失时保留子单位。保留后解除目标代理、伤害分摊和跟随。没有开启对应开关时，沿用 Stand 回收逻辑。失电或血量条件导致效果临时暂停时先回收子体，恢复时再生成，避免反复恢复产生永久副本。

- 对母体使用带有 UncoupleWH 的释放武器，在母体进入受击回调时结束该挂点所在的整个效果。DetachWarheads 只在 DetachOnEnd=yes 时生效，可填多个弹头。自带的挂点建议开启 AttachOnceInTechnoType，避免释放后下一帧自动创建新子体。该操作释放现有子单位，重新挂接任意场上单位和关节牵引不在此接口内。
