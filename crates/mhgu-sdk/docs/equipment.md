# MHGU SDK · 装备与道具

[返回 SDK 首页](../README.md)

## 自定义素材与道具注册

[item](../src/item.rs) 模块通过版本化服务 `mhgu::ItemRegistry`（`ITM1`）与启动队列 `mhgu::ItemRegistry::Startup`（`IMS1`，经 `item::when_ready` 订阅初始化）为内容插件提供只追加的自定义素材与道具注册。GU 原版 `rItemData` 占用 `0..=2990`（`NATIVE_ITEM_COUNT = 2991`），扩展道具须显式指定稳定 ID **`2991..=65534`**（严格拒绝覆盖或修改原版道具行与文本），`max_carry` 为 `1..=99`。

`ItemRowData::material(id, rarity, sell_price, icon_type, icon_color)` 构造的素材默认不出现在战斗道具栏（`show_window = false`），搭配九语言 `ItemText` 通过 `ItemRegistry::register(&ItemDefinition)` 登记。使用 JSON 时见[物品登记与配方](../../../plugins/mhgu-sdk-runtime/docs/equipment.md#物品登记与配方)。

注册后，工房配方和道具商店可直接引用该 ID。运行时按角色保存道具箱和随身袋内的扩展道具，内容插件无需另行读写存档。缺少定义的已存道具显示为[占位](../../../plugins/mhgu-sdk-runtime/docs/equipment.md#道具箱存档和分页)，指定 ID 的配方仍可扣除现有数量。`is_registered` 对占位返回 `false`，后续可以正常登记该 ID。没有注册内容和对应库存时沿用 GU 原有道具表。

## 武器类型与装备注册

在游戏线程通过 Rust 注册，或使用[运行时装备清单](../../../plugins/mhgu-sdk-runtime/docs/equipment.md#扩展装备与约定目录扫描)。两条路径都要求显式、稳定且未占用的 `id`。仅追加新行。现有装备、GMD、PWL、模型与派生槽位均受保护。

| 目标 | Rust 模块与服务 | SDK 接受的范围 |
| --- | --- | --- |
| 原生武器的新装备 | [weapon::native](../src/weapon/native.rs) · `mhgu::NativeWeaponRegistry` / `NWP1` | `w00`–`w14`，跳过 `w05`。用 `is_valid_equipment_id` 校验。原生追加行从 `native_weapon_count(kind)` 到 255，256–65535 为全局 ID |
| 独立类型与装备 | [weapon::registry](../src/weapon/registry.rs) | `WeaponId::FIRST_CUSTOM` 为 16，`EquipmentId::FIRST_CUSTOM` 为 256。构造和注册时都检查保留范围 |
| 防具 | [armor](../src/armor.rs) · `mhgu::ArmorRegistry` / `ARM1` | 系列 1287–65535。支持等级、生产、强化、商店、语言文本及男女模型与物理链 |
| 护石 | [amulet](../src/amulet.rs) · `mhgu::AmuletRegistry` / `AML1` | 等级 11–255。可追加技能池、孔数池与 GMD |

防具配置顺序是头、胸、手、腰、脚，模型槽顺序是 `body/arm/wst/leg/helm`。用 `ArmorPart::model_slot` 和 `from_model_slot` 双向转换。内置模型范围及成长行的处理见[目录校验](../../../plugins/mhgu-sdk-runtime/docs/equipment.md#清单字段与模型)。

`NWP1` 的 `NativeWeaponLevel` 和清单共用[弓与弩的专用字段](../../../plugins/mhgu-sdk-runtime/docs/equipment.md#弓与弩的专用字段)。`special_shots` 填速射或蹲射表的行号。`unique_shell` 用 74 表示空槽，保留旧调用者将一整槽置零的写法。超出原生行范围的弹种、速射、蹲射或蓄力箭注册返回 2。

### 高编号原生武器

`NativeWeaponBase.index` 大于 255 时，运行时以原生 `WeaponKind` 登记全局定义。与独立武器共享 `EquipmentId`，同一编号只能登记一次。原生表仍只接受 `is_valid_extended_index`，内置行、等级关联与原有派生槽保持原样。注册高编号原生派生前先登记同类母装备和目标，提供固定素材的 Lv.1 配方。高编号首造的 `NativeWeaponCreate.keys` 支持 `0` 和 `2`，后者要求曾取得对应素材。详见[工房规则](../../../plugins/mhgu-sdk-runtime/docs/equipment.md#商店与工房)。

按[编号约定](../../../docs/content-ids.md)在插件清单中记录装备 ID。`NWP1`、`WPN9`、`WTR3` 的二进制布局保持原样。

### 装备管理服务

在游戏线程用 `equipment::when_ready(register)` 登记初始化回调。此时可以注册模板，装备清单可能还未扫描。清单中的绑定直接填写 `effects` 或 `traits`。运行时从[装备管理器](../src/equipment/service.rs)按槽位、记录或已注册的武器编号查询。

```rust
use mhgu_sdk::{equipment::{EquipmentManager, EquipmentTarget}, weapon::EquipmentId};

fn target_for(id: EquipmentId) -> Option<EquipmentTarget> {
    EquipmentManager::current()?.weapons().target(id)
}
```

| 需求 | 调用 |
| --- | --- |
| 查询全局武器 | `manager.weapons().definition(id)` 返回 `WeaponEquipment<EquippedWeapon>`，`weapon.get()` 为清单类别。`level(id, upgrade)` 接受从 0 起的强化值，`model(id)` 返回资源路径 |
| 管理武器实例 | `manager.weapons()` 提供 `grant(id)`、`upgrade(instance_id)`、`instance(instance_id)`、`equipped_instance()` 和本地武器类型 `equipped()` |
| 读取猎人装备 | `unsafe { manager.equipped(actor, slot) }` 读取穿戴，`unsafe { manager.displayed(actor, slot) }` 读取展示和幻化。只传存活的猎人地址 |
| 读取 GU 行 | `unsafe { manager.record(record) }` 从存活的 44 字节记录读取类别和实际装备。不同类别可复用 0–255 行号 |
| 登记类型专属数据 | `manager.weapons().native()` 登记 GU 武器行和派生，`manager.armor()` 登记防具系列，`manager.amulets()` 登记护石品级、技能池和孔数权重 |
| 绑定或查找 | `manager.weapons().target(id)` 解析全局武器。`manager.effects()`、`manager.traits()` 共用 `attach_json`、`register_preset_json`、`resolve_for_target` 和 `resolve_for_actor`，模板 ID 和预设名各自独立 |

`EquipmentSlot` 包含 `Weapon`、`Armor(ArmorPart)` 和 `Amulet`。遍历 `EquipmentSlot::ALL` 可读七个槽位。返回的 `EquipmentView` 分别提供武器类别与编号、防具部位与系列、护石品级。武器和防具的 `level` 从 1 起，`target()` 可用于新增装备的模板绑定。现有模板仅支持武器和防具，护石返回 `None`。

自动模型尚未分配时可以提交绑定，回调在模型就绪后收到实际编号。`mhgu:` 仅供内建模板使用。[示例](../../../plugins/mhgu-sdk-runtime/examples/plugins/custom_effect_and_trait.rs)演示了一次初始化同时注册两类模板。

`mhgu::EquipmentManagerV1`（`EQM1`）兼容既有 `NWP1`、`ARM1`、`AML1`、`EEF1`、`ETR1` 和 `WPN9` 插件。旧的 `equipment_effect`、`equipment_trait` 模块、独立的装备初始化与查询入口、分类型武器目标构造函数已标记弃用。迁移时用 `equipment::effects`、`equipment::traits` 和 `equipment::when_ready`，共享参数类型从 `equipment` 导入。旧 `WeaponRegistry::equipment(id)` 只返回独立武器数据，改用 `manager.weapons().definition(id)`。新插件需搭配提供 `EQM1` 的运行时。

### 独立武器与装备实例

在 `weapon::registry::when_ready` 的初始化回调中调用 `register(&WEAPON, &STYLE, weapon_name, style_name, description)`。风格的 `weapon` 填类型的 `style_key()`。同一类型共用风格，每件装备有自己的名称、模型和等级。购买和生产类别显示 `weapon_name` 与 `Weapon.icon`。[`hunter::uses_primary_model`](../src/hunter.rs) 可按已绑定的主手模型选择反馈，也适用于队友。

自定义图标通过 `register_icon(slot, texture)` 把 128–255 的全局槽位绑定到一张独立的 64×64 GU TEX。路径相对于 `nativeNX`，使用 GU 反斜杠且省略 `.tex`。同一类型的装备均继承 `Weapon.icon`，运行时按各自的稀有度应用 GU 颜色。原生图集槽位仍可直接使用。

`register_equipment(&EQUIPMENT, LEVELS, name, description, model)` 接收常驻数据。`WeaponEquipment` 对应 GU 基础表中的稀有度、基准价值字段（`price`、`price_change_level`、`limit_level`）、两路属性或异常类型、固有技能号、音效请求号和打击音色。`EquipmentModel` 指定 ARC 和 MOD 的无扩展名资源路径。每个 `EquipmentLevel` 对应一个强化等级，依次声明攻击、防御、会心、属性值、孔数、斩味表编号和斩味等级。第 0 行为游戏里的 Lv.1，最后一行决定强化上限。

GU 原生固有技能由 `mSpecialSkill` 选择。属性、异常和固有技能可以由游戏的命中与装备逻辑消费。音效请求号、音色目前可通过装备定义查询。自定义招式的刀光、粒子和时间点由风格的动作事件提供。

角色 JSON 以实例号关联装备 ID、强化等级、装饰品、格位和组合。类型与风格注册见[磁斩锤入口](../../../plugins/magnet-spike/src/lib.rs)，装备条目清单见[扩展武器示例](../../../plugins/mhgu-sdk-runtime/examples/equipment/weapon/extended_weapon.json)。

### 独立武器实例定制与面板扩展（`weapon::customization`）

[customization](../src/weapon/customization.rs) 模块发布独立的可选服务 `mhgu::WeaponCustomizationV1`（`WCM1`），在不破坏既有 `WPN9`/`EQM1` ABI 的前提下，为独立自定义武器提供三项通用扩展能力：

- **逐实例 8 字节自定义参数**：通过 `params_for_actor(actor)` 读取活体猎人当前装备的自定义参数，或通过 `params_for_instance(instance_id)` 读取角色装备箱中指定实例（`0` 表示当前穿戴）的参数。全零视为未设置（保持 V2 存档），非零值随角色存档 V3 持久化。
- **武器详情面板行**：通过 `CustomizationProvider::panel` 填充 `PanelInfo`，复用 GU 原生近战详情页（第 1 页组 2 的 39/40 瓶/炮击类型槽、50/51/52 炮击等级槽，以及第 5 页说明后缀）展示该武器类型的专有信息，并在对比面板中对变更项高亮染色。
- **工房「装备强化」定制行**：通过 `CustomizationProvider::list_options` 返回 `CustomizationOption` 列表（标签、费用、最多 4 种材料、目标参数和当前生效标记），在工房强化界面与升级/派生一同展示、实时预览并按实例提交。未绑定提供者的武器保持原有默认路径。

### 商店、生产与派生

在同一次初始化回调中，给已注册的装备登记商店上架与纯材料配方。四类登记相互独立，每把武器可登记一条商店上架项（`trade::register_shop` 或带 GU 解锁标志的 `trade::register_shop_with_flags(id, open_flag, open_flag2)`）、一条制造配方、每个起始等级一条强化配方，以及最多 `trade::MAX_DERIVATIONS`（7）条正向派生配方。

商店购买价（`3 * price`）、工房制造费（`price + price / 2`）、各等级强化费（GU `calcLevelPrice(next_upgrade)`）、派生费（`target.price`）及出售基础价（`calcLevelPrice(cur_upgrade)`，再叠加已镶嵌装饰珠卖价）均按 GU 原生公式由 `WeaponEquipment` 的基准价值字段自动推导；SDK 亦提供 `trade::{level_price, shop_price, forge_price, upgrade_price, derivation_price, base_sale_price}` 供查询。

商店购买与工房制造会生成一个未强化实例。强化配方的起始等级与派生的最低要求等级 `min_upgrade` 均从 0 计，对应游戏显示的 Lv.1。

派生既可以从父武器通过 `trade::register_derivation` 正向登记，也可从子武器通过 `trade::register_derived_from` 反向声明。工房「装备强化」与「装备管理」共用格位和整理顺序。选中独立扩展武器后，按实例显示当前等级的升级配方与全部派生分支（包括尚未达到等级门槛的锁定预览）。确认派生后将当前实例替换为目标装备的指定等级（默认 Lv.1）并返还超槽装饰珠。新增原版武器之间的派生可通过 `weapon::native::NativeWeaponRegistry::register_derivation` 或 JSON 的 `derivations` / `derived_from` 登记（不可修改原版已有武器行）。

```rust
use mhgu_sdk::weapon::trade::{self, Material, Recipe};

trade::register_shop(EQUIPMENT.id)?;
// 或按 GU 原生村/集会所进度条件上架：
// trade::register_shop_with_flags(EQUIPMENT.id, 2, 0)?;

trade::register_recipe(EQUIPMENT.id, Recipe {
    materials: [
        Material { item: 100, quantity: 3 },
        Material::EMPTY,
        Material::EMPTY,
        Material::EMPTY,
    ],
})?;
trade::register_upgrade(EQUIPMENT.id, 0, Recipe {
    materials: [
        Material { item: 101, quantity: 2 },
        Material::EMPTY,
        Material::EMPTY,
        Material::EMPTY,
    ],
})?;
trade::register_derivation(EQUIPMENT.id, 2, TARGET_EQUIPMENT.id, Recipe {
    materials: [
        Material { item: 102, quantity: 1 },
        Material::EMPTY,
        Material::EMPTY,
        Material::EMPTY,
    ],
})?;
// 或从子装备侧反向声明来源父武器：
trade::register_derived_from(TARGET_EQUIPMENT.id, EQUIPMENT.id, 2, Recipe {
    materials: [
        Material { item: 102, quantity: 1 },
        Material::EMPTY,
        Material::EMPTY,
        Material::EMPTY,
    ],
})?;
```

SDK 实例的工房列表预留一行同名强化，另有七个派生目标。原生旧行保持五个派生槽。独立武器清单还可用 [`derived_from.steps`](../../../plugins/mhgu-sdk-runtime/docs/equipment.md#同一派生的分段配方) 和 [`upgrade_points`](../../../plugins/mhgu-sdk-runtime/docs/equipment.md#商店与工房)，Rust 服务签名不变。

材料填写 GU 道具编号，每项数量为 1–255，同一配方内编号不重复。`WeaponEquipment::price` 范围为 0–9,999,999z（超出上限、`price_change_level == 1` 或 `limit_level >= levels.len()` 均会被拒绝）。运行时在确认页用游戏的道具表检查编号，同时检查角色的余额、持有量和装备箱容量。

## 装备特效、预设与内建模板（`equipment::effects`）

[特效模板](../src/equipment/effects.rs)通过 `manager.effects()` 登记，使用新增武器或防具部位的显示模型。防具可跟随幻化。

- 插件用 `EffectTemplate::new(name, schema, instantiate)` 声明常驻描述符，调用 `manager.effects().register_template(&TEMPLATE)` 登记。`ParamField` 支持布尔、整数、浮点、字符串、资源路径、三种数组和原始 JSON。管理器解析预设、范围和默认值后传入只读的 `ParamView`。模板需要保留的字符串或数组须在回调返回前复制。
- **生命周期与自定义武器状态**：模板按需实现回调 `on_preload`、`on_attach`、`on_part_update`（接收 `PartUpdateContext`，含 `native_states` 位标、`motion_id`、`delta_frames` 与 `custom_states`）、`on_detach`、`on_particle_release` 及 `resolve_arc`。扩展武器插件可通过 `bind_state_provider(weapon_id, StateProviderFn)` 提交自定义武器状态掩码，并在动作或音效回调中用 `resolve_for_actor` / `resolve_for_target` 查询当前绑定的模板实例句柄。
- **共用原生部件原语（`part_fx`）**：内置模板与第三方插件共用 `equipment::effects::part_fx`，覆盖绘制组开关（`set_draw_group` / `get_draw_group`）、MRL 材质动画与跳转末尾（`play_material_anim`）、部件 LMT 运动层管理（`ensure_motion_layers`、`bind_lmt_bank`、`play_motion_layer`、`stop_motion_layer`）、原生/外部 SRQR 音效挂载与触发（`bind_native_sound_request`、`play_native_weapon_se`、`play_srqr_cue`）以及 PEL 显式选择器粒子发射（`emit_pel_selectors`）。运行时亦可通过 `attach_json` 与 `register_preset_json` 动态追加预设与绑定。

## 装备战斗与数值词条（`equipment::traits`）

[战斗词条](../src/equipment/traits.rs)通过 `manager.traits()` 登记，使用实际穿戴的装备和数值。

- 防具使用实际系列 `record + 6`。同系列多件匹配时，系列级词条只执行一次。
- 构造常驻 `TraitTemplate::new(name, schema, instantiate)`，与特效共用 `equipment` 模块中的参数和目标类型。
- **事件回调**。按需实现 `on_evade`（`TraitEvadeContext`）、`on_art_gauge`（`TraitArtGaugeContext`，来源为 `Hit`、`Other`、`Alchemy`）、`on_crit_roll`（`TraitCritContext`）、`on_stats`（`TraitStatsContext`）、`query_chaotic_affinity` 与 `query_named`。
- 在游戏线程用 `manager.traits()` 注册和查询。`equipment::traits::combat_fx` 提供原生斩味恢复、回避装填、狩技槽增加、技能查询与音效反馈。
