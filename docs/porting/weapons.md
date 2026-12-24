# 武器移植流程

[开发文档](../README.md) · [编号表和实例](../../plugins/README.md#武器) · [运行时依据](../reference/weapon-runtime.md) · [故障排查](../troubleshooting.md)

从一个能反复完成的动作开始，例如“拔刀 → 攻击 → 收刀”。下面以 MHF-Z 极之型接入 GU 1.4 为例。按[本地环境](../build.md#本地输入和构建)构建 SDK，再在目标插件下建立移植记录和用例。

| 阶段 | 交付物 | 进入下一阶段的条件 |
| --- | --- | --- |
| [1. 定义范围](#1-确定类型与源行为) | 编号、源版本、招式清单和适配差异 | 能从输入追到原版回调、片段与退出 |
| [2. 转换](#2-转换与核对资源) | 动作库、动作程序、形状和媒体 | 成品槽位、帧区间、挂点与资源引用可逐项核查 |
| [3. 接入](#3-接入注册与最小动作) | 可注册的开发模组 | 实际猎人能拔刀、完成一击、收刀并切回原版 |
| [4. 完成派生](#4-补齐招式与联机) | 逐招实现、手册和专项回放 | 连段、退出、判定和表现有正反例，远端有清理路径 |
| [5. 验收](#5-按功能验收) | 成品回放、实机记录和已知差异 | 每项注明通过、失败、未测或不适用及依据 |
| [6. 交付](#6-打包与交付) | 可独立更新的一组 NRO 与资源 | 重启后从安装版完成复测，未验证范围已列明 |

## 控制器组接入

同一风格可同时出现在玩家、模拟猎人和远端队友身上。用 `party::member(actor)` 判断角色，用 `HunterStates<T>` 保存按人变化的状态。完成隔离后，极之型风格用 `Components::bind_multi_hits`，自行登记组件的武器用 `party::enable_style`。未声明多实例的风格保持原有用途。参见[任务猎人与多实例](../../plugins/mhgu-sdk-runtime/docs/hunter-party.md)。

边境极之型和边境扩展武器都使用 [`mhfz_sdk::weapon::GROUP`](../../crates/mhfz-sdk/src/weapon.rs)。在 `src/lib.rs` 里通过 `mhfz_sdk::weapon::controller(STYLE_ID, battle::update, battle::suspend, battle::exit)` 创建常驻 `HunterController`，赋给 `Style.controls`。需要过滤原始按键或调整镜头时，直接在描述符上填可选回调。就绪后随风格或扩展武器登记一次，成功后再用 `weapon::Components` 绑定规则、预读、远端回放、收刀和手册。

共用的动作时钟、冲刺和弹刀规则由 [mhfz-sdk](../../crates/mhfz-sdk/README.md) 提供。各武器只运行自己的 `update`，按需组合这些能力和本武器派生。`suspend` 清除输入缓存、判定、持续效果和动作游标，保留该武器的形态与资源。`exit` 负责彻底释放。处理 `Retired` 时只用地址识别原记录。

探险武器使用 [mhxr-sdk](../../crates/mhxr-sdk/README.md) 的 `weapon::controller` 和 `weapon::Components`。沿用同一 GU 注册入口和控制器生命周期，按来源选择装备组与绘制规则。参考[爆速斧入口](../../plugins/accel-axe/src/lib.rs)和[特效路由](../../tools/mhxr-weapon-port/README.md#输出与特效)。

独立环境或事件需要接管猎人时，定义优先级大于 0 的组和成员。`matches` 声明持续条件，`select` 选择成员，也可从本地事件调用 `start`。在 `keep_native` 里明确允许继续执行的 GU 动作。退出时让管理器恢复仍有效的下层组。参考[独立插件示例](../../plugins/mhgu-sdk-runtime/examples/plugins/controller.rs)、[接口约定](../../crates/mhgu-sdk/docs/style.md#猎人控制器组)和[联机报文](../../plugins/mhgu-sdk-runtime/docs/network.md#控制器组报文)。运行时与使用方一起重建。

## 1. 确定类型与源行为

**沿用 GU 武器类型**时，选择 `plugins/<名称>-extreme/`。参考[大剑入口](../../plugins/great-sword-extreme/src/lib.rs)与[打包器](../../plugins/great-sword-extreme/package.py)。保留原装备身份、普通风格和 GU 公共动作。

**新增独立武器类型**时，先按[装备移植](equipment.md)定义武器类型、装备和模型，再接风格。参考[磁斩锤](../../plugins/magnet-spike/src/lib.rs)和[穿龙棍](../../plugins/tonfa/src/lib.rs)。另测装备实例、交易、存档、模型交接和联机装备身份。

分别登记 FZ 武器号、GU 武器类型、全局风格 ID、风格动作 ID 和装备 ID。核对[分配约定](../content-ids.md)。从 `mhfdat.bin` 动作目录、`mhfsdt.bin` 判定行、MOT 和 Vita 回调还原每招。建议在 `plugins/<插件>/docs/implementation.md` 维护下列记录。

| 每招记录 | 应能回答的问题 |
| --- | --- |
| 请求与前置 | 哪个键先按、哪些状态允许、竞争键谁优先、资源不够走哪条路径 |
| 源证据 | 表号、状态、回调地址、片段组与槽、起播帧、循环、混合、倍率 |
| 时序 | 哪一帧接收输入、哪一帧能执行、何时关窗、命中与音画各在哪一帧 |
| 结果与结束 | 空挥、命中、弹刀、成功防御、落地和受击分别申请哪个动作，哪些状态跨段保留 |
| GU 映射 | 使用原生动作还是私有槽，在哪个回调执行，怎样检查实际接受的动作 |

例如核对[单手剑的空中二连](../../plugins/sword-shield-extreme/README.md#操作)时，逐行记下腾空按 X、动作帧 16 和 52 的两次接触。另测首击后提前着地，确认第二击仍能完成，只有第二击带骑乘判定。

先选一个可从待机进入的基础攻击和一个条件派生。记录源行为无法直接对应 GU 的部分，例如公共回避、狩技、装备技能。移植差异要能在成品里复现。

## 2. 转换与核对资源

1. **创建构建入口**。参考同类插件的 Cargo、Forge 目标、`build.rs` 和 `package.py`。更新 crate、NRO、入口符号、资源命名空间和生成路径。由[打包工具](../../tools/frontier_package.py)组织转换与 Forge 构建，核对 `include_bytes!` 实际读到本次产物。
2. **转换动作与程序**。在[宿主转换器](../../tools/mhfz-weapon-port/README.md)读取源记录，保留空槽、循环点和提前交接。分别核对男女骨架、根位移、持刀手、副手和武器部件。检查动作程序的版本、段长度和枚举值是否与插件读取端一致。按[原表对照](../../tools/mhfz-weapon-port/README.md#武器的斩打权重)分别核对武器基础斩打权重、动作特例、部位积蓄和眩晕值。
3. **转换表现与命中**。按实际图集、音库和形状生成私有资源。检查 LMT 槽、HDP/HTS、PEL → EFL → MOD/MRL → TEX、SRQR → SBKR → ADPCM 的路径及类型。先验证资源存在，再捕获实际播放或提交。
4. **校正时钟**。分开记 FZ 逻辑刻、MOT 帧和 GU 场景帧。回放 30 与 60 Hz，比较混合结束、半速、循环回绕、非零起播与一次推进多帧。选一个事件验证同帧重复采样只触发一次。具体规则见[动作资源与时序](../reference/weapon-runtime.md#动作资源与时序)。

## 3. 接入注册与最小动作

先用已有插件确认开发环境。下例生成大剑成品并核对动作与资源。接入新武器后，把这两条命令换成本插件的打包和回放入口。

```sh
python3 plugins/great-sword-extreme/package.py "$MHFZ_DAT" "$MHGU_ROMFS"
python3 plugins/great-sword-extreme/tests/verify_assets.py
```

后续还要用本插件的成品，从 GU 入口执行实际动作。可参考[大剑专项回放](../../plugins/great-sword-extreme/README.md#构建与验证)。

两种注册方式都从 `src/lib.rs` 的 Forge 入口登记初始化函数，描述符必须常驻。

| 路线 | 就绪回调 | 注册内容 |
| --- | --- | --- |
| 追加风格 | `weapon::style::registry::when_ready` | 通过风格注册器提交 `Style`、名称和说明，沿用 GU 武器类型 |
| 独立武器 | `weapon::registry::when_ready` | 通过[武器注册器](../../crates/mhgu-sdk/src/weapon/registry.rs)一并提交 `Weapon` 和 `Style`，风格使用该类型的 `style_key()` |

1. 按[控制器组接入](#控制器组接入)在就绪回调里完成一次注册，再绑定本武器的附加能力。核对[风格接口](../../crates/mhgu-sdk/docs/style.md)。
2. 从 GU 已解析的 `Input` 与 `ActionRequest` 取得请求。仅接管本风格的槽位。固定窗口使用 `Style::commands`，动态窗口由插件负责。确认当前入口下 `PASS` 与 `NATIVE_ACTION` 的含义，防止原生命令表和插件重复消费。
3. 等 GU 接受动作后再修改朝向、启动片段并建立事件游标。沿用公共移动、收刀和恢复。预读失败或私有片段不可用时走明确退出路径。
4. 首次任务测试“待机 → 拔刀 → 一击 → 收刀 → 采集”。再在攻击中受击，换区后重做，最后切回普通风格。检查原版槽、输入、HUD 和武器模型已经恢复。

## 4. 补齐招式与联机

| 实现顺序 | 处理要点 | 独立观察值 |
| --- | --- | --- |
| 输入与方向 | 组合、长按、松键、预输入、死区和肩键交换。分开记录选招时与执行时的方向 | 请求组与槽、实际动作、当前及目标朝向 |
| 判定与防御 | 用 [`HitHooks` 与 `HitPolicy`](../../crates/mhgu-sdk/docs/combat.md#猎人攻击结算) 统一登记和提交刀身与独立攻击，标明接触序号、延迟、持续、命中停顿和资源消费。区分普通防御、原地防御点及反击 | HP、斩味、气绝、硬直、骑乘值、命中归属 |
| 槽与狩技 | 明确增减时机、暂停条件、上限和跨招保留。检查原生狩技后续与强制退出 | 逻辑值、HUD、狩技槽与可操作状态 |
| 表现与清理 | 按事件或原版条件触发声音、粒子、镜头、震动。状态退出、切装、任务结束时清理循环对象 | 触发次数、挂点、持续时间、残留 |
| 联机 | 通过 `remote::bind_playback` 等服务同步实际接受的动作，按名册槽和装备确认身份 | 发送与接收片段、命中结算端、进出区与换人后的状态 |

具体接口与 GU 入口见[交接和命中](../reference/weapon-runtime.md#注册与动作交接)、[联机与资源](../../plugins/mhgu-sdk-runtime/docs/network.md)。在本插件 `src/manual.txt` 只写玩家要用的操作与提示，[分页和按键格式](../../plugins/mhgu-sdk-runtime/docs/styles.md#武器风格)由运行时统一解析。

## 5. 按功能验收

修改猎人身份、输入或多实例状态时，运行[四槽回放](../../plugins/mhgu-sdk-runtime/tests/verify_hunter_party.py)。新增支持多实例的武器还要检查同武器交错输入、同址换人、镜头与 HUD 归属及发包隔离。

用**新武器自己的 NRO 和资源**执行下表。旧插件的回放只证明对应共用入口仍正常。

| 项目 | 必测场景 | 通过条件 |
| --- | --- | --- |
| 控制器组 | [多组回放](../../plugins/mhgu-sdk-runtime/tests/verify_controllers.py)，另测该武器有资源积累时接管 | 每帧只有一个成员处理输入和动作，恢复后原资源保留，旧招式不重放，退场时只清理一次 |
| 注册、预读、手册 | SDK 先后加载、重复初始化、切回普通风格、男女各首次拔刀、两个手册入口 | 注册唯一，首次资源齐全，页序与按键正确，可翻页和返回 |
| 输入窗口 | 同时按、错一采样、先按住再补键、两种松键顺序、松开重按。覆盖开窗前、接收至执行、最后合法帧、关窗后 | 单键和组合均可用，一次输入只命中一条合法派生。连段末尾追加一次无多余动作 |
| 位移与打断 | 两种方向类型、两种肩键布局、回中、台阶、墙边、空中、着地、受击和换区 | 对照真实坐标、朝向和结束动作。收刀后可交互，受击后无卡死或旧派生 |
| 碰撞与收益 | 空挥、硬部位、弱点、双手同帧、多段、独立弹波、格挡窗口前后、资源耗空 | 判定与出手一致，命中数、伤害、斩味、耐力、槽和狩技消费均符合记录 |
| 音画与反馈 | 同一招空挥、命中和中断，干地和水面，远近视角 | 源帧和挂点可追踪，图集、混合、深度及音量在任务内可辨，无重复或残留 |
| 多人与跨任务 | 房主与队员互换、同区与异区、断线换槽、回集会所、换武器再接任务 | 表现跟随正确猎人，伤害按预期结算一次，不串用上一场状态 |
| 扩展武器 | 购买、生产、强化、卸装、换档、保存退出、模型延迟加载 | 武器 ID、模型、实例属性与配方消耗一致，失败可恢复 |

新增 `*-extreme` 时，在[共用验收的 CASES](../../plugins/mhgu-sdk-runtime/tests/verify_weapon_styles.py)补齐武器号、风格号、猎人虚表、片段和媒体依赖。如发现缺例、重复 ID 或无对应插件，先修正登记。独立扩展武器另跑自身交易和战斗脚本。

```sh
python3 plugins/mhgu-sdk-runtime/tests/verify_weapon_styles.py
```

共用脚本需要已构建的 SDK 和全部 `*-extreme` 插件。专项回放从[插件首页](../../plugins/README.md#武器)进入。逐招记录[预期、实测与剩余差异](../validation.md#验收记录)。

## 6. 打包与交付

在[发布脚本](../../tools/package_release.py)中登记原生风格的 `WEAPONS` 项，或为扩展武器接入对应的可选内容。同步[整合包验证](../../tools/tests/verify_packed_release.py)的文件、共享依赖及加载用例。按[构建与安装](../build.md#整合包与归档)核对散装和合集。同步插件操作、手册和变更记录，单独报告实机、双机未覆盖的部分。
