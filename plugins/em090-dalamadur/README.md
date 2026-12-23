# 蛇王龙与蛇帝龙

[插件索引](../README.md) · [原版调查](docs/research.md) · [MH4U 原版与修复前后对照](docs/mh4u-comparison.md) · [验收记录](docs/validation.md) · [千剑山](../mh4u-maps/README.md) · [编号约定](../../docs/content-ids.md)

一个 crate 生成一个 NRO，分别登记 MH4U 蛇王龙和蛇帝龙。每种都有独立的本体和后半身，同一任务只生成选中的一对。两段都按原版固定为 100% 体型，与千剑山岩柱和攀爬面保持对齐。

| 怪物 | MH4U 本体 / 后半身 | GU 本体 / 后半身 | 物种号 | 图标 |
| --- | --- | --- | --- | --- |
| 蛇王龙（Dalamadur） | `em024` / `em083` | `em096_00` / `em097_00` | 96 / 97 | 14024 / 14083 |
| 蛇帝龙（Shah Dalamadur） | `em110` / `em111` | `em096_01` / `em097_01` | 352 / 353 | 14110 / 14111 |

双蛇已从基础号 90、91 移至 96、97。升级时整套替换双蛇插件、怪物资源和任务表，联机各端使用相同版本。插件目录名和 NRO 文件名保持不变。

[狩猎记录](../mhgu-sdk-runtime/docs/monsters.md)按物种号保存。旧编号下的记录保留，无法区分其来源，因此不会自动转入新编号。首次用新编号完成狩猎后，对应图鉴重新解锁。任务号、图标号和素材编号不变。

## 讨伐任务

[三场常规任务](quest.json)都需要千剑山 `m60` 和对应的两段怪物。上位 ★7 跟随 GU `10701` 开放，G★4 跟随 `11408` 开放。每场限时 50 分钟。难度三列依次是体力、攻击、防御等参数的档位。前后身固定 100% 体型，共享体力与怒气。

| GU 任务 | MH4U 来源 | 等级 | 档位 | 副目标 | 费用 / 主报酬 / 副报酬（z） |
| --- | --- | --- | --- | --- | --- |
| `14000001` 高难度：千剑之凶兆 | `10709` | 上位 | 37 / 72 / 76 | 破头 | 2200 / 21000 / 2100 |
| `14000002` 高难度：千剑山脉的霸主 | `10721` | 上位 | 43 / 102 / 77 | 无 | 2600 / 25200 / 0 |
| `14000007` 高难度：永恒的帝王 | `11030` | G | 65 / 109 / 79 | 破背 | 3600 / 35400 / 4200 |

[任务读取器](quests.py)直接从 MH4U 的 `loc/data/quest01.arc` 读取这三场，不包含活动任务。来源和道具映射见[常规任务范围](docs/mh4u-comparison.md#常规任务范围)。

## 登场与战斗

- 单人猎人每场首次进入 1 区时播放对应的 `d0801` 或 `d0802`，可按 B 跳过。单人猎猫沿用 GU 的跳过处理。联机走集体出发演出，结束回营，单人按键不会提前结束全队演出。战斗从盘柱待机开始，首次坍塌后切换第二段音乐。
- 吐息穿过猎人后仍会飞行。强吐息落地后连续爆炸，遇到缺口停止，撞墙不产生地面连爆。摆尾会震地。极光随头部转动并向下扫射。转场陨石会换落点中心，可采残骸会随平台坍塌消失。
- 盘柱时能沿移动的身体攀爬。首次破头后开放头顶落脚面，活体头部可剥取两次，另计剥取加成。尸体前后两处各可剥取四次，断尾一次。破坏两爪只结算一组爪部报酬。
- 同一次攻击扫过前后身只结算一次，染色球同时标记两段。后半身的骑乘累积交给本体判断倒地。姿态 2 时后半身可承受致命一击，本体还要求第三次坍塌。入招保血另计。
- 蛇王龙发怒时切换肉质。蛇帝龙在转场及俯冲、极光连招回场时重选赤热部位，破坏后仍可赤热。赤热头爪可留下灼热地面，新区域取代旧区域，按上下层和腾空状态判定。两种都有苍蓝热焰，耐暑和猫饭防暑可免疫。

## 模块

| 入口 | 用途 |
| --- | --- |
| [双实体](src/common/mod.rs) | [受击与硬直](src/common/reaction.rs)、[联机](src/common/network.rs)、[攀爬](src/common/walk.rs)、[剥取](src/common/mining.rs)及每对实体独立的状态 |
| [攻击帧](src/common/attacks.rs) | 两种共用主副通道、[吐息](src/common/breath.rs)、[陨石](src/common/meteors.rs)和[极光](src/common/hyperbeam.rs) |
| [蛇王龙](src/dalamadur/mod.rs)、[蛇帝龙](src/shah/mod.rs) | 分别登记资源、[怒态肉质](src/dalamadur/behavior.rs)、[赤热与灼热地面](src/shah/overheat.rs) |
| [战斗资源](assets/src/main.rs)、[演出](assets/src/intro.rs) | 读取[四个角色](port.toml)与本地 4U 演出包，自动转换追踪骨和材质动画，生成 GU 战斗资源、镜头、演员、分人数音轨、动作音效与粒子 |
| [任务读取](quests.py) | 转换补给和报酬，参见[道具](materials.json)、[部位报酬](rewards.json)、[蛇帝龙本体](gathering.shah.json)与[后半身和断尾](gathering.shah_tail.json) |

## 构建与安装

在仓库根目录设置 [MHGU_ROMFS 和 MH4U_DAT](../../docs/build.md)，构建 SDK、场地和怪物。

```sh
python3 plugins/mhgu-sdk-runtime/package.py
python3 plugins/mh4u-maps/package.py "$MHGU_ROMFS" --dat "$MH4U_DAT"
python3 plugins/em090-dalamadur/package.py "$MHGU_ROMFS" --dat "$MH4U_DAT"
python3 tools/package_release.py --include-dalamadur --include-mh4u-maps
```

`--include-dalamadur` 一次加入两种怪物。启用整合包中的 `0-mhgu-sdk`、`6-mh4u-monsters` 和 `7-mh4u-maps`。实体的 `combat`、`behavior_ext` 随 `monster::register` 一起登记。登场演出通过 `QuestManager::register_intro` 登记，蛇身承载通过[猎人交互服务](../../crates/mhgu-sdk/docs/scene.md#猎人交互)的 `register_ground` 登记。请同步更新 SDK 与蛇王龙插件。多人游戏各端应使用同一版 SDK、怪物和地图。缺少地图时三场任务保持锁定。

## 验证

在任务列表和锁定目标处检查蛇帝龙图标。头部左边不应混入相邻图标，后半身应保留完整尾尖。

```sh
.venv/bin/python plugins/em090-dalamadur/tests/verify_dalamadur.py
.venv/bin/python plugins/em090-dalamadur/tests/verify_dalamadur.py --shah
.venv/bin/python plugins/em090-dalamadur/tests/verify_surfaces.py
```

`--responses`、`--carves`、`--rain` 和 `--intro` 分别检查受击、客机剥取、逐颗陨石和登场演出。两种都要运行，蛇帝龙加 `--shah`。回放需要本地 `research/mh4u/main.elf`、`research/mhgu/main.elf` 和已构建的成品。其他命令、演出转换限制和实机清单见[验收记录](docs/validation.md)。
