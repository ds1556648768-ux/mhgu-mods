# MHGU SDK · 武器风格

[返回 SDK 首页](../README.md)

## 武器风格插件

`weapon::style::action::command::bind_native_filter(style_id, keep)` 对当前风格绑定的每张 GU 命令表检查原版行。回调接收目的动作的组号与槽号，返回 `false` 即排除该行。适用于多个表共同引用同一底层武器动作的情况。风格追加的派生和游戏直接发出的切招请求仍走原有入口。

[mhfz-sdk](../../mhfz-sdk/README.md) 在本 SDK 的 GU 接口上提供极型武器共用的 Frontier 动作、输入及表现逻辑。

[StyleRegistry](../src/weapon/style/registry.rs) 在 GU 游戏线程访问风格注册器。内容插件在 Forge 入口调用 `registry::when_ready`，在回调中执行一次 `registry.register(&STYLE, name, description)`。常驻的 `Style` 描述符提供动作编号、狩技槽位数、控制器引用及可选的请求和防御规则。`Style.id` 是从 10 起分配的自定义风格编号，角色存档和联机共用。用 `style::selected(weapon)` 查询启用的自定义风格，独立控制器接管期间返回 `None`，退出后恢复装备选择。实际用法见[极型大剑](../../../plugins/great-sword-extreme/src/lib.rs)。

## 猎人控制器组

[任务猎人接口](../../../plugins/mhgu-sdk-runtime/docs/hunter-party.md)用 `party::member(actor)` 和 `HunterStates<T>` 管理四个 GU 位置。玩家与模拟猎人都能进入独立组，`enter` 和 `resume` 的 `peer` 仅对远端为真。`camera_*`、计量槽与 `sync` 只服务实际玩家。不要用槽号判断玩家身份。

[`weapon::controller`](../src/weapon/controller.rs) 通过 `mhgu::ControllerManagerV1`（`HCM1`）管理每名猎人的控制权。一个 `ControllerGroup` 可以包含多个 `HunterController`，每次只运行一个成员。共享逻辑在成员内部组合。HUD、粒子释放、接触观察等订阅仍按各自的登记规则调用。

| 类型 | 注册方式 | 选择方式 |
| --- | --- | --- |
| 装备组 | 优先级、`slot`、`packet_group` 都为 0。`Style.controls` 指向常驻成员，成员 ID 与风格 ID 相同。随风格或扩展武器注册一次 | 玩家按装备与菜单选择确定成员。模拟猎人按出生前预约确定成员。`controls: None` 允许只替换资源的风格。队友使用已登记的远端回放 |
| 独立组 | 优先级大于 0。在 Forge 入口使用 `controller::when_ready`，在就绪回调里调用成员的 `register()`。每个成员占用 GU 组 16 中唯一的 `0x8100..=0xffff` 槽 | 由游戏线程事件请求 `start(actor, value)`，或由 `select(actor, &mut value)` 返回组内成员 ID。选择器返回 0 时不发起新请求 |

组 ID 和成员 ID 均非零，成员 ID 在组内唯一。不同 NRO 可用同一组 ID，优先级与组回调必须一致。高优先级先选，同优先级按组 ID 从小到大选择。组的 `matches(actor)` 判断本地环境，暂停期间仍检查，失效即退组。显式请求不能抢占更高排名的组。未命中注册项时保留 GU 行为。

| 生命周期 | 约定 |
| --- | --- |
| `enter(actor, peer, value)` | 可选。独立组在 GU 接受槽后启动。返回 `false` 将撤销请求，原控制器保持运行。新成员确认成功后，才暂停原组或替换同组成员 |
| `update(actor, &Input)` | 必填。返回 0 消费本帧，`style::PASS` 让 GU 派发公共动作。私有槽不会进入原版武器表。独立组可返回 `FINISH` 退出，或在保留原生动作后返回 `RETURN_TO_SLOT` |
| `suspend(actor)` | 取消本次动作、输入缓存和临时效果。武器自己保留跨动作资源 |
| `resume(actor, peer, value)` | 恢复有效成员或从保留的 GU 动作返回私有槽，收到最近一次同步值。返回 `false` 时退出该成员并继续向下查找 |
| `exit(actor, reason)` | 必填。清理该猎人所属状态。`Rejected` 可能早于起播。`Retired` 只允许用地址定位旧记录，禁止解引用猎人 |
| `ControllerGroup.notify` | 可选。组收到 `Enter`、`Suspend`、`Resume`、`Exit`。同组换成员和从保留的原生动作返回都不重复通知组。退出通知中猎人可能已失效 |

`filter_input` 在 GU 屏蔽菜单输入后、解析狩技与公共指令之前修改当前受控猎人的 `Buttons`。独立组可用 `keep_native(actor, group, slot)` 保留指定的原生动作，并在 `update` 返回 `PASS` 让 GU 执行。原生强制动作、受制状态、力尽和换区优先处理。攀爬期间保留 GU 独占派发。事件中可用 `release(actor)` 释放活动或暂停的独立成员，更新回调内用返回值退出。

可选回调包括 `camera_yaw`、`camera_lens`、`camera_offset`、`physical_factor`、`attack_row`、`allow_hitstop` 和 `allow_effect`。物理倍率接受非负有限值（含零），其他值沿用 GU。`packet_group` 默认 0，仅本地生效。为非零报文组提供 `receive` 后，可用 `sync(actor, value)` 发送变化的 16 位状态。详见[联机约定](../../../plugins/mhgu-sdk-runtime/docs/network.md#控制器组报文)和[独立示例](../../../plugins/mhgu-sdk-runtime/examples/plugins/controller.rs)。

风格 ABI 使用 `StyleRegistryV4`、`StyleStartupV4`、`StyleRulesV4` 和 `WeaponRegistryV9`。新攻击接口由 [`HunterHitV1`](migration.md#猎人攻击结算迁移) 提供，存档里的风格 ID 和装备 ID 保持不变。

## 命令、运动与退出

[输入快照](../src/weapon/style/input.rs)的 `Buttons::native` 和 `Buttons::filtered` 读取 GU 2A79CC 保留的原始和过滤后四组低位按键。先检查 `commands_enabled`、`item_selector_active` 和 `action::forced`，动作阶段用 `action::phase`。在过滤器内使用传入的按键和 `item_selector_owns_buttons` 判定道具栏优先权。

[`character::Character`](../src/character.rs) 的 `scene_frames` 为未乘移动倍率的场景帧，[移动](../src/weapon/style/movement.rs)的 `height_above_floor` 为猎人根节点相对缓存地面的高度。需要同步当前动作层时可显式调用 `action::set_running_layer_rate`，由调用者指定保持冻结的速率阈值。[`hunter::grant_super_armor`](../src/hunter.rs)（`+10288` 普通抗硬直）和 `hunter::grant_impact_resistance`（`+10296` 强霸体/抗冲击，由 GU `2F147C` 判定）均只延长现有计时，不缩短已有更长效果。以上接口仅操作回调中的活猎人。

输入过滤器可调用 `input::item_selector_owns_buttons`，在 GU 道具栏打开期间将按键交还原生处理。它读取当前键位和道具栏的开启状态。

GU 从武器动作组派发已登记的招式编号（0–255）。`Input` 提供 GU 已解析的公共和武器指令，`request` 处理 GU 已接受的拔刀和武器切招请求。公共动作可返回 `PASS` 交给 GU。控制器始终接收有效的借用输入，退出由独立的 `exit` 回调处理。

[action::play_motion](../src/weapon/style/action.rs) 通过 `53A06C` 启动主动作层，同步记录本次基础插值时长供后续 `53A0F8` 按播放速率换算，并在实际玩家切动作成功时对齐 GU `281998`/`281A70`/`281B4C` 调用 `19998` 重置任务镜头动作覆盖（FOV/目标偏移/固定镜头）。

[input](../src/weapon/style/input.rs) 读取 GU 的组合键状态、过滤后的 X／A 按下沿和当前附加肩键。通过 [movement](../src/weapon/style/movement.rs) 查询摇杆方向、应用朝向和使用原生耐力入口。方向派生用 `command_stick_yaw`，攻击执行时转向用 `attack_turn_yaw`，两者均读取猎人的 GU 指定方向类型。回避准入复用 `has_evade_stamina` 检查体术、料理和免耗效果。需要消耗强走时间的招式用 `spend_stamina` 先结算 GU 的单次耐力消耗，再以 60 Hz 帧数缩短强走药和强走旋律。读取任务专用字段前，用 [hunter::is_quest](../src/hunter.rs)（或 `Hunter::is_quest`）核对角色类型。

需要读取按下时方向的风格可使用 `DeferredAttack`。仅在 GU 等待 X＋A 时保存过滤后的单键采样，确认同动作内的对应单键时取出。各风格自行选择需要采样的派生。

风格招式可用 `movement::set_evade_invulnerability` 重设 GU 的回避无敌计时，或用 `grant_evade_invulnerability` 取当前余量和新时长中的较大值，用 `evade_invulnerability_remaining` 查询剩余时间；同理可用 `set_body_push_ignore`、`grant_body_push_ignore` 与 `body_push_ignore_remaining` 操作 GU 的体格防推挤计时（`actor + 5292`，供 `281920` / `17C9D0` 在有效期内跳过怪物模型推挤）。时长均以 GU 帧为单位，由招式根据当前技能和动作事件计算。

私有空中招式通过 [action::start_airborne_weapon_state](../src/weapon/style/action.rs) 进入 GU 空中移动。用 [movement::motion_frames](../src/weapon/style/movement.rs) 读取包含移动倍率的时间增量，再将每 60 Hz 帧的速度和加速度交给 `advance_airborne`。该入口调用 GU 的位移积分，叠加本次更新的前向和竖直距离，再检查墙体和落地。传 `Some(0.)` 使用脚底落地检查，也可以提供其他接触距离或传 `None` 延迟检查。着地高度由 GU 的地形探测决定。返回更新后的速度、阻挡和着地结果，供风格选择后续动作。

私有招式进入地面动作时，`action::start_weapon_state` 按 GU 地面动作的规则清除空中标志。可在动作更新中通过 [movement](../src/weapon/style/movement.rs) 叠加本帧的有符号世界距离。`displace_forward` 沿猎人当前朝向移动，`displace_vertical` 可在起手尚未切入空中模式时叠加竖直位移。GU 随后继续结算原有动作根轨和地形接触。

需要像 GU 步行、待机一样保持直立的地面动作，可在配置移动后调用一次 [`movement::keep_upright`](../src/weapon/style/movement.rs)。它通过 GU `28321C` 只清除当前动作的坡面倾斜标志，保留根位移、朝向和地形碰撞设置。GU `2E91FC` 继续逐帧平滑俯仰与侧倾。下个动作按自身移动配置决定是否随坡倾斜。

私有地面招式收招可用 `action::finish_weapon_state` 接回 GU 原生待机。需要指定混合时长时，`action::finish_weapon_state_with_blend` 通过 GU `2B6E94` 提交参数。正值经原生层播放多计两个 60 Hz 帧。

`Style::commands` 可在 GU 装载命令表时追加一组有序的武器派生，由 GU 缓冲先接收的输入并在指定帧切换动作。`action::enter` 走 GU 的公共动作切换。已判定的单条派生可通过 `action::transition` 提交，狩技使用 `Transition::HUNTER_ART`。`action::play_motion` 使用猎人的原生动作编码。[`HitPolicy::submit`](combat.md#猎人攻击结算) 把动作值和形状交给 GU 的攻击构造器及武器修正。注册器在大剑的首个有效攻击事件处理兽魂附身。`guard::Policy` 提供一次格挡结果，注册器负责把结果交给 GU 的受击、斩味和回正流程，内容插件可以用 `guard::take` 进入后续招式。

绕开 GU 原生回避动作的持刀回避，在动作被接受后调用一次 `movement::record_drawn_evade`。空中回避调用 `movement::record_airborne_evade` 以保留飞行地形标志。两个入口共用 GU 的异常恢复 `2A645C`（包括爆破）、火属性异常恢复 `2DF834` 和刃鳞研磨 `2DF9D0`。按这个顺序，`Roll` 使用类别 0／0／0，`Step` 使用 1／2／0，`LanceHop` 使用 1／1／3，`DemonStep` 使用 1／3／6。各状态、地形和消除阈值由 GU 处理。回避登记和无敌计时可在各自的事件帧独立调用。

## 资源与表现

[粒子接口](../src/particle.rs)与[猎人接口](../src/hunter.rs)提供 `hunter::weapon_parent` 获取已就绪的主手粒子父节点，`particle::model_path_starts_with` 在模型发生器回调内按调用者给出的路径前缀匹配。资源路径、绘制策略与颜色调整由内容方登记。

[preload](../src/weapon/style/preload.rs) 登记本地风格在 GU 完成任务猎人初始化后执行的资源准备回调。[MotionBanks](../src/weapon/style/action/motion_bank.rs) 缓存男女模型共用的 LMT。首次播放时才绑定运行时 bank，按装备模型选择基础片段或槽号加 128 的专用片段。私有 HTS 可通过 [CachedHitShape](../src/combat/collision/shapes.rs) 复用已加载资源。

[archive::bind](../src/archive.rs) 为内容登记私有归档及可选依赖，由 GU 在首次匹配路径时加载。[part_motion::begin_motion](../src/weapon/style/part_motion.rs) 重播关联部件并沿用 GU 的混合推进。需要保持起播姿势的内容可显式指定恢复推进时剩余的 GU 场景帧数。

扩展武器风格可用 [`hud::bind_meter`](../src/weapon/style/hud.rs) 登记任务内分段槽。回调提供余量、每格容量、格数、可选距离提示及最多两条附加进度。SDK 在原生斩味指示旁绘制一至八格。提供 `MeterSprite` 时按武器图集绘制，可相对斩味指示或屏幕中心定位。1024 像素高的 `GaugePlate` 图集用 `with_cells` 指定可见裁片。行距取 32 像素与裁片高度中的较大值。可选的 `MeterOverlay` 可给槽首和各个已充满的格子提供贴图帧，用于消耗与回充提示。可选的 `MeterPanel` 用于显示武器临时状态，回调提供静态 UTF-8 标题和最多两条进度。武器插件管理动画时钟，SDK 通过 GU HUD 绘制帧。回调参数用于匹配当前状态的猎人，怪物位置及动作数据应在所属场景回调中采样。

风格的动作编码器识别到自己负责的请求却无法播放时，可以返回 `action::NO_MOTION`。GU 的动作层据此返回失败。已进入私有状态的受控猎人可调用 `abort_weapon_motion`，按当前地面或空中状态交回 GU。

[rules](../src/weapon/style/rules.rs) 为已注册的风格提供可选的格挡半角、公共动作结束条件和状态栏技能适用性回调。弹刀规则通过 [`HitHooks::deflection`](combat.md#接触与停顿) 登记。[particle](../src/particle.rs) 提供模型粒子绘制与释放回调的登记接口。`hunter::weapon_joint_pose` 从已绑定的主武器部件复制关节矩阵。`pose_world_unit` 通过 GU 原生入口更新仍在播放的世界粒子坐标和朝向。`Bank::emit_with_anchors` 共用一次 GU 原生资源获取，为同一路由的各层提交独立锚点。`Anchor::JointAngles` 让粒子随关节移动并保留提交时的世界旋转。

需要跟随独立场景对象的特效可使用世界坐标发射。持有单位句柄时，通过 `on_release` 在原生释放前移除记录，在游戏线程用 `move_world_unit` 更新已提交单位的位置，保留其播放进度。对象结束时，先移除记录再调用 `stop_unit`。[磁力弹与部位标记示例](../../../plugins/magnet-spike/src/fx.rs)

[feedback](../src/weapon/style/feedback.rs) 通过 GU 武器入口 `2A063C` 请求指定镜头预设，可指定本次震动的场景帧数。`camera_vertical` 接受当前位置所需的纵向位移峰值，并从 GU 原版预设中选择最接近的一档。内容插件用 `PadBank` 预读自己的 `rVibration` 资源，按槽位请求本地手柄震动。GU 的 `sVibration` 管理播放时长、优先级和控制器路由，播放遵守游戏震动开关。[HitPolicy::first_impact](../src/combat/hit.rs) 可在提交刀身判定时登记一次接触回调，取得首次怪物接触的有效肉质。换招或同一刀身登记新判定时，旧回调失效。

[HunterController](../src/weapon/controller.rs) 可登记任务镜头回调。`camera_yaw` 返回水平视角的 GU 角度单位，返回 -1 时由游戏决定视角。注册器在原版按键处理前应用该角度。`camera_lens` 在普通任务镜头的碰撞检查前按 GU 帧数调整视野角、水平半径和相对猎人高度。`camera_offset` 为视图更新提供临时的垂直震动。

扩展装备可通过 `part_motion::bind_offhand` 为单件装备指定副手模型与动作库，或通过 `part_motion::bind_offhand_template`（`mhgu::WeaponOffhandTemplate` / `WOFT`）为整类自定义 `WeaponId` 登记共享的副手动作与覆盖层模板，由 JSON 清单中各武器的 `offhand_model` 字段自动实例化，无需在代码内硬编码装备编号或清单路径。副手与主手使用同一装备归档。独立近战的 `HitPolicy::group` 选择 GU HTS 组并携带调用者的招式编号。`HitHooks::on_part` 返回本次击中的部位、关节、GU 当前肉质行、本机攻击者和怪物控制权标志。怪物控制端可用 `DirectHit::apply` 将伤害加入 GU 部位结算。

[`hunter::contact`](../src/hunter.rs)（或 `Hunter::play_contact_sound`）在内容显式请求时调用 GU 的地面脚步、整体防具、腕甲或腰甲音效，使用当前猎人的地面和装备。

使用私有音库替换[格挡声](combat.md#防御与受制)等原生音效时，[`Bank::try_play_hunter_at`](../src/sound.rs) 在音频引擎、音库或请求不可用时返回 `false`。返回 `true` 表示已将带世界坐标的请求交给 GU，实际播出仍受区域和混音队列限制。

## 联机与装备

[remote](../src/weapon/style/remote.rs) 提供 GU 名册查询和远端状态存储。风格注册成功后，用 `bind_playback` 一次提交常驻的 `Playback` 描述符，包含动作回放 `tick`、可选的逐帧观察 `observe` 和动作包状态 `action_state`。注册器校验当前武器的动作包是否有可用位，校验通过后才登记整份描述符。

插件定义状态值及回放逻辑。读取远端装备前按当前名册核对猎人，角色离场、换武器或槽位更换时释放旧状态。

用 `send_monster_state` 可发布由本机控制的同区怪物状态及两个附加数据字，用 `bind_monster_state` 订阅同区控制端发来的出生实例、来源和快照。用 `send_monster_exchange` 和 `bind_monster_exchange` 在已注册武器的猎人与对应怪物控制端之间发送带序号的请求、确认和结束。SDK 核对 GU 房间成员、所在区域、当前装备、控制权与怪物出生实例。

使用 GU 公共收刀的风格可通过 `bind_sheathe` 登记常驻 `Sheathe` 描述符，提供冲刺动作 ID 和两种片段的显式编码请求。注册器把收刀变体加到原生动作包，并将接收到的变体交给风格的动作编码回调。

底层是弓或弩时，扩展近战仍保留原生装备记录。注册器在 `DEE34` 和 `4D0788` 分别提供近战的能力计算分类和技能详情分类，在 `2DF9D0` 和 `2AC990` 使用 GU 普通近战的刃鳞研磨和收刀斩味回复规则。GU 原生装备、远程扩展和底层为近战的扩展沿用原生分类。

扩展武器通过 [`remote::bind_playback`](../src/weapon/style/remote.rs) 登记队友动作回放。`ActionState` 可随动作包携带一个 0–7 的值，例如用于选择共有动作下的武器部件姿势。注册器根据收到的装备资料选择回放，内容插件按队友分别保存游标。[磁斩锤回放实现](../../../plugins/magnet-spike/src/peer.rs)

已注册联机回放的武器风格可调用 [`remote::bind_position_events`](../src/weapon/style/remote.rs) 登记任务位置事件。发送时沿用 GU 的任务位置包，在保留位携带 27 位武器数据。SDK 验证发射者装备，并把发射者的原生坐标一起交给接收回调。内容插件负责载荷格式、重复事件和效果清理。[磁力弹回放](../../../plugins/magnet-spike/src/magnet/network.rs)

扩展武器可通过 `remote::bind_target_events` 接收队友的怪物部位接触，再用 `remote::send_target_event` 发送本地扫掠取得的 `Target`。SDK 复用 GU 的怪物资料包，按原生发送者槽、装备、区域、怪物配置 ID、复活序号和受击形状行解析目标。风格使用事件序号处理先后顺序，可在后续动作中继续查询目标骨骼上的接触点。[怪物接触接口](../src/weapon/style/remote.rs)

`remote::bind_position_state` 通过 `PositionState` 登记 GU 周期位置包的编解码回调。`PositionSample::action` 可携带同一私有动作内的 0–7 值，省略 `weapon` 时可携带 0–127，按动作 ID 与动作序号核对。`PositionSample::weapon` 可携带跨动作的 0–3 值，按该武器状态的更新序号核对，待机时也能使用。两个字段都用 `u8::MAX` 表示本次未提供。位置与朝向由 GU 接收。[位置包实现](../../../plugins/mhgu-sdk-runtime/src/weapon/style/multiplayer/position.rs)
