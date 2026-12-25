# GU 扩展任务菜单 0.3.0


适用 GU 1.4、Forge 1.5 与支持 QuestManager read_romfs 的团队 SDK。
双端使用同一 ARM32 NRO；分类更改只写数据，无需重新编译。

## 玩家使用

进入原版村/集会所/G 位普通任务柜台，原版阶级入口仍然保持不变。
在对应原生星级选择页选择「扩展任务」，可继续按来源与星级进入原版任务列表。
原版任务列表不再重复展示已进入同一扩展任务快照的自定义任务。

选择「更多分类 / 分类设置」→「手动分配任务分类」→星级→任务→来源。
任务名称使用 GU 原生任务数据，读取不到才显示真实任务 ID；每页最多六个任务，使用上一页/下一页。
选择「更多 / 恢复继承」可以选择其他来源，或清除本游戏保存的手动选择。
只有读回与提交均成功才显示「已保存」。存储挂载、版本、读取或写入失败时不修改本次菜单的手动选择。

覆盖五个 GU 原生普通任务家族：村下位★1–6、村上位★7–10、集会所下位★1–3、上位★4–7、G1–4。
只纳入实际注册、原生判断已解锁可见，并出现在当前柜台普通类别的数据。
紧急任务、活动、特殊许可等独立特殊列表仍保留原生路径、不被本版本隐藏；不会让未覆盖任务消失。
不更改原版任务详情、接受、解锁、结算或角色存档格式。

## 作者直接声明（推荐）

在 MOD 的资源目录中，为每个实际注册任务提供：

    romfs/nativeNX/table/quest-category/11954851.json

内容：

    {"source":"Frontier"}

所有分类可选：

| source | 游戏显示 |
|---|---|
| Frontier | 边境 |
| Explorer | 探索 |
| 4G | 怪物猎人 4G |
| Online | 怪物猎人 Online |
| Sunbreak | 曙光 |
| Original | 原创任务 |
| Other | 其他来源 |

没有任何编号推断或固定编号例外。未声明、未手动选择即为「未分类」，不是显式 Other。
实际任务 ID 为十进制注册编号，必须 >= 10000000（SDK 自定义任务边界，不是来源规则）。
作者只声明自己实际拥有的任务 ID；Switch 资源合并时同一 ID 的不同声明产生路径冲突，不能静默覆盖。

如果使用管理器，可在 MOD 根目录（romfs 同级）另提供 quest-category.json：

    {"default":"Frontier","quests":{"27012345":"Original","27012346":"Frontier"}}

其中 default 仅用于该 MOD 真实拥有的任务，逐任务值优先于 default。管理器仅为缺少直接声明的明确作者数据生成独立 generated-v2 声明。
不使用管理器时，根目录文件不会被游戏直接读取，请使用每任务 JSON。

## 规则及存储

严格按以下优先级选择：

1. 游戏内手动分类：Forge savedata 私有双代文件 gu-quest-manager-categories.0.json / gu-quest-manager-categories.1.json；账户存档挂载范围内共用，独立于角色槽。
2. 管理器里玩家明确选择：nativeNX/gu-quest-manager/quest-categories.json。
3. 作者直接声明：nativeNX/table/quest-category/<id>.json。
4. 管理器仅从明确作者根声明生成：nativeNX/gu-quest-manager/generated-v2/<id>.json。
5. 未分类。

0.2.0 旧 generated/（含历史编号猜测）一律不读取。游戏内清除选择恢复下面的继承来源，而非强制把任务设为 Other。
两代独立存档均有版本、代数和 CRC32；只覆盖非活动代，写 flush、逐字节回读再 commit。失败时尽可能撤销非活动代。
管理器不覆盖游戏内保存文件，也不尝试直接修改 GU 角色存档。游戏内手动分类不自动跨 PC/Switch 复制。

## 安装与回退

- PC：mods/9-gu-quest-manager/romfs/nativeNX/plugins/gu_quest_manager.nro
- Switch：atmosphere/contents/0100770008DD8000/romfs/nativeNX/plugins/gu_quest_manager.nro
- 构建后按目标平台将 NRO 放入上述路径。替换前退出游戏并备份旧 NRO。
- 回退仅需恢复旧 NRO；游戏内新选择的独立私有文件由旧版忽略，删除它们会清除当前游戏内分类。
- 本次只做离线构建与静态回读。原生 UI、名称显示、实际存档挂载/提交和重启后的继承须在 PC/Switch 实机验收。

## 构建

在 plugins/gu-quest-manager 目录使用团队 Forge 工具链运行 cargo forge build --release。
Cargo.toml 指向仓库内 crates/mhgu-sdk；适配 QST5 并兼容 QST4 的 read_romfs。
私有保存 I/O 复用团队 mhgu-mods/plugins/mhgu-sdk-runtime/src/save/fs.rs 的 GU 1.4 nn::fs ABI（Forge 保存挂载接口）。
源码、分类描述及 NRO 均不需要包含原版游戏资源。

## 来源与许可

本目录来自冻树维护的 [MHGU Frontier Porting Kit](https://github.com/ds1556648768-ux/MHGU-Frontier-Porting-Kit) 项目线，采用 GU 扩展任务菜单 0.3.0 的本地源码。权利人对本次提交中有权授权的原创代码、配置与文档另行授予 [MIT 许可](LICENSE)。原仓库许可保持不变。第三方内容沿用原许可，游戏素材不在授权范围内。
