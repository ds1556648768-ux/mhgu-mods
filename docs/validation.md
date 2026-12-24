# 回归与交付验收

[开发文档](README.md) · [环境与成品目录](build.md) · [武器验收](porting/weapons.md#5-按功能验收) · [怪物验收](porting/monsters.md#按功能验收)

从改动会影响的路径选择最小有效回归。单个速度、距离或计时参数可直接构建并复现目标动作。资源格式或共用入口改变时，增加既有内容的兼容性检查。下表链接到实际脚本，专用输入和执行顺序见对应插件首页。

## 选择检查

| 影响范围 | 从这里检查 | 观察结果 |
| --- | --- | --- |
| 猎人伤害事件与浮字 | [实用插件验证](../plugins/mhgu-utilities/README.md#验证) · [成品回放](../plugins/mhgu-utilities/tests/verify_damage_numbers.py) | 原生结算、同帧多段、会心、部位回调共存、队友默认关闭、密集排版和淡出 |
| 猎人攻击结算链 | [阶段与部位回放](../plugins/mhgu-sdk-runtime/tests/verify_hit_lifecycle.py) · [接口迁移](../crates/mhgu-sdk/docs/migration.md#猎人攻击结算迁移) | 原生顺序、最佳斩击与打击肉质、最高眩晕系数、禁用和越界、共享碰撞数据只读、原版双刀逐轮去重、旧回调、零伤害、遍历前和会心阶段的嵌套命中、直接伤害与归属 |
| 风格近战的斩打判定 | [原表对照](../tools/mhfz-weapon-port/README.md#武器的斩打权重) · [肉质回放](../plugins/mhgu-sdk-runtime/tests/verify_strike_hitzones.py) · [磁斩锤](../plugins/magnet-spike/tests/verify_battle.py) · [穿龙棍](../plugins/tonfa/tests/verify_port.py) | 原版大剑和大锤对照、八把武器的斩打权重、剑盾双槽、弱点特效、部位与眩晕积蓄、两种磁缚终结、独立波、固定炮击和队友换装 |
| 场景与只读怪物查询 | [场景回放](../plugins/mhgu-sdk-runtime/tests/verify_scene.py) · [独立模组示例](../crates/mhgu-sdk/docs/scene.md#验证) | SDK 单独加载、示例先后加载、任务与村庄及集会所切换、原生与扩展物种、跨区和槽位复用、非游戏线程拒绝 |
| 冲刺与坡面姿态 | [坡面姿态](../plugins/mhgu-sdk-runtime/tests/verify_slope.py) · [刹停再冲刺](../plugins/mhgu-sdk-runtime/tests/verify_sprint_restart.py) | 在 24° 斜坡上分别沿坡、横坡检查俯仰和侧倾。核对九把武器的冲刺与刹停、待机和普通攻击，以及原生大剑对照 |
| 风格登记、手册、预读 | [共用武器验收](../plugins/mhgu-sdk-runtime/tests/verify_weapon_styles.py) | 八个成员的控制器与攻击回调各登记一次、SDK 最先或居中或最后加载、两个手册入口、动作库、声音、形状、粒子与 HUD |
| 猎人交互 | [交互服务回放](../plugins/mhgu-sdk-runtime/tests/verify_hunter_interaction.py) · [动态地面](../plugins/em090-dalamadur/tests/verify_walk.py) · [果实搬运](../plugins/em007_11-varusaburosu/tests/verify_port.py) | 用含蛇王龙和炎角龙的整合包验证六种加载顺序、独立启用、重复登记与首个有效回调。分别复测蛇背承载、远端搬运和 11 种原生道具 |
| 探险武器 | [爆速斧回放](../plugins/accel-axe/tests/verify_port.py) | XR 成品与手册、预读、交易与旧编号、动作和双槽。加 `--all-weapons` 检查两组九个成员的混合加载 |
| 褪色者 | [成品回放](../plugins/tarnished/tests/verify_port.py) · [动作值](../plugins/tarnished/README.md#动作值) · [逐招帧表](../plugins/tarnished/docs/implementation.md#动作与判定) | 碎星大剑的实装词条、同类换装、双剑预览、两套猎人骨架、持刀步幅、九招的派生和收招时点、按镜头方向全向翻滚、普通抗硬直与到期、重攻击蓄力、唤星起手防御、大小怪物吸引与地形阻挡、面板攻击力变化、固定伤害、冲击波逐目标选择相交部位中最高的眩晕系数、部位眩晕、左右剑独立命中、场景冲击波定点与三段去重、队友动作。加 `--all-weapons` 复测十个控制器混合加载和临时合包 |
| 输入和方向 | [快捷键](../plugins/mhgu-sdk-runtime/tests/verify_chat_shortcut.py) · [方向类型](../plugins/mhgu-sdk-runtime/tests/verify_direction_type.py) · [拔刀](../plugins/mhgu-sdk-runtime/tests/verify_draw_attacks.py) | 交换布局、按住与补键、回中、实际接受的请求和朝向 |
| 任务猎人多实例 | [四槽回放](../plugins/mhgu-sdk-runtime/tests/verify_hunter_party.py) · [外部插件](../plugins/mhgu-sdk-runtime/tests/hunter_party_probe.rs) | 两种加载顺序、原生武器与风格、装备预约、同时输入、控制器与碰撞、镜头、HUD、发包边界和同址重建 |
| 猎人控制器组 | [多组接管](../plugins/mhgu-sdk-runtime/tests/verify_controllers.py)，加 `--example <NRO>` 可检查[独立插件](../plugins/mhgu-sdk-runtime/examples/plugins/controller.rs)的两种加载顺序 | SDK 单独加载、八个成品暂停与恢复、同组换成员、优先级、非栈顶失效、起播失败、原生恢复、退场、队友隔离与增量包 |
| 公共动作与狩技 | [受身](../plugins/mhgu-sdk-runtime/tests/verify_ground_recovery.py) · [攀爬](../plugins/mhgu-sdk-runtime/tests/verify_climbing.py) · [弹刀](../plugins/mhgu-sdk-runtime/tests/verify_deflection.py) · [狩技](../plugins/mhgu-sdk-runtime/tests/verify_weapon_arts.py) | 退出条件、控制权交还、公共动作不被误接管 |
| Elden Ring 资源路径 | [发行版归档索引](../tools/eldenring-resource/README.md#发行版归档索引) · [容器测试](../tools/eldenring-resource/tests/archives.rs) · [玩家包查询](../plugins/tarnished/docs/implementation.md#验收) | 核对签名封装、BHD5 目录往返、按桶查询、附加表、缺省长度与 BDT 边界。检查展开文件优先级、嵌套 DCX 和 BND4 子目录。单个条目损坏时，其他可读条目仍应可用 |
| Elden Ring 动作资源 | [合成测试和样本检查](../tools/eldenring-resource/README.md#验证) · [inspect --sample](../tools/eldenring-resource/examples/inspect.rs) | 对比容器、TAE 参数、样条块的原始字节。检查首尾帧、跨块衔接、旋转归一化和根运动，使用[骨架绑定](../tools/eldenring-resource/README.md#逐帧采样)复核骨骼和浮点槽映射。损坏输入应返回对应的[错误变体与原因](../tools/eldenring-resource/README.md#错误处理) |
| Elden Ring 猎人动作 | [重定向与 LMT 回读](../tools/eldenring-motion-port/README.md#验证) · [合成骨架测试](../tools/eldenring-motion-port/tests/motion.rs) | 分别用男女身体核对左右关节、腿长换算、根位移和转身。检查循环点的姿势差、支撑期脚踝偏差和逐帧回读误差。实机另查动作衔接和装备挂点 |
| Elden Ring 角色资源包 | [源格式测试](../tools/eldenring-resource/tests/assets.rs) · [联包测试](../tools/eldenring-motion-port/tests/pack.rs) · [配置示例](../tools/eldenring-motion-port/assets.toml) | 核对多流顶点、三角带、材质和贴图引用、挂点、FXR 采样、音频采样率及请求号。按 60 Hz 左闭右开区间回读 HTS 组和 TAE 事件。游戏内另查渲染、音频路由、出招时序与命中 |
| 边境粒子光照 | [光照与染色回放](../tools/tests/verify_frontier_lighting.py) · [极吼地裂](../plugins/em057_11-howling-zinogre/docs/presentation.md#地裂与碎岩) | [构建所需插件](../tools/mhfz-resource/README.md#粒子转换与换模验证)后检查受光层的场景光源组。用六组地裂的成品 EFL 执行 GU 选光，核对顶点 RGB 和 Alpha |
| 边境特效透明度 | [整合包检查](../tools/tests/verify_packed_release.py) · [霸种翼膜](../plugins/em110-supremacy-doragyurosu/docs/research.md#身体材质与部位显隐) · [极吼背光](../plugins/em057_11-howling-zinogre/docs/validation.md#常驻背光) · [红莲发光](../plugins/em111-voljang/docs/research.md#4-身体模型显隐表与发光材质) | 检查 `effect\frontier_*` 粒子材质的颜色与透明度通道。附着在身体上的发光层和翼膜另查本体材质与阶段贴图 |
| 声音、粒子与材质 | [资源](../plugins/great-sword-extreme/tests/verify_assets.py) · [原生粒子](../plugins/great-sword-extreme/tests/verify_native_fx.py) · [材质](../plugins/great-sword-extreme/tests/verify_native_material.py) | 资源引用、曲线、实际绘制参数和停止时机。亮度、遮挡与听感留给实机 |
| 私有音效并发 | [整合包](../tools/tests/verify_packed_release.py) · [GU 原生函数回放](../tools/tests/verify_sound_limits.py) · [运行方法](reference/sound-requests.md#验证) | 查表、程序与音区、同角色和跨角色、跨库、变上限、优先级保护和停声。用爆速斧 `--sound-only` 复查本地、远端和退场。另按正常速度实测[炎角龙长吼](../plugins/em007_11-varusaburosu/docs/research.md#开场与重燃)的实际采样数 |
| 粒子库生命周期 | [引用计数回放](../plugins/mhgu-sdk-runtime/tests/verify_particle_bank.py) · [怪物成品目录](../tools/mhfz-monster-port/README.md#验证转换结果) | 检查 PEL 临时引用、共享句柄、部分发射失败、怪物先退场、最后一个粒子释放和常驻预载缓存 |
| 边境粒子换模与子发射器 | [逐帧换模对照](../tools/tests/verify_frontier_mesh_tracks.py) · [极吼场景回放](../plugins/em057_11-howling-zinogre/tests/verify_identity.py) · [电罩和雷球](../plugins/em057_11-howling-zinogre/tests/verify_thunderbugs.py) | 先构建 SDK、大剑、穿龙棍、斩斧和极吼。按 Vita 选模结果核对 GU 每帧提交，检查换模时的空帧、重叠、再次出生时的取样和宽定义随机偏差。电罩与四肢电光另查各子轨的延迟、挂点和回收 |
| 物种、选招和攻击 | [物种变种](../plugins/mhgu-sdk-runtime/tests/verify_species_variants.py) · [EMC](../plugins/mhgu-sdk-runtime/tests/verify_monster_emc.py) · [采集点、动作包、BGM、查询与析构](../plugins/mhgu-sdk-runtime/tests/verify_bgm_and_query.py) · [分段扫掠](../plugins/mhgu-sdk-runtime/tests/verify_world_sweep.py) · [红莲狮子](../plugins/em111-voljang/README.md#验证) · [狱狼龙](../plugins/em057_01-stygian-zinogre/README.md#验收) · [蛇王龙与蛇帝龙](../plugins/em090-dalamadur/README.md#验证) | 同族隔离、地形校正开关、模型矩阵与收招衔接、命令续行、采集槽位复用、动作包过滤、物种 EMC `0x6F` 查询、自定义战斗 BGM、析构回调清理、跨刻弹道、序号去重。另跑该怪物的任务与战斗用例 |
| 炎角龙 | [插件验收](../plugins/em007_11-varusaburosu/README.md#验证) · [Vita 对照](../plugins/em007_11-varusaburosu/tests/verify_vita.py) · [GU 行为](../plugins/em007_11-varusaburosu/tests/verify_port.py) · [切断和剥取](../plugins/em007_11-varusaburosu/tests/verify_tail.py) | 核对三档任务、手动搬运、抢球转向、接力与换主控。超时只由主控扣实际最大体力的 10%，向下取整、至少留 1 点。检查吞果、火圈、播种、双角、断尾和分级素材入袋。用两档体型复测火焰姿态、翼膜深度和独立音效入队 |
| 地图、任务和物品 | [地图](../plugins/mhgu-sdk-runtime/tests/verify_stage.py) · [千剑山](../plugins/mh4u-maps/tests/verify_m60.py) · [任务](../plugins/mhgu-sdk-runtime/tests/verify_quest_registry.py) · [任务上限](../plugins/mhgu-sdk-runtime/tests/verify_quest_limits.py) · [物品](../plugins/mhgu-sdk-runtime/tests/verify_item_registry.py) · [物种报酬](../plugins/mhgu-sdk-runtime/tests/verify_monster_rewards.py) · [报酬工具](../tools/tests/test_monster_rewards.py) | 缺依赖、原版保护、可破坏地貌与舞台帧回调、预加载/柜台/紧急/二名/存档上限与翻页、结算越界防护、物种破坏/捕获报酬与两种加载顺序、目标与报酬、回程和重入 |
| 装备、预设、词条 | [管理服务](../plugins/mhgu-sdk-runtime/tests/verify_equipment_manager.py) · [登记](../plugins/mhgu-sdk-runtime/tests/verify_equipment_registry.py) · [派生](../plugins/mhgu-sdk-runtime/tests/verify_weapon_derivation.py) · [特效](../plugins/mhgu-sdk-runtime/tests/verify_equipment_effects.py) · [词条](../plugins/mhgu-sdk-runtime/tests/verify_equipment_traits.py) | 七个槽位、幻化和实际穿戴、两种加载顺序、旧接口、空清单、重复与非法行、模型分配、实例查询和回调重入 |
| 武器全局 ID | [原生详情页](../plugins/mhgu-sdk-runtime/tests/verify_weapon_views.py) · [ARM32 回放](../plugins/mhgu-sdk-runtime/tests/verify_weapon_ids.py) · [跨类别换装挂点](../plugins/mhgu-sdk-runtime/tests/verify_weapon_sockets.py) · [打包检查](../tools/tests/test_weapon_ids.py) | 等级、弹量和弓蓄力箭，14 类原生武器的主副手、收刀姿势和切回原版，单类超过 255 款、同低字节、工房复核、组合与名片、定向同步。加 `--previous-sdk "$OLD_SDK_NRO"` 用旧版回读模拟存档与广播 |
| 高编号原生装备 | [专用面板](../plugins/mhgu-sdk-runtime/tests/verify_weapon_views.py) · [实例参数](../plugins/mhgu-sdk-runtime/tests/verify_weapon_parameters.py) · [模型与动作](../plugins/mhgu-sdk-runtime/tests/verify_weapon_projection.py) · [双端资料](../plugins/mhgu-sdk-runtime/tests/verify_weapon_profiles.py) | 从仓库根目录设 `MHGU_ROMFS` 指向本机 GU 数据根目录，使用含 Unicorn 的 Python。验证属性页与工房对比、内藏弹空槽与数量、速射和蹲射、弓瓶和蓄力箭、弩改装、养虫、换虫、首次 V3 保存与回滚，14 类动作库、斩斧选片、具名角色的 GU 编解码与出发。画面、网格骨骼和真实联机另验 |
| 边境武器与工房 | [磁斩锤](../plugins/magnet-spike/tests/verify_magnet_spike.py) · [边境名剑](../plugins/frontier-equipment/tests/verify_relics.py) · [名剑特效](../plugins/frontier-equipment/tests/verify_effects.py) · [穿龙棍](../plugins/tonfa/tests/verify_port.py) · [选料](../plugins/magnet-spike/tests/verify_smithy_points.py) · [精确斩味](../plugins/tonfa/tests/verify_sharpness.py) | 核对两把磁斩锤和两把穿龙棍的注册、生产与同名强化。检查 16 款原生名剑的关键素材、售价、25 次强化与派生、存档、终强斩味、收拔刀光效和大剑蓄力。选料和精确斩味回放只在内存中添加测试配方与斩味。选料回放用 `MHGU_ROMFS` 读取 GU 表，覆盖固定预留、大库存、32 种上限、素材位阶与确认时母级变化 |
| 交易与存档 | [道具箱](../plugins/mhgu-sdk-runtime/tests/verify_item_box.py) · [装备箱和装备组合](../plugins/mhgu-sdk-runtime/tests/verify_equipment_box.py) · [占位装备穿戴](../plugins/mhgu-sdk-runtime/tests/verify_missing_equipment.py) · [菜单](../plugins/great-sword-extreme/tests/verify_menu.py) · [同类武器列表](../plugins/mhgu-sdk-runtime/tests/verify_weapon_catalogue.py) · [商店与工房](../plugins/great-sword-extreme/tests/verify_trade.py) · [防具兼容](../plugins/mhgu-sdk-runtime/tests/verify_armor_switch.py) | 购买和生产同页混排、预览与结算分流、工房与装备管理共用格位、跨页同款武器强化、原生格写回、缺定义占位、穿戴回退、末尾排序、恢复和出售、按 ID 跨页扣料及回滚、取消、库存满、写入失败、角色切换、保存退出后再读取、跨武器和风格的狩技与 SP 记忆、组合优先 |
| 联机与跨区 | [大剑与双剑](../plugins/mhgu-sdk-runtime/tests/verify_gs_db_multiplayer.py) · [片手与铳枪](../plugins/mhgu-sdk-runtime/tests/verify_sns_gl_multiplayer.py) · [收刀](../plugins/mhgu-sdk-runtime/tests/verify_sheathe_multiplayer.py) · [集会所模型](../plugins/magnet-spike/tests/verify_lobby_model.py) | 收发两端、命中归属、重复事件、队友槽复用。双机表现另测 |
| 合包与升级 | [组装与校验命令](build.md#整合包与归档) · [验证脚本](../tools/tests/verify_packed_release.py) | 开发资源完整、共享引用正确、归档解压后一致、安装目录无旧版混用 |

## 共用入口验收

1. **SDK 单独加载**。用原生装备、物种或任务走同一入口，确认输入、碰撞、解锁和保存仍走原生路径。
2. **内容登记**。用同一批产物比较运行时先加载和最后加载。登记只生效一次。用匹配和不匹配对象各运行一次。
3. **清理与重入**。重复切换风格、角色、区域或任务。留意预加载资源、命中序号、计时、远端槽与模型引用。
4. **故障分支**。选择缺文件、无效清单、注册失败、中断或旧版本中的相关情形，验证能诊断且不污染其他对象。

## 定位失败阶段

| 症状 | 第一处要比对的证据 |
| --- | --- |
| 修改后表现不变 | [安装目录](build.md#安装和确认)与本次 `dist` 的文件内容，运行时实际启用的版本与重复目录 |
| 能加载 NRO 但没有内容 | 就绪回调、服务版本、登记结果、装备或物种是否匹配、任务依赖 |
| ARC 成功却缺动作 | 制作时选择的 PAC、MOT 空槽、绑定、EMC 或动作程序、运行时实际请求 |
| 判定正常但模型或音画不对 | 从本帧发射器或音轨事件，追到具体材质与波形、挂点、绘制和发声请求 |
| 只在下一场或联机复现 | 记录上一场退出原因、任务与集会所对象交接、双方文件版本、模拟权和旧对象残留 |

武器的典型故障见[共用排查](troubleshooting.md)。特定招式和物种的证据从[插件索引](../plugins/README.md)进入。

## 验收记录

在对应插件的开发文档或交付说明中填写。把“未执行”和“已验证失败”分开记录。每条结果附可复现的证据，不适用时说明原因。

```text
对象与版本    插件、目标 ID、提交、源资源版本、GU 版本
原版依据      函数、表行、触发条件、帧与预期行为
构建          命令、目标、成品路径、资源绑定或哈希
离线          输入文件、脚本、正例与反例、实际值
安装          目录与成品比对、运行时版本、启用的依赖
实机          任务和区域、角色状态、站位、输入、持续时间、结果
双机          双方版本、房主、控制权、入退场顺序、双方观察
差异与遗留    有意适配、失败项、未覆盖场景及下一次复现步骤
```

例如验证“收招后突然掉头”，需要记录是哪一招、目标方位、交接前后两帧的朝向和后续动作。静态表匹配、离线选招通过、安装文件一致分别回答不同问题，均不能代替任务内复现。
