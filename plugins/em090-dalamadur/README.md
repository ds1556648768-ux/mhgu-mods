# 蛇王龙（MH4U `em024` + `em083` → GU `em090_00` + `em091_00`）

[插件索引](../README.md) · [原版调查](docs/research.md) · [验收记录](docs/validation.md) · [千剑山地图](../mh4u-maps/README.md) · [编号约定](../../docs/content-ids.md)

将 MH4U 超巨大古龙 **蛇王龙（ダラ・アマデュラ / Dalamadur）** 移植到 MHGU 1.4，沿用 MH4U 的双实体结构。

- **本体 `em090_00`**（物种 ID `90`，图标 `14024`，对应 MH4U `uEm024`）
- **后半身 / 可断尾 `em091_00`**（物种 ID `91`，图标 `14083`，对应 MH4U `uEm083`）
- **专用场地**：千剑山 `m60`（由独立插件 [`mh4u-maps`](../mh4u-maps/README.md) 提供）

[物种配置](port.toml)只声明本体与 `entities.tail` 的来源和目标。[构建入口](assets/src/main.rs)提供相对骨架根、断尾模型归属、剥取位置、图标格及原版回调触发的世界攻击和特效。[本体掉落](gathering.json)和[后半身掉落](gathering.tail.json)分别配置次数和物品。转换器扫描两套 ARC、所有攀爬面和专用曲目。插件使用第 1 套攀爬面，按战斗状态控制挂接与阶段切换。

本体和后半身的源 ETD 都给出 17,600 基础体力，构建时直接读取。三档[讨伐任务](quest.json)各自使用 `hp_rank` 43、49、80。要调整共享体力的基础值时，在 `port.toml` 的 `[combat]` 和 `[entities.tail.combat]` 填写相同的 `base_hp`。

三项任务均按 MH4U 原版将前后身固定为 100% 体型，避免随机缩放拉开接缝，或让盘柱、俯冲和极光的位置偏离千剑山地形。

## 特性与机制

- **双实体联动**：本体与后半身共享同一 HP 池、怒气蓄积与三态姿态机（姿态 `0 / 1 / 2` 六条有向转场 `2:0..5`）；致死许可严格遵循原版 `0x773174`（仅在姿态 `2` 且三处地形均破坏时允许 HP 归零，双方同步播放 749 帧死亡动作 `829` / `929`）。
- **三次场地破坏与双段 BGM**：尾部 `7:60`（第 1238 帧）触发 `k01` 破坏并切换第二阶段专属 BGM（`bgm_em090_00.stqr` 曲目 `1 → 2`）；尾部 `7:61`（第 810 帧）触发 `k02`；本体 `7:62`（第 1082 帧）触发 `k03` 终极坍塌，并与 `mh4u-maps` 的绘制组 `50 / 51 / 52` 实时联动。
- **动态可攀爬身躯**：按逻辑骨拆分 8 份动态 `rCollision`（本体骨 `1..5`，尾部骨 `140..142`），插件把后半身挂在本体的根骨上，独立摆尾时也跟随本体姿势。盘柱时蛇背可站立区域随骨骼移动。俯冲等动作会暂时关闭这些碰撞面。头骨 `5` 攀爬面与头部采矿点在破头一次后解锁。
- **核心招式与环境机制**：
  - 动作特效按原版选择图层，并随千剑山的破坏进度变化。蓄力和持续特效在招式结束或被打断时停止。离开 1 区后，营地看不到战斗区的攻击特效。
  - 俯冲和极光的高度由动作控制，前后身依次使用对应的起手、攻击、下潜和回场动作。倒地后按姿态起身，受击中断后恢复原点。
  - 横扫极光（`LMT 576` 第 248 帧从口部发射一束随头部转动的极光，长 12000 / 半径 800，第 380 帧威力从 120 升至 150，第二方向会转身并抬升）与多段俯冲横扫连招（`7:80..85`）。
  - 9 种模式的陨石雨以本体的 GU 动作种子确定落点表和特殊落点，落点先有声音提示，首颗从目标上方 9000 单位落下，后续陨石从世界高度 Y=10000 落下，触地时出现撞击特效（含模式 3 的 7200 帧冷却、6 张原版 XZ 落点表与 1800 帧限时可采矿凶星残骸，产出 *凶星的碎片* `40687` 与 GU 原生矿石）。
  - 苍蓝烈焰热伤害光环（怒态骨 `4` / `LMT 3,516` 骨 `101`，22 帧/11 帧扣血，遵守耐暑与猫饭防暑免疫）。
  - 完整部位破坏（头、双爪、胸、背、后半身、尾壳、断尾）、动态肉质切换、过热发光组（`24 / 25 / 108`）、19 项 MH4U 专属素材（`40677..40687`、`41369..41376`）、本体 4 次 / 后半身 4 次 / 断尾 1 次剥取、头部 2 次采矿与部位破坏报酬。
- **三项集会所 / 酒馆讨伐任务**：
  - `14000001`（上位 ★7，《高难度：千剑之凶兆》 / *Advanced: Speartip Menace*，随 `10701` 解锁）
  - `14000002`（上位 ★7，《高难度：千剑山脉的霸主》 / *Advanced: Here to Eternity*，随 `10701` 解锁）
  - `14000003`（G★4，《千剑山之王》 / *The Speartip's King*，随 `11408` 解锁）

## 构建与安装

已安装支持蛇王龙地形设置的 SDK 和对应插件时，退出游戏后替换整个 `6-mh4u-monsters/`，重启并重新接任务。体型修正在三份任务 ARC 和对应的独立 EXT 中，只替换 NRO 不会生效。

从更早版本升级时，同时更新 `0-mhgu-sdk/`。旧 SDK 不识别物种地形设置，无法登记这两段身体。保留模组中的两份怪物 ARC，出生时的推挤参数由它们提供，战斗中由插件禁止两段身体互相推挤。

先设置 `MHGU_ROMFS`（GU 1.4 原版 RomFS）和 `MH4U_DAT`（MH4U 3DS 解包 RomFS 根目录），在仓库根目录执行：

```sh
python3 plugins/mhgu-sdk-runtime/package.py
python3 plugins/mh4u-maps/package.py "$MHGU_ROMFS" --dat "$MH4U_DAT"
python3 plugins/em090-dalamadur/package.py "$MHGU_ROMFS" --dat "$MH4U_DAT"
```

[本体和尾部的同步](src/network.rs)支持两者由不同玩家控制。GU 分别登记本体四组、后半身两组破坏报酬。双爪都破坏后才给一次爪部报酬。联机各端需同时更新蛇王龙、千剑山和 SDK 运行时，使用 `GTN1` 采集点代次与 `MNW1` 的动作包校验（兼容 `MRC1`）。单独测试时同时启用 `0-mhgu-sdk`、`plugins/mh4u-maps/dist/mh4u-maps/` 和 `plugins/em090-dalamadur/dist/em090-dalamadur/`。

整合包组装请使用：

```sh
python3 tools/package_release.py --include-dalamadur --include-mh4u-maps
```

这会分别生成独立模组目录 `6-mh4u-monsters/` 与 `7-mh4u-maps/`（未启用 `7-mh4u-maps/` 时，蛇王龙的三项任务因 `required_map: 60` 自动保持锁定）。

## 验证

```sh
cargo test --release --manifest-path tools/mh4u-resource/Cargo.toml
python3 -m unittest tools/tests/test_mh4u_monster.py tools/tests/test_package_release.py
.venv/bin/python3 plugins/mhgu-sdk-runtime/tests/verify_species_variants.py
.venv/bin/python3 plugins/mhgu-sdk-runtime/tests/verify_bgm_and_query.py
.venv/bin/python3 plugins/mh4u-maps/tests/verify_m60.py
.venv/bin/python3 plugins/em090-dalamadur/tests/verify_dalamadur.py
```
