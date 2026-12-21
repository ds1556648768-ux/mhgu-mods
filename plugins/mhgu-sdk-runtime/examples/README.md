# MHGU SDK 运行时示例

本目录提供与 [mhgu-sdk-runtime](../README.md) 约定目录扫描（`equipment/`、`item/`、`monster_reward/` 与 `quest/`）、`EEF1`/`EES1`（特效与音效）、`ETR1`/`ETS1`（战斗与数值词条）、`ITM1`/`IMS1`（自定义素材/道具）、`MRW1`（物种捕获与部位破坏报酬）、`QST5`（自定义任务清单，兼容 `QST4`）、原生表只追加扩展及自定义 Rust 插件服务完全对齐的参考示例。

示例中的 `arc\example\...`、`weapon\example\...`、`sound\se\example\...` 和 `effect\example\...` 是占位路径。实机使用前需准备对应的 GU 资源和实际路径。

## 目录索引

| 文件 | 示例内容 |
| --- | --- |
| [equipment/00_presets.json](equipment/00_presets.json) | 跨清单共享预设：`effect_presets`（绘制组、材质动画嵌套继承及 `null` 复原默认、独立 SRQR 音效、PEL 粒子）与 `trait_presets`（刃鳞阈值/回避点覆盖及 `null` 复原、二名狩技/炼金槽）。 |
| [equipment/weapon/native_greatsword.json](equipment/weapon/native_greatsword.json) | 原生大剑（`weapon: 0`）：九语言文本、自定义模型与 `pwl` 自动分配 `model_id`、商店上架、锻造/升级配方、正/反向派生（`derivations` / `derived_from`）、多特效与音效 ARC 重定向，以及单把武器叠加 `mhgu:bladescale` + `mhgu:chaotic_affinity` + `mhgu:deviant_gauge` 多词条。 |
| [equipment/weapon/native_bow.json](equipment/weapon/native_bow.json) | 顶层 `"weapon": 10` 原生弓清单：`arc_shot`、`charge_shots`、`coatings` 与 `mhgu:enhanced_close_coating` + `mhgu:deviant_gauge` 词条。 |
| [equipment/weapon/native_light_bowgun.json](equipment/weapon/native_light_bowgun.json) | 顶层 `"weapon": 6` 原生轻弩清单：`load_shell_count`/`load_enable_shell` 与可调参 `mhgu:evade_reload`。 |
| [equipment/weapon/native_longsword_effects.json](equipment/weapon/native_longsword_effects.json) | 顶层 `"weapon": 7` 原生太刀（`id: 205`）：刀刃与刀鞘双模型、GU 1.4 气刃发光位 `states: [23]`、全部 5 个内建 `mhgu:*` 特效/音效模板及 `mhgu:bladescale` 词条。 |
| [equipment/weapon/extended_weapon.json](equipment/weapon/extended_weapon.json) | 自定义扩展武器（`weapon >= 16`）：主副手模型、统一基准价值（`price` / `shop`）、纯材料锻造/升级/反向派生、引用 `custom_states` 的自定义状态特效，以及引用第三方插件词条 `example:frenzy_guard`。 |
| [equipment/armor/example_series.json](equipment/armor/example_series.json) | 约定 `armor/` 目录与扁平 `part: 0..=4` 声明：同 `id: 1300` 自动合并五部位、男女分拆路径、`levels[]`（`limit: true`）自动推导 `rArmorBuildData`、`mhgu:draw_group` / `mhgu:material_anim` / `mhgu:particle` 外观特效（随 `record + 8` 幻化），以及 `mhgu:bladescale` / `mhgu:deviant_gauge` 实际穿戴词条（仅随 `record + 6`）。 |
| [equipment/armor/gimmick_helm.json](equipment/armor/gimmick_helm.json) | `armor/` 下显式 `id: 1301`（省略 `model_id` 自动分配）带男女分拆路径、独立 `lmt` 机关动画、共通音库槽 `0` 与 `mhgu:deviant_gauge` 词条的单件头饰示例。 |
| [equipment/amulet/example_amulets.json](equipment/amulet/example_amulets.json) | `amulet/` 清单：新增护石等级（显式固定 `id: 11`）、技能池（`skill_pools`）与孔数概率池（`slot_pools`，四项之和 `<= 100`）。 |
| [item/example_materials.json](item/example_materials.json) | `item/` 对象清单（`{"items": [...]}`）：九语言怪物素材（`id: 3001`）及省略默认字段、突破原生存档 12 位 `4095` 上限的高 ID 素材（`id: 5001`）。 |
| [item/example_tickets.json](item/example_tickets.json) | `item/` 顶层数组清单（`[...]`）：自定义任务票券/交换素材（`id: 3100`）。 |
| [monster_reward/example_species_rewards.json](monster_reward/example_species_rewards.json) | `monster_reward/` 对象清单（`{"rewards": [...]}`）：自定义物种（`{"base": 200, "sub": 0}`）语义条件 `"capture"`/`"part_break_1"`/`"part_break_2"`，以及自定义二名变种（`1224` = `0x04C8`）的 `10..=12`、`60..=62` 分层条件。 |
| [quest/example_hub_quests.json](quest/example_hub_quests.json) | `quest/` 顶层数组清单（`[...]`）：集会所下位 ★3 / 上位 ★7 / G★4 自定义任务（`11000001`–`11000003`），涵盖 `category`/`star` 显式路由、`mirror`/`always` 解锁与 `required_species` 单物种/多物种数组门控。 |
| [quest/example_village_and_special.json](quest/example_village_and_special.json) | `quest/` 对象清单（`{"quests": [...]}`）：村猎喵任务（`category: "village"`, `prowler: true`）与特殊许可锁定占位任务（`category: "special_permit"`, `unlock: {"kind": "locked"}`）。 |
| [plugins/custom_effect_and_trait.rs](plugins/custom_effect_and_trait.rs) | 第三方内容插件 Rust 代码参考：订阅 `equipment_effect::when_ready` / `equipment_trait::when_ready`，登记自定义 `ParamField` Schema、`bind_state_provider`、`on_part_update`、`on_evade` / `on_art_gauge` / `on_crit_roll` / `on_stats`，以及游戏内绑定防具系列级（`part: None`）词条。 |
| [plugins/scene.rs](plugins/scene.rs) | 独立模组按出生标识查询怪物体力，见[场景查询与两种加载顺序验证](../../../crates/mhgu-sdk/docs/scene.md#验证)。 |
| [plugins/controller.rs](plugins/controller.rs) | 独立 Forge 插件通过 `controller::when_ready` 登记控制器组成员，校验本地和远端入场参数，恢复时重启片段，结束后交回控制。 |
| [plugins/custom_items.rs](plugins/custom_items.rs) | 第三方内容插件 Rust 代码参考：订阅 `item::when_ready`，使用 `ItemRowData::material` 与完整 `ItemRowData` 配合 `ItemText::Localized` / `ItemText::Single` 通过 `ITM1` 注册扩展素材。 |
| [plugins/monster_rewards.rs](plugins/monster_rewards.rs) | 独立 Forge 插件参考：在 `monster::when_ready` 中登记物种并用 `MRW1` 引用 `table/item/` 中的自定义素材，用 `MonsterContext::report_part_break_reward` 演示特殊条件下的手动上报。按部位硬直次数判定时直接配置 [GU 部位表](../../../tools/monster-port/README.md#部位破坏)。 |

## 使用与规则要点

1. 只选择需要的 JSON，保留 `equipment/`、`item/`、`monster_reward/` 或 `quest/` 子目录，放入模组的 `romfs/nativeNX/table/`。先检查示例与已启用内容的稳定 ID 是否冲突。
2. 结合[装备清单与预设](../docs/equipment.md#扩展装备与约定目录扫描)、[物品登记](../docs/equipment.md#物品登记与配方)、[任务报酬](../docs/monsters.md#任务报酬)和[地图与任务依赖](../docs/monsters.md#地图与任务清单)核对格式及受保护范围。原有行保留。
3. [特效与词条](plugins/custom_effect_and_trait.rs)和[物品](plugins/custom_items.rs)是独立插件的源码示例。放在配置了 ARM32 `mhgu-forge` 目标的插件 crate 中使用。运行时本身不编译这些例子。

## 核对示例

将 [controller.rs](plugins/controller.rs) 作为独立 Forge 插件的 `src/lib.rs`，使用与运行时相同的 ARM32 目标、`mhgu-forge` 和 `mhgu-sdk` 依赖。构建后在仓库根目录运行下列命令。示例在运行时之前和之后加载各一次，回放检查拒绝、起播及退出。

```sh
python3 plugins/mhgu-sdk-runtime/tests/verify_controllers.py --example "$CONTROLLER_NRO"
```

宿主机测试 `parses_and_resolves_all_example_manifests`、`parses_all_example_item_manifests`、`parses_all_example_monster_reward_manifests` 和 `parses_all_example_quest_manifests` 校验字段、参数范围与类型。加载结果由[装备预设回放](../tests/verify_equipment_traits.py)、[物品回放](../tests/verify_item_registry.py)、[物种报酬回放](../tests/verify_monster_rewards.py)和[任务回放](../tests/verify_quest_registry.py)检查。
