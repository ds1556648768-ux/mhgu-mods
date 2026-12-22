# 装备与道具移植流程

[开发文档](../README.md) · [编号约定](../content-ids.md) · [清单示例](../../plugins/mhgu-sdk-runtime/examples/README.md) · [装备排查](../../plugins/mhgu-sdk-runtime/docs/equipment-troubleshooting.md)

先确定需要增加哪种内容。已有武器类型追加一件装备时，直接使用该类型的装备表。新增武器类型还需要在插件注册类型、风格和控制器，衔接[武器移植](weapons.md)。

## 原生类型和独立武器的装备 ID

按[分配表](../../tools/weapon_ids.json)选定全局编号。顶层 `weapon` 决定类型，条目 `id` 决定装备。原生类型的高编号使用该类原生字段，独立武器使用自己的字段。两者都使用 SDK 实例、配方和角色 JSON。建议将原生高编号放在单独的文件中，以便旧运行时仍能加载旧行。模型号和装备号分别分配。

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

[三条名剑路线](../../plugins/frontier-equipment/README.md#三条名剑路线)使用原生武器类型和[全局编号](../content-ids.md)。每条路线的首个编号是商店终点，第二个编号是工房起点。用[名剑回放](../../plugins/frontier-equipment/tests/verify_relics.py)核对关键素材、售价、整条强化路线和读档。三条名剑路线使用 `arc/frontier/relics.arc`。烤肉斩锤（10009）和母装备碎光斩锤（10007）都由磁斩锤包提供，使用 `arc/frontier/magnet_spike.arc`。

### 连续强化上限

磁斩锤和穿龙棍的所有普通路线从入手等级往后逐级检查。到达新等级时若解锁新的派生目标，连续计数归零。已有选项仍可选、换配方、改变斩味或提高面板都不算新分支。连续纯数值强化最多三次，若与每个位阶两次成长的旧规则冲突，优先遵守三次上限。二名例外，保留 Lv.11 换型和 Lv.12～15 四次逐证强化。雷狼龙保留 3／5／8 分流。纯爆破路线经碎龙、临界碎龙后，磁斩锤转烤肉斩锤，穿龙棍转红黑龙。已发布编号沿用[分配表](../../tools/weapon_ids.json)，终强数值见[平衡表](frontier-terminal-balance.md)。

合并时保留稀有素材、G 位狞猛化和固定加凑点门槛，逐一重算子项的开放等级与分段配方。缩短后的普通武器按新上限读取旧高等级实例。核对孔位、旧档满级换型、初次开放、延后换型、两类武器回放和金钱素材扣除。迅龙从 Lv.1 到 Lv.4 恰好强化三次，再转白疾风 Lv.11。

两类武器都要检查全树，涵盖独立生产、单出口、多出口、双来源、二名和组合款。等级从 1 开始计数。先排素材可得位阶，再定基础攻击、斩味、会心、属性与孔位，最后检查每个入口的实际换型结果。

1. 在连续强化上限内，普通怪每个位阶尽量安排两次成长，换怪另计。跨下位、上位、G 位时让面板和斩味有明显提升，位阶内第二次以延长最高斩味为主。普通同阶换怪优先小幅加攻，参考 5～10 点，新增元素、异常和高会心也应计入收益。用同阶原版武器对照终值。试作型保持入门性能，保留旧等级和孔位。
2. 每个母武器同一级最多新增一个分支。较弱旁线先出，高阶目标靠后，主线可以继续同名强化。按实际位阶错开，避免全在首级或满级开放。雷狼龙 Lv.3／5／8 对应海龙、狱狼龙、金雷公。煌黑龙至少完成两次强化，再于 Lv.3／4／5 分别开放黑龙、红黑龙、祖龙。特殊组合采用独立武器名，在说明里交代来源。
3. 换怪用当前位阶常见素材起步，后续逐步加入稀有素材。按 GU 道具表核实部位、位阶和取得条件。缺少下位材料时可做下位前身，保留原上位编号和等级。眠丝以蜘蛛网和眠草入门，影蜘蛛坚壳和锐爪留在上位。G 位有狞猛化阶段的路线要安排对应狞猛化素材。二名从 Lv.11 开始至 Lv.15，五证种使用证 1～5，其余使用证 11～15。双二名逐级收同号两证各一张。
4. 普通同名强化同时收固定材料和可选凑点，凑点类别必须有实际可交付道具，避免固定材料被重复计入。保留至少一个材料栏给凑点，四格固定的特殊终强和上游原有独立武器按既有例外核对。用工房回放验证固定数量、选料、扣料、金钱和确认后等级。
5. 每条已解锁分支从开放等级逐级检查到母武器满级。双来源分别检查。换型后基础攻击、最高斩味颜色及同色长度均不得倒退。需要承接进度时，在 derived_from.steps 按母级指定更高的目标等级和对应材料，严禁仅用早期成本跳过高阶门槛。全程只显示一个目标选项。检查比较面板、实际扣料、存档写入和珠子超孔返还。不得重排既有装备编号或改写旧存档。
6. 复查两个武器清单的对应路线上限、分支门槛、每一档目标和配方。核对源表与打包表一致，检查模型、双手、字库和说明换行。回放首级、门槛前后、延后换型、满级连续换型、二名及旧档重读。安装后单独核对本机表和加载日志。
