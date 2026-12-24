# MHGU 边境移植

在 MHGU Switch 1.4 中移植 MHF-Z、MH4U、MHXR 与 Elden Ring 的武器动作、怪物与场地。包含 6 种原生武器的极之型、磁斩锤与穿龙棍、极吼雷狼龙、霸种冥雷龙、红莲狮子、炎角龙与古迹地图；MH4U 的[狱狼龙](plugins/em057_01-stygian-zinogre/README.md)、[蛇王龙与蛇帝龙](plugins/em090-dalamadur/README.md)及[千剑山](plugins/mh4u-maps/README.md)；《怪物猎人 探险》的[爆速斧](plugins/accel-axe/README.md)和《艾尔登法环》的[褪色者](plugins/tarnished/README.md)。运行时通过 Forge 加载。

**[按插件查操作和任务](plugins/README.md) · [开发文档](docs/README.md) · [构建与安装](docs/build.md) · [更新日志](CHANGELOG.md)**

## 使用现有内容

- 安装整合包时，保留压缩包内各模组目录的 `romfs/nativeNX` 层级，只启用一份 SDK。升级和版本核对见[安装和确认](docs/build.md#安装和确认)。
- SDK 默认开启[道具箱扩展](plugins/mhgu-sdk-runtime/README.md#道具箱扩展)，每格最多 9999 件，最多 100 页。可单独关闭。
- [实用插件](plugins/mhgu-utilities/README.md)在任务中显示伤害数字，默认只显示自己的命中。可独立停用 `5-mhgu-utilities`。启用时请关闭其他伤害数字插件，避免重复显示。
- [边境装备](plugins/frontier-equipment/README.md)提供大剑、片手剑、双剑三条名剑路线，可在工房生产或在商店购买终点武器。
- 原生武器在装备箱的「切换风格」中选择极之型。游戏内可从「猎人笔记 → 武器操作指南」或暂停菜单「使用说明书」查看按键。扩展武器另见[磁斩锤](plugins/magnet-spike/README.md)、[穿龙棍](plugins/tonfa/README.md)、[爆速斧](plugins/accel-axe/README.md)和[褪色者](plugins/tarnished/README.md)。
- [极吼雷狼龙](plugins/em057_11-howling-zinogre/README.md)的任务需要[古迹地图](plugins/frontier-maps/README.md)，[蛇王龙与蛇帝龙](plugins/em090-dalamadur/README.md)需要[千剑山地图](plugins/mh4u-maps/README.md)。[霸种冥雷龙](plugins/em110-supremacy-doragyurosu/README.md)、[红莲狮子](plugins/em111-voljang/README.md)、[炎角龙](plugins/em007_11-varusaburosu/README.md)和[狱狼龙](plugins/em057_01-stygian-zinogre/README.md)使用禁足地。均在集会所接取。

## 开发新内容

从[环境准备](docs/build.md#本地输入和构建)和[SDK 职责边界](docs/development.md#sdk-职责边界)开始，再选一条流程。

| 工作 | 从这里开始 |
| --- | --- |
| 追加风格或独立武器 | [武器移植与逐招验收](docs/porting/weapons.md) |
| 增加怪物或变种 | [怪物移植与完整狩猎验收](docs/porting/monsters.md) |
| 追加场地、任务和报酬 | [地图与任务联调](docs/porting/maps-and-quests.md) |
| 增加装备、素材或特效 | [装备与道具登记](docs/porting/equipment.md) |
| 修改公共入口 | [开发约定](docs/development.md) · [选择回归](docs/validation.md) |

游戏原始资源可放在 `game_resources/<游戏代号>/`，可执行文件、IDA 数据库和反编译导出放在 `research/<游戏代号>/`。这些文件只保留在本地。提交前核对[仓库约定](AGENTS.md)和[待验证问题](docs/known-issues.md)。
