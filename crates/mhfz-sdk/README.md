# mhfz-sdk

极之型武器在 MHGU 1.4 中共用的 Frontier 动作与表现逻辑。武器插件提供各自的动作表、招式、阈值和资源路径。调用 GU 原生动作、地形、粒子、碰撞和声音时使用 [mhgu-sdk](../mhgu-sdk/README.md) 的引擎接口。

六种极之型风格通过 `Components::bind_multi_hits` 登记组件并声明支持[多实例](../../plugins/mhgu-sdk-runtime/docs/hunter-party.md)。独立扩展武器完成自身登记后调用 `party::enable_style`。翻滚朝向、精防命中与动作效果按当前猎人隔离，镜头震动只交给实际玩家。

| 模块 | 职责 |
| --- | --- |
| [weapon](src/weapon.rs) | `GROUP` 统一六种极之型风格和两种扩展武器的装备控制器身份。`controller` 组合每个成员的更新、暂停和退出回调，`Components::bind_hits` 在登记成功后绑定规则、[猎人攻击结算](../mhgu-sdk/docs/combat.md#猎人攻击结算)、斩打权重、预读、收刀、手册、联机回放与模型粒子。固定权重的武器用 `fixed_weights`，片手剑和磁斩锤在各自的动作程序中选择有效权重。`ground_facing` 供自由态起手读取 GU 行走方向，摇杆回中时保留当前朝向。 |
| [action](src/action.rs) | 按 Frontier 片段帧、混合与循环执行动作事件，缓冲派生请求。`hitzone_weights` 读取[武器的斩打权重](../../tools/mhfz-weapon-port/README.md#武器的斩打权重)。当前循环的动作帧门槛等混合结束才检查，即时和混合倒计时记录仍可在起手处理。`branch_at_press_time` 可按已记录的按键帧检查接收窗口，再按当前帧检查执行门槛。调用方接管已到执行帧的派生后，可用 `consume_branch` 清除缓冲。 |
| [combat](src/combat.rs) | 按 Frontier SDT 计算命中延迟和剩余有效帧，将攻击者停顿的源刻数换算成 GU 场景帧，并提供弹刀阈值、格挡和回避技能补正及受身判定。`GuardSuccessProtection` 统一按原版写入语义（取较大值或直接覆盖）在切入成功动作后的下一次源武器更新交付入场保护，`apply_guard_hitstop` 在 GP 卡肉期间暂停无敌倒计时。 |
| [feedback](src/feedback.rs) | 按 Frontier 镜头预设的纵向振幅、距离衰减和持续时间请求 GU 镜头震动。手柄预设随武器资源打包，各武器按 FZ 原版事件及自己的动作结果请求相应波形。 |
| [monster::target](src/monster/target.rs) | 使用边境仇恨规则的物种实现 `Targeting`，按出场实例保存 `Tracking`。视野取 GU 的 DTT 首行，识别时长取 DTB。物种指定近距感知和缺少时长时的处理。主控用 `position`、`geometry` 和 `current` 读取实时仇恨目标，处理选招和宏续行。招式内使用 `motion_target` 和 `motion_bearing`。联机双方读取 GU 动作确认的目标点，主控暂时丢失猎人时留到下次选敌再清除目标槽。单机沿用实时追踪。保留 GU EMC 选敌的物种可单独调用 `engage_all` 和 `update_native`，由物种指定接战时机和全向感知半径，复用 GU 的仇恨与计时。 |
| [monster](src/monster.rs) | 在 `mhgu_sdk::monster::when_ready` 回调中用 `mhfz_sdk::monster::register_port` 提交 `MonsterDefinition`，同时启用边境模型粒子渲染。见[迁移指南](../mhgu-sdk/docs/migration.md#怪物服务迁移)。 |
| [motion](src/motion.rs) | 把 Frontier 1000、1200、1400 三组片段映射到男女模型共用的 GU LMT 库，并将模型专用槽解码回源片段号。支持任务初始化时预加载、持刀左右回避和公共收刀接入冲刺片段。 |
| [sprint](src/sprint.rs) | 每个成员持有一份 `Sprint`，按 `81ECC418` 识别同向双推及第二推方向修正。共用急停和经过 GU 攀爬、落地动作后的恢复规则。 |
| [sound](src/sound.rs) | 武器游标 `update_with` 将跨过的请求交给武器选择音库或 GU 地形、防具声音。怪物用 `MonsterAudio` 保存单次出场的音轨进度和标签历史。单库用 `play_monster_event`。双库先按 `next_index()` 处理物种替换，再调用 `MonsterBanks::event`。程序直接触发时区分 `base_at`、`tagged_extra_at` 和 `inherited_extra_at`。仅在实例状态锁内选请求号，释放锁后提交给 GU。见[调用入口](../../docs/reference/sound-requests.md#边境)。 |
| [effects](src/effects.rs) | `MotionClock` 按 `[当前姿势帧, 下一播放帧)` 扫描特效事件。需要同时处理动作表和程序触发的粒子时，可将 `window` 返回的同一帧区间传给 `motion_events`。`world_pose_angles` 与 `world_pose_angles_inverted` 将取样姿势（含 FZ 模式 2 反转基底）转换为 GU 的世界粒子旋转角。 |
| [effects::sharpen](src/effects.rs) | 播放公共片段 413 和穿龙棍 1210 的磨刀火星及完成闪光。武器提供转换后的粒子组，节奏取 MHF-Z 摩擦声与族 21 的触发帧。 |
| [effects::ChildClock](src/effects/children.rs) | 以父组出生为零点，每两个源帧按原表顺序派发所有到期的周期子轨。父组退出和子轨寿命终点不再发射。调用者在每次发射时提供当前关节或保存的世界点，并在父组失效或换区时清理时钟。 |
| [effects::model](src/effects/model.rs) | 按 `effect\frontier_` 前缀识别武器和怪物模型粒子，将发射镜像、摄像机轴向偏移和场景深度淡化接入 GU 绘制。除固定白色染色外，各混合方式都保留粒子采样的 RGB。换模层在零缩放等待期不提交绘制。按网格选择雾效、方向光数量和共享染色，按定义控制深度写入。主通道有深度图时用原生体积透明着色器，缺图时按[混合方式分配透明度](src/effects/fade.rs)。 |
| [换模取样](src/effects/birth.rs)与[宽定义偏差](src/effects/wide.rs) | `A9958C` 在同一颗粒子的换模段间传递两组随机游标。`A9A280` 在 GU 写入当前帧角度和缩放后加上对应偏差，位移只作用于绘制矩阵。重复绘制不消耗随机数。 |
| [trail](src/trail.rs) | 根据历史刀身姿态插值 Frontier 刀轨，在模型粒子绘制回调中提交。 |

[模型光照](src/effects/model_light.rs)只处理已登记的边境粒子主通道。`C9016C` 通过 `BD0DAC` 和 `BD2ADC` 绑定环境光与动态光源。[逐顶点计算](src/effects/lighting.rs)使用最多一盏或三盏方向光，保持各材质的环境光和漫反射系数。`B49090` 只返回组首，受光网格按同组的绘制记录逐条提交。多材质的顶点色网格共用一次计算，两次深度采样也共用同一份结果。

[临时顶点缓冲区](src/effects/vertices.rs)按需分配，GU 退役对应帧后才能复用。绘制只替换当前提交的顶点流，原模型、共享图集和发射器曲线保持不变。缺少光照绑定或没有可用缓冲区时保留原顶点，染色开关独立生效。字段和验证入口见[粒子转换与换模验证](../../tools/mhfz-resource/README.md#粒子转换与换模验证)。

装备组通过 `HitHooks::deflection` 共用弹刀策略，按动作表选择收拔刀与翻滚结束条件。成员只持有自己的动作和资源状态。武器使用 `Components::bind_hits` 登记共用的 FZ 模型粒子渲染器，并按需登记刀轨。归档版武器用 [resource::bind_weapon_archive](src/resource.rs) 登记自己的资源命名空间和 ARC 依赖；武器装备条目与配色/模型路径由 `mhgu-sdk-runtime` 自动扫描 `nativeNX/table/equipment/` 下的 JSON 清单并完成注册（双部件武器通过 `mhgu_sdk::weapon::style::part_motion::bind_offhand_template` 绑定共享副手动作模板）。`motion::play_step` 将 FZ 混合时序换成 GU 场景帧并显式请求保留起播姿势。动作、音效和粒子资源由各武器插件的打包流程生成。

怪物插件可通过 `MonsterEntity::ailments` 注册边境异常行为。`monster::EMD_AILMENTS` 使用 EMD 等级行的阈值和原版中毒时钟。变种专有的命中修正及反应计时由各物种插件登记。

硬直次数直接读取 GU 的 `part_break_state`，按 GU 的上限 14 选择受击动作。原生动作包负责恢复各部位进度。见 [GU 部位同步](../mhgu-sdk/docs/monsters.md#联机动作与物种状态)。
