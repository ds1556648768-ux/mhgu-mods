# 插件索引

[项目首页](../README.md) · [移植流程](../docs/README.md) · [构建与安装](../docs/build.md) · [验收记录](../docs/validation.md)

## 实用工具

[道具箱扩展](mhgu-sdk-runtime/README.md#道具箱扩展)内置于 SDK，随标准包默认开启。可独立关闭，不依赖实用插件。

[MHGU 实用插件](mhgu-utilities/README.md)提供任务内伤害数字，默认只显示本人的命中。可在 Forge 菜单调整大小和队友显示，并支持外部 Mod 通过 `mhgu::DamageNumbersV1`（[Rust 客户端库](../crates/mhgu-utilities-api/README.md) 或 C ABI）为自定义 `DamageSource` 登记专用配色、缩放、会心角标开关与自动生成的 Forge UI 勾选框。配合新版 SDK 使用，可单独安装或启用整合包内的 `5-mhgu-utilities`。

## 武器

[边境装备](frontier-equipment/README.md)为 GU 原生大剑、片手剑和双剑增加三条名剑路线。装备插件、清单和私有 ARC 一起加载，配合同版 SDK 使用，可与各武器风格分别选用。

六种极之型风格、磁斩锤、穿龙棍、爆速斧和褪色者都可由外部插件通过[任务猎人接口](mhgu-sdk-runtime/docs/hunter-party.md)分配给模拟猎人。安装武器本身不会生成同伴。

点击武器名查看操作和构建命令。FZ 编号决定源表和动作包，GU 类型决定装备与派发，风格 ID 用于注册和角色选择。三者分别记录。

八把边境武器共用[边境装备控制器组](../crates/mhfz-sdk/src/weapon.rs)，一次只启用当前武器的成员。更新时请一并替换 [SDK 运行时](mhgu-sdk-runtime/README.md)和使用的武器 NRO。风格、装备和存档编号保持不变。

| 插件 | 源编号与动作文件 | GU 类型 | 风格 ID | 开发与排查 |
| --- | --- | ---: | ---: | --- |
| [大剑](great-sword-extreme/README.md) | 0 · `w00.mot` | 0 | 10 | [蓄力、精防、辉烈剑](great-sword-extreme/docs/implementation.md) |
| [双剑](dual-blades-extreme/README.md) | 6 · `w06.mot` | 11 | 11 | [鬼人、分段取消、刃打](dual-blades-extreme/docs/implementation.md) |
| [太刀](long-sword-extreme/README.md) | 7 · `w07.mot` | 7 | 12 | [化解、瞬斩与解放](long-sword-extreme/docs/implementation.md) |
| [斩斧 F](switch-axe-extreme/README.md) | 12 · `w12.mot` | 8 | 13 | [变形、双槽、吸收](switch-axe-extreme/docs/implementation.md) |
| [单手剑](sword-shield-extreme/README.md) | 4 · `w04.mot` | 1 | 14 | [刃药、盾击与真空波](sword-shield-extreme/docs/implementation.md) |
| [铳枪](gunlance-extreme/README.md) | 9 · `w09.mot` | 9 | 15 | [炮击与点火](gunlance-extreme/docs/implementation.md) · [故障](gunlance-extreme/docs/troubleshooting.md) |
| [磁斩锤](magnet-spike/README.md) | 13 · `w13.mot`、`w13w.mot` | 16 | 16 | [战斗入口](magnet-spike/docs/battle.md) · [验收](magnet-spike/docs/validation.md) · [故障](magnet-spike/docs/troubleshooting.md) |
| [穿龙棍](tonfa/README.md) | 11 · `w11goku.mot` | 17 | 17 | [空中派生与龙气](tonfa/docs/implementation.md) · [故障](tonfa/docs/troubleshooting.md) |
| [爆速斧](accel-axe/README.md) | MHXR · `mot_w15`、`mot_wg15` | 18 | 18 | [接入与验收](accel-axe/docs/implementation.md) · [动作值](accel-axe/docs/moves.md) |
| [褪色者](tarnished/README.md) | 碎星大剑、遗迹大剑 · 本篇玩家动作、重力波与战灰 | 100 | 100 | [装备词条与派生](tarnished/docs/implementation.md) |

爆速斧使用独立的 [MHXR 装备控制器组](../crates/mhxr-sdk/README.md)，和八把边境武器共用同一份 GU 运行时。

### 共用操作

六种原生武器在装备箱切换风格。持刀时向同一方向连推两次摇杆，中间回中，进入持刀冲刺。刹停中可先推一次，恢复行动时再推一次。两次都在刹停结束前完成时需重新双推。冲刺和刹停时可发动已蓄满的狩技。方向、肩键与道具栏的实际优先级以各武器操作表和游戏键位设置为准。

六种极之型、磁斩锤、穿龙棍和爆速斧在斜坡上冲刺和刹停时保持直立，转入攻击后按原有招式规则随坡调整。见[坡面姿态回放](mhgu-sdk-runtime/tests/verify_slope.py)。

磁斩锤、穿龙棍、爆速斧和褪色者使用独立装备。先通过商店或工房取得武器，再在「装备管理」中换装。存档与换装问题见[运行时说明](mhgu-sdk-runtime/docs/equipment.md#角色存档)。

## 怪物与地图

| 插件 | 原始资源 | GU 登记 | 入口 |
| --- | --- | --- | --- |
| [极吼雷狼龙](em057_11-howling-zinogre/README.md) | 146，变种 11，`em146_b.pac` | `em057_11`，`0x0B39` | [选招](em057_11-howling-zinogre/docs/behavior.md) · [攻击](em057_11-howling-zinogre/docs/combat.md) · [验收](em057_11-howling-zinogre/docs/validation.md) |
| [霸种冥雷龙](em110-supremacy-doragyurosu/README.md) | 95，变种 9，`em095_c.pac` | `em110_09`，`0x096E` | [原版调查](em110-supremacy-doragyurosu/docs/research.md) · [验收](em110-supremacy-doragyurosu/README.md#验证) |
| [红莲狮子](em111-voljang/README.md) | 158，变种 0，`em158.pac` | `em111_00`，`0x006F` | [原版调查](em111-voljang/docs/research.md) · [验收](em111-voljang/README.md#验证) |
| [炎角龙](em007_11-varusaburosu/README.md) | 130，标准 `em130.pac` | 角龙族 `em007_11`，`0x0B07` | [原版调查](em007_11-varusaburosu/docs/research.md) · [任务与打法](em007_11-varusaburosu/README.md#任务与打法) · [验收](em007_11-varusaburosu/README.md#验证) |
| [狱狼龙](em057_01-stygian-zinogre/README.md) | MH4U `em049` | `em057_01`，`0x0139` | [原版调查](em057_01-stygian-zinogre/docs/research.md) · [验收](em057_01-stygian-zinogre/README.md#验收) |
| [蛇王龙与蛇帝龙](em090-dalamadur/README.md) | MH4U `em024 / em083`、`em110 / em111` | `em096_00 / em097_00`、`em096_01 / em097_01` | [原版调查](em090-dalamadur/docs/research.md) · [验收](em090-dalamadur/docs/validation.md) |
| [边境地图](frontier-maps/README.md) | `st460`、`st461` | `m70` 古迹 | [区域、石柱、碰撞与材质](frontier-maps/docs/ancient-ruins.md) |
| [MH4U 地图](mh4u-maps/README.md) | MH4U `m08`（`m08a00`、`m08a01`） | `m60` 千剑山 | [场景、碰撞与破坏联动](mh4u-maps/docs/speartip-crag.md) |

## 公共运行时

[MHGU SDK 运行时](mhgu-sdk-runtime/README.md)提供注册、装备、物种、地图、任务与角色存档服务。新任务使用 [JSON 清单](mhgu-sdk-runtime/examples/README.md)。
