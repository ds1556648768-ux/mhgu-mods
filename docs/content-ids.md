# 内容编号与清单

[开发指引](development.md) · [已使用编号](../plugins/README.md) · [运行时清单示例](../plugins/mhgu-sdk-runtime/examples/README.md)

先查当前内容插件、任务和装备清单，确认编号可用。项目的边境号段比 SDK 可接受的取值范围更窄。保留已发布的编号，避免旧存档和联机数据指向其他内容。

原生类型和独立类型共用 [全局武器装备 ID](design/weapon-equipment-ids.md)。按 [分配表](../tools/weapon_ids.json) 保留已发布和已停用的身份。新增条目写明 `id`、`weapon`、`plugin`、源路线 `route` 和系列 `series`。边境用 `frontier` 的 10000–29999，探险用 `xr` 的 30000–39999，MH4U 和其他系列用 `other` 的 40000–49999。项目暂不分配其余高编号，第三方 SDK 编号范围见 [接口说明](../crates/mhgu-sdk/docs/equipment.md#武器类型与装备注册)。

磁斩锤新增的 51 款占用 10000–10050，穿龙棍新增的 55 款占用 10051–10105。[边境装备](../plugins/frontier-equipment/README.md)的原生名剑分别占用大剑 10106–10115、片手剑 10116–10118、双剑 10119–10121。烤肉斩锤保留原龙司暗之斩锤的 10009。所有派生和分段配方都按清单中的完整 ID 查找。SDK 实例最多七个派生目标，原生旧行最多五个。同一目标的分段配方共用一个选项。

停用后在原条目标 `retired: true` 并保留编号。纯代码登记的装备另写 `code_levels` 记录等级数，有派生时写 `derivations`。合包按实际选中的插件检查清单、代码声明和保留编号。已有型号改名、换模型或重新排序都不改变 ID。

| 对象 | 边境项目的取值 | 保持一致的位置 |
| --- | --- | --- |
| 风格 | 自定义风格 ID `10..=65535`，全局唯一 | 常驻 `Style`、注册回调、手册、联机、验收用例 |
| 武器动作 | 风格内部 `0..=255`，GU 组 16 的 `0x8000..=0x80ff` | 动作声明、请求路由、实际处理器 |
| 猎人控制器 | 边境装备组 ID 为 `u32::from_le_bytes(*b"MHFZ")`，优先级 0，成员 ID 与风格 ID 一致 | [公共组声明](../crates/mhfz-sdk/src/weapon.rs)、各武器 `Style.controls` |
| 探险装备控制器 | 组 ID 为 `u32::from_le_bytes(*b"MHXR")`，优先级 0，成员 ID 与风格 ID 一致 | [探险组声明](../crates/mhxr-sdk/src/weapon.rs)、爆速斧风格 18 |
| 独立控制器组 | 非零组 ID，优先级大于 0，组内成员 ID 非零且唯一。GU 组 16 的 `0x8100..=0xffff` 槽和非零报文组 `0x8000..=0xffff` 各自全局唯一 | [注册、选择与联机](../crates/mhgu-sdk/docs/style.md#猎人控制器组) |
| 原生武器 | `w00`–`w14`，不含 `w05`。旧行按类保留至 255，新增装备使用全局编号 | 旧行的 `mNo` 和派生槽保持单字节，高编号用 SDK 实例 |
| 独立扩展武器 | 类型从 `w16` 起，新增装备使用全局编号 | `w16` 保留 4097、4098，`w17` 保留 4353、4354，`w18` 保留 4609–4611 和 4865–4867。不可从高字节推断类型 |
| 防具系列 | `10000 + fz_armor_id`，范围 10000–19999 | 系列与部位。原生武器和防具的自定义资源可省略 `model_id` 或填 `null` 由运行时分配 |
| 大型怪物 | 基础号 1–255，变种 0–15。`(variant << 8) \| target` | `port.toml`、资源名、物种注册、任务目标、`required_species`。保护原生种和原生变种，避开小型怪标志 `0x1000` |
| 怪物图标 | `10000 + fz_species_id` | 源物种号生成贴图，插件 `SpeciesIcon` 的 `code` 与清单 `icons` 对应槽一致 |
| 场地 | 基础 `MapId` 70–89。夜晚编码为基础号加 100 | `m70`–`m89` 资源、地图注册与 `required_map` 用基础号。夜间任务数据用 170–189 |
| 任务 | `11000000..=11999999` | 清单、任务 ARC、EXT、QDL、GMD 与柜台。低于 10000000 的任务 ID 受原版保护 |
| 边境物品 | `20000 + fz_item_id`，范围 20000–39999 | `materials.json` 显式登记最终编号。使用现有 GU 物品时直接引用原生编号 1–2990 |

## MH4U 移植号段约定

MHGU 已包含绝大部分 MH4U 怪物与场地，因此 MH4U 专属移植使用紧凑号段，与 GU 原生、边境（MHF-Z）和探险（MHXR）全部隔离：

| 对象 | MH4U 移植取值 | 保持一致的位置 |
| --- | --- | --- |
| 大型怪物 | 基础号 `90..=99`，变种 `0..=15`（`(variant << 8) \| target`）；GU 已有基础种的 4U 亚种复用原基础号加自定义变种 | 资源名（如蛇王龙本体 `em096_00`、尾部 `em097_00`）、物种注册、任务目标、`required_species`；避开 GU 原生上限 88 与边境 100+ |
| 怪物图标 | `14000 + mh4u_species_id`（`14000..=14199`） | `GUI/mh4u/species/emXXX_YY.tex`、`SpeciesIcon::Texture.code` 与任务清单 `icons`（如蛇王龙本体 `em024` 用 `14024`，尾部 `em083` 用 `14083`） |
| 场地 | 基础 `MapId` `60..=69`，夜晚 `160..=169` | `m60`–`m69` 资源、[`mh4u-maps`](../plugins/mh4u-maps/README.md) 注册与任务 `required_map`（如千剑山 `m08` 用 `m60`） |
| 任务 | `14000000..=14099999` | 任务清单、任务 ARC、EXT、QDL、GMD 与柜台；避开 GU `< 10000000` 与边境 `11000000..=11999999` |
| MH4U 物品/素材 | `40000 + mh4u_item_id`（`40000..=42999`） | `materials.json` 显式登记最终编号；GU 已存在的通用素材直接复用原生编号 `1..=2990` |
| 防具系列（预留） | `20000 + mh4u_armor_id`（`20000..=21999`） | 避开边境 `10000..=19999` |
| 资源与合包命名空间 | `GUI/mh4u/`、`6-mh4u-monsters/`、`7-mh4u-maps/` | 独立于 `frontier` 与 `xr` 命名空间 |

**已发布的探险装备**沿用原登记号。爆速斧 w18 的前三把占 4609–4611，后三把保留 4865–4867。分配 w19 装备时跳过这三个旧号，从 4868 开始。装备所属类型以清单为准，见[爆速斧装备表](../plugins/accel-axe/equipment.json)。

## 交叉检查

极吼源 PAC 是 `em146_b`，目标为 `57 + 11 × 256 = 2873`。因此敌人资源名是 `em057_11`，任务的 `required_species` 是 `2873`，图标用 `10146`。可对照[源配置](../plugins/em057_11-howling-zinogre/port.toml)、[任务清单](../plugins/em057_11-howling-zinogre/quest.json)和[登记代码](../plugins/em057_11-howling-zinogre/src/lib.rs)。

[狱狼龙](../plugins/em057_01-stygian-zinogre/README.md)源为 MH4U `em049`，在 GU 的雷狼龙族中登记为 `em057_01`（`57 + 1 × 256 = 313`），图标 `14049`。GU 原生 `em057_00`、`em057_04` 和边境极吼 `em057_11` 各自保留。集会所任务用 `14000004..=14000006`，专属素材用 `40534..=40541` 和 `41507..=41513`。复用 GU 禁足地 `m16` 时不声明扩展地图依赖。

[蛇王龙与蛇帝龙](../plugins/em090-dalamadur/port.toml)共用基础号 96、97。千剑山 `m08 → m60` 由[场地插件](../plugins/mh4u-maps/README.md)提供。[任务清单](../plugins/em090-dalamadur/quest.json)逐项填写对应的 `required_species` 和 `required_map: 60`。

| 怪物 | 来源 | 目标 | `required_species` | 图标 | 任务 | 新增专属素材 |
| --- | --- | --- | --- | --- | --- | --- |
| 蛇王龙 | `em024 / em083` | `em096_00 / em097_00` | `[96, 97]` | 14024 / 14083 | `14000001..=14000003` | `40677..=40687`、`41369..=41376` |
| 蛇帝龙 | `em110 / em111` | `em096_01 / em097_01` | `[352, 353]` | 14110 / 14111 | `14000007` | `41377..=41384` |

## 运行时扫描位置

路径相对每个模组的 `romfs/nativeNX/`。所有自定义任务（`>= 10_000_000`）都在任务清单中显式声明 `category`、`star`、`prowler`、`group`、`unlock`、`required_species` 和 `icons`。分类与开放条件不从 ID 位数推断。编译时的 `quest.json` 还可以包含主报酬，生成的登记清单仅保存路由字段。

| 目录 | 对应资料 |
| --- | --- |
| `table/quest/**/*.json` | [任务登记与依赖](porting/maps-and-quests.md#任务清单) |
| `table/item/**/*.json` | [素材、剥取与报酬](../tools/mhfz-monster-port/docs/rewards.md) |
| `table/equipment/` | [武器、防具、护石示例](../plugins/mhgu-sdk-runtime/examples/README.md) |
