# 边境装备

[插件索引](../README.md) · [全局编号](../../docs/content-ids.md) · [装备移植](../../docs/porting/equipment.md)

本包为 GU 原生大剑、片手剑和双剑增加 16 款装备，沿用原有狩猎风格。请同时启用 [MHGU SDK 运行时](../mhgu-sdk-runtime/README.md)和本包。随包的 [`frontier_equipment.nro`](src/lib.rs)登记私有资源和模型粒子渲染，武器清单直接调用 GU 内建特效模板。

## 三条名剑路线

首次取得表中的关键素材后，到工房「武器生产」选择对应的原生武器类别。材料用完仍能查看配方。也可以在武器商店同类列表末尾直接购买终点，每把 **90,000z**。三把终点的基准价值均为 30,000z，最后一步派生费和无珠基础卖价也都是 30,000z。终点均为稀有度 10、三孔，沿用 GU 的动作和属性规则。

| 类别与清单 | 关键素材 | 工房起点 | 终点 | 攻击 / 会心 | 属性 |
| --- | --- | --- | --- | --- | --- |
| [大剑](weapon/w00.json) | 铁矿石 | 双手剑Ⅰ | 王剑【誓约胜利】 | 340 / 25% | 睡眠 45 |
| [片手剑](weapon/w01.json) | 雷狼龙的重壳 | 加拉廷 | 神剑【加拉廷】 | 330 / 20% | 麻痹 32 |
| [双剑](weapon/w11.json) | 黑蚀龙的重壳 | 戴因斯雷夫 | 邪剑【戴因斯雷夫】 | 320 / 15% | 龙 38、毒 25 |

使用支持高编号武器关键素材的同版 SDK。联机双方应同时更新 SDK、清单和资源包。试用版使用的类内编号 200–209 不会自动转换，避免误认其他模组的装备。

## 名剑特效

[源行与缩放](package.py)由本插件选定，使用 Vita 近战装备表、G 武器等级表、发射器和材质控制器。清单直接选用 `mhgu:particle`、`mhgu:material_anim`、`mhgu:draw_group`。常驻光和收刀光也在大厅及预览中生效。战斗拔刀光只匹配相应角色和姿态，任务中跨区时停用粒子。

| GU 装备 ID | 边境源行 | 表现 |
| --- | --- | --- |
| 10107–10112 | 3530–3533、6694、7896 | 共用 `wf050`，原表无武器粒子 |
| 10113、10114、10115 | 8220、11670、13485 | 拔刀材质与三段蓄力。圣剑满级切到组 904，增加收刀光 |
| 10106 | 16362 | 王剑在战斗拔刀时使用组 1203 |
| 10117、10118、10116 | 13366、13367、17214 | 加拉廷满级切换主副手模型。原型满级与神剑分别使用组 908 和 1311，均有收刀光 |
| 10120、10121、10119 | 15081、15082、16890 | 戴因斯雷夫满级切换外观。魔剑满级使用组 1117，邪剑使用组 1312 常驻光 |

边境 G 武器等级 1–49 对应本包的 Lv.1–2，等级 50 对应 Lv.3。模型变化按绘制组切换，粒子按 `weapon_levels` 选择。发射器的 Vita 条件 0、3、5 分别对应常驻、战斗拔刀、收刀，条件 11 对应 GU 蓄力位 10–12，条件 12 只匹配位 12。转换出的 9 组 PEL 共 55 层 EFL，组内选择器从零开始。

## 构建与验证

按[构建说明](../../docs/build.md#本地输入和构建)准备环境并构建 SDK，然后从仓库根目录执行。

```sh
python3 plugins/frontier-equipment/package.py "$MHFZ_DAT" "$MHGU_ROMFS"
python3 plugins/frontier-equipment/tests/verify_relics.py
python3 plugins/frontier-equipment/tests/verify_effects.py
```

[打包脚本](package.py)检查编号与派生，调用[通用转换器](../../tools/mhfz-weapon-port/README.md#装备模型与特效)生成模型、材质和粒子。`dist/frontier-equipment/romfs/nativeNX/` 下包含 `plugins/frontier_equipment.nro`、`arc/frontier/relics.arc` 及 `table/equipment/weapon/` 下的三份清单。各清单原样放入 `w00`、`w01` 或 `w11`，文件名为 `frontier_relics.json`。

[装备回放](tests/verify_relics.py)核对 SDK 单独加载、两种插件加载顺序、16 款武器的主副手挂点、关键素材、购买与生产、25 次强化和派生、终强斩味与存档回读。[特效回放](tests/verify_effects.py)核对蓄力、收拔刀、满级模型、常驻光、大厅、预览、跨区和释放。实机还需观察光效亮度、方向和材质循环。

[整合包](../../docs/build.md#整合包与归档)用 `--include-frontier-equipment` 选择本包，打包和验证使用相同开关。资源放入 `1-frontier-weapons`，可独立于磁斩锤和穿龙棍选用。
