# mhgu-sdk

MHGU Switch 1.4 的 Rust 引擎绑定。插件通过路径依赖引用 `mhgu-sdk`，Rust 中使用 `mhgu_sdk`。包为 `no_std`；宿主工具可以使用 `MotionId` 等值类型，ARM32 小端目标还提供运行时绑定。

风格插件需要安装 [mhgu-sdk.nro](../../plugins/mhgu-sdk-runtime/README.md)。Cargo 依赖提供 Rust 类型和调用接口，进程内的版本化服务由该 NRO 提供。运行时可先于或晚于内容加载。

库与运行时的依赖和默认行为须符合 [SDK 职责边界](../../docs/development.md#sdk-职责边界)。新增接口前按[服务粒度](../../docs/development.md#服务粒度)判断能否用普通 Rust 接口或已有服务承载。

| 文档 | 适用场景 |
| --- | --- |
| [任务猎人与多实例](../../plugins/mhgu-sdk-runtime/docs/hunter-party.md) | 用 `hunter::party` 查询玩家、远端和模拟猎人，预约任务装备并按猎人隔离状态 |
| [猎人交互](docs/scene.md#猎人交互) | 用 `hunter::interaction` 分别登记动态地面和远端搬运识别，使用 [`FieldCarry`](docs/scene.md#场内搬运) 控制搬运动作 |
| [场景与怪物查询](docs/scene.md) | 通过 `Scene::current()` 区分任务、村庄和集会所，读取怪物快照，以及使用 `character::Character` / `hunter::Hunter` 借用活体 `uFestaChar` 角色 |
| [输入、动作与联机](docs/style.md) | [猎人控制器组](docs/style.md#猎人控制器组)、风格注册、命令、猎人移动、装载、顶层 `particle`/`sound`/`archive` 与远端回放 |
| [碰撞与结算](docs/combat.md) | [猎人攻击结算](docs/combat.md#猎人攻击结算)、部位优先级、接触、停顿、防御、受制和伤害 |
| [装备与素材](docs/equipment.md) | [装备管理服务](docs/equipment.md#装备管理服务)、武器类型、模型、道具、特效模板和数值词条 |
| [怪物、任务与地图](docs/monsters.md) | 物种、地形校正、双层动作、资源槽、活动对象、EMC、[受击与承载](docs/monsters.md#受击与承载)、任务演出、异常与报酬 |
| [迁移指南](docs/migration.md) | 仍保留 `#[deprecated]` 转调的[猎人攻击](docs/migration.md#猎人攻击结算迁移)、[装备管理](docs/migration.md#装备管理迁移)与[活体角色/顶层模块](docs/migration.md#活体角色与顶层公共模块迁移)替换表 |

## 用法与运行环境

[服务的实现和加载时机](../../plugins/mhgu-sdk-runtime/README.md) · [注册与清单示例](../../plugins/mhgu-sdk-runtime/examples/README.md) · [新内容移植](../../docs/README.md)

接口定义以 [src/lib.rs](src/lib.rs) 导出的模块为准。选用具体入口前，先确认调用线程、借用期限、服务版本和缺省路径。
