# 运行时 · 装备与存档

[返回运行时首页](../README.md)

## 扩展装备与约定目录扫描

运行时的武器与装备模块管理扩展装备定义、等级表、库存、模型、装备组合，以及对 GU 原生装备表（武器、防具、护石）的按需扩展。[武器模块](../src/weapon/mod.rs) · [风格子模块](../src/weapon/style/mod.rs) · [约定目录扫描与原生表扩展](../src/equipment/mod.rs)

运行时在 Forge 启动结束、GU `0x13C630`（`sEquipData::init`）以及武器类型或装备注册后，递归扫描 `app:/nativeNX/table/equipment/`。按路径排序读取 JSON 并去重。先看[可用示例](../examples/README.md)和 [SDK 编号限制](../../../crates/mhgu-sdk/docs/equipment.md#武器类型与装备注册)。

### 选择清单格式

每个文件只声明一个装备类别。对象可以带 `effect_presets`（别名 `presets`）和 `trait_presets`。独立的[预设文件](../examples/equipment/00_presets.json)可供多个清单共享。

| 放置位置 | 支持的顶层结构 | 约束 |
| --- | --- | --- |
| `weapon/` | 对象含 `weapon` 和 `equipments`，可加 `archive`、`derivations` | 不接受顶层数组。类型只看顶层 `weapon`，与子目录名无关。条目内不能再写 `weapon`，不支持类型 5、15 |
| `armor/` | 数组，或含 `equipments` 的对象，可加 `part`、`archive` | 对象使用 `equipments`。不能同时声明 `armor` 或派生 |
| `amulet/` | 数组，或含 `amulets` 的对象 | 不接受 `archive` |
| 根目录和其他目录 | 单类别对象 | 武器同上，防具使用 `armor` 作为条目列表，护石用 `amulets` |

### 清单字段与模型

- **共同字段**。使用完整字段名。未知字段会被拒绝。`id` 不能省略、为 `null` 或 0。价格由 `price`、`price_change_level`、`limit_level` 与 `shop` 推导。`shop` 可用布尔值或 `{ open_flag, open_flag2 }`。旧的 `purchase_price`、`levels[].sale_price`、`recipe.zenny` 均无效。
- **武器**。顶层 `archive` 只接受字符串。用 `element` / `element2` 和 `element_value` / `element_value2` 分别指定两路属性。瓶、炮击、猎虫和旋律等按类型填写 `bin_type`、`bin_element_value`、`shoot_type`、`shoot_level`、`insect_type`、`music_type` 或 `extra`。原生武器等级的 `sharpness` 填七色累计边界，末值为 450。省略时沿用 `sharpness_type`。
- **配方**。生产用 `forge_recipe`，强化用 `levels[].upgrade_recipe`。新增武器间的派生可由父武器填 `derivations`，也可由子武器填 `derived_from`（对象或数组）。跨清单的父武器晚到时延迟挂接。原有 GU 武器的派生槽受保护。
- **防具**。单件的 `part` 按 0–4 指定头、胸、手、腰、脚。同 `id` 的不同部位可跨文件合并，重复部位或系列字段冲突会报错。`levels` 有 1–21 项，`defense` 不能降低，`limit: true` 只能从第 2 级或之后连续延伸到末级。非末级可有强化配方。运行时由等级推导 `mMaxLv`、`mMaxLvForLimit`、`mDef` 和去重后的成长表。
- **资源**。防具 `archive`、`model`、`chain` 接受单路径或 `{ male, female }`。原生武器或防具带自定义资源时，省略 `model_id` 或填 `null` 可自动分配。`w14` 从 150 起，其他原生武器从 200 起，防具从 800 起。显式指定更小的编号（含 0）不能覆盖模型、ARC、链或 PWL。

### 原生表与回退

没有登记原生装备扩展时，仅保留 `0x13C630` 的扫描入口。有效扩展按需安装下列入口。冲突行保留原版路径。服务包括 `NWP1`、`ARM1`、`AML1` 和副手模板 `WOFT`。见[登记回放](../tests/verify_equipment_registry.py)。

| 读取对象 | 原生入口和检查项 |
| --- | --- |
| `rWeaponXXBaseData`、`LevelData`、`MsgData` | `0x13CC80`、`0x4CA0C4`、`0x4CA540`。`0x13C630` 追加 `rPlayerWeaponList` |
| `rArmorSeriesData` | `0x129958`、`0x4BFEA4`、`0x4C0324` |
| `rArmorBuildData` | `0x12875C` 与 `0x13C630` 的 `s_equip[19]`。保留 22 行内置记录，去重追加至最多 255 行 |
| 商店与护石 | `0x6E7E08` 读取商店列表。`0x13C630` 处理 `rAmuletData`、`SkillData00..07`、`SlotData00..03` |
| 语言与资源 | 九语言 GMD 查找 `0xB84114`。模型与 ARC 路径合成 `0x288D10`、`0x152960`、`0x15339C` |

### 特效与词条

只给新增武器、防具系列或部位绑定。实例数组接受预设名、`{ preset, params }` 或 `{ template, params }`。词条的字符串先找预设再查模板，旧 `special_skill` 和 `named` 仍兼容。预设跨清单解析，最多继承 8 层，检测循环。参数浅合并，`null` 可清除继承的可选值。模板或装备晚到时延迟实例化。只声明预设不启用对应钩子。`mhgu:` 前缀为内建模板保留。

| 机制 | 绑定与时机 |
| --- | --- |
| [特效](../tests/verify_equipment_effects.py) · `EEF1` / `EES1` | `effect_presets` 与 `effects`。防具按 `record + 8` 解析幻化。部件回调使用 `0x307B70`（`part+5081 == 0` 时回退到 `0x3078B8`）、`0x303790`、`0x289670`、`0x303C10`。音效 ARC 仅在 `0x15339C` 的 case 38 且 `srqr_no >= 200` 时重写 |
| [词条](../tests/verify_equipment_traits.py) · `ETR1` / `ETS1` | `trait_presets` 与 `traits`。按 `record + 6` 和扩展注册身份取实际装备。`0x2DF9D0` 的 `handled_native` 避免回避技能 95/297 重算。`0x17885C` 会心结算后派发 `on_crit_roll` |
| 面板与狩技 | `0xE1FE4` 重算面板和染色。`0xDE21C` 与 `0xDE1C0` 处理狂龙双会心及 `mSpecialSkill = 3`。`0x1722C0`、`0x2A2720`、`0x11E3690` 处理槽倍率，避免 `0xDBB98` 的二名标志再次乘 1.2 |

内建特效有 `mhgu:draw_group`、`mhgu:material_anim`、`mhgu:bone_gimmick`、`mhgu:sound_bank` 和 `mhgu:particle`。实现新模板见[参数与生命周期](../../../crates/mhgu-sdk/docs/equipment.md)和[Rust 示例](../examples/plugins/custom_effect_and_trait.rs)。

| 内建词条 | 主要参数与默认值 |
| --- | --- |
| `mhgu:bladescale` | `threshold=0`、`restore=5`、`restore_with_skill=7`、`evade_points`、`play_sound=true`、`sound_id=129` |
| `mhgu:evade_reload` | `reload_count=1`、`reload_count_with_skill=2`、`chance=100`、`play_sound=true` |
| `mhgu:chaotic_affinity` | 武器专用，`negative_affinity=0` |
| `mhgu:deviant_gauge` | `art_gauge_multiplier=1.2`、`alchemy_multiplier=1.2`、`mark_named=true` |
| `mhgu:enhanced_close_coating` | 弓专用，默认 `upgrade_existing_only=false`，授予近战瓶 Lv.2 |

## 物品登记与配方

[物品服务](../src/item/mod.rs)（`ITM1` / `IMS1`）扫描 `app:/nativeNX/table/item/**/*.json`，支持数组或 `{"items": [...]}`，也接受 C ABI 注册。登记[有效物品](../../../crates/mhgu-sdk/docs/equipment.md#自定义素材与道具注册)后启用自定义物品处理。道具箱的读写与整理入口也可由道具箱配置单独启用，两者只安装一次。

- JSON 省略 `show_window` 时默认为 `false`。需要在战斗道具栏切换的道具显式设为 `true`。该字段不影响随身袋和道具箱的存放。
- `0x19355C`（`sItemData::init`）及动态登记后追加 `rItemData` 的 56 字节行。`0x19222C` 析构前恢复原缓冲，避免跨分配器释放。
- 九语言文本复用 `0xB84114`（`0x18583AC`）。`0x1943D4`、`0x194408`、`0x19443C`、`0x194460` 处理扩展编号，避免访问原版位图之外的地址。
- 保存时，扩展物品的完整编号、格位和数量按角色写入 `custom_items`（道具箱）和 `custom_pouch`（随身袋）。原生槽写空记录，读档时恢复。旧档缺 `custom_pouch` 时使用空列表。

工房配方、按类别选料、生产与强化确认、道具商店的商品栏和结算均可识别已注册的扩展道具。整理含扩展道具的箱子时，按道具排序号排列，未启用扩容时每组最多 99 件，沿用 GU 的预览和确认流程。离线验证见 [素材与道具注册回放](../tests/verify_item_registry.py)。

### 道具箱存档和分页

[运行时](../src/item/expanded/mod.rs)在初始化时读取 `app:/nativeNX/config/mhgu-sdk.json`。开发包与整合包都包含[默认配置](../config/mhgu-sdk.json)。只有 `expand_item_box` 为 `true` 才启用扩容，缺少文件或配置无效时保留原版容量。无需 Utilities 或自定义道具。虚拟分页的设计参考 [Adam-MHGU-Mods](https://github.com/wxy5592/Adam-MHGU-Mods/tree/HEAD/plugins/extra-items/src/vault)，本实现使用本仓库的角色存档流程，不读取 Adam 的独立库存文件。

- GU 1.4 的 `0x19A55C` 和 `0x19A4EC` 固定写入和读取 2300 格。保存前按逻辑顺序取前 2300 格，每格最多 99 件，自定义道具的基础部分仍由 `custom_items` 处理。超过 99 的差额以及第 2301 格起的全部数量写入 `item_box_extra`，每条是 `[从零开始的逻辑格号, 道具编号, 额外数量]`。没有余量时省略该字段，旧档按空数组读取。角色 JSON 仍由 SDK 在 GU 保存成功后提交。
- 读档时先确定角色槽，再[恢复库存](../src/item/pages.rs)。优先保留每条记录原来的同种格或空格，再将冲突的记录按编号合堆，剩余数量放入空格。未注册道具和无法放下的余量保留到下次读档。关闭扩容时不消费扩展记录，重新开启时使用当前原版库存。例如 3000 个蜂蜜拆成 99 和 2901，关闭期间用完 99 个并换入秘药，再开启后保留秘药，另外恢复 2901 个蜂蜜。
- [库存操作](../src/item/expanded/operations.rs)按逻辑库存查询、入箱和扣除。[翻页](../src/item/expanded/ui.rs)只在道具箱光标处理输入时使用逻辑页号，返回 GU 前换成已解锁的物理页号，并保留跨页移动的源格。整理预览与确认分别经过 `0x199AE4` 和 `0x199D6C`。

构建运行时后执行 `python3 plugins/mhgu-sdk-runtime/tests/verify_item_box.py` 和 `python3 plugins/mhgu-sdk-runtime/tests/verify_item_registry.py`。前者使用内存存档和 GU 原生道具箱读写、翻页、整理入口，绘制调用以替身记录参数。界面位置、分页动画及实机存档空间仍需在游戏中确认。

## 换装与装备实例

从道具箱首页进入「扩展装备箱」，在 GU 的装备管理子菜单选择换装、装饰品、移动或出售。各页面沿用原版的光标、翻页、排序、确认与返回。装饰品页先选装备，再选孔位和珠子，可替换、卸下或一键卸下扩展箱内全部珠子。移动和排序结果随角色保存。已装备的武器不能出售，带珠出售会连同珠子一并结算。基础卖价与商店买价、工房制造/强化/派生费一样，由武器定义的 `price`、`price_change_level`、`limit_level` 与 `rarity` 按 GU 原生公式自动推导，带珠出售会连同装饰珠卖价一并结算。商店、工房与装备格按同一装备编号统计持有数。注册器提供扩展库存、模型、孔位和实例属性，装备扩展武器时，武器的「已装备」标记显示在扩展实例上，原版防具按实际穿戴显示。在原版装备箱可以直接选回先前的武器。[扩展装备箱故障排查](equipment-troubleshooting.md)

确认装备扩展武器后，GU 按该武器的近战或远程类别卸下不兼容的防具，保留兼容的防具和护石。卸下的防具及其珠子仍在装备箱。换装对比对候选配装副本执行同一检查。[枪手防具换装回放](../tests/verify_armor_switch.py)

[武器注册器](../../../crates/mhgu-sdk/src/weapon/registry.rs)提供武器定义、发放、强化和查询接口。角色最多持有 128 个扩展武器实例，允许同时持有同一武器的多个实例。当前整合包包含六个原生武器极之型，扩展装备页显示通过内容插件发放、商店购买或工房制造取得的实例。强化等级由 SDK 持久化，内容插件负责登记配方和实现各级效果。

任务中装备扩展武器时，SDK 会跳过只包含回退武器专用槽的 HUD 布局绘制。生命值、斩味和狩技等共用界面继续由 GU 绘制。扩展武器可通过 `weapon::style::hud::bind_meter` 在斩味旁显示自己的资源槽，SDK 在 `hud0.gui` 的主组下创建 GU 多边形及可选的闪光贴图，图元随任务布局回收。SDK 在原生状态控件更新后检查 HUD0 主组和 GU 的任务状态显示条件，任一关闭时隐藏所有自定义图元。武器也可提供整套 FZ 图集帧，由原生贴图对象绘制槽框、图标、准星和游标。临时提示从同一个回调读取，用 `hud0.gui` 原生文字和条形图元在屏幕中央显示。斗技大会等使用原版固定装备时，GU 会照常显示该装备的武器槽。

角色状态页（`632EE8 → 62E910 → 62EB04`）打开和刷新时，若传入的是扩展猎人的原配装，运行时将本次读取转到猎人当前持有的任务配装。攻击力由 GU 读取结算值（`E173C` 第 15 项），随鬼人药等加成变化。武器详情仍显示基础攻击力。猎人销毁后恢复原配装读取。见[状态页回放](../tests/verify_status_stats.py)。

装备身份统一由 [records.rs](../src/weapon/records.rs) 解析。整套配装用 `records::display`（同时识别本地集会所房间槽位 `manager + 7004 + 1376 * slot`），单件武器记录用 `records::for_record`。插件临时创建的展示记录用 `records::with_record` 限定关联的生命周期。整套装备经 GU 复制（`E175C`）以及临时部件复制（`DADF0`，跳过原生存档箱范围）后继承来源的武器、等级和珠子；状态页与页数查询（`57EDAC`、`57F468`）会对扩展武器及对比栏使用中立的大剑临时记录并清除幻化字段，避免显示错页或沿用回退武器斩味。

任务队友姓名旁的武器图标按联机槽位更新。扩展装备资料或贴图晚于姓名行到达时，在原生面板更新时替换图标，队友切回原版武器时恢复原版图标。绘制保留 GU 的玩家颜色。[联机图标回放](../../magnet-spike/tests/verify_magnet_spike.py)

选档时先保留该槽保存的装备编号、等级和装饰品。GU 排队加载预览武器时先请求扩展资源包，再取模型；资源就绪后由原生部件完成首次绑定。技能详情的武器栏和总计使用扩展实例的装饰品点数，即使原版配装的武器栏为空。[选档与技能详情回放](../../magnet-spike/tests/verify_magnet_spike.py)

商店和工房预览按当前选中的扩展装备编号绑定模型。预览的原生部件会在模型就绪后补绑，对两部件武器分别更新主手和副手。[工房预览回放](../../tonfa/tests/verify_port.py)

扩展装备箱的装饰品对比显示所选武器在镶嵌、替换或卸下前后的技能点数。原版武器栏为空或对应条目不可用时，对比仍使用所选扩展实例。[装饰品对比回放](../../magnet-spike/tests/verify_magnet_spike.py)

装备模型在原生武器部件绑定时由 SDK 解析。扩展武器可在注册后调用 `weapon::style::part_motion::bind` 登记主部件的动作库和选片函数。SDK 在 GU 部件更新入口应用挂点矩阵并采样注册轨道。磨刀动作 5255 按原版装备事件 30 标记手持阶段，供挂点和部件选片共同使用。片段有独立的循环终点时按猎人的帧增量推进。内容插件可通过 `part_motion::begin_motion` 为本地或队友登记换招时的部件重播和起播姿势混合。状态栏、装备资料和装备组合按装备 ID 找到名称，风格栏按类型找到风格。查看方缺少对应装备时显示原版资料。

原版装备和组合仍可在移除模组后直接读取。SDK 将扩展武器实例、强化、当前选择和装备组合关联保存在角色槽侧车中。组合关联使用原版记录指纹，应用时缺少武器插件或指纹变化会沿用原版组合。装备箱、队友资料和装备组合回退可用 [离线回放](../../great-sword-extreme/tests/verify_menu.py) 核对。

## 商店与工房

进入武器商店的购买武器或工房的武器生产，原版类别之后按每页 7 条继续排列注册类型，按左右键循环翻页，也可从最后一个原版类别向下进入注册类型。第一页向前翻会到包含扩展类别的最后一页。选择对应名称和图标，例如「磁斩锤」。A 打开商品列表，方向键选择装备，A 确认，B 返回。工房生产沿用原版材料面板。首页的「扩展装备强化」位于「装备强化」和「装饰品」之间。GU 强化页从扩展装备格选择实例，显示材料、费用及前后数值。确认后更新该实例，未装备的武器可在成功提示后选择装备。列表中的名称、图标和等级数值都从对应装备读取。

扩展商品通过 GU 商店和工房的原版入口打开同一套列表，由 GU 处理商品翻页、预览操作、退出、确认框及成功音效。SDK 为这些控制器提供商品和配方，为预览提供注册模型。「扩展装备强化」支持同武器升级配方及最多 5 条正向派生分支（支持父武器 `derivations` 正向声明与子武器 `derived_from` 反向挂接）：按等级解锁情况向 GU 共用面板投影目标武器与 `Lv.N` 锁定提示，预览目标装备面板与 3D 模型；若目标 `Lv.1` 孔数不足以容纳已镶嵌珠子，在道具箱有空位时确认派生后会将其返还到道具箱并刷新猎人当前持武模型与技能。GU 扣除钱包里的金钱和原版材料，先用随身道具袋，再用道具箱。购买、制造、强化或派生成功后，原版确认框询问是否立即装备。选择「是」时装备这次交易得到的扩展实例，选择「否」时保留在扩展装备箱。扩展装备箱满时仍可强化或派生已有武器。[武器派生回放](../tests/verify_weapon_derivation.py)

在工房预览中切换扩展商品时，SDK 使 GU `4AD8CC` 重新创建预览猎人并请求当前装备的模型。同武器类型的不同装备也按各自登记的资源加载。

## 猎人资料与公会卡片

集会所的角色头顶姓名、玩家资料和任务板参加者名单按各人的实际装备显示武器图标。头顶姓名沿用 GU 的排版、玩家颜色和任务状态标记。任务板按报名行中的房间槽位识别队员。

角色选档预览随光标读取该槽保存的武器。选档等候资源期间沿用 GU 的部件加载顺序，切换角色会重新核对当前装备。能力值、装备一览和装备详情按实例强化等级读取攻击、会心、属性、防御加成和斩味。匠在该等级的基础斩味上生效。队友资料和模型通过 GU 的房间装备包取得扩展装备 ID 和强化等级。双方需要安装本版 SDK 及相同的武器插件。接收端缺少对应注册装备时沿用原版资料和模型。

任务内的扩展近战武器按自身强化等级和匠初始化斩味，并通过任务装备的原版近战类别走 GU 的斩味消耗、刃鳞和收刀回复。战斗 HUD 与命中计算读取同一个当前斩味等级。[战斗斩味回放](../../magnet-spike/tests/verify_magnet_spike.py)

换装对比的当前栏和候选栏分别读取对应实例的攻击、属性、会心、孔位与斩味，会心技能和匠使用该栏的配装。装备详情的匠高亮跟随该实例的斩味条末端。切换幻化显示触发重绘时，装备列表的名称、图标及详情标题沿用各自副本关联的武器实例。[装备显示回放](../../magnet-spike/tests/verify_magnet_spike.py)

自己的公会卡片随 GU 刷新装备时保存扩展武器快照。装备页和封面展示读取该快照。武器使用情况把注册的武器类型依次排在 GU 原版栏目之后。所有列沿同一条基线等距排列，在原版绘图区内居中，图标和柱宽随列数缩放。左右仍切换综合、村庄、集会所和斗技大会。扩展武器的次数按类型独立记录，GU 判定使用固定装备的斗技任务仍按原版计数。猎人生活日记保留原版任务、日期与滚动列表，在对应新记录上补充扩展武器类型，每累计 100 次会在该条记录标注里程碑。

GU 刷新名片装备时，同时写入已装备的扩展武器编号和强化等级。双方安装相应模组时，收到新版名片也能在装备页和封面查看这把武器。旧版收到的名片沿用 GU 装备外观，扩展使用次数和日记保存在本机。

## 角色存档

SDK 在 GU 存档对象的更新入口 `3E6434` 读取角色加载和保存的阶段。GU 提交普通保存或预先准备好的存档缓冲区时，SDK 按该缓冲区的角色槽记录当时的风格、装备和强化等级。主存档及其备份都写入成功后，SDK 再提交这份扩展资料。

菜单的「保存并退出」、床上休息和任务结算都会同步保存扩展资料。GU 确认角色保存成功后，SDK 将风格、扩展库存、强化等级和公会卡片的扩展资料直接写入 `savedata:/mhgu-sdk-<角色槽>.json`（每个角色管理一份，例如第一个角色用 `mhgu-sdk-0.json`）：已有存档时原地调用 `OpenFile` + `SetFileSize` + `WriteFile(Flush)` 覆写，首次建档时直接 `CreateFile` 写入，回读校验后调用 `CommitSaveData` 提交到存档设备，不再创建 `.tmp`/`.bak` 临时文件（依靠 Switch SaveData 原生事务提交保证原子性，避免在空间紧张的实机存档分区触发 `0x3c02` 空间不足）。原版角色存档仍保存金钱和材料。若在 GU 保存成功后、扩展资料写入前退出，两边可能相差最后一笔交易。

读取时仍兼容旧版遗留文件：正式文件缺失或校验损坏时优先从有效的旧版 `.bak` 或 `.tmp` 恢复，并在加载或保存时自动清理残留的 `.tmp`/`.bak`。对不支持 `CommitSaveData` 的重定向/普通文件系统挂载点（返回 `MountNameNotFound` 或 `UnsupportedOperation`）视为无需额外提交继续完成保存。扩展资料写入失败后，下次在同一角色保存时会重试。Forge 日志的 `failed to save character data` 会带角色槽、失败步骤和可用的文件系统返回码。

新版从单文件读取。旧版轮换文件和交易日志留在原处，首次使用新版时从空的扩展资料开始。

JSON 版本 1 包含 `slot` 和 `data`。`weapons` 按 GU 武器编号记录风格，`equipment_sets` 记录组合的风格 ID、武器编号和指纹。

`inventory.instances` 按实例 ID 记录装备定义编号与强化级别，`inventory.decorations` 按实例 ID 保存已镶嵌的装饰品，空记录省略。`inventory.equipped` 记录当前实例，`inventory.sets` 按组合槽保存实例 ID 和原版组合指纹。

`guild_card` 保存装备快照、武器类型使用次数和与原版日记条目关联的扩展资料，`species_records` 保存自定义物种与变种狩猎记录，`custom_items` 和 `custom_pouch` 分别保存道具箱和随身袋中扩展道具的 `(slot, item_id, count)` 侧车记录，`quest_flags` 按自定义任务 ID（`>= 10000000`）保存完成、已读与扩展标志位（3 位掩码，避免溢出原版 `sSaveData + 1068` 的 2048 位定长位图）。缺少该字段时从空白记录开始。旧的 `custom_weapons` 启用标记会被忽略。
