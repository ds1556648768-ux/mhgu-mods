# 开发指引

[文档导航](README.md) · [本地环境与打包](build.md) · [编号约定](content-ids.md) · [回归与交付](validation.md)

## 先确定改动范围

| 需求 | 修改位置 | 核对依据 |
| --- | --- | --- |
| 识别原文件的新记录或编码目标资源 | [边境](../tools/mhfz-resource/README.md)、[探险](../tools/mhxr-resource/README.md)、[4U](../tools/mh4u-resource/README.md)、[Elden Ring](../tools/eldenring-resource/README.md) 与 [GU 格式](../crates/mhgu-resource/src) | 原表字段、边界、空槽、解包后逐项比对 |
| 将共用表转换成可加载的内容 | [武器](../tools/mhfz-weapon-port/README.md)、[怪物](../tools/mhfz-monster-port/README.md)、[场地](../tools/mhfz-stage-port/README.md)工具 | 同格式至少对照一个既有样本，确认旧成品是否变化 |
| 转换 MHXR 资源、复用探险动作与粒子 | [mhxr-weapon-port](../tools/mhxr-weapon-port/README.md) 与 [mhxr-sdk](../crates/mhxr-sdk/README.md) | 动作库、发生器遮罩、挂点、私有资源与控制器生命周期 |
| 将 Elden Ring 人形 HKX 转成猎人 LMT | [eldenring-motion-port](../tools/eldenring-motion-port/README.md) 与 [GU 骨架表](../crates/mhgu-resource/src/model/skeleton.rs) | 骨骼绑定、GU 逻辑骨号、根位移、循环接缝、锁脚和编码误差 |
| 将 Elden Ring 模型、贴图、特效、音频和攻击表与动作联包 | [配套格式与查询入口](../tools/eldenring-resource/README.md#模型与事件关联) · [pack](../tools/eldenring-motion-port/README.md#生成资源包) · [GU 模型粒子](../crates/mhgu-resource/src/particle.rs) | 源字段解释放资源库。骨骼、材质与事件映射放转换器。共用的 GU 格式写入放 mhgu-resource。按槽号、挂点、粒子选择器、音效请求和 HTS 组核对索引 |
| 为同一武器类型绑定不同招式 | [褪色者](../plugins/tarnished/docs/implementation.md#装备词条) · [动作集](../plugins/tarnished/src/moveset.rs) | 核对实装词条、展示挂点、换装中断、空词条和多人动作归属 |
| 复用 MHF-Z 时钟、事件、渲染与物种注册 | [mhfz-sdk](../crates/mhfz-sdk/README.md) | 源逻辑刻、跨帧行为、资源归属与登记条件 |
| 某个招式的条件、某个变种的专表、实际产出 | [内容插件](../plugins/README.md)的构建入口、配置或运行时 | 原生调用链、实际加载的变种、插件的移植取舍 |
| 扩展 GU 的通用能力 | [mhgu-sdk](../crates/mhgu-sdk/README.md) 和 [mhgu-sdk-runtime](../plugins/mhgu-sdk-runtime/README.md) | [服务粒度](#服务粒度)、服务版本、默认路径、注册路径、加载顺序 |

同一事实只维护一处。文件能给出字段和映射时，由解析器读取。原生函数按物种或战斗状态决定的分支，由插件按调用条件实现。任务平衡、剥取与主报酬等有意选择写入对应内容清单。新增配置前，先回答“换一个资源包，这个值还能从同一张表读到吗”。

## 资源工具分层

更新已有工具调用、Cargo 路径或怪物配置时，按[资源转换器迁移指南](porting/resource-migration.md)核对调用方和转换产物。

`tools/<系列>-resource` 负责源格式解析和跨内容复用的转换。`tools/<系列>-<类型>-port` 选择资源、适配骨架与行为、分配槽位并组装成品。各类型的转换器直接依赖系列资源库。新增共用能力时放入对应库，避免一个转换器引用另一个转换器的可执行包或内部目录。

[monster-port](../tools/monster-port/README.md) 定义跨系列怪物清单。系列转换器解析 `source`，优先从输入资源推导字段。GU 文件的通用读写放在 [mhgu-resource](../crates/mhgu-resource)。

## SDK 职责边界

边境插件依赖 `mhfz-sdk`，探险插件依赖 `mhxr-sdk`，两者分别依赖 `mhgu-sdk`。内容可直接使用 GU SDK。`mhgu-sdk` 和 `mhgu-sdk-runtime` 只提供 GU 原生绑定、数据和通用扩展机制。

1. **独立构建**。两者不直接或间接依赖边境库、探险库、内容插件、移植资源、路径或其他游戏规则。
2. **原生回退**。未注册、未配置或无匹配对象时，保留 GU 原有输入、动作、伤害、资源与存档行为。
3. **显式启用**。时钟、倍率、阈值、粒子绘制、命名空间和归档清单由内容方提供。优先用已有服务的注册和提交接口。
4. **验证两条路径**。改动共用入口后，先单独加载 SDK，再启用匹配内容。复测不匹配的原生对象、两种加载顺序和退出后的清理。见[共用入口验收](validation.md#共用入口验收)。

### 服务粒度

新增 SDK 接口时，先判断哪些信息需要跨 NRO 传递。内容插件能自行完成的判断留在插件里。只需复用计算或封装 GU 调用时，优先提供普通 Rust 函数或类型。

需要跨 NRO 协作时，按职责、使用方和生命周期划分[版本化服务](../crates/mhgu-sdk/src/service.rs)。相关能力优先复用现有注册描述符、函数表或提交参数。避免按回调、策略或原生挂钩逐个建服务，也避免为减少服务数量而合并无关接口。

- **共用入口**。同一结算阶段的不同选择规则适合共用一个策略。例如[猎人攻击结算](../crates/mhgu-sdk/docs/combat.md#猎人攻击结算)用提交参数选择最佳斩击肉质、打击肉质或眩晕系数，仅在需要动态选择时登记回调。共用服务仍可按需启用各项能力，例如[猎人交互](../crates/mhgu-sdk/src/hunter/interaction.rs)分别登记动态地面和远端搬运识别。
- **独立发布**。当调用方需要单独探测可选能力、资源有独立的初始化与清理时机，或合并会迫使无关插件同步升级时，可以新增服务。例如[世界攻击的半径调整](../plugins/mhgu-sdk-runtime/docs/monsters.md#世界攻击与扫掠)单独发布，保留了原函数表布局。

每个独立服务都要维护注册、版本和回归用例。选择独立发布时，在改动说明中简述现有入口的局限和拆分的收益即可。扩展已有服务时，若函数签名或描述符布局发生不兼容变化，按[实现与生命周期](#实现与生命周期)升级 ABI。

## 调查原生入口

先查本地 `research/mhfz/out/`、`research/mhgu/out/` 的 `function_list.txt`、`decompiled.c` 和转换器解析值。记录平台、版本、函数地址、调用者、目录索引、行宽、字段单位和触发条件。反编译无法确认跳转、虚表目标或浮点传参时再查对应指令。区分文件偏移、运行时指针与 GU 相对地址。

```sh
rg -n 'func-address: 0x2b72d4' research/mhgu/out/decompiled.c
rg -n 'func-address: 0x81001712' research/mhfz/out/decompiled.c
```

追踪一次真实调用，记录“输入状态 → 选中哪个表项 → 引擎收到什么 → 何时退出”。再选一个不满足条件的反例。仅在文件里找到编号，尚不能说明某个变种或招式会调用它。

## 实现与生命周期

- 在游戏线程的回调内使用活对象与借用句柄。长期由引擎读取的描述符和表使用常驻存储。读取任务字段前区分集会所与任务猎人，角色交接时不要解引用失效对象。
- 原生内存读写、ABI 和桥接留在 GU SDK 与运行时。新增接口优先接收值或受检查的借用句柄。时机敏感的参数由内容提供，运行时在正确的原生阶段提交。
- 内容通过对应的 `when_ready` 注册。登记成功后再绑定后续服务，避免重复挂接。已发布的函数签名或布局不兼容时分配新版本，并一起构建运行时与使用方。

## 文档同步

| 信息变化 | 唯一维护位置 |
| --- | --- |
| 玩家按键、派生、槽位、可见机制 | 插件 README，玩家操作同步进本插件 `src/manual.txt`。游戏内只放操作表与简短提示 |
| 单个插件的逆向地址、阶段表、适配差异、复现步骤 | `plugins/<插件>/docs/`。从本插件首页链接，通用流程只引用实例 |
| 通用移植步骤、阶段门槛与复用经验 | [移植流程](README.md#从需求到交付)与[共用排查](troubleshooting.md) |
| SDK 契约、运行时派发、数据格式及参数 | 各自模块的 README 和 `docs/`。链接真实声明、入口和测试文件 |
| 交付范围与未完成验证 | [验收记录](validation.md#验收记录)、[问题索引](known-issues.md)和发布时的[更新日志](../CHANGELOG.md) |

修改前读本页和对应插件首页。交付前复核文件名、命令参数、链接锚点和验收覆盖，移除失效入口。手册改动需重建对应 NRO 并检查两个游戏入口。示例从仓库根目录运行，路径使用相对路径或环境变量。游戏数据、离线导出、临时存档、日志和构建产物只留在本地。
