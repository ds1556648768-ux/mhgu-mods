# MHGU SDK · 战斗

[返回 SDK 首页](../README.md)

## 猎人伤害事件

事件服务升级为 `mhgu::HunterDamageV2`（`HDM2`），将订阅与显式上报合并为同一服务。`HunterDamage` 包含物理肉质 `hitzone`（未知或固定伤时为 0）、属性会心 `elemental_crit`、特殊会心 `status_crit` 和可选来源标识 `source: DamageSource { namespace, kind }`。前两个会心标记分别表示正属性伤害获得倍率加成和异常蓄积取整后增加，与物理会心倍率分别读取。`source` 默认为 `DamageSource::NONE`（`0, 0`，GU 原生命中及不需要追踪来源的显式上报均使用此值）；需要区分自身追加伤害来源的插件可自行填写非零 `(namespace, kind)`，并可按需配合 [mhgu-utilities-api](../../mhgu-utilities-api/README.md) 或 [mhgu-utilities 的 C ABI](../../../plugins/mhgu-utilities/README.md#外部-mod-样式与开关注册) 为该来源注册专用配色、字号缩放与 Forge UI 开关。使用本次构建的 SDK 与插件，避免混用不同布局。

在 `scene::when_ready` 的初始化回调中调用 [`combat::damage::observe_hunter_damage`](../src/combat/damage.rs)，可订阅 `mhgu::HunterDamageV2`。无需登记风格或物种。缺少服务或不在 GU 游戏线程时返回 `false`。多个插件可以订阅，同一函数重复登记只触发一次。参见[实用插件](../../../plugins/mhgu-utilities/src/damage_numbers/overlay.rs)。

回调接收 `&HunterDamage`，可复制命中位置、会心倍率、正伤害、物种、部位、猎人槽和本机标记。每次原生命中独立派发，含其他成员控制的怪物。位置为命中时的世界坐标。伤害值取 GU `9D6F8` 返回值，包含防御和唤醒修正，尚未按剩余体力截断。对于不经 GU `170968` 的猎人归属直接伤害（如穿龙棍的追击与引爆），内容插件在通过 `Monster::queue_part_damage` / `queue_part_hit` 取得实际入账值后，可调用 `combat::damage::report_hunter_damage` 显式上报；无订阅者、参数无效或不在游戏线程时返回 `false` 且不安装额外钩子。按物种监听其他来源的部位伤害、仇恨归属与攻击倍率加成，统一通过 `MonsterEntity` 的 `on_damage_queued`、`on_damage_credit` 与 `attack_rate_bonus` 登记。

## 碰撞场景与怪物状态

只读场景、任务等级或跨区怪物名单时，见[场景查询与旧接口迁移](scene.md)。以下接口用于碰撞回调中的实时对象操作。

独立近战和世界判定可用 [bind_strike_contact](../src/combat/melee.rs) 订阅本地命中。GU 的伤害入口确认对应武器判定后，回调提供动作值、会心倍率和可选的怪物出生标识。SDK 检查怪物存活且和猎人在同一区域后，才提供怪物类型、配置 ID 和复活序号，可复制后用于按出生实例记录积蓄。用 [bind_monster_strikes](../src/combat/melee.rs) 可订阅当前客户端所控制怪物的本地与队友命中。按出招者的风格匹配回调，本地猎人可以装备任意武器。本地任务猎人初始化时收到清理回调，可重置上一场任务的累计数据。

[HurtScene](../src/combat/collision/hurt.rs) 在碰撞回调中按 GU 怪物表顺序迭代同区活体怪物。借用的 `Monster` 可查询其出生标识、本地是否控制该怪物、当前启用的受击关节及关节的世界坐标，也可用 `overlaps` 查询世界坐标球是否接触其受击体积。用 `emit_joint_particle` 可在当前怪物关节上发射按世界方向定向的粒子，由 GU 原生模型父节点维持挂载。用 [observe_hurt](../src/weapon/style/world_contact.rs) 可在当前猎人装备其他武器时继续观察碰撞通行，并查询本地或复制的受制动作。

GU 在任务中持续维护怪物管理器的 10 个槽。SDK 直接读取 `5CEB4` 对应的槽表，并按当前区域和存活状态筛选。同一回调有多处使用名单时，可用 `HurtScene::snapshot_monsters` 在栈上采样一次。快照里的怪物借用只在该回调内有效。

可对借用的 `Monster` 调用 [try_ground_hold](../src/combat/collision/hurt/ground_hold.rs)，为本机控制且符合条件的地面怪物请求一段 GU 原生受制动作。联机任务须有活动的 GU 怪物动作同步流程，时长以整数 GU 帧同步。返回的 `GroundHold` 在游戏线程上重新校验怪物出生身份和当前动作。

可通过 `observe_ground_hold` 借用本地或复制的现有受制，查询是否仍在受制和怪物的位置。控制权变化后句柄随同一出生实例查询当前控制成员，只有当前控制端可提前结束计时。

受制结束后的效果可用 `resolve` 在当前 `HurtScene` 查询同区存活的原目标。受制计时生效时，GU 仍计算眩晕、麻痹和睡眠的积蓄与衰减，达标值暂时限制为阈值前一点。普通 GU 控制动作仍执行自身的异常规则。

普通地面受击硬直 `10/0` 可转入受制。`try_ground_hold_replacing_ailment` 还可打断兼容的其他地面动作，或接替计时中的眩晕、麻痹和睡眠。观察端可用 `can_ground_hold_replacing_ailment` 查询同一套入场条件，当前控制端在实际开始受制前会重新校验。

需要接替地面异常动作时，可显式调用 `can_ground_hold_replacing_ailment` 检查资格，再用 `try_ground_hold_replacing_ailment` 请求受制。接受动作后，初始化移除正在计时的眩晕、麻痹或睡眠标志，保留毒、异常积蓄及待结算的异常。

`Monster::stun_parts` 返回受击肉质含气绝系数的部位掩码，`part_has_cut_break` 读取当前破坏阶段是否使用 GU 的切断通道。`Monster::stagger_limit` 读取 GU 任务和怪物倍率计算后的部位硬直上限。`queue_cut_buildup` 调用怪物的切断积蓄入口。`grant_hit_stun` 为指定怪物开启限时零眩晕补值，由该怪物的模拟端结算。`hunter::apply_attack_bonus` 和 `restore_sharpness` 分别使用 GU 的限时攻击加成和斩味恢复入口。

`Monster::hurt_part_joints` 遍历当前有效碰撞行的硬直部位与关节。`drop_material` 在指定世界坐标请求这只怪物的原版掉落物，由 GU 的 rHagi 表、剩余掉落次数和地面检测决定结果。

本地或队员的怪物命中回调可以调用 [VolumeAnchor::from_hit](../src/combat/collision/hurt.rs)，取得命中点和可跨帧保存的受击行挂点。`position_for` 重新核对同区活体、出生身份和受击行，再按 GU 当前姿势展开形状。双关节胶囊按命中点在两端之间的比例跟随，径向偏移限制在当前半径内。挂点失效时返回 `None`。`restrict_contact` 通过 GU `169188` 将已构造的攻击限制到原怪物，部位相交和伤害仍由 GU 判定。

提交世界坐标球体时，[HitShape::single_sphere_radius](../src/combat/collision/shapes.rs) 可读取首组唯一球体的有效半径。若要同步移动世界坐标特效，在绑定释放回调后用 [TrackedUnits::move_world](../src/particle.rs) 更新仍在跟踪的各层，保留发生器进度。

## 接触与停顿

[任务猎人接口](../../../plugins/mhgu-sdk-runtime/docs/hunter-party.md)中玩家和模拟猎人的 `PartContact.local` 都为真。`owned` 单独描述怪物归属。`HunterDamage.local` 仍用于判断玩家本人。格挡、弹刀、左右手命中与停顿按猎人隔离。世界碰撞回调 `bind_pass` 每轮运行一次，风格的 `bind_hurt` 和 `bind_attack` 分别接收各受控猎人的场景。

普通 `Strike::submit` 始终按实际几何执行 GU 碰撞，`MonsterReaction::Topple` 只决定命中后的反应。定向球形攻击可单独绑定目标回调并通过 `Strike::submit_targeted` 提交。[近战接口](../src/combat/melee.rs)

[physical](../src/weapon/style/physical.rs) 提供统一的物理攻击力回调登记。回调可限定在 GU 的左右刀身碰撞槽，也可覆盖同一猎人的独立武器碰撞。风格插件负责数值与生效条件。

扩展武器可用 [combat::melee::Strike](../src/combat/melee.rs) 提交斩击或打击，提供动作值、命中窗口、眩晕积蓄、命中停顿和一组已加载的 HTS。SDK 通过 GU 构造命中，在可用的两槽中保留重叠窗口。已创建的扩展近战窗口随场景时间到期，跨动作保留剩余时间。同一 HTS 组的多个形状共用一个命中编号。HTS 可以使用 `0x4000 + 关节编号` 锚定猎人的主武器部件，GU 在每次展开时读取对应骨骼矩阵。

`Strike::damage` 指定部位积蓄标记及默认物理通道，`Strike::stun` 独立控制眩晕积蓄。独立风格可用 `bind_strike_weights` 登记斩打权重查询，按提交时的动作编号或独立场景判定返回 `HitzoneWeights`。例如同一切断标记可以按不同动作取斩肉质或打肉质。弱点特效与伤害事件使用相同权重。

登记权重规则后，经 `Attack::submit` 或 `stun::submit` 提交的风格攻击沿用 GU 模板的部位标记、属性、会心和武器修正。模板攻击不会触发独立 `Strike` 的命中通知。两种刀身提交路径都在构造结束时按动作和左右手保存权重，判定结束后恢复猎人原值。

使用 `prepare_world_attack` 或 `prepare_world_strike` 时，通过 `bind_world_strike_power` 在插件自己的接触池内核实归属，只对仍在生效的接触返回动作值。场景判定可多次查询权重和归属，查询回调只读数据，把命中收益放在通知回调中。见[运行时结算](../../../plugins/mhgu-sdk-runtime/docs/combat.md#风格近战的斩打判定)。

攻击默认采用 GU 模板的停顿系数。风格可通过 [combat::hitstop::exact_frames](../src/combat/hitstop.rs) 明确指定全停时长，或用 `profiled_frames` 和 `bind` 登记按有效肉质决定全停或减速的规则。时长均使用 GU 场景帧，倒计时和播放倍率由 GU 更新。

格挡停顿可在 `GuardResult::on_block` 中用 `guard::is_monster_contact` 识别来袭来源，并用 `combat::melee::extend_full_hitstop` 延长格挡者的停顿时钟。该函数返回剩余的 GU 场景帧。

独立武器可用 [combat::melee::bind_strike_contact](../src/combat/melee.rs) 监听受控猎人的命中。运行时在 GU 结算会心后按猎人、碰撞槽和原生命中编号匹配近战。场景命中可登记 `bind_world_strike_power`，在自己的接触池中核对当前有效的接触对象并返回其动作值。两者通过同一回调提供原始动作值、生成时的加成及该次命中的实际会心倍率。独立近战的 `Strike::reaction` 可声明 `MonsterReaction::Topple`，用于在 GU 结算伤害后请求可倒地的地面怪物进入 GU 地面倒地动作。控制端用 `MonsterStrikes::restrained_contact` 指定出招者当前束缚的目标部位，其他怪物沿用原生几何判定。

`Strike::submit_group` 将选定的碰撞组传给 GU `2B72D4`。`PartContact::position` 提供 GU 解算后的接触点，可用于世界空间的命中特效。

## 独立判定与伤害

设置 `Strike::deflectable` 后，已登记的 `Rules::deflection` 会处理匹配的近战接触。运行时检查 GU 的心眼等豁免，风格控制器用 `melee::take_deflection` 取得结果并切换动作。

与猎人动作独立的命中可在 [world_contact](../src/weapon/style/world_contact.rs) 的碰撞回调中提交。用 [ContactPool](../src/combat/collision/mod.rs) 保持接触对象地址稳定，由 `prepare_world_strike` 生成 GU 接触对象，再用 `submit_world_capsule` 提供其固定世界坐标。GU 按场景时钟更新命中窗口。风格在切换区域或失去有效的猎人时停用其接触对象。[强化磁冲击示例](../../../plugins/magnet-spike/src/shock.rs)

风格可用 `Contact::struck_monster` 读取 GU 上次接触记录。需要再次命中时，可在加入碰撞队列前用 `renew_hit_serial` 从当前管理器分配新序号，并清空上次命中记录。新序号沿用已有的形状、威力及剩余时间。触发条件和次数由调用者决定。

`world_contact::bind_cut_priority` 可为指定的单胶囊斩击启用部位优先级。运行时在 GU `16C0C0` 结算前比较已经与胶囊相交的有效受击体，使用 `BAB60 → 16DC6C` 取得当前有效斩肉质。选中的受击行连同原胶囊交给 GU 结算一次，同值沿用原版顺序。未登记或回调未选择的攻击继续由 GU 按原顺序结算。[辉烈剑回放](../../../plugins/great-sword-extreme/tests/verify_style.py)

[world_contact::bind_hurt](../src/weapon/style/world_contact.rs) 可为当前本地任务猎人的风格登记受击检测回调。回调通过 [HurtScene](../src/combat/collision/hurt.rs) 使用 GU 的地形、受击形状展开和相交函数，适合磁力标记一类只需要接触位置的效果。命中返回可跨帧保存的部位标记。在猎人动作回调中可用 `Target::position_for` 查询，SDK 会重新检查怪物身份、区域和部位，再解析当前骨骼位置。

`world_contact::bind_impact` 可订阅 GU 确认的独立判定命中。回调收到猎人、判定实例及命中世界坐标，内容插件按自己持有的判定筛选。武器模型可通过 `MotionBanks::encode_model` 绑定指定的骨骼片段。

[world_contact::bind_attack](../src/weapon/style/world_contact.rs) 在 GU 展开攻击形状后、伤害结算前派发。回调可通过 [AttackScene](../src/combat/collision/attack.rs) 用世界坐标球查询当前任务猎人收到的怪物来袭攻击。判定球的位置、半径和时限由风格提供，原版攻击继续进入原有伤害结算流程。需要使用猎人本体时，`AttackScene::visit_body_hits` 以 GU 当前的受击胶囊查询相交攻击，返回各碰撞实例的序号和 HDP 威力。需要等待来袭判定结束时，可用同一序号调用 `AttackScene::strike_is_live`，查询碰撞管理器中的原生活跃状态。

碰撞观察者需要提交部位伤害或切断积蓄时，使用 `observe_resolved_hurt`。该回调在 GU `16B15C` 清空旧伤害队列并结算当前接触后运行，提交的数值由怪物的 `97DDC` 消费。`Monster::queue_part_hit` 同时登记本次命中，让 GU 根据部位耐久和怪物当前状态选择反应。持续伤害可继续调用 `queue_part_damage`。两者均返回 GU `9D6F8` 实际接受的正伤害值（跳过时返回 `0`）；非怪物控制端需要按 GU 防御倍率做只读预览时，可用 `Monster::defense_rate` 读取 `status + 904`。

怪物插件可用 [`sound::Bank::play_monster_at`](../src/sound.rs) 提交私有 SRQR 请求。GU 用第 8 类怪物音源检查区域并复制声源的世界坐标。

## 防御与受制

独立风格可在注册后调用 `guard::own_private_guard_entry(style_id)`。本地猎人执行该风格登记的私有动作时，SDK 从 GU 命令表移除普通防御行，同时拦截控制器以外的防御切招。控制器仍可依招式派生回盾。防御受击槽按原有格挡结算授权。

独立武器通过 [`guard::bind_stance(style, &STANCE)`](../src/weapon/style/guard.rs) 登记常驻的 `guard::Stance`。其 `half_angle` 使用 GU 角度单位。仅在举防标志已开启、耐力达到原生要求且该次攻击可防时接受普通格挡。硬直和消耗沿用 GU。半角为零会停用该配置。

`Stance::feedback` 可选。GU 派发普通格挡或防御点的特效时，回调接收猎人、接触点世界坐标和指向来袭方的水平角。返回的 `guard::Feedback` 用 `effect` 和 `sound` 分别声明已替换的部分。未设置回调或字段为 `false` 时，对应部分保留 GU 原生表现。攻击可能禁止显示特效，请用 `GuardResult::on_block` 处理原地格挡的结算。

风格自行播放格挡成功动作时，使用 `guard::take_for_followup` 取已确认的格挡。需要 GU 原生后退来衔接的风格使用 `guard::take`。

扩展武器可以在私有动作中使用 [`guard::Decision::InPlace`](../src/weapon/style/guard.rs)。风格提供格挡角度与窗口，GU 结算后通过 `GuardResult::on_block` 通知一次，当前动作继续播放，格挡免除伤害、耐力和斩味消耗。

[guard::bind_sharpness](../src/weapon/style/guard.rs) 可为风格登记负向斩味变化的拦截条件。形态切换可用 `hunter::set_sharpness_points` 直接设定点数并刷新 GU 斩味档位。独立碰撞可用 [`Contact::prepare_fixed_damage`](../src/combat/collision/mod.rs) 提交已经计算的固定物理、属性类型和属性值，再由风格提供世界形状。GU 按当前目标的防御、肉质和猎人归属结算。

独立判定初始化后可调用 [`Contact::set_art_gain`](../src/combat/collision/mod.rs) 设置基础狩技积累值。未设置时沿用构造器写入的值，固定伤害判定默认为 0。GU 在确认命中后计算倍率并检查猎人归属、狩技状态和槽位上限。

`guard::bind_in_place` 让私有防御姿势在生效时提供格挡半角和确认格挡后的结算回调。回调收到相对正面的来袭角、GU 有效防御威力及命中伤害，可请求普通防御受击动作，并返回剩余的削血。攻击排除和防御强化资格由 GU 运行时检查。

## 怪物世界攻击的成组扫掠

`MWS1` 的成组扫掠通过 `spawn_world_shell_group` 为一组 HTS 形状分配一个攻击句柄。形状数必须与实际组相符，序号 `0xffff` 由 GU 分配，也可传入本次攻击已有的原生命中序号。用 `sweep_world_group` 一次提交全组，每个胶囊有独立端点及半径，共用伤害、持续时间与状态。碰撞管理器余量不足时整组跳过当轮扫描。结果和取消复用 `world_attack_contact` 和 `cancel_world_attack`。

ARM32 的 `MWS1` 函数表保留偏移 0、4、8 的创建、单球提交、结果查询，在 12、16 追加成组创建和提交。单球在同一轮重复提交时取最后一次有效提交。SDK 用内部保留查询 `contact(0, 0)` 取得表长，旧运行时返回 `-1`，新版返回 20。读取追加项前检查表长，旧运行时上的成组创建返回 `None`，提交返回 `false`。使用成组功能的内容与新版运行时成套部署。
