# 运行时 · 物种、任务与地图

[返回运行时首页](../README.md)

## 地图与任务清单

[地图服务](../src/stage.rs)（`STG2` / `STU1`）在首次登记自定义地图（28–99）时安装对应入口，并在登记舞台帧回调（`StageUpdateV1`）时按需挂接 `sStage` 更新入口，仅在当前地图匹配时调用对应回调。按 `(map_id, area_id, is_night)` 合成原生路径，夜晚缺少专用资源时回退到白天。[地图回放](../tests/verify_stage.py)验证登记及原版回退。

GU `0x4FE4C0` 读取光照后查询每区五个可选场景。昼夜起点为 `44455 / 46275`，加上 `65 × 载体编号 + 5 × 区域编号 + 槽号`。只查登记地图自己的 SDL，夜晚缺失时回退白天，缺少对应槽或区域越界时返回空。未登记地图仍走原版表。

| 地图入口 | 检查项 |
| --- | --- |
| `0x3A30F4`、`0x3BD2A8`、`0x3AD988` | 任务地图编号与出生区 |
| `0x15339C`、`0x152960` | ARC 路径和共享资源。覆盖碰撞、模型、光照、可选区域场景 `-a00..-a04`、区域信息、小地图、采集、环境特效与区域关联表 `53872`（`relation\m{m:02}\m{m:02}a{a:02}`） |
| `0x61225C`、`0x613170`、`0x6135FC`、`0x614778` | 任务板的地图名与底图。行绘制入口由 `quest/board.rs` 共享 |

[任务服务](../src/quest/mod.rs)（`QST4`）扫描 `app:/nativeNX/table/quest/**/*.json`。清单与 C ABI 均拒绝登记低于 10000000 的任务 ID，解锁查询对这些 ID 保持原生行为。

任务条目用 `category`（`village`、`hub`、`arena`、`training`、`special_permit`）、`star`、`prowler` 与 `group` 决定分类。`unlock` 支持 `always`、`mirror`、`locked`。`required_species` 可写单个 ID 或数组，指定的物种须全部登记。见[任务示例](../examples/README.md)、[任务回放](../tests/verify_quest_registry.py)和[任务上限回放](../tests/verify_quest_limits.py)。

有效自定义任务（`>= 10000000`）登记后，运行时按需解除 GU 1.4 的四类任务容量上限与存档位图上限；无有效登记时不安装这些入口，未越界或原版任务保持 GU 原生路径：

- **集会所预加载**（原生 864 条）：`0x3B7CF8` 与 `0x3B7DE8` 按当前 `rQuestGroup` 总数动态扩展 `*(sQuestSelector + 36)` 槽位，并在 `0x3B62D8`、`0x3B651C` 同步/异步卸载时完整释放超出 864 的资源。
- **常规星级与训练/斗技/日常桶**（原生每桶 99 条）：`0x3BB318` 在原生槽满后无缝转入扩展容器并同步更新 `0x3BC96C`/`0x3BC9F8`，`0x3BA8FC`、`0x3BC234`、`0x3BC458` 负责对应清理；翻页沿用 GU 原生 `0x54B834`/`0x54B994`（上限受 UI `u16` 计数约束）。
- **紧急任务**（原生每档 16 条且超 8 条截断为 16 位 ID、无翻页）：`0x783B48`、`0x784B6C`、`0x54B994` 使用完整 32 位任务 ID 列表并提供多页显示与菜单项补全。
- **特殊许可（二名）**（原生每只 16 条）：`0x3BC9E0`、`0x783074`、`0x783FB0`、`0x54D7B8`、`0x54CB3C`、`0x618324`、`0x54DB40`、`0x54C130`、`0x784E94`、`0x54CF10` 解除 16 条上限并独立评估自定义二名解锁与门票消耗；`0x3B98CC`、`0x3B85D8`、`0x3F1950` 避免自定义二名或斗技任务在结算与勋章统计中按编号取模/查表越界。
- **自定义任务存档位图**（原生 `sSaveData + 1068` 为 2048 位定长位图）：`0x523DA4`、`0x523F30`、`0x523D00`、`0x523E44`、`0x526C84`、`0x526B98` 与 `0x526A38` 将自定义任务的完成、已读和扩展标志路由到当前角色的 `quest_flags` 存档字段，同时防止原版任务配对写入或超界行越界写穿存档。

| 有效任务登记后启用的功能 | GU 入口 |
| --- | --- |
| 追加 `rQuestGroup` 和查询解锁 | `0x39BB30`、`0x3D7E90` |
| 本地 RomFS、8 位以上 GMD 编号重试与 DLC 缓存 | `0x3BA3C8`、`0x3BA88C`、`0x2321E8` |
| 柜台分类、承接、参团和公告板同步 | `0x3BB318`、`0x3BE7E4`、`0x3BF558`、`0x3C3800`、`0x3C47A0` |
| 预加载、柜台桶、紧急任务与二名扩容及结算防护 | `0x3B7CF8`、`0x3B7DE8`、`0x3B62D8`、`0x3B651C`、`0x3BA8FC`、`0x3BC234`、`0x3BC458`、`0x3BC96C`、`0x3BC9F8`、`0x3BC9E0`、`0x783B48`、`0x784B6C`、`0x54B994`、`0x783074`、`0x783FB0`、`0x54D7B8`、`0x54CB3C`、`0x618324`、`0x54DB40`、`0x3B98CC`、`0x3B85D8`、`0x3F1950`、`0x54C130`、`0x784E94`、`0x54CF10` |
| 自定义任务存档位图侧车与越界保护 | `0x526A38`、`0x523DA4`、`0x523F30`、`0x523D00`、`0x523E44`、`0x526C84`、`0x526B98` |
| 斗技、训练预设隔离 | `0x3C07A4`、`0x3C09EC`、`0x3C131C`、`0x3C1568`、`0x3C2038` |

任务清单的可选字段 `required_map` 接收一个自定义基础地图 ID（`28..=99`）。夜晚任务填写同一个基础 ID，`+100` 只写入任务数据。登记该地图后，任务才可按原有规则开放、接取、发布或参团。使用 GU 原生地图的任务省略该字段。

## 任务报酬

自定义怪物通过 [MRW1](../../../crates/mhgu-sdk/docs/monsters.md#自定义怪物报酬) 或约定目录清单 `app:/nativeNX/table/monster_reward/**/*.json` 登记物种级捕获与部位破坏报酬（见[物种报酬模块](../src/monster_rewards/mod.rs)、[JSON 示例](../examples/monster_reward/example_species_rewards.json)与[离线回放](../tests/verify_monster_rewards.py)）。任务主报酬（`.rem`）仍由任务资源包提供。

- **清单格式与校验**：顶层支持数组 `[...]` 或对象 `{"rewards": [...]}`，禁止未知字段。每行声明 `species`（打包 `u16` 或 `{"base", "sub"}`）、原始奖励档位 `rank`（`0..=4`）与 1–18 组 `groups`；`condition` 支持语义名（`"capture"`、`"part_break_1"`–`"part_break_5"`）或 18 个有效 GU 条件码（含二名偏移 `11..=12` 至 `61..=62`）；每组 `entries`（`{"item", "quantity", "weight"}`）权重之和须为 100，总字数（含每组终止符）不超过 106。
- **启动顺序、延迟激活与冲突规则**：运行时在启动阶段先完成 `ITM1` 回调与 `table/item/` 扫描，再执行 `monster::when_ready`（`MBS1`），使插件在物种就绪回调内直接通过 `MRW1` 注册依赖 RomFS 素材的报酬不受加载顺序影响。`table/monster_reward/` 扫描后若目标物种（`MGR1`）或自定义物品（`ITM1`）尚未登记，对应行会暂存并在依赖补齐后自动激活；无有效激活行时不安装 `0x3A3874` 钩子。原版物种始终受保护，先成功激活的 `(species, rank)` 保留且不覆盖（重复注册返回 `Error::Occupied`，底层 `MRW1` 返回 `1`）。
- **破坏触发**由 `ResourceSlot::Parts` 中的 [DTP 条件](../../../tools/monster-port/README.md#部位破坏)决定。GU `99F98` 在受击结算和接收动作时检查阈值，`CCDE4` 处理联机报酬通知。两路按 `status + 23742` 去重，`3A6F54` 只把槽 1–5 的破坏报酬放入任务队列。DTP 无法表达的条件由主控调用 `MonsterContext::report_part_break_reward(slot)` 登记。

## 怪物服务与兼容

`monster::when_ready` 与旧就绪入口共用 `MBS1`。运行时发布物种、行为、战斗、世界攻击、联机和报酬六组服务。旧 NRO 仍可按原标签找到相同函数表。各服务只安装一套挂钩，方向、异常和采集等按需启用的服务仍在首次有效登记或请求时生效。详见[迁移指南](../../../crates/mhgu-sdk/docs/migration.md#怪物服务迁移)与[服务回放](../tests/verify_monster_services.py)。

## 独立物种与变种

运行时通过 `mhgu::MonsterRegistryV1`（`MGR1`）接收独立大型怪物物种及自定义变种声明（`base_id` `1..=255`、`sub_id` `0..=15`，严禁覆盖原版 137 个基础种与原生变种或占用小型怪位 `0x1000`）。`MonsterBase::Native(template)` 复用指定原生物种的构造器与虚表并转发其 CRO 模块状态，`MonsterBase::CommonLarge` 使用公共 `uFestaEnemy` 的原生分配器、构造器和销毁流程；GU 1.4 的大型怪物表引用 61 种原生类型。

`MonsterBase::CommonLargeNoTerrain` 使用 `SPC7` 的 `base_kind = 2`，登记结构大小不变。旧运行时会拒绝这个编号，使用它的插件需要配套更新 SDK。运行时只在该物种复制出的虚表上替换 `+680` 原空函数 `6C028`。`ADB3C` 先由 `A5198` 清掉上一帧标志，再经这个虚方法设置 `status+2328/23765/1468`，随后 `A6298` 跳过墙壁、地面探测与高度校正，`A8138` 以动作坐标生成模型矩阵。独立物种默认值、原生模板和未登记怪物保留 GU 校正。猎人碰撞与怪物互推独立处理。见[物种隔离回放](../tests/verify_species_variants.py)。

`ResourceSource::Native { base, overrides }` 从原版 51 槽资源行继承未覆盖的槽位，仅把 `overrides` 槽路由至自定义资源缓存查找；当无资源覆盖且名称、HR 点数均继承时直接复用原版行，不消耗 `137–254` 的自定义行槽位。`55BC4C`/`55BAC0` 按当前语言字节（`sScene + 165`）返回九语言本地化名称或回落到原版模板行；`ACB1C` 缺省参数表按原生模板行或行 0 安全回退。离线回放见[物种与变种注册回放](../tests/verify_species_variants.py)。

GU 的物种图标查询 `560CA4` 和任务 EXT 图标查询 `3A3178` 都通向 `56EF50`。首次登记独立 TEX 后，运行时在这两条路径绑定整张贴图，柜台详情的 `613318` 按原始任务字节区分已登记图标与原版狞猛化标记。换回原版行时，`546F84` 恢复该控件的图集和裁切区域。[任务图标回放](../../em057_11-howling-zinogre/tests/verify_quest_icon.py)

`4EBFC` 按打包物种 ID 选择已登记的类型描述符（DTI 类名为 `uEmXXX_YY`，与原生 `0x15339C` 合成的 `enemy\emXXX_YY` 路径一致），GU 随后调用构造函数并挂入场景。普通物种使用原始 DTI。声明了 `on_create` 时，`6FB14` 写完出场参数后执行回调。新增物种或变种的行为文件位于 `nativeNX/enemy/emNNN_YY/main.em` 或 `main.emc`。

物种服务 `MGR1` 支持按物种/变种配置或继承 `alerts_hunters`、`icon`、`name` 与 `hunter_rank_points`。`6B3FC` 按声明返回猎人警戒位或继承原版模板查表，未注册物种沿用原生路径。猎人侧的 `66F5C` 和背向威胁查询 `671AC` 按 GU 规则读取怪物的接战阶段、猎人识别位及所在区域。使用该接口的内容插件需要配套构建的运行时。

狩猎时在 GU 原生任务记录写入处（`3A75FC`）把新增物种的大小、讨伐和捕获数写入独立行，再返回原版目标判定和通知流程。结算时按物种 ID 合并到当前角色的 `species_records` 存档字段。已有存档缺少该字段时按空表读取。任务柜台的解锁查询（`3D7E90`）由[任务解锁服务](../src/quest/mod.rs)统一托管，按内容插件登记的 `UnlockCallback` 决定沿用原版、映射到模板任务或强制锁定，无注册或返回 `Native` 时保持 GU 原生行为。SDK 单独加载、内容先后加载、原生任务读取、独立实例及角色存档的回放见[极吼测试说明](../../em057_11-howling-zinogre/README.md)。

`MGR1` 的图鉴接口在首次登记有效条目时接入 GU 的怪物列表。打开列表时在已解锁的原版条目后追加当前角色可见的物种，详情沿用原版的资料、生态和狩猎提示页。名称和图标来自物种登记，讨伐、捕获与体型来自该角色已有的狩猎记录。扩展体型以相对标准个体的百分比显示。图鉴解锁无需额外存档字段。[图鉴回放](../../em057_11-howling-zinogre/tests/verify_notes.py)

## 怪物异常服务

`mhgu::MonsterCombatV1`（`MCB1`）按完整物种编号分派异常规则。`9D8B4` 在同帧合并前处理单击，`755B4` 在 GU 装入普通或陷阱内反应计时后通知已登记的物种。运行时对未登记物种保留 GU 的命中、难度、计时及捕获判定。接口见 [mhgu-sdk](../../../crates/mhgu-sdk/docs/monsters.md#怪物异常与受制反应)。

## 怪物行为服务

怪物插件通过 `MonsterEntity` 按物种声明伤害回调，由 `MCB1` 分派。`on_damage_queued` 在 GU `9D6F8` 成功提交伤害后逐笔派发，`attack_rate_bonus` 在 `C0528` 写入原生攻击系数后叠加有限数值，`on_damage_credit` 在 GU `9DD40` 提交正值仇恨后提供原生猎人槽（其他来源使用 `u8::MAX`）。

硬直阈值事件内可读取 `MonsterContext::damage_reaction_yaw` 取得 GU 保存的受击反应角。每个回调入口按需挂接，其他物种维持 GU 原生流程。[霸种成品回放](../../em110-supremacy-doragyurosu/tests/verify_port.py)

`MonsterContext::motion_ended` 查询 GU 动作完成状态，`restart_motion_sequence` 将当前动作回调的片段游标归零。拥有怪物模拟权的回调可调用 `extend_enrage`，给 GU 已进入活跃态的怒计时设置下限。原生动作和怒状态的转换继续由 GU 处理。

GU 在 826B4 初始化怪物时调用 7109C 获取原生表。SDK 对本机控制的实例和已注册自定义物种的客机实例依次查找 `nativeNX/enemy/<类名去掉 u 后转小写>/main.em`、`main.emc`。加载器读取 EM 文件头的 `version 1;`，核对 `species N;` 与当前怪物种类，再使用编译出的 GU 命令表。独立 EMC 直接读取。原有表的槽位必须全部覆盖。无匹配资源或首次加载失败时沿用原版。已有资源更新失败时，新实例可继续使用同种类且覆盖原始槽位的上次有效版本。已绑定的实例保留脚本及宏续行指针直到析构，下一实例初始化时读取更新。[三层格式与导出](../../../crates/mhgu-monster-dsl/README.md#原版怪物的无损导出与装回)

EM 与 EMC 的动作请求均交给 GU 派发。客机预载自定义物种脚本供控制权交接使用，GU `82538` 仍只允许当前控制端执行。未注册物种的客机保留原生表。GU 调用怪物类的虚表槽 127，直到返回的动作编号稳定。

### 离线验证

使用[EMC 回放](../tests/verify_monster_emc.py)检查脚本和原版回退。可直接运行，也可用 `--profile` 指定导出的 EMC 文件。

```sh
python3 plugins/mhgu-sdk-runtime/tests/verify_monster_emc.py
```

- 核对首条脚本、表槽、两个思考状态和动作选择。别名状态 `run state.follow_target;` 嵌套调用命名函数后应回到下一条语句。自动分配的函数也能调用固定槽并经 `return;` 返回。
- 检查循环计数、`script.local_value`、实例脚本变量、状态参数、下一站与最终目的区不同的路线，以及物种和主目标查询计数。
- 比较 40%、40.5% 和 41% 体力分支、物种 1 的查询与变体、原生和替换表的槽 127 动作改写，以及源代码无效时的资源回退。

### 动态采集点

[采集服务](../src/gather.rs)发布 `mhgu::GatherNodeV1`（`GTN1`），多个 NRO 共享 128 个槽位的 64 位代次。只有首次有效的创建请求才挂接 GU 分配 `31B6E0`、移除 `31AAF4`、槽位重置 `3186D4` 与效果释放 `319408`。释放效果时检查占用位，仍在使用的节点保留原代次。所有入口继续执行原函数。

GU 的内联分配、整池重建 `31A4F4`、释放 `31A198` 都会逐槽调用 `3186D4`。两个析构入口 `31A154` 和 `31A26C` 先清空单例，因此重置时按已记录的池地址处理。查询代次时还会检查当前单例、池地址、槽位对齐与占用位。[严格内存回放](../tests/verify_bgm_and_query.py)覆盖两种加载顺序、原生编号回绕、独立 NRO 和整池清理。

### 派发顺序与回退

[怪物模块](../src/monster.rs)通过 `MonsterBehaviorV2`（`MHB2`）提供行为、EMC `0x6F` 物种查询（`vtable[133]`）和 `0xC9D98` 析构前回调。`MonsterCombatV1` 负责命中与伤害。音频模块另发布 `mhgu::BattleBgmV1`（`BBG1`，按需挂接 `0x4E60D4` 为已登记物种绑定私有 `.stqr` 与阶段选曲，见[BGM、查询与析构回放](../tests/verify_bgm_and_query.py)）。无规则、程序、钩子或中间件时，以及 `MonsterSelector` 不匹配时，保留 GU 原生路径。`BehaviorProfile` 按 `trigger.group` 索引，`BehaviorProgram` 按 `(TriggerKind, ActionId)` 索引。热替换时重建索引。

| GU 入口 | 执行顺序 |
| --- | --- |
| `76154` 动作请求 | 本机控制的怪物依次经过 `before_evaluate`、匹配规则或 `BehaviorProgram`（`ActionRequest` / `AfterAction`）、`on_action_request` 和 `after_evaluate`。`Condition::Custom` 或 `RuleOutcome::Custom` 未登记时回退原生 |
| `AD7B4` → `ADB3C` 模拟帧 | 每个有效帧只调用一次。按实例跟踪出生和换区。控制端执行 `on_think`，各端执行 `on_action_tick`，随后控制端按 `actor+29437` 匹配 `state N` 的 `Think` 入口 |
| `82F80` EMC | 对已登记 `EmcOverlay` 的怪物克隆并替换 `rEnemyCmd` 表指针（`actor+29428`），解释原生流中的 `0xA8` 条件块和 `0xA9` 效应 |
| `99DB8`、`178B00` | 部位阈值重置和按物种登记的猎人命中确认 |
| `CC154` 动作接收 | [可选的动作包校验](network.md#大型怪动作与状态)在 GU 写入姿态或重置阶段前执行，未登记时保留原生派发 |
| `C9D98` 析构 | 先通知 `MonsterDestroyV1` 订阅者并清理世界攻击，再调用原版析构并清理实例跟踪与绑定记录 |

联机物种可用[大型怪动作与状态](network.md#大型怪动作与状态)在切招前传递分支参数，在动作期间同步持续变化的状态。

## 世界攻击与扫掠

物种显式提交的世界攻击与独立绑骨攻击在 GU 碰撞遍历前登记。绑骨接触体使用原生 HTS 展开入口 `1696FC`，切换动作保留其命中序号。`MonsterWorldV1` 同时提供返回布尔值和返回独立句柄的接口，兼容 `MAA1` 和 `MAA2`。物种显式使用后者时可在换片或中断时撤销单个绑骨判定。取消时检查拥有者和句柄，旧句柄不能撤销槽位复用后的新判定。[独立加载与撤销回放](../tests/verify_world_sweep.py)覆盖旧接口、错误拥有者与失效句柄。常规攻击优先使用原生形状槽，超出 64 槽的独立攻击组在对应猎人结算时临时展开并恢复。客机同样提交本机判定。AI 控制权变化时保留现有命中序号，怪物离区、死亡、被替换或销毁时撤销。[世界攻击接口](../../../crates/mhgu-sdk/src/monster/world.rs)

物种首次登记 HDE 传播方向时启用 `16DA88` 转接。运行时按接触地址、拥有者和命中序号匹配方向，猎人相对方向使用 `16BB38` 当前处理的猎人。未匹配时回到 GU 原生方向计算。[攻击方向接口](../../../crates/mhgu-sdk/src/monster/direction.rs)

HDE 世界攻击通过 `sustain_world_attack_swept` 启用单球体扫掠。每次移动产生一段胶囊。累计多段时，各段按飞行顺序进入 GU 碰撞列表，共享拥有者、来袭方向与命中序号。每段占一个形状槽，超出 64 槽时沿用猎人临时展开。运行时在 `16B15C` 结束后撤销该轮各段。[HDE 世界攻击接口](../../../crates/mhgu-sdk/src/monster/world.rs)

HDS 世界攻击的扫掠扩展在 `16B15C` 扫描前提交普通世界空间胶囊，扫描后按现有世界攻击句柄记录接触字节。只有实际提交并指定怪物接收反应的接触体才启用并命中 `172BF0` 转接。猎人受击、其他接触体和未启用扩展的扫描沿用 GU 路径。[HDS 扫掠接口](../../../crates/mhgu-sdk/src/monster/world/sweep.rs)
