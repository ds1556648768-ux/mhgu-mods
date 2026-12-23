# 边境装备

[插件索引](../README.md) · [全局编号](../../docs/content-ids.md) · [装备移植](../../docs/porting/equipment.md)

本包为 GU 原生大剑、片手剑和双剑增加 16 款装备。只需 [MHGU SDK 运行时](../mhgu-sdk-runtime/README.md)，可以使用原有狩猎风格。装备清单和模型由 SDK 读取，无需额外的武器插件。

## 三条名剑路线

首次取得表中的关键素材后，到工房「武器生产」选择对应的原生武器类别。材料用完仍能查看配方。也可以在武器商店同类列表末尾直接购买终点，每把 **90,000z**。三把终点的基准价值均为 30,000z，最后一步派生费和无珠基础卖价也都是 30,000z。终点均为稀有度 10、三孔，沿用 GU 的动作和属性规则。

| 类别与清单 | 关键素材 | 工房起点 | 终点 | 攻击 / 会心 | 属性 |
| --- | --- | --- | --- | --- | --- |
| [大剑](weapon/w00.json) | 铁矿石 | 双手剑Ⅰ | 王剑【誓约胜利】 | 340 / 25% | 睡眠 45 |
| [片手剑](weapon/w01.json) | 雷狼龙的重壳 | 加拉廷 | 神剑【加拉廷】 | 330 / 20% | 麻痹 32 |
| [双剑](weapon/w11.json) | 黑蚀龙的重壳 | 戴因斯雷夫 | 邪剑【戴因斯雷夫】 | 320 / 15% | 龙 38、毒 25 |

使用支持高编号武器关键素材的同版 SDK。联机双方应同时更新 SDK、清单和资源包。试用版使用的类内编号 200–209 不会自动转换，避免误认其他模组的装备。

## 构建与验证

按[构建说明](../../docs/build.md#本地输入和构建)准备环境并构建 SDK，然后从仓库根目录执行。

```sh
python3 plugins/frontier-equipment/package.py "$MHFZ_DAT" "$MHGU_ROMFS"
python3 plugins/frontier-equipment/tests/verify_relics.py
```

[打包脚本](package.py)检查编号和派生，再从本地客户端[转换模型](../../tools/mhfz-weapon-port/README.md#边境名剑)。`dist/frontier-equipment/romfs/nativeNX/` 下有 `arc/frontier/relics.arc` 和 `table/equipment/weapon/` 下的三份清单。每条路线按 GU 类型放入 `w00`、`w01` 或 `w11`，清单名为 `frontier_relics.json`。

[离线回放](tests/verify_relics.py)只加载 SDK 和本包清单，核对 16 款武器从铳枪切换后主副手挂点和背负姿势与同类 GU 武器一致，并检查模型登记、关键素材、商店余额边界、生产、25 次强化与派生、终强斩味和存档回读。模型显示效果需在游戏内确认。

[整合包](../../docs/build.md#整合包与归档)用 `--include-frontier-equipment` 选择本包，打包和验证使用相同开关。资源放入 `1-frontier-weapons`，可独立于磁斩锤和穿龙棍选用。
