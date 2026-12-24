# 开发文档

[项目首页](../README.md) · [插件索引](../plugins/README.md) · [待验证问题](known-issues.md)

## 从需求到交付

| 当前要做的事 | 阅读顺序 | 完成时应有 |
| --- | --- | --- |
| 第一次运行 | [准备环境](build.md#本地输入和构建) → [构建一个插件](build.md#单插件构建) | 能加载的一份 SDK 和匹配的内容目录 |
| 确认实现放在哪里 | [职责边界](development.md#sdk-职责边界) → [编号与清单](content-ids.md) | 源数据、转换器、插件和 SDK 各自负责的部分 |
| 分配武器装备编号 | [现行号段](content-ids.md) → [武器装备 ID 扩容方案](design/weapon-equipment-ids.md) | 保留历史身份，核对全局 ID、旧存档和混合房间回退 |
| 移植新内容 | [武器](porting/weapons.md) · [怪物](porting/monsters.md) · [地图与任务](porting/maps-and-quests.md) · [装备与道具](porting/equipment.md) | 每阶段的源证据、构建产物和验收记录 |
| 排查故障 | [通用定位](validation.md#定位失败阶段) → [武器与共享入口](troubleshooting.md) 或 [具体插件](../plugins/README.md) | 可复现的输入、首次出现偏差的步骤和回归用例 |
| 准备交付 | [选择回归](validation.md) → [组装整合包](build.md#整合包与归档) → [安装和确认](build.md#安装和确认) → [文档同步](development.md#文档同步) | 可追溯到同一批文件的成品、安装核对与实测范围 |

## 查接口和原版依据

| 主题 | 实现与格式 | 调用与例子 |
| --- | --- | --- |
| GU 公共入口 | [Rust SDK](../crates/mhgu-sdk/README.md) · [Forge 运行时](../plugins/mhgu-sdk-runtime/README.md) | [扩展清单与回调示例](../plugins/mhgu-sdk-runtime/examples/README.md) |
| 边境动作、判定、表现 | [边境共用库](../crates/mhfz-sdk/README.md) · [资源库](../tools/mhfz-resource/README.md) · [武器转换器](../tools/mhfz-weapon-port/README.md) | [武器时钟、命令与表现](reference/weapon-runtime.md) |
| 私有音效 | [GU 请求、音区和声部上限](reference/sound-requests.md) | [边境武器与怪物](reference/sound-requests.md#边境) · [探险爆速斧](reference/sound-requests.md#探险) · [成品验证](reference/sound-requests.md#验证) |
| 探险武器、动作和特效 | [mhxr-sdk](../crates/mhxr-sdk/README.md) · [资源库](../tools/mhxr-resource/README.md) · [武器转换器](../tools/mhxr-weapon-port/README.md) | [爆速斧](../plugins/accel-axe/README.md) |
| Elden Ring 角色资源 | [资源库](../tools/eldenring-resource/README.md) · [虚拟文件系统](../tools/eldenring-resource/README.md#虚拟文件系统) · [TAE](../tools/eldenring-resource/src/tae/mod.rs) · [HKX](../tools/eldenring-resource/src/hkx/mod.rs) | [模型与事件关联](../tools/eldenring-resource/README.md#模型与事件关联) · [曲线解码与逐帧采样](../tools/eldenring-resource/README.md#逐帧采样) · [错误处理](../tools/eldenring-resource/README.md#错误处理) · [离线验证](../tools/eldenring-resource/README.md#验证) |
| Elden Ring 人形动作移植 | [猎人动作转换器](../tools/eldenring-motion-port/README.md) · [槽位示例](../tools/eldenring-motion-port/example.toml) | [骨骼映射](../tools/eldenring-motion-port/README.md#骨骼映射) · [根运动与锁脚](../tools/eldenring-motion-port/README.md#动作参数) · [LMT 回读](../tools/eldenring-motion-port/README.md#验证) |
| Elden Ring 资源包 | [生成 ARC 和事件索引](../tools/eldenring-motion-port/README.md#生成资源包) · [联包示例](../tools/eldenring-motion-port/assets.toml) | [模型和材质](../tools/eldenring-motion-port/README.md#模型和材质) · [特效和音效](../tools/eldenring-motion-port/README.md#特效和音效) · [攻击判定](../tools/eldenring-motion-port/README.md#攻击判定) |
| 褪色者与碎星大剑 | [玩家操作](../plugins/tarnished/README.md) · [装备词条](../plugins/tarnished/equipment.json) | [动作和判定](../plugins/tarnished/docs/implementation.md#动作与判定) · [成品回放](../plugins/tarnished/tests/verify_port.py) |
| MH4U 怪物与场地 | [资源库](../tools/mh4u-resource/README.md) · [怪物转换器](../tools/mh4u-monster-port/README.md) · [场地转换器](../tools/mh4u-stage-port/README.md) | [狱狼龙](../plugins/em057_01-stygian-zinogre/README.md) · [蛇王龙与蛇帝龙](../plugins/em090-dalamadur/README.md) · [千剑山地图](../plugins/mh4u-maps/README.md) |
| 升级已有资源转换流程 | [工具路径、库依赖与怪物清单迁移](porting/resource-migration.md) |
| 怪物资源 | [公共配置与多实体](../tools/monster-port/README.md) · [边境转换入口](../tools/mhfz-monster-port/README.md) · [模型与动作](../tools/mhfz-monster-port/docs/model.md) | [战斗与选招](../tools/mhfz-monster-port/docs/behavior.md) · [音效和特效](../tools/mhfz-monster-port/docs/presentation.md) · [剥取与报酬](../tools/mhfz-monster-port/docs/rewards.md) |
| 怪物脚本 | [MHF-Z 指令对照](reference/mhfz-monster-opcode-catalog.md) · [GU EMC 指令](reference/emc-opcode-catalog.md) | [EM 脚本与往返验证](../crates/mhgu-monster-dsl/README.md) |
| 场地、地图与任务 | [场地转换工具](../tools/mhfz-stage-port/README.md) · [任务打包器](../tools/frontier_monster.py) | [地图插件](../plugins/frontier-maps/README.md) · [任务登记](../plugins/mhgu-sdk-runtime/docs/monsters.md#地图与任务清单) |

具体武器的按键、物种招式、场地参数及其回放由各自插件维护。查某项内容时，从[插件目录](../plugins/README.md)进入即可。
