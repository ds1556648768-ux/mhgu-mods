# 怪物移植流程

[开发文档](../README.md) · [转换器与配置](../../tools/mhfz-monster-port/README.md) · [任务与地图](maps-and-quests.md) · [按功能验收](#按功能验收)

**先验证资源能读，再验证怪物能完成一场狩猎。** 独立 CLI 导出模型等资源与 Rust 绑定。可玩的物种还需要插件的专用构建回调、运行时逻辑、任务和依赖登记。

| 阶段 | 产物 | 阶段通过条件 |
| --- | --- | --- |
| [1. 原版调查](#1-确认身份与原版证据) | 身份表、选表依据、动作与差异清单 | 能从原任务沿加载分支找到实际 PAC、等级、变种和行为入口 |
| [2. 试转换](#2-独立试转换) | 独立 ARC、绑定和诊断 | 主模型、骨架、动作和引用可解包，空槽与不支持项有解释 |
| [3. 接入个体](#3-建立插件与最小任务) | 构建程序、资源清单、Forge 插件和测试任务 | 正确物种在目标区域生成，不改原生同族 |
| [4. 选招与动作](#4-让选招与动作稳定循环) | EMC、动作映射、阶段和目标逻辑 | 开场、接战、出招、收招能连续循环，失败时有退出路径 |
| [5. 战斗与表现](#5-接入战斗与表现) | 受击体、攻击窗口、反应、外观、声音和特效 | 一招能从源调用追到实际接触、扣血及表现，退出后状态干净 |
| [6. 任务与退出](#6-打通任务与退出) | 图标、地图依赖、剥取、主报酬和记录 | 从柜台接取到讨伐、结算、返程、再接均通过 |

## 1. 确认身份与原版证据

[公共配置](../../tools/monster-port/README.md)适用于边境和 [MH4U](../../tools/mh4u-monster-port/README.md)。`source` 是由各系列解释的非空字符串，目标使用 GU 数字编号。多个实体使用 `[entities.角色名]`，逐个生成 ARC 与资源绑定。任务依赖、EXT、QDL 及 BossSet 的顺序均为本体在前，其余角色按名称排序。共享血量、骨架挂接、阶段与销毁顺序在插件中验收。

4U 亚种可以复用 GU 物种的基础号，身份、资源和行为分开选择。以[狱狼龙](../../plugins/em057_01-stygian-zinogre/docs/research.md)为例，先确认变种号未占用，再用 `MonsterBase::CommonLarge` 绑定独立资源。折叠共享指令表时使用 4U 源物种号，地形适配留在内容插件。用 GU 原生解释器从状态 0 回放，检查原种、亚种和其他已发布变种共存。

在有地图巡逻表的场地，检查物种资源槽 40–44。GU `4BEFC` 只在五槽齐全时调用 `70A6C` 绑定区域资源。出生登记 `5B454 → 5B508 → 69E6F0` 会先查物种巡逻表（`actor + 30220`），空指针会在 `69E6F4` 读取失败。MH4U 和配置战斗参数的边境单区任务自动写入五张 GU 空表，让 GU 继续查询地图路线。回放时应提供地图巡逻表并保留空闲登记位。

按[本地环境](../build.md#本地输入和构建)准备两个游戏的输入。从对应版本的原任务取源物种、变种、等级和场地。沿 Vita 的加载器确认实际标准画质 PAC、身体描述符、EMD 行、攻击族、选招入口和音库分支。不要靠文件后缀推断全部选择条件。

- **调查记录**放在新插件 `docs/`。记录源版本、文件成员、函数地址、表索引和单位。区分“存在记录”“某个分支引用”“离线实际请求”和“实机看见”。
- **目标身份**按[编号约定](../content-ids.md)选未占用的大型怪组合。核对 `target`、`target_variant`、打包物种号、资源名、任务图标和 `required_species`。目录名不参与推断。
- **选参考实现**。标准 SDT、部位破坏、离体效果参考[极吼](../../plugins/em057_11-howling-zinogre/README.md)。旧式攻击族、变种专表、觉醒和飞行参考[霸种](../../plugins/em110-supremacy-doragyurosu/docs/research.md)。每一处专用逻辑都要重新找本物种的依据。

## 2. 独立试转换

先按[转换器示例](../../tools/mhfz-monster-port/README.md#转换另一个怪物)跑通已有 PAC，再以 [em143.toml](../../tools/mhfz-monster-port/examples/em143.toml) 为起点填写新插件的 `port.toml`。以下命令中的 `PLUGIN` 指向仓库内的插件目录。试验输出写到临时目录。

```sh
export PLUGIN=plugins/em057_11-howling-zinogre
out="$(mktemp -d)"
cargo run --release --manifest-path tools/mhfz-monster-port/Cargo.toml -- \
  --profile "$PLUGIN/port.toml" --dat "$MHFZ_DAT" --romfs "$MHGU_ROMFS" \
  --vita research/mhfz/eboot.bin.elf --output "$out/standalone.arc"
```

检查 `standalone.arc` 和同目录的 `standalone.bindings.rs`。逐项解包检查 MOD、MRL、TEX、LMT 的数量、路径与附着关系。记下缺块、跳过的动作、未绑定关节和依赖原生条件的事件。**待机补齐只补姿势**，缺通道不能凭空播放它的声音。空动作目录可用于模型调查，不能据此验收可玩物种。

| 数据 | 通用转换器负责 | 插件提供 |
| --- | --- | --- |
| [模型与动作](../../tools/mhfz-monster-port/docs/model.md) | PAC、FMOD 材质与纹理、FSKL 骨架、MOT 通道和可用槽 | 动态显隐、换肤条件、根位移选择、尾部对象 |
| [行为和战斗](../../tools/mhfz-monster-port/docs/behavior.md) | 共用目录、距离与权重解析、动作跟踪、EMC 编码、受击体、耐性、攻击与形状 | 实际选表、原生动作和攻击调用、阶段、条件分支与反应覆盖 |
| [粒子和音轨](../../tools/mhfz-monster-port/docs/presentation.md) | PAC 可绘制编号与固定子轨、EMD 音库号、SNP 程序和逐波形采样率、动作音轨 | 壳体回调、手工绘制的原生层、专用音库分支及战斗状态替换 |
| [剥取与主报酬](../../tools/mhfz-monster-port/docs/rewards.md) | 关节、几何、目标格式、编号与权重校验 | 位阶、任务体力、素材和产出。需要自定义物品时才加 `materials.json` |

## 3. 建立插件与最小任务

以一个现有物种的目录结构为参考。新建 Cargo 与 Forge 入口时，同步更换包名、生成的 NRO 名和私有路径。已生成的资源、游戏数据和调试输出留在本地。

| 文件 | 负责内容 |
| --- | --- |
| `port.toml` | `source`、`target`、可选 `target_variant` 和具名附属实体。主实体战斗参数写在 `[combat]`，附属实体写在 `[entities.<角色名>.combat]`。`base_hp` 覆盖 GU 任务倍率前的体力，边境另用 `rank` 选择 EMD 等级 |
| `assets/src/main.rs` | 调用 `mhfz_monster_port::run`，通过 [Extensions](../../tools/mhfz-monster-port/src/lib.rs)登记所需构建回调。仅资源调查可使用默认扩展 |
| `src/lib.rs` 和模块 | 每个物种用 `MonsterEntity` 声明行为、联机、伤害和笔记。将关联实体合入同一份 [MonsterDefinition](../../crates/mhgu-sdk/src/monster/registration.rs)，在 `monster::when_ready` 中调用 `monster::register`。边境使用 [register_port](../../crates/mhfz-sdk/src/monster.rs) 启用模型粒子。详见[统一注册](../../crates/mhgu-sdk/docs/monsters.md#统一注册)。 |
| `src/network.rs` | 需要额外同步时，在物种内集中定义 `Synced`、`Stream`、动作编解码和可选的快照收发。见[联机状态分工](#联机状态分工) |
| `quest.json`、`rewards.json`、`gathering.json` | 任务与主报酬、捕获和部位报酬、本体和尾部剥取。引用最终物品 ID |
| `package.py` | 传入本物种的语言文本、地图和出生点，调用[共用打包脚本](../../tools/frontier_monster.py)。需要完整的行为构建入口生成命令成员 |
| `tests/` 和 `docs/` | 原表对照、成品回放、实机复现步骤与适配差异 |

从一个可回到待机的动作和一个可接取的测试任务开始。独立资源一般用公共大型怪底座，继承原生怪类时必须核对原生变种分支。[物种接口](../../crates/mhgu-sdk/docs/monsters.md)说明构造器、资源和选择器的独立选择。

```sh
python3 plugins/mhgu-sdk-runtime/package.py
python3 plugins/frontier-maps/package.py "$MHGU_ROMFS" --dat "$MHFZ_DAT"
python3 "$PLUGIN/package.py" "$MHGU_ROMFS" --dat "$MHFZ_DAT"
```

上例单独构建地图，供极吼的古迹任务联调。仅构建怪物或使用 GU 原生场地时可跳过地图命令。

核对 `$PLUGIN/target/assets/bindings.rs` 和 `$PLUGIN/dist/<插件>/romfs/nativeNX/` 中的 NRO、敌人 ARC、`enemy/<标识>/main.emc` 和任务资源。独立 EMC 应与 ARC 内的命令成员一致。先在原生对象和测试个体同时存在时验证隔离，再增加攻击。

## 4. 让选招与动作稳定循环

4U 怪物的 [转换器](../../tools/mh4u-monster-port/README.md#资源发现)自动导出追踪骨与材质动画。验收时分开检查资源与行为。先逐项核对 DTP 槽位、MRL 组号、具名轨道和贴图，再按原版的动作与状态条件调用追踪或材质切换接口。

4U 怪物沿用源 EMC。用 [4U 原生动作提取器](../../tools/mh4u-monster-port/README.md#选招与动作派生)按源物种号查看派生，按播放器能力启用处理函数。对照报告绑定蓄力、任务等级与动作随机值、目标搜索等条件。检查未决分支和显式规则，区分入场计时、片段结束后计时与动画采样帧。使用 GU 现成动作函数时保留其入场阶段，确认原函数只读取当前对象具有的字段和资源。

先从原宏进入，检查标记帧前后、跳帧与重复采样、左右目标、查询阈值和未命中时的宏返回。再让客机在等待中或跨过标记后接管，分别提供空位置和同一宏中另一分支的旧位置，核对只请求一次正确的下一招。一直运行到末招结束并重新选招，确认旧分支没有再次执行。连段中途触发硬直，检查 GU 恢复时是否已丢弃被打断的后续动作。

1. **选表**。确定地图描述符、任务变种覆盖与 EMD 入口。用 `Extensions::behavior` 读取支持的结构。查[MHF-Z 指令对照](../reference/mhfz-monster-opcode-catalog.md)和[GU EMC](../reference/emc-opcode-catalog.md)，为每条可达分支记录条件、跳转、随机权重、调用与返回。
2. **请求映射**。逐项列出源 `组:槽`、片段序列、起播帧、混合、提前交接、根位移和结束原因。区分空槽、不可达槽、条件未满足与跟踪上限。构建时验证所引用的片段存在。循环、转向和需要实时目标的动作由插件明确接管。
3. **目标与朝向**。分开验证发现、保持、丢失、重选。对每个距离阈值测前、等于、后三点，并覆盖身后近距离、高低差、跨区、第二名猎人。收招前后记录目标槽、当前朝向、目标朝向、根轨和下一个请求，定位突然掉头发生在哪一刻。
4. **阶段和中断**。依次引入怒态、特殊阶段、空地转换、硬直与死亡。跨帧事件按实际经过的时间段处理，提前退出清理上一招的攻击和持续效果。由主控选敌、选招、发起派生。各端用 GU 动作包的目标和种子执行转向、位移、切段与判定。只为原生字段无法表达的分支、落点和持续状态登记[物种同步](../../crates/mhgu-sdk/docs/monsters.md#联机动作与物种状态)。

排查收招掉头时，给同一段回放连续记三行。表格中的观察项也适用于未发生掉头的对照站位。

| 采样点 | 记录 | 用来区分 |
| --- | --- | --- |
| 最后一段追转前 | 目标所在区、槽、相对位置、感知计时 | 是否已丢失目标或换人 |
| 关闭攻击并结束片段时 | 当前角、期望角、根轨偏航、转向上限 | 根运动与程序转向是否叠加 |
| 下一请求首刻 | EMC 组和槽、新片段起点、朝向、目标槽 | 新招重新取向、跨段继承或旧状态残留 |

按[极吼选招证据](../../plugins/em057_11-howling-zinogre/docs/behavior.md)的方法比较边界和各分支概率。不同引擎推进随机序列的方式可能不同，需验证目标分布与分支条件。

### 联机状态分工

先用 GU 已同步的动作号、起始姿态、目标点、动作种子与部位进度。进入动作前，GU 恢复八个部位的硬直次数、剩余耐久和至多两组破坏阶段。首帧直接读取 `part_break_state`，硬直次数沿用 GU 的上限 14。异常使用 GU 的蓄积、标志与倒计时。详见 [SDK 联机动作与物种状态](../../crates/mhgu-sdk/docs/monsters.md#联机动作与物种状态)。

把常规破坏条件写入每个实体的 [DTP](../../tools/monster-port/README.md#部位破坏)，由 GU 登记报酬。外观和肉质按本实体原生进度切换。两个实体共享体力时也分别验证各自的部位表。

需要额外传递的值在插件的 `src/network.rs` 中列出，按动作或快照的用途编码到现有四个 `u32`。把同一招分别当作主控和客机执行，检查双方在首帧读到的分支是否一致。

- `Synced` 保存影响两端行为的值。动作逻辑直接读写这些字段，发包时按用途选取。新动作清掉上一招的参数，换区和个体重建只保留有效的进度。
- `Stream` 记录本机的收发进度、待应用数据和重发时机。先验证输入与序号，再更新状态。只有匹配的动作入口可以取走待用参数。
- 片段游标、已触发的标记、碰撞句柄和收招结果留在本机。若片段只报告一次结束，客机保留已经决定的派生，接管后从该处继续。新动作先到时丢弃旧结果。

| 物种 | 动作参数与持续状态 |
| --- | --- |
| [狱狼龙](../../plugins/em057_01-stygian-zinogre/src/network.rs) | 动作入场蓄积、龙光态与警戒 |
| [极吼雷狼龙](../../plugins/em057_11-howling-zinogre/src/network.rs) | 蓄雷门槛、转身、换位落点、开场倒计时与起扑目标 |
| [霸种冥雷龙](../../plugins/em110-supremacy-doragyurosu/src/network.rs) | 觉醒与蓄积、积怒、转身宏和受击方向 |
| [红莲狮子](../../plugins/em111-voljang/src/network.rs) | 积怒、冷却和倒地侧，快照补充显隐、发光与当前阶段 |
| [炎角龙](../../plugins/em007_11-varusaburosu/src/network.rs) | 体温、宏位置、冷却和播种占位随动作传递。主果实和三株小仙人掌各用一个快照序列，先到的快照按所属动作合并。另验[搬运与交接](../../plugins/em007_11-varusaburosu/docs/research.md#搬运与交接)、竞抢裁定和滚动途中换主控 |
| [蛇王龙与蛇帝龙](../../plugins/em090-dalamadur/src/common/network.rs) | 本体与尾部同步体力、姿态、断尾、怒气计时、骑乘累积和硬直。尾部按控制权代次提交累计增量，丢包重发后只结算差值 |

## 5. 接入战斗与表现

多段实体可按需[登记受击与承载回调](../../crates/mhgu-sdk/docs/monsters.md#受击与承载)。同击过滤要在命中后置位，分别验证前后两种命中次序和首段落空。移动承载要区分猎人地面、镜头与弹体查询，检查实际脚底位移、跨段选面、失去承载和退出释放。

**先贯通一招**。从原动作回调定位攻击行，核对源帧、形状、挂点、方向、有效时长与接触编号。对应到导出的 HDE、HTS 和成品回调，验证猎人命中与擦边未命中。记录声光的实际提交时刻，再按下表扩展覆盖。

| 模块 | 最易漏掉的边界 |
| --- | --- |
| 本体与受击 | 肉质组选择、部位硬直、墙体与互推、左右独立破坏、切断门槛、倒地与死亡抢占 |
| 离体攻击 | 生成与首刻、延迟、地形终止、同一序号去重、多段重叠。跨逻辑刻按真实轨迹分段扫掠，同时测弯道命中和仅穿过直弦的未命中 |
| 异常 | 以本物种本等级 EMD 为基准，另追原生反应是否改写。测初次阈值、再触发、衰减、持续与实际伤害，分开记录怪物受制和猎人异常 |
| 外观 | `appearance` 处理原版选表与切换条件。比较常态、怒态、变种、破坏和死亡的显隐、贴图、透明边缘 |
| 特效 | `prepare_particles` 绑定原生壳体，`particles` 补程序绘制。分别核对父层、子轨、生成次数、轨迹、色彩、深度、回收。判定命中不能证明特效可见 |
| 音效 | 比较实际选库、请求、帧、同帧次序、挂骨和阶段替换。独立导出出现声音挂点回退时，正式插件仍需解决其映射 |

## 6. 打通任务与退出

按[地图与任务流程](maps-and-quests.md)检查柜台、EXT、图标、出生点和开放条件。依次跑未满足依赖、正常进入、任务中断、讨伐、结算和再次出发。将原生怪的一条任务作为对照。新增可选怪物包还需接入合包与验证开关。

## 按功能验收

| 用例 | 通过条件 | 可参考的检查 |
| --- | --- | --- |
| SDK 单独、插件先后加载、变种隔离 | 原版不变，登记一次，资源和笔记指向本个体 | [物种](../../plugins/mhgu-sdk-runtime/tests/verify_species_variants.py) · [任务与身份](../../plugins/em057_11-howling-zinogre/tests/verify_identity.py) |
| 出生登记与首次更新 | 逐档核对区域槽、地图巡逻回退和首次仇恨计算。保留初始 EMC 表号 0，覆盖四个距离边界和范围外的同区猎人 | [共用出生回放](../../tools/tests/monster_replay.py) · [低地址检查](../../plugins/mhgu-sdk-runtime/tests/verify_low_memory.py) |
| 同区多实体 | 以双方成品 DTB 回放 GU `17CBF0`，交换槽位。分别核对推挤球、特殊优先级和动作回调的逐帧标志，另测猎人侧面接触 | [蛇王龙验收](../../plugins/em090-dalamadur/docs/validation.md) |
| 等待出场、锁定、连续换招与跨阶段 | 边界选招正确，目标变化有依据，无卡招或额外半圈转向 | [选招](../../plugins/em057_11-howling-zinogre/tests/verify_selection.py) · [霸种回放](../../plugins/em110-supremacy-doragyurosu/tests/verify_port.py) |
| 身体、壳体与异常 | 命中窗口、伤害次数、硬直和状态与源记录相符，阶段退出无残留 | [扫掠](../../plugins/mhgu-sdk-runtime/tests/verify_world_sweep.py) · [成品回放](../../plugins/em057_11-howling-zinogre/docs/validation.md) |
| 可破坏部位和剥取 | 阈值前后、错误伤害类型、重复打击、尾部落点、次数与背包物品均正确 | [部位](../../plugins/em057_11-howling-zinogre/tests/verify_breaks.py) · [断尾](../../plugins/em057_11-howling-zinogre/tests/verify_tail.py) |
| 完整狩猎 | 各任务体力和倍率正确，讨伐与报酬只计一次，能返程再接。失败与放弃不误结算 | [任务](../../plugins/em057_11-howling-zinogre/tests/verify_hunt.py) · [产出](../../tools/tests/test_monster_rewards.py) |
| 联机回放 | 用同一动作包和不同的本地猎人位置、特效随机序列分别推进主控与客机。清空客机部位字段后让原版恢复，核对硬直、外观和报酬。异常反应按实际倒地时长扣减原生计时，检查起身前一帧和起身当帧。在下一包覆写前比较朝向、本体坐标、片段和攻击轨迹。覆盖跳帧、重复采样、乱序和中途接管，同一命中序号只扣血一次 | [动作与快照夹具](../../plugins/mhgu-sdk-runtime/tests/monster_network.py)、两端逐帧记录 |
| 实机与双机 | 同一招在原版、GU 的起手、峰值和收尾可对照。互换进区顺序，核对目标、阶段、落点与结算，换区或换人后不串个体 | 记录原版与成品片段、站位、持续时间、个体控制权和文件版本 |

从仓库根目录先跑公共检查，再用新插件自己的成品重放。`verify_monster_emc.py` 验证 GU 解释器，无法单独验证物种选表。

GU 怪物回放使用 [StrictGame](../../plugins/mhgu-sdk-runtime/tests/gu_replay.py)。回放中的主程序从地址 0 开始，前 64 KiB 允许执行指令，ARM 数据读写会立即失败。报错给出访问方向、地址、字节数、回放入口、PC 和 LR。先从 PC 核对缺失的对象，再区分成品数据缺失和测试场景未初始化。直接用 Python 读写模拟内存不经过这项检查。

```sh
python3 tools/tests/test_monster_rewards.py
python3 plugins/mhgu-sdk-runtime/tests/verify_low_memory.py
python3 plugins/mhgu-sdk-runtime/tests/verify_monster_emc.py
python3 plugins/mhgu-sdk-runtime/tests/verify_world_sweep.py
```

[资源目录回归](../../tools/mhfz-monster-port/README.md#验证转换结果)使用已构建的极吼、霸种、红莲狮子和[炎角龙](../../plugins/em007_11-varusaburosu/README.md#验证)。新物种另补自己的样本和期望值。交付前按[整合包与归档](../build.md#整合包与归档)同时启用物种和所需地图，核对安装文件，再从柜台完成一次完整狩猎。更新插件首页并附上[验收记录](../validation.md#验收记录)，列出未实测的招式、场地或联机路径。
