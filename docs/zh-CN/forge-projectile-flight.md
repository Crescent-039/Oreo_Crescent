# 工坊发射与拦截

适用于带有 CreateProjectile 实现的原生引擎。用 OnSuperWeapon 接收释放事件，在项目内选择发射者、阵营、射程和齐射时序。FireWeapon 使用自身的武器发射流程，DetonateWeapon 直接在一格起爆。需要可拦截的定时飞行时，使用以下动作。

```lua
local weapon = vera.try_lookup("Weapon", weaponName)
if weapon then
    local shot, status = vera.action("CreateProjectile", launcher, {
        id=weapon, cell=aim, value=frames, value2=height, arg=muzzleZ, arg2=rise
    })
end
```

成功时 status 为 0，shot 是新弹体标识。launcher 必须为场上存活对象，武器须有有效弹头及非隐形弹体。value 为飞行帧数，范围 2 到 3600。高度单位为 lepton，arg 为相对发射高度，范围 0 到 8192。value2 的绝对值上限为 65536。零表示直线，正值为相对连线的弧高。负值指定相对目标地面的垂直上升高度，arg2 指定开始下落的帧次，取值从 1 到 value 减一。常规轨迹令 arg2 为 0。定时弹与追踪拦截弹仅进入目标格或同一建筑范围不会提前引爆，途中仍可能撞上地面、障碍或其他单位。

INI 触发器可使用 `CreateProjectile(Subject,武器名,航点号,飞行帧数,弧高,上升帧数)`。事件携带的另一对象不自动作为拦截目标。

### 原生抛射与追踪拦截

三个模式共用发射对象、武器序号、有效目标格和相对高度。原生抛射和追踪拦截还可用 `arg2` 打包平面炮口偏移，高 16 位是 X，低 16 位是 Y，均为有符号数，每轴不超过 2048 lepton。定时模式的 `arg2` 仍是上升帧数。

- 原生抛射使用 `value=0, value2=0, other=0`。弹种须为 `Arcing=yes` 且 `ROT=0`，按武器速度、重力和弹体散布计算初速。起点基于发射对象。
- 追踪拦截将 `other` 设为在飞弹体 ID，`value` 为速度 1 到 2048，`value2` 为接触计数增量 1 到 65536。ROT 大于零时逐帧追踪，其他情况瞄准发射时的位置。命中半径取弹头 CellSpread，换算后限制在 32 到 4096 lepton。拦截弹只累加被拦截弹的 Data1，不对地面结算伤害。项目应为此保留 Data1，并在后续更新按阈值决定移除或引爆。不能以另一枚这种拦截弹为目标。

### 飞行决策

飞行使用原生弹体表。OnProjectileUpdate 只读回调中可以观察位置和归属，按弹体类型订阅，防御武器伤害和冷却由项目维护。下列返回值由引擎处理。

- 返回 "intercept" 会移除弹体，无命中事件。
- 返回 "airburst" 会在当前位置起爆。
- 返回 {deflect=true,dx=x,dy=y,speed=s} 会保留发射方和弹头，改向当前位置加水平偏移、绝对高度为零的点。偏移为有符号 16 位整数，速度为每帧 1 到 1024 lepton。仅对没有脚本路径且未反射过的弹体生效，成功后会标为 reflected。
- 原有 "reflect" 仍要求 canReflect。

同帧已有反射、移除、改向或空爆请求时，后续 Lua 飞行表不能覆盖它。Lua 更换目标和原生拦截改向都会清除旧脚本路径，受控定时弹切换到直飞。逐帧控制字段见[原生作战扩展](native-combat.md)。

只有 Detonated 才能追加落点效果。主弹头由原生引擎结算。回调内要改变仿真状态或播放特效时，记录请求并推迟到可写帧。SDK 动作不代扣母技能费用，项目要避免给已经有原生发射器的技能重复发射。

## Phobos 规则

启用 Phobos 后，非穿透 Straight 弹体按 Trajectory.Speed 归一化三维初速，末段可读取 Trajectory.Straight.SnapOnTarget 和 SnapThreshold。DirectionalArmor 与 DirectionalWarhead 从 CombatDamage 读取，允许车型和弹头覆盖。车辆距离命中点不超过 64 lepton 且无激活护盾时才算方向倍率。垂直弹和地图动作 42 直接引爆不应用该倍率。

飞行插值、拦截决策及方向角边界均需用实际项目回归。新弹体状态和规则摘要会影响回放与同步，测试时请从同一构建开新局。
