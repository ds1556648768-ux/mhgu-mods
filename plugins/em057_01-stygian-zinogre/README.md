# 狱狼龙 · Stygian Zinogre

MH4U 的雷狼龙亚种，使用独立的 GU 大型怪物插件 `em057_01-stygian-zinogre`。原种、金雷公和[极吼雷狼龙](../em057_11-howling-zinogre/README.md)可以继续使用各自的物种和存档。

## 集会所任务

| 星级 | 任务 | 目标 | 随 GU 任务解锁 |
| --- | --- | --- | --- |
| 上位 ★7 | 14000004 狱中的霸主 | 狩猎一头狱狼龙 | 10701 |
| 上位 ★7 | 14000005 高难度：捕虫行动 | 捕获一头狱狼龙 | 10701 |
| G★4 | 14000006 山中的救援 | 狩猎一头狱狼龙 | 11408 |

三条任务都在 GU 禁足地进行，不需要额外地图包。捕获任务中讨伐目标会失败，补给箱内有捕获用品。进入龙光状态后注意增强的连爪和折返的蚀龙虫。狱狼龙侧翻倒地时，靠近背部可以用捕虫网采集。解除龙光时有机会拾取地面掉落物。完成狩猎后可在猎人笔记中查看资料。

GU 按[部位表](docs/research.md#任务与采集)登记破坏报酬。头部第一次硬直只裂角，第二次才给报酬。左右前爪分别显示破损，双爪都破坏后给一份报酬。背部首次硬直即可登记。

## 构建与安装

按[构建说明](../../docs/build.md)准备本地 GU 1.4、MH4U 资源和支持 libopus 的 FFmpeg。[原生动作提取器](../../tools/mh4u-monster-port/README.md#选招与动作派生)还需要 4U 的 `mh4u/main.elf`，也可用 `MH4U_ELF` 指向本地文件。所有 77 条已接入的派生规则都从 4U 提取。构建报告写入插件目录的 `target/assets/em057_01.actions.tsv`。在仓库根目录运行以下命令。

```sh
python3 plugins/mhgu-sdk-runtime/package.py
python3 plugins/em057_01-stygian-zinogre/package.py "$MHGU_ROMFS" --dat "$MH4U_DAT"
```

单独使用时，安装 SDK 和本插件 `dist/em057_01-stygian-zinogre/` 下的完整 `romfs/`。插件文件为 `romfs/nativeNX/plugins/em057_01_stygian_zinogre.nro`。任务、模型、指令、战斗音乐、素材和报酬与 NRO 配套。

合包时给 [package_release.py](../../tools/package_release.py) 增加 `--include-stygian-zinogre`，成品位于 `6-mh4u-monsters/`。与蛇王龙、蛇帝龙合包时同时选择 `--include-dalamadur --include-mh4u-maps`。与极吼合包时同时选择 `--include-howling-zinogre --include-frontier-maps`。同一插件只装一份。

## 验收

使用装有 Unicorn 的 Python 环境。先构建 SDK 与狱狼龙，另有极吼成品时可在第一条命令末尾加 `--family` 检查同族共存和两种加载顺序。

```sh
python3 plugins/em057_01-stygian-zinogre/tests/verify_stygian.py "$MHGU_ROMFS" --dat "$MH4U_DAT"
python3 -m unittest tools/tests/test_mh4u_monster.py tools/tests/test_monster_rewards.py tools/tests/test_package_release.py
```

[离线回放](tests/verify_stygian.py)核对任务图标、身体和断尾材质、原始动作与攻击表、三条任务的原生解码和出生、战斗曲循环点、GU 选招、音效请求、[EMC 固定派生、目标选边、蓄力与连爪分支](docs/research.md#选招与派生)、龙光状态、分段弹道、上位虫弹折返时的指令兼容性、[联机动作包](src/network.rs)、GU 恢复八个部位及断尾阶段、跨过派生帧后在脚本位置缺失或过期时接管连段、等待片段循环、宏 29 选中猎人或随从及目标丢失后的恢复、原生睡眠与气绝时长、部位破坏结算、捕虫和地面掉落。[特效回放](tests/stygian_effects.py)检查双爪前扑、疲劳落地、悬崖、龙光分层、离区、落雷预兆与虫弹。目标交互回放执行 GU 的原生选目标和组 8、9 动作函数，替代目标资格、地形和命中事件等引擎服务，无法验证实际渲染和完整狩猎体验。

实机需检查以下项目。

- 核对任务列表、锁定目标和猎人笔记的狱狼龙图标。上位《狱中的霸主》让蚀龙虫完整飞过折返点，检查前爪高光、鬃毛两面、眼睛和断尾。
- 上位和 G 位各进一次禁足地，确认入场、索敌、转身、冲刺、跳跃落地、龙光蓄积与解除。核对音乐循环、音效和蚀龙虫命中位置。
- 在禁足地平地、斜坡和崖边分别引出[双爪前扑与背砸](docs/research.md#飞扑与冲刺位移)。确认连续前扑不会冲过目标太远，落地时身体不沉入坡面，双爪烟尘紧贴地面，崖外无悬空火光。龙光态从侧面观察鬃毛间的红纹和渐变，检查有无黑片。区分蓄力时的体表红光和逐点出现的落雷预兆。
- 分别以讨伐、捕获结算，核对头部两次破坏、双前爪、背部、断尾剥取和倒地捕虫。连续接任务后检查图鉴、地面掉落、素材和怪物记录。
- 联机双方保持相同 SDK 和插件版本，检查同步连爪、蓄力、虫弹、腾跃高度、落地转身、倒地恢复与主控移交。连爪蓄势时跨到另一侧，核对双方看到的出爪方向和后续动作。再进 GU 原种和金雷公任务确认互不影响。

任务移植保留了三条 4U 任务的目标和强度档，场地与解锁采用 GU 的任务模板。当前插件不含 4U 原地图路线和专属装备。原版依据、动作适配和待验证差异见[开发记录](docs/research.md)。
