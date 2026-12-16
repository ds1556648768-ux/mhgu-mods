# MHGU SDK 运行时

任务清单可通过 `player_start_area` 指定 STG2 注册地图的首次出生区。运行时按当前任务读取字段，并检查区域编号小于地图的登记区数。省略字段或区域超出范围时沿用地图默认规则。

[控制器组](docs/styles.md#控制器组)通过 `mhgu::ControllerManagerV1` 统一管理装备风格、扩展武器和独立模式。每名猎人只运行当前组的一个成员。新旧 ABI 不混用，升级时一并替换运行时和武器 NRO。参见[接入流程](../../docs/porting/weapons.md#控制器组接入)和[离线回放](tests/verify_controllers.py)。

Forge 插件由 `mhgu-sdk-runtime` 构建，发布为 `mhgu-sdk.nro`。它提供武器和风格注册、扩展装备箱、武器交易、自定义物种、自定义地图和角色存档服务。Rust 模组通过 [mhgu-sdk](../../crates/mhgu-sdk/README.md) 注册武器、风格、物种与地图。

| 文档 | 适用场景 |
| --- | --- |
| [场景与怪物查询](../../crates/mhgu-sdk/docs/scene.md) | `mhgu::SceneV1` 为独立 Mod 提供游戏线程只读快照，见[示例](examples/plugins/scene.rs)和[回放](tests/verify_scene.py) |
| [风格注册与输入](docs/styles.md) | 派发、命令表、手册与公共动作 |
| [战斗与格挡](docs/combat.md) | 碰撞、受制、伤害与接触时序 |
| [猎人伤害事件](../../crates/mhgu-sdk/docs/combat.md#猎人伤害事件) | 逐击读取命中位置、会心、归属和伤害，`mhgu::HunterDamageV2` 同时提供物理肉质、属性/特殊会心标志与显式上报入口，见[实用插件](../mhgu-utilities/README.md) |
| [联机与资源](docs/network.md) | 猎人与大型怪动作包、物种状态快照、装备身份、预读、绘制回调 |
| [装备与角色存档](docs/equipment.md) | [素材注册与战斗道具栏](docs/equipment.md#物品登记与配方)、换装、工房、资料和持久化 |
| [装备故障排查](docs/equipment-troubleshooting.md) | 按装备箱、存档、预览、交易症状定位 |
| [物种、任务与地图](docs/monsters.md) | [怪物服务迁移](../../crates/mhgu-sdk/docs/migration.md#怪物服务迁移)、独立物种、地形校正、EMC、世界攻击、任务清单与地图 |

## 道具箱扩展

标准包默认开启，直接使用原来的道具箱。每页 100 格，每格最多 9999 件，超过后另开一格。保留已解锁页数，随着末尾格子被使用自动增加页面，最多 100 页。手动留空的位置会保留，确认整理才会合堆。选中格显示实际数量，右侧同种道具总数超过 9999 时显示红色 9999。随身袋和商店单次购买上限不变。

要关闭，在 SDK 目录的 [`romfs/nativeNX/config/mhgu-sdk.json`](config/mhgu-sdk.json) 中将 `expand_item_box` 改为 `false`，重启游戏。改回 `true` 并重启即可恢复。这个设置对所有角色生效，与伤害数字开关无关。不要同时启用其他道具箱扩展。

首次使用会保留现有库存。关闭后只能使用原版容量内的部分，其余数量仍在该角色的 `mhgu-sdk-<槽>.json` 中。重新开启时优先放回原格，原格被其他道具占用时先找同种道具，再找空格。满箱放不下的余量会保留，腾出空间并保存后，下一次读档再尝试恢复。备份和恢复时请将原版存档和角色 JSON 一起处理。旧 SDK 不认识这个字段，回退版本后保存可能丢失扩展数量。

实现与验收见[道具箱存档和分页](docs/equipment.md#道具箱存档和分页)与[道具箱回放](tests/verify_item_box.py)。

## 构建与使用

从仓库根目录运行 `python3 plugins/mhgu-sdk-runtime/package.py`，生成开发安装目录 `plugins/mhgu-sdk-runtime/dist/mhgu-sdk/`。SDK 可单独加载，其依赖与默认行为须符合[职责边界](../../docs/development.md#sdk-职责边界)。

在 Forge 中只加载一份 `mhgu-sdk.nro`。内容可以先于运行时加载，通过 `when_ready` 在服务就绪后注册。模型、任务和装备清单示例见 [examples](examples/README.md)。

## 离线验证

按[改动范围选择回放](../../docs/validation.md#选择检查)。先验证 SDK 单独加载，再启用匹配的内容与依赖，分别验证两种加载顺序。回放通常使用内存文件、渲染和传输替身。

- [装备与存档](../great-sword-extreme/tests/verify_menu.py)覆盖风格选择、角色隔离、保存失败、装备组合、个人与队友资料。异常见[装备箱排查](docs/equipment-troubleshooting.md)。
- [集会所原生装备回放](../switch-axe-extreme/tests/verify_lobby.py)检查使用注册风格返回集会所时，斩斧和身体模型超时后补载、途中换装和队友离开时的处理。未启用注册风格时保留 GU 的原生流程。见[装备与模型就绪](docs/network.md#装备与模型就绪)。
- [商店和工房](../great-sword-extreme/tests/verify_trade.py)使用 GU 金额和材料函数，检查购买、制造、容量、扣除失败和强化等级重载。
- [怪物服务兼容回放](tests/verify_monster_services.py)检查新旧函数表、注册顺序、重复实体与缺失能力。可用 `--sdk` 指定要验证的运行时 NRO。
- [采集点和物种回放](tests/verify_bgm_and_query.py)用独立 ARM32 调用方检查采集槽位复用、动作包过滤、战斗 BGM、查询和析构。
- [物种和 EMC](docs/monsters.md#离线验证)覆盖原生脚本与插件扩展。怪物回放用 `StrictGame` 检查 ARM 低地址读写，见[边界测试](tests/verify_low_memory.py)和[成品验收](../../docs/porting/monsters.md#按功能验收)。
