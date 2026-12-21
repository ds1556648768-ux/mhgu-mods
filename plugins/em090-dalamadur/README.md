# 蛇王龙与蛇帝龙

[插件索引](../README.md) · [原版调查](docs/research.md) · [验收记录](docs/validation.md) · [千剑山](../mh4u-maps/README.md) · [编号约定](../../docs/content-ids.md)

一个 crate 生成一个 NRO，分别登记 MH4U 蛇王龙和蛇帝龙。每种都有独立的本体和后半身，同一任务只生成选中的一对。两段都按原版固定为 100% 体型，与千剑山岩柱和攀爬面保持对齐。

| 怪物 | MH4U 本体 / 后半身 | GU 本体 / 后半身 | 物种号 | 图标 |
| --- | --- | --- | --- | --- |
| 蛇王龙（Dalamadur） | `em024` / `em083` | `em096_00` / `em097_00` | 96 / 97 | 14024 / 14083 |
| 蛇帝龙（Shah Dalamadur） | `em110` / `em111` | `em096_01` / `em097_01` | 352 / 353 | 14110 / 14111 |

双蛇已从基础号 90、91 移至 96、97，避开 DE 的同号物种。升级时整套替换双蛇插件、怪物资源和任务表，联机各端使用相同版本。插件目录名和 NRO 文件名保持不变。

[狩猎记录](../mhgu-sdk-runtime/docs/monsters.md)按物种号保存。旧编号下的记录保留，无法区分其来源，因此不会自动转入新编号。首次用新编号完成狩猎后，对应图鉴重新解锁。任务号、图标号和素材编号不变。

## 讨伐任务

| 任务 | 等级 | 目标 | 解锁跟随 | 体力档 |
| --- | --- | --- | --- | --- |
| `14000001` 高难度：千剑之凶兆 | 上位 ★7 | 蛇王龙 | `10701` | 43 |
| `14000002` 高难度：千剑山脉的霸主 | 上位 ★7 | 蛇王龙 | `10701` | 49 |
| `14000003` 千剑山之王 | G★4 | 蛇王龙 | `11408` | 80 |
| `14000007` 高难度：永恒的帝王 | G★4 | 蛇帝龙，副目标为破坏背部 | `11408` | 65 |

[四项任务](quest.json)均要求千剑山 `m60` 和对应的两个物种。基础体力由两段各自的 ETD 读取，均为 17,600。两段在战斗中共享体力、怒气与姿态。三次坍塌后，姿态 2 才能完成讨伐。第一次坍塌时战斗音乐切到第二段。两种任务均从盘柱待机开始，未包含 MH4U 的[独立登场演出](docs/research.md#登场演出与战斗开场)。

## 战斗与采集

- 盘柱时可以攀上移动的躯体。俯冲、极光横扫及其连招期间注意落脚点。两段身体各可剥取四次，断尾可剥取一次，头部有两次采矿机会。破坏双爪后只结算一组爪部报酬。
- 蛇王龙发怒时切换肉质。苍蓝烈焰在发怒与盘柱动作中造成热伤害。部分陨石留下限时可采的凶星残骸。
- 蛇帝龙变换姿态或完成俯冲、极光连招后，头、背、胸、左右爪会重新选择赤热部位。发红时肉质软化，破坏后仍可赤热。发怒时会同时有三至五处赤热。
- 赤热的头或爪会留下灼热地面。上层与下层的伤害区分开判定，新区域会取代旧区域。强吐息落地后沿发射方向连续爆炸，击中猎人或撞墙时不会触发地面连爆。摆尾还会引起震地。
- 两者共用部分稀有素材。蛇帝龙另有八种专属素材，见[道具表](materials.json)、[部位报酬](rewards.json)、[本体剥取](gathering.shah.json)和[后半身与断尾剥取](gathering.shah_tail.json)。

## 模块

| 目录 | 职责 |
| --- | --- |
| [common](src/common/mod.rs) | 双实体生命周期、姿态、受伤、破坏、攀爬、音乐、[动作包与快照](src/common/network.rs)。每一对持有独立的战斗状态和资源句柄 |
| [dalamadur](src/dalamadur/mod.rs) | 蛇王龙登记、怒态肉质、目标分类、接触攻击与陨石调度 |
| [shah](src/shah/mod.rs) | 蛇帝龙登记、[赤热与灼热地面](src/shah/overheat.rs)、[攻击帧](src/shah/attacks.rs)、[吐息](src/shah/breath.rs)和[陨石](src/shah/meteors.rs) |
| [assets](assets/src/main.rs) | 按[四个角色](port.toml)分别生成资源。共用骨架和剥取几何，按各自的 ARC 绑定图标、音效、攀爬面、攻击行与特效 |

## 构建与安装

在仓库根目录设置 [MHGU_ROMFS 和 MH4U_DAT](../../docs/build.md)，构建 SDK、场地和怪物。

```sh
python3 plugins/mhgu-sdk-runtime/package.py
python3 plugins/mh4u-maps/package.py "$MHGU_ROMFS" --dat "$MH4U_DAT"
python3 plugins/em090-dalamadur/package.py "$MHGU_ROMFS" --dat "$MH4U_DAT"
python3 tools/package_release.py --include-dalamadur --include-mh4u-maps
```

`--include-dalamadur` 一次加入两种怪物。启用整合包中的 `0-mhgu-sdk`、`6-mh4u-monsters` 和 `7-mh4u-maps`。旧版 SDK 缺少持续接触和命中反馈。多人游戏各端应使用同一版 SDK、怪物和地图。缺少地图时四项任务保持锁定。

## 验证

在任务列表和锁定目标处检查蛇帝龙图标。头部左边不应混入相邻图标，后半身应保留完整尾尖。

```sh
.venv/bin/python plugins/em090-dalamadur/tests/verify_dalamadur.py
.venv/bin/python plugins/em090-dalamadur/tests/verify_dalamadur.py --shah
.venv/bin/python plugins/em090-dalamadur/tests/verify_surfaces.py
```

只复查蛇帝龙专属机制时使用 `--shah --mechanics`。完整离线验证与实机复核范围见[验收记录](docs/validation.md)。
