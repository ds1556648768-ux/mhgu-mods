# MHGU SDK · 怪物与任务

[返回 SDK 首页](../README.md)

读取当前场景中的怪物请用 [Scene 和实体快照](scene.md)。本页说明物种注册、行为控制与任务扩展。

## 统一注册

用 [MonsterDefinition](../src/monster/registration.rs) 汇总插件的物种，每个 `MonsterEntity` 对应一个完整物种号。从 `monster::when_ready` 调用 `monster::register(&DEFINITION)`。

```rust
use mhgu_sdk::monster::{self, MonsterDefinition, MonsterEntity, Replication};

static DEFINITION: MonsterDefinition = MonsterDefinition {
    entities: &[MonsterEntity {
        hooks: Some(&HOOKS),
        note: Some(&NOTE),
        replication: Some(Replication::Native(&CODEC)),
        ..MonsterEntity::new(&SPECIES)
    }],
    ..MonsterDefinition::DEFAULT
};

extern "C" fn bind() {
    if let Err(error) = monster::register(&DEFINITION) {
        forge::log::prelude::error!("monster registration failed: {error:?}");
    }
}

#[forge::entry]
fn start() {
    monster::when_ready(bind);
}
```

- `MonsterEntity::new` 默认只登记物种，行为选择器精确匹配变种，省略的能力不注册。边境插件将 `monster::register` 换为 [`mhfz_sdk::monster::register_port`](../../mhfz-sdk/src/monster.rs) 以启用边境粒子渲染，参见[极吼入口](../../../plugins/em057_11-howling-zinogre/src/lib.rs)。
- `combat: Some(&COMBAT)` 与 `behavior_ext: Some(&BEHAVIOR)` 限 `CommonLarge` / `CommonLargeNoTerrain`，旧运行时缺少所需服务时在登记首个物种前返回 `RegisterError::Unavailable`。物种登记成功后再登记[猎人交互](scene.md#猎人交互)与 `QuestManager::register_intro`。
- 多实体时将本体、尾部等依次放入 `entities`，运行时先核对编号、重复项与所需服务，再按顺序登记物种并绑定回调。`on_destroy` 在整份定义顶层登记一次，会收到所有怪物的析构通知，回调须按实例筛选后释放句柄。参见[双蛇入口](../../../plugins/em090-dalamadur/src/lib.rs)。同一插件中只调用一次 `monster::when_ready`，不要在 `monster::register` 后重复登记同一能力。分组服务端点见[运行时怪物服务](../../../plugins/mhgu-sdk-runtime/docs/monsters.md#怪物服务与兼容)。

## 实体骨骼挂接

当子实体播放相对动作时，内容插件可在游戏线程逐帧调用 `MonsterContext::follow_joint`。该接口通过 GU `0xC2100` 建立模式 4 的零偏移挂接，保持子实体局部位移为零、旋转为单位四元数。GU 在 `0x8A8448` 合成父骨世界变换并使用子实体自身的缩放。调用方负责选择父子实体、保证父实体存活，并在分区或父实体销毁前调用 `release_joint_parent`。未调用接口时沿用 GU 行为，无需额外注册全局钩子。

## 独立怪物物种与变种

`MonsterKind` 表示 GU 1.4 的 16 位打包物种 ID（低 8 位为 `base_id` `1..=255`，高 4 位 `bits 8..=11` 为变种号 `sub_id` `0..=15`，`bit 12` 为小型怪标志），可通过 `MonsterKind::large(base_id, sub_id)` 与 `MonsterKind::base(base_id)` 构造，并用 `base_id()`、`sub_id()`、`is_small()`、`is_valid_large()` 拆包或校验。

`MonsterEntity::new(&SPECIES)` 默认按完整物种号匹配，保护 GU 原版基础种和原生变种。单独登记物种时仍可使用 `SpeciesManager::register`。选择 `MonsterBase` 和 `ResourceSource` 时分别考虑行为与资源来源。

- **`MonsterBase::CommonLarge`**：使用 GU 公共大型怪底座（`uFestaEnemy`），适合移植怪或全自定义怪物。
- **`MonsterBase::CommonLargeNoTerrain`** 适用于完全由动作给定世界坐标的公共大型怪。GU 不再用地面或墙壁修正该物种的根坐标。对普通移动、寻路或需要落地的怪物保留默认的 `CommonLarge`。
- **`MonsterBase::Native(template)`**：复用指定 GU 原生物种（含原版变种，如金雷公 `0x0439`）的构造器与虚表行为。注意原版怪类内部会读取 `actor + 46581`（`sub_id`）决定原生变种分支。
- **`ResourceSource::Custom(&[Resource])`**：全自定义资源槽（须提供 `ResourceSlot::Model`）。
- **`ResourceSource::Native { base, overrides }`**：继承指定 GU 原生物种的全部 51 个资源槽，仅覆盖 `overrides` 中声明的槽位；当 `overrides` 为空且名称/HR 均继承时直接复用原版行，不消耗自定义行槽位。

`SpeciesName` 支持 `Single`、`Localized([Option<&CStr>; 9])`（按 GU 九语言切换，空项回退英文或首项）或 `Inherit`；`SpeciesIcon` 支持 `Atlas(0..=195)`、`Texture { code: u32 (>= 197), path }` 或 `Inherit`。

完整的自定义资源登记可参考[极吼入口](../../../plugins/em057_11-howling-zinogre/src/lib.rs)。只覆盖少量资源时，使用 `SpeciesDefinition::variant_of` 和 `ResourceSource::Native`，先检查目标变种号能否登记。

内容应将自定义资源放入该物种对应的 GU ARC（`enemy/emXXX_YY.arc`，由 GU 原生 `0x15339C` 自动按 `(base_id, sub_id)` 合成）。根据需要用 `ResourceSlot::Commands`、`Attack`、`HitSize`、`BaseParameters`、`Tuning` 等声明战斗数据。路径为 ARC 内的资源名，使用反斜杠，省略扩展名。

`alerts_hunters` 选择是否启用 GU 的猎人发现与逃跑资格检查（`None` 时继承原生模板，无原生模板时默认 `false`）。需要脚本强制接战时，可在拥有模拟权的怪物动作回调中先确认猎人活跃且同区，再调用 `MonsterContext::engage_hunter(slot)`。该调用使用 `BaseParameters` 配置的识别时长登记猎人，并进入原生接战阶段。`track_hunter` 单独负责选择 AI 的主目标。`in_battle()` 读取 GU 战斗状态。对已确认活跃且同区的猎人，主控可在战斗中调用 `restore_hunter_detection` 恢复未过期的发现位，剩余时间保持不变。`add_hunter_threat` 通过 GU `BAD44` 增减对应槽的仇恨，范围为 0 至 20000。

`MonsterContext::base_hunter_sight()` 读取已绑定 DTT 首行的视距、上下高差和水平半视角，表或行指针为空时返回 `None`。`hunter_recognition_frames()` 从 DTB 读取识别时长。两个查询都不修改 GU 的警戒和主目标。

`SpeciesIcon::Atlas(tile)` 选择 GU 怪物图集中的 0–195 号格。`SpeciesIcon::Texture { code, path }` 登记独立贴图，`code` 为 1-based `u32`（`>= 197`）：`197..=255` 可直接写入 `EXT` 图标栏，`>= 256` 则在自定义任务清单（`nativeNX/table/quest/**/*.json`）的可选 `icons` 数组（最多 5 项，`null` 保留 `EXT` 原字节，`0` 清空，`1..=196` 走 GU 原生图集，`>= 197` 走扩展贴图）中绑定。将 TEX 放在柜台可直接加载的 `romfs/nativeNX/` 路径下，注册时使用反斜杠并省略扩展名。

怪物的部位进度由 GU 保存。`MonsterContext::part_break_state(part)` 读取部位 0–7 的硬直次数，`part_break_stage(part)` 读取第二耐久对应的破坏或切断阶段，`break_reaction_part()` 读取本次反应选择的部位。

`MonsterContext::set_static_hit_zone(slot, row)` 将当前个体的 `status + 1048 + 4 × slot` 指向常驻的十字节 GU 肉质行。槽位 0–7 有效，缺少 DTT 或槽位越界时不写入。共享 DTT 保持原样。插件按需调用 `reset_hit_zones()` 恢复默认行，或用 `set_hit_zone` 选择 DTT 备用组。

常规破坏条件写入 `ResourceSlot::Parts` 绑定的 [DTP](../../../tools/monster-port/README.md#部位破坏)。GU 在硬直结算和联机补齐次数时执行 `99F98`，按条件登记报酬。`part_break_reward_mask()` 返回 `status + 23742` 的位 1–5，`part_break_reward_reported(slot)` 查询单个槽。槽 0 用于无素材的阶段。仅在 DTP 无法表示的特殊条件下，由主控调用 `report_part_break_reward(slot)`，通过 GU `9D458` 登记一次。

`broken_parts_mask()` 读取另一个字段 `status + 948`。物种用 `mark_broken_parts(mask)` 经 `A3C94` 追加自己的标志，保留已有的断尾位。不能把报酬字段的位 0 当作断尾位。

需要断尾的物种可显式登记 `TailModel`、`Parts`、`OptionalMotion` 和 `Carve0` 至 `Carve4`，由主控个体调用 `detach_tail` 提交起始关节与目标落点。`tail_detached` 读取原生断尾位，`set_draw_group_visible` 可同步模型绘制组。物种自行选择触发条件、关节和绘制组。

`SpeciesManager` 提供 `is_native`、`is_registered`、`is_available` 与 `hunting_record` 查询，并按完整打包物种 ID 关联任务、个体及角色狩猎记录。已发布的物种与变种应保持编号稳定；同一声明可重复登记，重复占用 ID 且配置不同会返回冲突。

在 `MonsterEntity::note` 填入 `Some(&NOTE)`，即可将物种加入「猎人笔记 → 怪物列表」。也可通过 `SpeciesManager::register_note` 单独登记。说明至少提供一种语言，狩猎提示可省略。文本按 GU 的九种语言排列，缺译时优先使用英语。支持立即公开（`Always`）或该角色首次讨伐／捕获后公开（`AfterHunt`）。原版列表有 123 条，扩展最多登记 132 条；重复登记相同资料可成功，冲突会返回错误。[接口定义](../src/monster/species/notes.rs) · [极吼登记示例](../../../plugins/em057_11-howling-zinogre/src/lib.rs)

`on_create` 接受安全的 `extern "C" fn(&mut MonsterContext<'_>)`，在 GU 写完出场参数（含 `actor + 46576` 打包 ID、`+46580` `base_kind` 与 `+46581` `sub_kind`）后、挂入场景前执行。行为回调可通过 `MonsterSelector::for_species(id)` 精确匹配单个变种，或通过 `MonsterSelector::for_base(base_id)` 通配整族变种。见[物种接口](../src/monster/species.rs)和[极吼样例](../../../plugins/em057_11-howling-zinogre/README.md)。

### 私有粒子库

按挂点需要选择 [`Anchor`](../src/particle.rs)。`Joint` 随关节位置，`JointPose` 还继承关节旋转，适合偏移已经刻在网格里的效果。`ScaledJoint` 用 GU 属性 30 乘粒子尺寸，局部偏移仍只受父骨变换一次。模型旋转后若网格飘离，先核对 PEL 的关节模式和生成器姿态。装备与怪物通过同一段代码写入原生粒子参数。

将 PEL 登记到 `ResourceSlot::EffectUnique`，让 GU 随物种加载。用同一路径和路由表声明 `const EFFECTS: particle::BankSource`。直接调用 `emit`、`emit_tracked` 或 `emit_layers` 时，每批只查找一次 PEL。粒子管理器取得句柄后，SDK 归还临时引用。未就绪、加载失败和句柄不足时也会归还查找所得的引用。

同一回调需要连续发射多条路由时，可以调用一次 `BankSource::open()`，在游戏线程借用返回的 `BankRef`。每次 `clone()` 增加一个 GU 引用，每个副本离开作用域时释放自己的引用。所有副本都应在资源管理器关闭前释放。每个已生成的粒子独立持有 PEL，可在怪物离场后继续播放至自身结束。

需要进程常驻缓存的调用方继续使用 `particle::Bank::new`。只有该类型提供 `preload()` 和 `resource()`。参见[粒子接口](../src/particle.rs)和[引用计数回放](../../../plugins/mhgu-sdk-runtime/tests/verify_particle_bank.py)。

## 怪物行为扩展

[monster](../src/monster/mod.rs) 提供宿主机可编译的值类型（`MonsterKind`、`MonsterSelector`、`ActionId`、`TransitionMode`、`ActionDecision`）与纯 Rust 声明式规则引擎 [policy](../src/monster/policy.rs)（`BehaviorProfile`、`ActionRule`、`Condition`、`RuleOutcome`、`const` 链式构造器 `ActionRule::replace` / `replace_group` / `block` / `custom`、`validate_rules`、`evaluate_rules`），以及 Switch ARM32 运行时接口：

[context](../src/monster/context.rs) 提供游戏线程上下文。`MonsterContext` 在游戏线程回调内借用活体 `uEnemy` 对象，通过 `character()` 借出共用 [`character::Character`](../src/character.rs) 视图查询区号、模型坐标、模型绑定状态（`has_model`）、三轴缩放（`scale`）、动画采样（`motion_sample`）、骨骼关节与地面高度（`floor_at`），并直接提供种类、变种、出生标识、模拟坐标/朝向、已发现猎人掩码（`detected_hunters`）、本地控制权（`locally_owned`）、血量、当前/上一动作与目标距离查询，以及受控制权保护的 `request_action`（调用 GU `76154`）。

### 选择行为接口

在 [monster::when_ready](../src/monster/registration.rs) 回调中提交定义。扩展原生物种或注册自定义谓词时使用 `BehaviorRegistry`。无登记或不匹配时沿用 GU 行为。

`CommonLargeNoTerrain` 的地形标志在每帧 GU 处理地形前设置。在动作被接受后的 `on_action_tick` 中可用 `set_motion_pose(position, heading)` 同步调整当前坐标、前一帧坐标与朝向。两端都要根据已接受的动作和采样帧计算同一姿态。切换坐标原点时用 `play_clip_blended(clip, 0, 0.0)` 避免混合两个原点下的局部骨骼。普通动作使用 `set_motion_position` 和 `set_yaw`，保留上一采样点与 GU 地形处理。

普通大型怪可在动作回调中显式调用 [`MonsterContext::set_flying(bool)`](../src/monster/context.rs)，由 GU `BC8B0` 在地面模式 0 与飞行模式 1 之间切换，同时更新墙面探测球。各端根据已接受的动作设置模式并推进位置。飞行时 `BF340` 约束地面和顶面高度，切回地面时按原生地面高度落地。已处于目标模式时直接返回 `true`。特殊移动模式或切换所需的 DTB 碰撞行缺失时返回 `false`，保持原状态。未调用时沿用 GU 的移动规则。

需要起跳和着地判定时，内容插件可按以下顺序调用原生接口。各接口只处理当前个体，不安装全局钩子。

1. `take_off(height)` 用 GU `BCA40` 按个体缩放抬高模拟坐标并切换飞行碰撞球。已在飞行模式时不会重复抬高。
2. `set_local_motion(velocity, acceleration)` 设置局部速度、加速度。`step_local_motion()` 调用 `7A8DC`，按当前姿态和场景帧增量积分一次。额外位移轨用 `apply_motion_track(clip, heading)`，由 `B0EB0` 采样主层当前帧到下一帧的差值。主动画自带的根位移由 GU 推进，调用方避免重复叠加。
3. 下降时用 `check_landing(height)` 调用 `BF178`，按当前位置、体型和接触偏移检测地形并更新落点。接触或中断时清零局部运动量，调用 `set_flying(false)` 恢复贴地。

在 `on_action_tick` 中调用 [`MonsterContext::suppress_monster_push()`](../src/monster/context.rs) 可让该怪物在本次 GU 推挤检查中跳过与其他怪物的互推。它只设置 `status + 1321`，保留猎人接触标志 `+1320`。GU `A5198` 会清除该标志，持续禁用时需在每个模拟帧调用，包括客机。出生时仍需提供有效的 DTB 推挤球。

| 需要的能力 | 登记对象 |
| --- | --- |
| 拦截动作和生命周期 | `BehaviorHooks` 提供 `on_spawn`、`on_think`、`on_action_request`、`on_action_tick`、`on_event`。事件含 `Spawned`、`AreaChanged` 和 `PartThresholdCrossed` |
| 匹配声明式规则 | `BehaviorProfile` 按 `trigger.group` 建索引，条数没有固定上限 |
| 使用编译后的规则 | [BehaviorProgram](../src/monster/program.rs) 提供 32 位寄存器字节码与解释器 |
| 保留 GU 原生 EMC 执行 | [EmcOverlay](../src/monster/emc.rs) 可嵌入 `0xA8` 谓词块和 `0xA9` 效应指令；`MonsterEntity::emc_query`为自定义大型怪注册 EMC `0x6F` 物种查询（`vtable[133]`） |
| 监听怪物析构 | `MonsterDefinition::on_destroy`在 GU `0xC9D98` 销毁怪物前于游戏线程通知内容释放动态碰撞与采集句柄 |
| 修改猎人命中反应与异常积蓄 | [MonsterEntity::on_hunter_hit](../src/monster/registration.rs) |
| 物种自定义战斗 BGM | [sound::bgm::register](../src/sound.rs)（`BBG1`）为指定大型怪绑定私有 `rSoundStreamRequest`（`.stqr`）与按阶段选曲回调，未登记或返回 `NO_OVERRIDE` 时走 GU 原生路径 |

扩展规则时使用 `register_predicate`（`PredicateId`）、`register_effect`（`EffectId`）或 `register_middleware`（`EngineMiddleware`）。游戏线程可用 `upsert_hooks`、`upsert_profile`、`upsert_program`、`upsert_emc_overlay`、`upsert_predicate`、`upsert_effect` 替换登记项。卸载用对应的 `unregister_*`。

### 播放片段与开关攻击

`MonsterContext::tick_motion_action(clip, first_frame)` 从指定 GU LMT 采样帧播放。`tick_motion_action_with` 向插件传入有序标记和当前姿势帧。每次进入动作时，已跨过的标记各执行一次。动作结束后由本地模拟拥有者通知 EMC 续行。

GU 接受动作后在 `76154` 将 `status+417` 置零，包括连续两次进入同一动作。自行维护阶段的插件可在 `on_action_tick` 调用 `MonsterContext::take_action_entry()`，仅在游标为零时返回 `true` 并将它推进到 1。使用 SDK 动作序列时由序列函数自行推进游标。请求回调发生在 GU 决定是否切换之前。

两条 LMT 需要按目标方向同时混合时，用 `play_clip_pair([primary, secondary], first_frame, blend_frames, flags, weight)`。GU `B0170` 在两个动作层设置相同的起始采样、过渡时长和标志，`726DC` 设置第二层权重。权重限制在 0 到 1。只有一层或权重非有限时只播放主片段。

用 `play_clip` 切片。`set_motion_speed(speed)` 通过 GU `B0870` 同步更新 `status+920`、`actor+1292` 和 `actor+1612`。同一动作的多段 LMT 可交给 `tick_motion_sequence`。每段使用自己的采样帧，`transition` 指定切换帧，末段结束后续行。

联机时，每台机器在 `on_action_tick` 中按同步动作的标记开关本机攻击通道。每个通道维护独立的命中序号和绑骨形状。GU `16B15C` 的猎人分支按同区、命中履历、无敌时间等条件决定是否进入 `16BB38`。不要用 `locally_owned()` 跳过客机的攻击标记。选招、目标切换和 EMC 续行仍由怪物控制端负责。

| 接口 | 用途 |
| --- | --- |
| `open_attack` | 开启主通道 |
| `open_attack_channel(AttackChannel, row, flags)` | 选择主或次通道，沿用 GU `7DC2C` 的 `a4 = 1` |
| `open_sustained_attack_channel(channel, row)` | 按动作标记立即开启持续判定。GU `7DC2C` 的 `a4 = 0x802` 跳过 HDE 起始延迟，逐帧续期并保持命中序号。结束或中断时由调用方关闭通道 |
| `open_attack_channel_scene_clock(AttackChannel, row, flags, elapsed)` | 用 `a4 = 5` 按场景帧倒计时，扣除已过去的帧数，独立于动作倍速 |
| `set_attack_channel_hit(channel, power, reaction)` | 修改本机活动通道的威力和猎人受击反应，保留命中编号和计时，资源表不变 |
| `extend_attack_channel(channel, frames)` | 为活动通道设置剩余时长下限，保留准备时间和命中编号。已关闭的通道保持关闭 |
| `close_attack_channel`、`close_attacks` | 分别关闭指定通道或两个通道 |

`tick_motion_sequence_with` 接收逐段混合长度和完成回调。中间段可将 `transition` 设为 `MotionSegment::ON_END`，按当前客户端的 GU 动画结束信号换片。插件接管讨伐死亡动作时可在逐帧回调中调用 `finish_slain_motion`，末帧按 GU 的讨伐类型和已有采集点检查触发一次尸体剥取虚方法。`resume_into_next_action` 在下一条 EMC 指令直接请求另一项经插件确认的动作时保留末姿势，由 GU 常规更新继续取指。其他指令及重复请求走原生完成入口。`play_clip_blended` 可显式指定 GU 混合帧数。

条件派生可以通过 `emc_position()` 读取本机的表号、槽号和下一条指令相对槽首的字节偏移。缺少脚本、表号越界或指针在槽首之前时返回 `None`。动作包没有脚本位置，非空指针也可能属于旧动作。用当前动作在成品脚本中的已知位置核对三个值，匹配时调用 `schedule_emc()`，由主控在 GU 下次更新执行条件和后续指令。无需同时请求动作。

需要在脚本外重现 `2E 00 00` 选边时，`emc_target_positive()` 直接调用 GU `87520`。它按目标槽 0 的存储坐标和当前朝向判断相对角的第 15 位，位为零返回 `true`，不推进解释器。即使目标索引已清空或坐标重合，GU 仍按坐标计算。需要有效目标的追踪逻辑继续使用 `target_yaw()`。

自定义硬直替代 GU `A134C` 时，在每端受击动作入场时调用一次 `interrupt_emc_for_reaction()`。它通过 GU `82D8C(actor, 18, 0)` 处理本机脚本位置。GU 保留受保护的脚本，其余情况由 `8282C` 清理宏返回栈，按当前状态选择主表或事件入口。这个调用不会请求动作，硬直结束时仍由主控续行。保留原生受击处理的怪物无需重复调用。

### 联机动作与物种状态

`locally_owned()` 表示当前个体的 AI 控制权。`on_think` 和 `on_action_request` 只在主控执行。`request_action()`、EMC 续行、目标写入、怒态写入、断尾和手动上报部位报酬的接口已在 SDK 内检查权限。插件仅调用这些接口时可省略外层判断。若还要消耗待发动作、改变 AI 状态或决定下一落点，应在改动这些状态前判断控制权。

主控负责选敌、选招、请求下一动作和续行 EMC。GU 发出动作时带上起始姿态、目标点和随机值。`on_action_tick` 在每台机器上执行，转身、额外位移、升降、片段切换和攻击标记都按同一动作输入推进。`tick_motion_sequence_with` 在各端执行中间切段，最终完成回调只在主控执行。若需要在最后一帧之后接管，可用 `tick_motion_sequence_local` 获取本机的末段结束信号，存到该个体当前动作的状态里。接管后只消费一次，新动作入场时清除。若把转向留给主控，客机的动画根位移会沿旧方向推进，下一次动作包写回坐标时就会跳变。

动作被接受后，可用 `MonsterContext::action_seed()` 读取 GU `76154` 保存的 16 位动作随机值（`actor + 29672`）。GU 发包前先把新值写入 `actor + 29678`，再在动作生效时更新 `actor + 29672`。接收端由 `CC154` 写入同一随机值。读取不会推进场景随机序列。需要按当前招式分支时，在 `on_action_tick` 读取，动作请求时可能仍是上一招的值。

需要多次取值时，`action_roll(index)` 按动作种子和固定索引派生 `u32`。按标记帧或弹体序号分配索引，重复采样和少播特效不会影响下一次取值。跨动作持续的效果在起始动作中保存结果。需要保持来源游戏的阈值或随机算法时直接使用 `action_seed()`。主控的实时选敌和地形查询结果无法从种子还原。

GU `CB330` 已为 8 个部位各写入 16 位数据，高 4 位是硬直次数，低 12 位是剩余耐久。另有两个位置给配置了第二耐久的部位保存破坏阶段与剩余值。`CC154` 在调用 `76154` 前通过虚表 `+1064` 执行 `CB22C`。在 `on_action_tick` 首帧直接读取原生值即可，`CheckedCodec::unpack` 执行时它们还没更新。`97DDC` 在调用 `99DB8` 前增加硬直次数，次数在 14 封顶，此后再次耗尽耐久仍能发出 `PartThresholdCrossed`。接收端通过 `99D64` 和 `99F98` 补齐跨过的次数和破坏报酬，不会逐次重放该事件。GU 还通过 `CBF10` 发送类型 5、子类型 2 的部位通知。`CCDE4` 调用 `9D458`，与动作包共用报酬位去重。

`CommonLarge` 与 `CommonLargeNoTerrain` 物种通过 `MonsterEntity::replication` 设置 `Some(Replication::Native(&CODEC))`，按完整物种号登记常驻 [Codec](../src/monster/network.rs)。调用方随动作发送四个 `u32`。控制端在 GU 打包动作时收到 `pack`，此时应按传入的 `ActionId` 选择数据，当前动作仍可能是上一招。客机 `unpack` 在 GU 切入该动作前执行，插件按动作匹配并在入场时消费。不同步本地指针或容器。

需要在 GU 改写动作和姿态之前拒绝过期动作包时，可改用 `Replication::Checked(&CODEC)` 登记 `CheckedCodec`。仅对匹配的带标记动作包调用 `unpack`。返回 `false` 会丢弃整包，返回 `true` 交给 GU。原有 `Codec`（`Replication::Native`）保持原签名，同一物种只能选择其中一种。两种接口共用快照通道。

只需给动作排序时，每个个体可保存一份 `network::ActionSequence`。发送时把 `issue()` 返回的 16 位序号写进自己的扩展字。接收时先验证内容，再用 `accept(ctx, serial)` 排除旧包和重复包。序号允许回绕，主控或出场代次变化时重新建立顺序。动作与状态快照共用序号、需要处理快照先到的物种继续在编解码器中联合校验。

`MonsterContext::network_controller()` 返回关联任务个体的控制成员。需要联机广播的动作使用 `TransitionMode::Normal` 或 `Interrupt`。GU 的 `Force` 不发送动作包。动作中变化的状态可由控制端调用 `network::send` 提交独立快照，接收端通过可选的 `snapshot` 回调消费。内容负责定义序号、校验数值、拒绝过期快照和定期补发。无匹配登记时保持原生处理。见[传输与过滤](../../../plugins/mhgu-sdk-runtime/docs/network.md#大型怪动作与状态)。

### 怒态与攻击倍率

`MonsterContext::attack_rate()` 读取 GU 当前攻击倍率。在已登记的攻击倍率回调中，这个值是本次 `C0528` 算出的原生值，回调只返回要增加的量。未登记或物种不匹配时沿用 GU 结果。

`start_enrage(frames)` 供持有模拟权的活体显式调用。已绑定 DTT、个体标志允许且帧数为有限正数时，经 GU `BD184` 进入生效状态 2，成功后设置持续帧数并返回 `true`。`enrage_frames()` 读取当前原生怒计时（`status+1292`），`extend_enrage(frames)` 只延长已经生效的怒态，`end_enrage()` 在持有模拟权时经 `BD184(actor, 0)` 退出怒态并清零剩余帧数。触发条件、时长和动作由调用者提供。

### 目标和感知

- `primary_target_zone()` 调用 GU `979CC`，返回当前目标的地面区域号。`primary_hunter_actor()` 经 `C2EB4` 获取单一猎人目标的活体视图。目标不可解析时返回 `None`。
- `shake_camera_at(preset, position)` 通过 GU `49EAC` 在指定世界坐标请求镜头震动。预设范围为 0 至 29，GU 按显示区域、距离和优先级处理。`shake_camera_in_area(preset, horizontal)` 用 `19148` 发送当前区域内无距离衰减的震动，支持 GU 允许无目标的预设，可附加水平分量。两个入口在没有场景或相机管理器时都跳过。
- `primary_target_position` 和 `target_yaw` 读取 GU 当前目标槽。`simulation_position` 读取模拟坐标，`set_simulation_position` 只允许主控主动重定位。各端用 `set_motion_position` 应用已接受动作的位移或落点，用 `set_yaw` 写入根运动使用的朝向。`terrain_blocks_path` 使用与 EMC 0x71 同一场地查询，`floor_at` 返回指定位置的地面高度。`hunters_in_area` 按参与槽返回同区活跃猎人，拥有模拟权的物种可用 `track_hunter` 选定具体槽。`next_emc_action` 可读取游标紧随的原生动作请求。`primary_hunter` 可识别单一玩家或掩码玩家槽，`schedule_emc` 让拥有模拟权的个体保留目标和末姿势并在下次原生更新续行。
- `resume_emc()` 只在控制端标记动作完成并恢复解释器。中断后需要放弃宏续行的物种可调用 `resume_emc_at_state(state)`，显式指定要重新进入的主表槽。入口清除宏栈深度与等待时间，缺表或缺槽时沿用原生续行。
- `MonsterContext::hunter_recognition_frames()` 通过 GU `71304` 读取 DTB 配置的猎人识别初始帧数。资源尚未绑定或缺少识别表时返回 `None`。`engage_hunter` 在同一区域的有效猎人槽上调用 `C4194` 刷新识别并进入接战阶段，缺表时跳过。

[怪物行为工具](../../mhgu-monster-dsl/README.md)使用 EM 描述状态、函数、事件和原生动作请求，EMCASM 提供逐指令汇编，EMC 直接交给 GU 解释器。[导出器](../../../tools/mhgu-monster-extract/src/main.rs)的 `--all --emit-asm` 按 rEnemyCmd 资源类型遍历 RomFS 并验证两种文本的字节往返。

### 世界攻击与方向

`MonsterWorldV1`（`MWD1`）提供世界、挂接和扫掠接触体的创建、更新与取消，半径调整单独发布 `MWR1`。插件统一通过 `MonsterContext` 调用，服务端点说明见[运行时怪物服务](../../../plugins/mhgu-sdk-runtime/docs/monsters.md#怪物服务与兼容)。怪物插件另可用 [`sound::Bank::play_monster`](../src/sound.rs) / `play_monster_at` 通过第 8 类怪物音源提交私有 SRQR 请求。

物种回调可用 `MonsterContext::spawn_world_attack` 从自己的 HDE 和 HTS 创建独立世界攻击体。HTS 关节位的 `0xffff` 表示世界轴，`0xfffe` 表示按提交的朝向旋转。需要俯仰的调用方可用 `spawn_world_attack_with_pitch(attack, pitch)`，让定向端点先绕局部 X 轴旋转，再应用朝向。角度均以 65536 单位为一周。

世界攻击、独立绑骨攻击和扫掠都由各端显式提交。只交接 AI 控制权时保留同一个体的活动判定和命中序号，换区、死亡、个体替换或移出名单时撤销。更新这套行为时须一并重建运行时和调用接口的物种插件。

每行球体或胶囊使用自己的半径。延迟和已过时间使用 GU 帧。句柄可用于续时、移动或撤销，伤害归属和命中序号由 GU 管理。换片回调可用只读上下文调用 `cancel_world_attack(id)` 撤销本个体的旧判定。

`set_world_sphere_radius(id, radius)` 用游戏单位设置已有单球 HDE 的绝对半径。保留中心、原生命中序号、计时与命中历史。独立服务 `mhgu::MonsterWorldAttack::Radius`（`MWR1`）缺失，或拥有者、句柄、形状、正有限半径不符合要求时返回 `false`。有未完成的扫掠时须先让该轮碰撞扫描完成。

`spawn_attached_attack(row, elapsed)` 为物种创建带独立寿命的绑骨 HDE 接触体。GU 按场景时钟扣除剩余帧，每次碰撞按本体当前骨骼和部位状态展开 HTS。换动作保留接触地址和命中序号，调用方传入越过起始标记的 GU 帧数。

需要提前结束绑骨判定时，使用 `spawn_attached_attack_with_handle(row, elapsed)`。成功后用返回的句柄调用 `cancel_world_attack(id)`，不影响同一动作的其他判定。运行时缺少 `MonsterWorldV1` 或创建失败时返回 `None`。

需要保留粒子句柄的物种可用 [`particle::observe_release`](../src/particle.rs) 订阅原生释放事件。[世界攻击接口](../src/monster/world.rs)

对于 HTS 组只含一个球体的 HDE，物种可用 `sustain_world_attack_swept(id, position)` 移动并续时。每推进一刻提交一次球心。`MonsterWorldV1` 的扫掠接口将相邻两次位置连成原球半径的胶囊，在下一轮 GU 扫描中按提交顺序结算全部移动段。扫描完成后恢复当前位置的球体。沿用原接触体的拥有者、HDE、命中序号和来袭方向。旧运行时或不支持该形状的句柄会返回 `false`，调用方可改用 `sustain_world_attack`。[HDE 世界攻击接口](../src/monster/world.rs)

`MonsterWorldV1` 的扫掠扩展从 HDS 行与已加载的单形状 HTS 组创建 shell 接触体。调用 `spawn_world_shell_attack` 后，用现有世界攻击句柄逐次提交 `sweep_world_attack`，由上次与当前位置和半径形成世界空间胶囊。一次提交只参与下一轮 GU 扫描，原生命中序号随句柄保留。

`world_attack_contact(id)` 同时支持 HDS 和 HDE 世界攻击。HDE 扫掠按轨迹顺序保留本轮第一个命中的接触字节，包括扫描后立即释放的中间段。返回 `255` 表示本轮已提交但没有命中。尚无扫描记录、未提交、已撤销或拥有者不匹配时返回 `None`。HDS 没有可用形状槽时也返回 `None`。

按需填写原生怪物接收反应，`255` 沿用 HDS。用 `cancel_world_attack` 结束接触体，SDK 在脱离 GU 链表后释放持有的 HTS 引用。飞行、地形接触与表现由内容维护。[HDS 胶囊接口](../src/monster/world/sweep.rs)

成组扫掠通过 `spawn_world_shell_group` 为一组 HTS 形状分配一个攻击句柄（形状数须与实际组相符，序号 `0xffff` 由 GU 分配或传入已有原生命中序号），再用 `sweep_world_group` 一次提交全组胶囊（各胶囊独立端点与半径，共用伤害、持续时间与状态；余量不足时整组跳过当轮扫描）。结果与取消复用 `world_attack_contact` 和 `cancel_world_attack`。`MWD1` 扫掠子表偏移 0/4/8 为单球创建/提交/查询，12/16 为成组创建/提交。

物种可通过 `MonsterEntity::directions` 登记逐 HDE 行的传播方向。 `OwnerAtSpawn` 在打开攻击通道或创建独立接触体时保存物种模拟朝向，再应用有符号偏移。`RelativeToHunter` 在猎人碰撞中按防御面向应用偏移。两者均使用每周 65536 角度单位。未登记、未匹配或 `Native` 的行使用 GU 原生方向。[攻击方向接口](../src/monster/direction.rs)

### 受击与承载

- 独立 CommonLarge 物种在 [MonsterEntity](../src/monster/registration.rs) 中声明回调，由 `monster::register` 统一预检并绑定。`combat` 接收 [CombatHooks](../src/monster/hit.rs)，控制同击记录、第二部位、破坏硬直、死亡许可、染色、异常累计前处理和受击反应。阈值和伙伴关系由物种决定。
- `behavior_ext` 接收 [BehaviorExt](../src/monster/behavior.rs)，控制收招、追踪前处理和地图骨。`Completion::Native` 保留 GU 收招，`Resume` 请求指定动作，拒绝时允许重试。两组都按完整物种号匹配，未填的回调保留原生处理。
- 通过 [`hunter::interaction::register_ground`](scene.md#猎人交互) 登记 [地面提供者](../src/hunter/ground.rs)。在猎人主接触前采样，返回移动量与可选高度、向上法向及是否随面下降。第一个有效提供者接收 `resolved` 通知。没有匹配时走 GU 地形。不要再把同一支撑面作为通用动态碰撞重复提交。
- `MonsterContext::finish_slain_motion_tracked` 保留原生剥取点所有权，返回的 `BodyCarve` 可随末帧更新圆柱。节点释放或复用后旧句柄失效。`gather::extra_carve` 读取 GU 的额外剥取次数。
- `Character::select_material_animation` 按材质分组与名称选择轨道。`sound::WorldBank` 向当前区域或任务库提交定位声音。`stage::trace_with_object` 返回地形命中和地貌编号，`koware_is_disappearing` 可检查地貌是否正在消失。

### 动态碰撞面与动态采集点

`MonsterContext::drop_material(position)` 由主控在 DTB 和五张 rHagi 表就绪后请求普通掉落物。与碰撞回调中的 `Monster::drop_material` 共用 GU `AC0EC`，由原生入口决定地形、拾取池和剩余次数。返回 `false` 表示本次没有生成拾取点。

- **动态 `rCollision` 碰撞面**（[dynamic_collision.rs](../src/monster/world/dynamic_collision.rs)）：`CollisionResource` + `DynamicCollisionHandle` 封装 GU `sCollision`（`0x21270E0`：`0xC47F68` / `0xC47DC8` / `0xC47DEC` / `0xC473C0` / `0xC482A0`），支持为巨型怪物按区域注册可攀爬/可站立的动态地面或墙体 `SBC\xff` 并逐帧提交 4×4 骨骼矩阵。句柄记录管理器、槽位、拥有者、资源与区域。用 `is_live_in(area)` 检查是否仍可复用。先调用 `set_enabled(true)` 再提交矩阵，`set_matrix` 仅在 GU 成功入队时返回真。提交失败时应禁用旧碰撞面。内容插件须在 `MonsterDefinition::on_destroy` 回调及死亡时主动调用 `unregister`。
- **动态采集 / 采矿点**（[gather.rs](../src/gather.rs)）：`GatherNodeHandle` + `GatherNodeSpec` + `GatherDropRow` 封装 GU `sItemGather`（`0x1889EC0`：`0x31B6E0` / `0x3191A0` / `0x319358` / `0x319554` / `0x31ABAC` / `0x31B16C` / `0x31AAF4`），校验游戏线程、区域槽范围（`< 13`）、节点池指针及掉落表终止符 `GatherDropRow::END`。`spawn_attached` 借用活体 `&MonsterContext` 接入 GU 模式 1（跟随逻辑骨原点，不带局部偏移）；需要带骨骼局部偏移的节点可使用 `spawn` 配合 `Character::joint_transform` 与 `set_position` 逐帧更新。
  采集句柄依赖运行时 `mhgu::GatherNodeV1`（`GTN1`）。服务缺失时创建返回 `None`。各插件共享同一份槽位代次，GU 移除、重置或复用槽位后旧句柄失效，即使 15 位编号、掉落表和采集上限都相同也无法修改或注销新节点。

## 怪物异常与受制反应

`MonsterEntity::ailments` 通过 `MonsterCombatV2` 按完整物种编号登记 `AilmentRules`。配置可调整单次命中蓄积、异常难度倍率、中毒计时、捕获与地面束缚资格。`on_reaction_enter` 在 GU 初始化第 10 组动作及其 DT 计时后调用，内容可通过 `MonsterContext` 读写当前反应或陷阱的剩余帧数。未登记的物种走 GU 原生路径。

GU `C8DDC` 在各端通过 `72128` 递减 `status + 24076`。若完整持续时间从趴地开始，在对应片段切换时调用 `restart_ailment_timer()`。它按当前睡眠、麻痹或气绝标志读取 GU `A28BC`、`A2C04`、`A2F0C` 所用的 DT 行，只恢复计时。未置标志的束缚或缺失的时长行保留原计时。物种自行指定时长时可用 `set_ailment_frames()`。自定义麻痹、气绝动作在转入恢复片段时用 `finish_timed_ailment()` 清理本机仍有效的异常标志。该方法按标志调用原生清理函数，重复调用时不会再次提高已清理异常的耐性。请求下一动作和续行 EMC 交给 SDK 检查控制权。

原生麻痹和扩展地面束缚都可使用动作 `10:31` 与 `ailment_frames()`。`MonsterContext::is_paralyzed()` 读取 GU `A2C04` 写入的麻痹标志。需要区分两者时，在动作更新中查询该标志。要保留受击方向，在 `on_reaction_enter` 中读取 `damage_reaction_yaw()`，后续的 `9D67C` 会重置它。

## 世界坐标径向模糊

[`particle::RadialBlur::world`](../src/particle/radial.rs) 在游戏线程向 GU 的第 17 层登记 `uRadialBlurFilter`。调用方指定中心、距离、透明度、采样次数和优先级，按自身的时间轴调用 `set_width`。宽度按 GU 的带符号 UV 方向填写。场景不可用时创建返回 `None`，已离场的单元不再更新。丢弃句柄时只请求移除仍由该句柄持有的单元。

## 任务与解锁

调用 [QuestManager::register_intro](../src/quest/mod.rs) 为每项自定义任务登记静态 [Intro](../src/quest/intro.rs)，并检查返回值。旧版任务服务返回 `ServiceUnavailable`，无效任务号返回 `InvalidQuestId`，资源描述不合法或登记冲突返回 `IntroRejected`。填写地图、区域、无扩展名的 ARC、SDL、STQR、猎人动作槽和四个演员动作库。音频库提供按人数连续排列的四个类型 10 请求及类型 11 请求 1000。`multiplayer` 控制是否使用集体出发流程。单人每场首次进入指定区域时播放，资源失败时清理已取得的引用。未登记的任务沿用 GU。

在 `player_slot = 15` 时，可用 `player_sounds` 为四个预览槽提供独立 MSS，`voices` 仅在猎人的 GU 声库路径匹配时给预览对象替换槽 1。无替换填 `&[]`。`player_effects` 可指定含第 2 组的 PEL，供 `uPlayerActor` 的 `EffectUniqueID` 和 `EffectCreateFlag` 触发。两种可选资源不需要时填 `None`。

在游戏线程用 [QuestManager::current()](../src/quest/mod.rs) 获取句柄。`is_unlocked` 查询 GU 原生状态。`register_unlock` 登记 `UnlockCallback`，无注册或全部回调返回 `Native` 时由 GU 判定。

宿主机编解码使用 [mhgu-resource::quest](../../mhgu-resource/src/quest.rs) 的 `QuestGroup`、`QuestData`、`QuestLink`（QDL）和 `QuestGmd`（GMD）。清单与加载时机见[任务登记](../../../plugins/mhgu-sdk-runtime/docs/monsters.md#地图与任务清单)。

## 自定义怪物报酬

[monster::rewards](../src/monster/rewards.rs)（`MRW1`）提供安全接口 `rewards::register(species, rank, &[Group::new(condition, &[Entry { .. }])]) -> Result<(), Error>`，按已注册自定义物种（`MonsterKind`）和 GU 原始任务奖励档位（`questDesc + 44`，`0..=4`：0 村早期、1 下位、2 上位、3 斗技/训练/挑战、4 G 级）提交捕获与部位破坏报酬组，运行时复制并校验数据为 4 字节对齐的 468 字节 GU 原生 `rBui` 行（切片无需 `'static`）。

支持的 18 个有效条件码为捕获 `10`（`CONDITION_CAPTURE`）与部位破坏槽 `1..=5` 对应的 `20 / 30 / 40 / 50 / 60`（`CONDITION_PART_BREAK_1..=5`），以及二名变种（`sub_id == 4` 在 `rank` 为 `2` 或 `4` 时按等级 `level % 3` 叠加偏移 `+1 / +2`）对应的 `11..=12` 至 `61..=62`。物品 ID 须为 GU 原生物品（`1..=2990`）或已通过 `ITM1` 登记的自定义物品。除 C/Rust ABI 外，运行时亦扫描约定目录 `app:/nativeNX/table/monster_reward/**/*.json`，详见[运行时任务报酬说明](../../../plugins/mhgu-sdk-runtime/docs/monsters.md#任务报酬)。

## 地图注册服务

`stage` 模块通过版本化服务 `mhgu::Stage`（`STG2`）向内容插件开放自定义地图注册，并通过 `mhgu::StageUpdateV1`（`STU1`、`StageManager::set_tick`）支持为指定自定义地图登记按帧舞台同步回调；同时暴露 GU 原生 `sStage`（`0x18977A0`）地形绘制组与可破坏物件辅助函数（`set_area_draw_group`、`area_draw_group`、`koware_is_broken`、`koware_is_triggered`、`trigger_koware`、`set_koware_draw_group`）。GU 原版地图占用 `0..=27`（`id + 100` 表示夜晚变体），内容插件可通过 `stage::when_ready` 获取 `StageManager` 并直接注册 `28..=99` 的独立 `MapId`、区域数 `area_count`（`1..=13`）及九语言本地化地图名称，无需指定原版模板地图或资源重定向表；任务数据 `questData.ext`（`+20` 字节）可直接写入该 `MapId`（或 `id + 100` 夜晚变体）。

宿主机离线场景资源编解码（`SBC\xff` 碰撞、`SIS\0`、`rAreaInfo`、`rSetItemData`、静态场景 `MOD`/`MRL`）位于 [mhgu-resource](../../mhgu-resource/src/lib.rs)，边境古迹转换示例见 [mhfz-stage-port](../../../tools/mhfz-stage-port/README.md)。未注册任何自定义地图或当前任务使用原版地图时，所有入口均走 GU 原生路径。
