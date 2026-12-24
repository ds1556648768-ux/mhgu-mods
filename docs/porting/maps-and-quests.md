# 地图与任务移植流程

[开发文档](../README.md) · [内容编号](../content-ids.md) · [怪物流程](monsters.md) · [古迹实例](../../plugins/frontier-maps/docs/ancient-ruins.md)

复用 GU 原版场地时，记录地图、区域和出生点后直接进入[任务清单](#任务清单)。新增地图先让场地独立加载，再接入任务。这样可以分别定位资源、地图登记和任务分类的问题。

## 场地转换与登记

| 阶段 | 操作和交付物 | 通过条件 |
| --- | --- | --- |
| 1. 场地调查 | 核对原版地图表、区域 PAC、昼夜差异、营地、门、场景对象、声音与小地图来源。列出区域号和坐标变换 | 营地、战斗区和每个入口有明确对应关系，出生点可在目标坐标中复核 |
| 2. 几何与场景 | 在[边境场地工具](../../tools/mhfz-stage-port/README.md)或 [MH4U 场地工具](../../tools/mh4u-stage-port/README.md)解析模型、材质和场景表，应用一致的缩放、轴向和平移。区分静态、可破坏和带动画对象 | 几何、场地碰撞、小地图和实际出生点重叠。透明层、远景与区域专属动画可分别检查 |
| 3. 碰撞与交互 | 转换地面、墙面、相机和动态碰撞，绑定出入口、床、补给箱、交纳点及返回路径 | 能在两端换区，从营地出发再返回。破坏前后模型和碰撞同时变化 |
| 4. GU 登记 | 在[边境地图插件](../../plugins/frontier-maps/src/lib.rs)或 [MH4U 地图插件](../../plugins/mh4u-maps/src/lib.rs)登记基础 `MapId`、区域数和名称，并在对应 `package.py` 汇入同一地图模组 | 原生地图无变化，自定义区域和全局资源可找到，地图缺失时对应任务保持锁定 |

边境场地转换器当前按古迹的 `st460` 和 `st461` 取源文件与平移量（`--map-id` 只改变输出编号）；MH4U 场地转换器负责将 `m08` 转为千剑山 `m60`（见[千剑山转换记录](../../plugins/mh4u-maps/docs/speartip-crag.md)）。移植另一张地图需要接入它自己的源区域、坐标、场景与交互数据。参考[古迹转换记录](../../plugins/frontier-maps/docs/ancient-ruins.md)核对特例。

```sh
python3 plugins/mhgu-sdk-runtime/package.py
python3 plugins/frontier-maps/package.py "$MHGU_ROMFS" --dat "$MHFZ_DAT"
python3 plugins/mhgu-sdk-runtime/tests/verify_stage.py
```

在地图成品的 `romfs/nativeNX` 下检查 `arc/stage/`、`loc/arc/stage/map_com/`、`sound/bgm/map/` 和 `plugins/frontier_maps.nro`。当前回放覆盖已登记的地图，新增地图应补自己的区域断言。

## 任务清单

有两种输入。仅扩展 GU 任务时参考[运行时示例](../../plugins/mhgu-sdk-runtime/examples/quest/example_hub_quests.json)和[清单解析](../../plugins/mhgu-sdk-runtime/src/quest/manifest.rs)。怪物讨伐任务通过插件目录中的 `quest.json` 生成资源和登记清单：边境插件调用 [frontier_monster.py](../../tools/frontier_monster.py)，MH4U 插件调用 [mh4u_monster.py](../../tools/mh4u_monster.py)（专属字段见 [MH4U 转换器说明](../../tools/mh4u-monster-port/README.md#内容扩展与验收)），支持范围见下表。

| 项目 | 通用服务 | 当前怪物打包器 |
| --- | --- | --- |
| 身份与分类 | `quest_id`、`category`、`star`、`prowler` 和三字节 `group` 明确指定柜台位置 | 项目号段、模板和分组见[现有任务](../../plugins/em057_11-howling-zinogre/quest.json)。避免误继承关键任务分组 |
| 解锁 | `unlock.kind` 可为 `always`、`mirror` 或 `locked` | 使用 `mirror`，源任务必须存在于 `DIFFICULTY`。当前模板为 10334、10701、11408 |
| 依赖 | `required_species` 可指定一个或多个物种。`required_map` 使用自定义地图的基础号 | 检查打包物种、图标和地图与实际遭遇一致。GU 原生场地（如禁足地 16、熔岩岛 19）不填自定义地图依赖 |
| 图标和文本 | `icons` 按任务图标槽绑定，目标语言文本另写入任务资源 | 当前使用单个源物种的图标。向打包器传入语言标题和主目标，核对各语言 GMD |
| 奖励 | 任务清单负责登记，奖励由任务资源提供 | 顶层 `main_rewards` 供各任务共用。单任务同名字段完整覆盖，空数组表示无主报酬。见[奖励格式](../../tools/mhfz-monster-port/docs/rewards.md#任务与主报酬) |

### 生成与检查

1. 对照 [frontier_quest.py](../../tools/frontier_quest.py) 确认模板、主目标、强度档、实际地图与出生点。新增模板时一并核对模板依赖和强度换算。
2. 运行内容插件的 `package.py`。确认 `loc/arc/quest/` 的任务 ARC、`loc/quest/questData/` 的 EXT、`loc/quest/questLink/` 的 QDL、各语言 GMD 与 `table/quest/` 的登记项对应同一任务。新素材先查 `table/item/` 的最终编号。
3. 从成品读取主怪的物种、体力和全体防御倍率，验证第一栏 REM 首行和权重。剥取次数、位置、掉落与主报酬分开核对。
   一个 MH4U 插件包含多组实体时，在[打包入口](../../plugins/em090-dalamadur/package.py)用 `parties` 按出场顺序列出每组角色。每项任务的 `required_species` 只列对应组。带部位副目标的任务还要核对实际拥有部位的物种号、GU 部位槽、分阶段结算和七语言目标文字。双蛇的副目标使用本体部位槽，QDL 的副报酬指向 A 表。按源表判断首项是否保底，逐项验证 A/B 的权重总和。补给另查 40 个格子、追加标签与 EXT 触发字段。可参考[双蛇任务验收](../../plugins/em090-dalamadur/tests/verify_quests.py)。

   有登场演出时由内容插件按任务登记 [QuestManager::register_intro](../../crates/mhgu-sdk/src/quest/mod.rs) 并检查结果。分别验证首入、重复进区、联机回营、退出清理和资源加载失败，确认原生任务的观看标志与战斗玩家不受影响。

   需要和地形对齐的怪物还要检查每个实体的体型。默认沿用模板的随机体型表。需要统一固定体型时，可像[蛇王龙与蛇帝龙](../../plugins/em090-dalamadur/package.py)一样向打包器传入 `fixed_size_percent=100`，由 [`build_arena_quests`](../../tools/frontier_quest.py) 在复制附属槽前写入百分比并清除浮动表。对照任务 ARC 内和独立的 EXT，确认所有相关槽都生效。
4. 新增打包开关时，同步[合包器](../../tools/package_release.py)和[成品验证器](../../tools/tests/verify_packed_release.py)。怪物与地图各自选择、分目录发布。`required_map` 仅控制运行时的任务可用性。用[合包回归](../../tools/tests/test_package_release.py)检查单选、全选和均不选的结果。

## 验收

```sh
python3 tools/tests/test_package_release.py
python3 tools/tests/test_monster_rewards.py
python3 plugins/mhgu-sdk-runtime/tests/verify_quest_registry.py
python3 plugins/mhgu-sdk-runtime/tests/verify_item_registry.py
```

| 场景 | 通过条件 |
| --- | --- |
| 只启用 SDK | 原版任务分类、解锁和图标不变，受保护的任务 ID 无法覆盖 |
| 缺物种、缺地图、模板未开放 | 目标任务不会错误开放。恢复依赖并满足模板条件后仅出现一次 |
| 柜台与加载 | 星级、组、语言、图标和主目标一致。区域文件、出生点、BGM 与小地图匹配 |
| 场内实测 | 到达门两侧、边缘、墙面与可破坏物，复核穿透、卡位、相机遮挡和昼夜表现。营地交互可完成 |
| 结算与重入 | 验证讨伐、放弃、失败、返程再接和多人入场，物品和任务记录无重复或串档 |

参考[极吼任务验收](../../plugins/em057_11-howling-zinogre/docs/validation.md)跑一条真实遭遇。新增任务换用自己的成品 ID、区域和奖励预期。按[安装流程](../build.md#安装和确认)检查最终文件。
