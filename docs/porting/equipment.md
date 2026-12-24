# 装备与道具移植流程

[开发文档](../README.md) · [编号约定](../content-ids.md) · [清单示例](../../plugins/mhgu-sdk-runtime/examples/README.md) · [装备排查](../../plugins/mhgu-sdk-runtime/docs/equipment-troubleshooting.md)

先确定需要增加哪种内容。已有武器类型追加一件装备时，直接使用该类型的装备表。新增武器类型还需要在插件注册类型、风格和控制器，衔接[武器移植](weapons.md)。

## 原生类型和独立武器的装备 ID

按[编号约定](../content-ids.md)在插件源清单中分配全局编号。顶层 `weapon` 决定类型，条目 `id` 决定装备。原生类型的高编号使用该类原生字段，独立武器使用自己的字段。两者都使用 SDK 实例、配方和角色 JSON。建议将原生高编号放在单独的文件中，以便旧运行时仍能加载旧行。模型号和装备号分别分配。

下面的示例只用于本地回放，发布前按系列分配实际编号。

```json
{
  "weapon": 0,
  "equipments": [
    {
      "id": 60000, "model_id": 1, "name": "测试大剑", "details": "编号回放",
      "price": 100, "shop": true, "forge_recipe": {"materials": [[9, 1]]},
      "levels": [{"attack": 100, "sharpness_type": 12, "sharpness_level": 4}]
    }
  ]
}
```

在武器商店的「购买武器」或工房的「武器生产」选中大剑，按 A 打开列表。示例中的「测试大剑」会排在原有大剑之后。商店按 `shop` 判断是否解锁，工房按 `forge_recipe` 登记生产。高编号原生武器的生产和强化使用固定素材。首造可在 `forge_recipe.keys` 对应素材的位置填 `2`，按 GU 取得记录解锁，其他位置填 `0`。派生两端需同类且都使用 SDK 实例，写 `derivations` 或 `derived_from`，可设七个目标。原生高编号派生附目标 Lv.1 配方。独立武器的反向派生可用 `target_level` 和 `steps` 指定起始等级与分段配方。旧行与高编号间的派生会在登记时被拒绝。详见[读写与联机](../design/weapon-equipment-ids.md)。

发布前核对[原生面板](../../plugins/mhgu-sdk-runtime/tests/verify_weapon_views.py)。斩斧、盾斧的瓶和铳枪的炮击在属性页，弓的蓄力箭和瓶、轻重弩弹表、笛谱及猎虫还有独立页面。弓弩按[专用字段](../../plugins/mhgu-sdk-runtime/docs/equipment.md#弓与弩的专用字段)填各级弹表、瓶和蓄力箭，内藏弹空槽用 74。操虫棍用 `insect_type` 指定 GU 初始猎虫，1–31 有效，省略或填 0 时沿用 GU 第 1 把操虫棍的 1 号虫。验证同款两件的[改装与养虫](../../plugins/mhgu-sdk-runtime/tests/verify_weapon_parameters.py)各自独立。

### 模型与装备特效

高编号原生武器使用新增网格时可省略整个 `pwl`，继承 GU 同类模型 1 的机关动作组、显示、背负和子参数。指定 `pwl` 后未填字段按零处理。使用已有 GU 模型时保留原表。斩斧需让骨骼适配所选动作组，核对站立、出刀、斧转剑、剑转斧和收刀。操虫棍的副手由 GU 生成猎虫。用[模型回放](../../plugins/mhgu-sdk-runtime/tests/verify_weapon_projection.py)和[双端回放](../../plugins/mhgu-sdk-runtime/tests/verify_weapon_profiles.py)检查共用路径，再用成品实机核对。

在武器条目的 `effects` 中直接声明[内建模板](../../plugins/mhgu-sdk-runtime/docs/equipment.md#特效与词条)。按 `part_slot` 选择主副手，用 `states` 和 `roles` 表达实际触发条件。等级切换用一基的 `weapon_levels`。常驻和收刀效果也要核对大厅、工房及名片展示。需要读取装备或注册自定义模板时，用[装备管理服务](../../crates/mhgu-sdk/docs/equipment.md#装备管理服务)。

武器专属动作可以通过 `traits` 绑定。参考[碎星大剑清单](../../plugins/tarnished/equipment.json)中的 `tarnished:moveset` 和[动作集解析](../../plugins/tarnished/src/equipment.rs)。动作集由内容插件登记，词条参数指定所用的动作集名称。

[边境装备](../../plugins/frontier-equipment/README.md)演示了按源武器行号和比例调用[通用转换器](../../tools/mhfz-weapon-port/README.md#装备模型与特效)，在清单中选取粒子、材质动画和绘制组。内容插件负责源行、等级对应和场景条件。

## 阶段与产物

| 阶段 | 需要完成 | 通过条件 |
| --- | --- | --- |
| 1. 确认身份 | 源系列与型号、GU 类别、目标 ID、各等级、语言名称和用途 | 编号无冲突。明确哪些素材沿用 GU，哪些需要新登记 |
| 2. 处理资源 | 模型、贴图、图标、主副手、男女装备与声音资源。以实际归档路径核对引用 | 预览和任务内模型都能加载，切装后恢复正确资源 |
| 3. 编写清单 | 装备、等级、斩味或弹种、配方、价格、技能和素材。保留明确的默认与覆盖关系 | 所有引用指向有效 ID。商店、生产、强化和最终装备行指向同一实例 |
| 4. 接入可选效果 | 优先使用已有模板和预设。专用回调由插件按服务就绪顺序注册 | 无匹配对象时不触发，装备生效一次，卸下与换区后正确清理 |
| 5. 成品验收 | 检查清单扫描、详情、实际结算、持久化及联机资料 | 通过正常流程取得道具或装备，保存、重启和切换角色后可正确还原 |

## 按内容选择入口

所有目录相对模组的 `romfs/nativeNX/`。下面的示例展示 SDK 接受的字段。为边境内容分配 ID 时按项目号段重新选择。

| 内容 | 目录与起点 | 重点检查 |
| --- | --- | --- |
| 物品与素材 | `table/item/` · [物品清单](../../plugins/mhgu-sdk-runtime/examples/item/example_materials.json) | 各语言名称、图标、堆叠、箱内数量及报酬引用。怪物包从 `materials.json` 写入 |
| 原生武器 | `table/equipment/weapon/` · [大剑](../../plugins/mhgu-sdk-runtime/examples/equipment/weapon/native_greatsword.json) · [轻弩](../../plugins/mhgu-sdk-runtime/examples/equipment/weapon/native_light_bowgun.json) | 近战逐档斩味，远程弹种和装填，等级切换与防具兼容 |
| 扩展武器 | [穿龙棍清单](../../plugins/tonfa/equipment.json) · [注册](../../plugins/tonfa/src/lib.rs) · [打包](../../plugins/tonfa/package.py) | 类型和风格都已登记。档案、实际装备、动作派发与武器节点一致 |
| 防具与护石 | `table/equipment/armor/` · [防具](../../plugins/mhgu-sdk-runtime/examples/equipment/armor/example_series.json) · [护石](../../plugins/mhgu-sdk-runtime/examples/equipment/amulet/example_amulets.json) | 系列与部位、性别、技能、装饰孔、预览与幻化。护石写入 `table/equipment/amulet/` |
| 附加表现与词条 | [装备声明](../../plugins/mhgu-sdk-runtime/examples/equipment/weapon/native_longsword_effects.json) · [插件回调](../../plugins/mhgu-sdk-runtime/examples/plugins/custom_effect_and_trait.rs) | 区分纯表现、战斗数值与状态条件，确认触发顺序和回收时机 |

[SDK 装备接口](../../crates/mhgu-sdk/docs/equipment.md)定义 Rust 侧契约，[运行时](../../plugins/mhgu-sdk-runtime/docs/equipment.md)负责扫描、交易与存档。新增内容先生成一个能正确展示的等级，再加入强化链。把源型号、模型 ID、装备 ID 和持有实例分列记录。

## 验收与交付

先构建运行时和实际内容插件，使用存档副本验证会写入物品或装备的流程。在仓库根目录运行相应的共用检查。

```sh
python3 plugins/mhgu-sdk-runtime/tests/verify_item_registry.py
python3 plugins/mhgu-sdk-runtime/tests/verify_equipment_registry.py
python3 plugins/mhgu-sdk-runtime/tests/verify_weapon_ids.py
python3 plugins/mhgu-sdk-runtime/tests/verify_equipment_manager.py
python3 plugins/mhgu-sdk-runtime/tests/verify_weapon_views.py
python3 -m unittest tools.tests.test_weapon_ids tools.tests.test_package_release
python3 plugins/mhgu-sdk-runtime/tests/verify_equipment_effects.py
python3 plugins/mhgu-sdk-runtime/tests/verify_equipment_traits.py
```

- **登记边界**。覆盖无清单、正常清单、重复 ID、原生 ID 冲突、缺资源与缺依赖。原有商品和物品不被覆盖。
- **交易**。检查取消、资金或素材不足、库存满、成功购买、制造、强化和出售。逐次对比金钱、素材、等级与实例数量。失败不应提前扣款。
- **换装与战斗**。比较详情页、候选栏、任务实际数值和效果。检查近战与枪手互换、主副手、装饰品、装备组合、原生狩技和不同角色预览。
- **保存与多人**。保存退出、重启读档、切换角色、返回集会所，检查实例与模型分别恢复。联机核对队员显示、名片、装备资料和归属。
- **交付**。按[合包流程](../build.md#整合包与归档)核对模型、图标、清单及其依赖。交易与角色相关的脚本见[分项验收](../validation.md)。

## 边境武器的派生设计和验收

[三条名剑路线](../../plugins/frontier-equipment/README.md#三条名剑路线)使用原生武器类型和[全局编号](../content-ids.md)。每条路线的首个编号是商店终点，第二个编号是工房起点。用[名剑回放](../../plugins/frontier-equipment/tests/verify_relics.py)核对关键素材、售价、整条强化路线和读档。三条名剑路线使用 `arc/frontier/relics.arc`。

[磁斩锤](../../plugins/magnet-spike/README.md#获取与强化)和[穿龙棍](../../plugins/tonfa/README.md#获取与强化)各提供两把独立武器，只做同名强化。核对试作型的购买、生产和七次强化，幻影神威与死兆･加利分别独立生产并强化到 Lv.3、Lv.4。[编号检查](../../tools/tests/test_weapon_ids.py)核对清单、等级数、派生字段和停用编号。
