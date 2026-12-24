# MHGU SDK · 战斗

[返回 SDK 首页](../README.md)

## 猎人伤害事件

事件服务升级为 `mhgu::HunterDamageV2`（`HDM2`），将订阅与显式上报合并为同一服务。`HunterDamage` 包含物理肉质 `hitzone`（未知或固定伤时为 0）、属性会心 `elemental_crit`、特殊会心 `status_crit` 和可选来源标识 `source: DamageSource { namespace, kind }`。前两个会心标记分别表示正属性伤害获得倍率加成和异常蓄积取整后增加，与物理会心倍率分别读取。`source` 默认为 `DamageSource::NONE`（`0, 0`，GU 原生命中及不需要追踪来源的显式上报均使用此值）；需要区分自身追加伤害来源的插件可自行填写非零 `(namespace, kind)`，并可按需配合 [mhgu-utilities-api](../../mhgu-utilities-api/README.md) 或 [mhgu-utilities 的 C ABI](../../../plugins/mhgu-utilities/README.md#外部-mod-样式与开关注册) 为该来源注册专用配色、字号缩放与 Forge UI 开关。使用本次构建的 SDK 与插件，避免混用不同布局。

在 `scene::when_ready` 的初始化回调中调用 [`combat::damage::observe_hunter_damage`](../src/combat/damage.rs)，可订阅 `mhgu::HunterDamageV2`。无需登记风格或物种。缺少服务或不在 GU 游戏线程时返回 `false`。多个插件可以订阅，同一函数重复登记只触发一次。参见[实用插件](../../../plugins/mhgu-utilities/src/damage_numbers/overlay.rs)。

回调接收 `&HunterDamage`，可复制命中位置、会心倍率、正伤害、物种、部位、猎人槽和本机标记。每次原生命中独立派发，含其他成员控制的怪物。伤害取 GU `9D6F8` 的返回值，包含防御和唤醒修正，尚未按剩余体力截断。带猎人归属的直接伤害用 `DirectHit::apply`，已入队的伤害无需另行上报。全局监听和显式展示仍使用 `combat::damage`。按物种监听其他来源的部位伤害、仇恨归属与攻击倍率加成，使用 `MonsterEntity` 的 `on_damage_queued`、`on_damage_credit` 与 `attack_rate_bonus`。

## 碰撞场景与怪物状态

只读场景、任务等级或跨区怪物名单时，见[场景查询与旧接口迁移](scene.md)。以下接口用于碰撞回调中的实时对象操作。

独立近战与场景攻击用 `HitHooks::on_strike` 取得受控猎人的动作值、会心倍率和可选的怪物出生标识。SDK 只为存活且与猎人同区的怪物提供类型、配置 ID 和复活序号。`on_monster` 在怪物控制端接收出招者对应风格的命中，包括队友的攻击。`begin_hunt` 可清理上一场任务的累计数据。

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

## 猎人攻击结算

用 [`combat::hit`](../src/combat/hit.rs) 管理一次攻击的策略和各阶段回调。风格注册成功后调用一次 `hit::bind(style.id, &hooks)`。运行时复制整份 `HitHooks`，重复绑定会替换原配置。每次提交用 `HitPolicy` 指定本击的选部位、斩打权重、眩晕、停顿、反应、碰撞组与标签。`Setting::Inherit` 保留原值，`Set(0)` 明确指定零。

```rust
use mhgu_sdk::combat::hit::{self, HitHooks, HitPolicy, PartPriority};

let hooks = HitHooks {
    on_damage: Some(on_damage),
    ..Default::default()
};
let bound = hit::bind(style.id, &hooks);
```

在攻击事件帧提交已准备好的 `Strike` 和 `HitShape`。例如这次攻击只优先选择打击肉质最高的相交部位，保留 `strike` 中的伤害类型和眩晕值。

```rust
let submitted = HitPolicy::DEFAULT
    .prioritize(PartPriority::BestBlunt)
    .group(group, tag)
    .strike(actor, &strike, &shape);
```

GU 驱动各阶段。一个判定可访问多个目标，每次访问都有独立的 `HitContext`。`actor`、`hit` 和 `target` 只在回调期间有效。跨帧保存猎人身份和怪物出生标识，按 `serial` 区分同槽的新判定。`tag` 由提交方定义。

| 阶段 | 接口和触发条件 |
| --- | --- |
| 创建 | `submit` 取装备的 HDP 模板，`strike` 构造独立近战，`world`、`world_strike` 和 `fixed` 初始化持有的接触对象。提交时保存策略，`weights` 只在没有显式权重时查询。 |
| 展开 | `enqueue` 每轮一次，`expand` 提供世界形状。`attack_pass`、`hurt_pass`、`observe_hurt` 可在 GU 展开后查询场景。 |
| 选部位 | 定向球用 `target`。普通攻击按提交时指定的部位策略选择，未指定时才查询 `select_part`。 |
| 记录与物理结算 | `on_mark` 接收 GU 记录的怪物目标，也覆盖原生追加攻击。`physical` 修正武器攻击力。GU 计算有效肉质后执行停顿规则、刀身首次反馈、`on_contact` 和弹刀规则。 |
| 会心结算 | `on_resolved` 提供世界坐标和最终会心倍率。需要动作值和归属信息时用 `on_monster`、`on_part`、`on_strike`。此时仍可能没有正伤害。 |
| 伤害入队 | GU 接受正伤害才调用 `on_damage`，随后通知全局伤害监听者。直接伤害从此阶段进入。 |
| 收尾 | `on_finish` 在本目标的查询结束时执行，包含未相交的候选。`finish_pass` 在整轮 GU 接触完成后执行。 |

各动作只经过 GU 实际执行的阶段。固定伤害、免疫、被拒绝的目标和空挥会跳过部分回调。武器无需自行调用下一阶段。对一次伤害产生的收益只在相应阶段登记一次。参见[结构迁移](migration.md#猎人攻击结算迁移)和[运行时入口](../../../plugins/mhgu-sdk-runtime/docs/combat.md#猎人攻击结算链)。

### 部位优先级

`PartPriority` 只决定本次用哪个受击行。斩打通道、部位破坏标记和基础眩晕值分别由权重、攻击数据与眩晕设置决定。

| 策略 | 选择规则 |
| --- | --- |
| `Native` | 默认使用 GU 原有顺序。登记了动态选择时，回调返回 `Native` 也保留原顺序。 |
| `BestCut` | 比较怪物当前状态修正后的斩击肉质。 |
| `BestBlunt` | 比较怪物当前状态修正后的打击肉质。 |
| `BestStun` | 比较当前肉质表中大于零的眩晕系数。没有正系数时保留原顺序。 |

仅比较与原单球或单胶囊相交的有效受击体。同分保留靠前的行。复合形状、特殊攻击类别及无法取得肉质时沿用 GU 顺序。优先级只改变本次查询的起始行，不扩大范围，不写入共享攻击体和受击体，也不会为同一目标追加一次伤害。

`HitPolicy::targeted().strike(...)` 为显式定向球。`target` 指定目标和受击行，优先于普通部位策略。定向时仅调整本次查询栈上的球心副本。

## 接触与停顿

[任务猎人接口](../../../plugins/mhgu-sdk-runtime/docs/hunter-party.md)中玩家和模拟猎人的 `PartContact.local` 都为真，`owned` 单独描述怪物归属。`HunterDamage.local` 表示玩家本人。格挡、弹刀、左右手命中与停顿按猎人隔离。`on_part` 返回实际命中的硬直部位、肉质、关节、位置、标签及双方控制权。

模板攻击沿用 GU 的武器修正、属性和会心。`HitHooks::physical` 的 [`Rule`](../src/weapon/style/physical.rs) 可限定左右刀身槽或覆盖其他武器接触。独立 [`Strike`](../src/combat/melee.rs) 使用空闲刀身槽，按场景时间保留跨动作的剩余窗口。HTS 组内的形状共用命中编号，主手和副手关节分别用 `0x4000` 和 `0x4100` 加关节号。

`Strike::damage` 决定部位积蓄标记及默认物理通道。`HitPolicy::weights` 显式覆盖本击权重，`HitHooks::weights` 可按提交时的动作和类型选择。弱点特效与伤害事件使用相同权重，查询后恢复猎人原值。`HitPolicy::stun` 独立控制眩晕值。

默认停顿取 GU 模板。用 [`combat::hitstop::exact_frames`](../src/combat/hitstop.rs) 请求全停，或用 `profiled_frames` 配合 `HitHooks::hitstop` 按有效肉质选择全停或减速。`first_impact` 按受控猎人、刀身、动作和命中序号提供一次反馈。`Attack::DEFLECTABLE` 或 `Strike::deflectable` 启用 `HitHooks::deflection`，运行时保留 GU 心眼等豁免。控制器通过 `hit::take_deflection` 消费弹刀结果。

格挡停顿可在 `GuardResult::on_block` 中用 `guard::is_monster_contact` 识别来袭来源，并用 `combat::melee::extend_full_hitstop` 延长格挡者的停顿时钟。该函数返回剩余的 GU 场景帧。

## 独立判定与伤害

用 [`ContactPool`](../src/combat/collision/mod.rs) 保持接触对象地址稳定。`world` 取自备 HDP 行，`world_strike` 取独立近战数据，`fixed` 取固定伤害。运行时记录归属、动作值和策略，插件在展开时用 `submit_world_capsule` 等提供世界形状。[强化磁冲击示例](../../../plugins/magnet-spike/src/shock.rs)

`Contact::struck_monster` 读取 GU 上次接触记录。中断、换区或失去猎人时，核对所有者和 `hit_serial()` 再 `disable()`。追加判定可在入队前用 `renew_hit_serial` 清空旧命中并换号，继承同一接触的形状、威力、策略与剩余时间。GU 重新使用槽位时不会继承旧策略。`MonsterReaction::Topple` 在命中后请求原生地面倒地反应。

`HitHooks::hurt_pass` 通过 [`HurtScene`](../src/combat/collision/hurt.rs) 查询地形、受击形状和交点。跨帧使用 `Target::position_for` 重新核对身份、区域和部位，再按当前姿势解析位置。`attack_pass` 通过 [`AttackScene`](../src/combat/collision/attack.rs) 查询来袭攻击。`visit_body_hits` 用猎人受击胶囊取得碰撞序号及 HDP 威力，`strike_is_live` 查询同一判定是否仍活跃。

`finish_pass` 在 GU `16B15C` 清空上一轮队列并处理接触后运行。已知硬直部位的直接攻击用 `DirectHit::new(slot, part, amount, point).apply(monster, issuer)`。`mark_hit()` 另置原生命中标志，供 `97DDC` 选择部位反应。直接攻击跳过选部位、会心和停顿，`HitContext::is_direct()` 为真，`hit` 和 `serial` 均为零。原出招者已离场时不向替换者派发回调。非控制端可用 `preview` 显式上报展示值，不入伤害队列，不触发 `on_damage`。无猎人命中收益的持续伤害仍可使用 `Monster::queue_part_damage`，切断积蓄用 `queue_cut_buildup`。

怪物插件可用 [`sound::Bank::play_monster_at`](../src/sound.rs) 提交私有 SRQR 请求。GU 用第 8 类怪物音源检查区域并复制声源的世界坐标。

## 防御与受制

独立风格可在注册后调用 `guard::own_private_guard_entry(style_id)`。本地猎人执行该风格登记的私有动作时，SDK 从 GU 命令表移除普通防御行，同时拦截控制器以外的防御切招。控制器仍可依招式派生回盾。防御受击槽按原有格挡结算授权。

独立武器通过 [`guard::bind_stance(style, &STANCE)`](../src/weapon/style/guard.rs) 登记常驻的 `guard::Stance`。其 `half_angle` 使用 GU 角度单位。仅在举防标志已开启、耐力达到原生要求且该次攻击可防时接受普通格挡。硬直和消耗沿用 GU。半角为零会停用该配置。

`Stance::feedback` 可选。GU 派发普通格挡或防御点的特效时，回调接收猎人、接触点世界坐标和指向来袭方的水平角。返回的 `guard::Feedback` 用 `effect` 和 `sound` 分别声明已替换的部分。未设置回调或字段为 `false` 时，对应部分保留 GU 原生表现。攻击可能禁止显示特效，请用 `GuardResult::on_block` 处理原地格挡的结算。

风格自行播放格挡成功动作时，使用 `guard::take_for_followup` 取已确认的格挡。需要 GU 原生后退来衔接的风格使用 `guard::take`。

扩展武器可以在私有动作中使用 [`guard::Decision::InPlace`](../src/weapon/style/guard.rs)。风格提供格挡角度与窗口，GU 结算后通过 `GuardResult::on_block` 通知一次，当前动作继续播放，格挡免除伤害、耐力和斩味消耗。

[guard::bind_sharpness](../src/weapon/style/guard.rs) 可为风格登记负向斩味变化的拦截条件。形态切换可用 `hunter::set_sharpness_points` 直接设定点数并刷新 GU 斩味档位。独立碰撞可用 [`HitPolicy::fixed`](../src/combat/hit.rs) 提交已经计算的固定物理、属性类型和属性值，再由风格提供世界形状。GU 仍应用目标防御和猎人归属，固定物理部分跳过斩打肉质。

独立判定初始化后可调用 [`Contact::set_art_gain`](../src/combat/collision/mod.rs) 设置基础狩技积累值。未设置时沿用构造器写入的值，固定伤害判定默认为 0。GU 在确认命中后计算倍率并检查猎人归属、狩技状态和槽位上限。

`guard::bind_in_place` 让私有防御姿势在生效时提供格挡半角和确认格挡后的结算回调。回调收到相对正面的来袭角、GU 有效防御威力及命中伤害，可请求普通防御受击动作，并返回剩余的削血。攻击排除和防御强化资格由 GU 运行时检查。

## 怪物世界攻击的成组扫掠

`MWS1` 的成组扫掠通过 `spawn_world_shell_group` 为一组 HTS 形状分配一个攻击句柄。形状数必须与实际组相符，序号 `0xffff` 由 GU 分配，也可传入本次攻击已有的原生命中序号。用 `sweep_world_group` 一次提交全组，每个胶囊有独立端点及半径，共用伤害、持续时间与状态。碰撞管理器余量不足时整组跳过当轮扫描。结果和取消复用 `world_attack_contact` 和 `cancel_world_attack`。

ARM32 的 `MWS1` 函数表保留偏移 0、4、8 的创建、单球提交、结果查询，在 12、16 追加成组创建和提交。单球在同一轮重复提交时取最后一次有效提交。SDK 用内部保留查询 `contact(0, 0)` 取得表长，旧运行时返回 `-1`，新版返回 20。读取追加项前检查表长，旧运行时上的成组创建返回 `None`，提交返回 `false`。使用成组功能的内容与新版运行时成套部署。
