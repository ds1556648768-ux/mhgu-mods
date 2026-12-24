# MHGU SDK · 迁移指南

[返回 SDK 首页](../README.md) · [场景与活体角色](scene.md) · [武器风格](style.md) · [战斗接口](combat.md) · [怪物与任务](monsters.md)

本页记录猎人攻击、怪物服务、活体角色句柄、场景公共模块和历史 `Scene` 查询接口的迁移方式。

## 猎人攻击结算迁移

[猎人攻击结算](combat.md#猎人攻击结算)统一使用 `mhgu::HunterHitV1`（`HIT1`）。新运行时继续发布旧函数表，旧版武器成品可以直接加载。旧的 Rust 调用入口保留并标记弃用。新版武器需配套提供 `HIT1` 的运行时。旧运行时缺少该服务时，新的 `hit::bind` 和提交函数返回失败。风格、装备和存档编号均保持不变。

保留 `registry::when_ready` 和原风格注册。把每个风格的回调放入一份 `HitHooks`，注册成功后调用 `hit::bind` 一次。绑定会替换整个描述符，迁移时移除该风格的旧逐项登记。既有配置不要同时走两条登记路径。

| 旧调用 | 新调用 |
| --- | --- |
| `Attack::submit`、`submit_with_hitstop`、`stun::submit` | `HitPolicy::DEFAULT` 按需链上 `hitstop`、`stun`，最后 `submit(actor, &attack)` |
| `Strike::submit`、`submit_group`、`submit_targeted` | 用 `group(group, tag)` 或 `targeted()` 设置本次参数，最后 `strike(actor, &strike, &shape)` |
| `Contact::prepare_world_attack`、`prepare_world_strike`、`prepare_fixed_damage` | `HitPolicy::world`、`world_strike`、`fixed`。返回失败时接触已停用 |
| `bind_world_strike_power` | 提交时保存威力和归属，取消额外的反查表。重复命中使用 `Contact::renew_hit_serial` |
| `bind_cut_priority`、`bind_sphere_priority` | 用 `prioritize(PartPriority::BestCut)` 等按攻击选择，也可登记 `HitHooks::select_part`。旧球体的固定肉质编号语义仅由兼容接口提供 |
| `bind_strike_weights`、`physical::bind`、`hitstop::bind` | `HitHooks` 的 `weights`、`physical`、`hitstop` |
| `Rules::deflection`、`melee::take_deflection` | `HitHooks::deflection` 与 `hit::take_deflection` |
| `melee::first_impact`、`melee::bind_contact` | 提交刀身时配置 `first_impact`。逐次物理接触用 `on_contact`，主手限定可检查 `ctx.hand() == Some(0)` |
| `bind_strike_target`、`bind_strike_contact`、`bind_part_impact` | `HitHooks` 的 `target`、`on_strike`、`on_part` |
| `bind_monster_strikes` | `begin_hunt`、`on_monster`，可单独登记任务重置 |
| `world_contact::bind_pass`、`bind`、`bind_impact` | `enqueue`、`expand`、`on_resolved`。使用 `ctx.tag` 或 `ctx.hand()` 筛选判定 |
| `bind_attack`、`bind_hurt`、`observe_hurt`、`observe_resolved_hurt` | `attack_pass`、`hurt_pass`、`observe_hurt`、`finish_pass` |

命中位置和会心倍率在 `on_resolved` 可用，需要确实产生伤害的效果放在 `on_damage`。已知部位的立即或延迟伤害用 `DirectHit::apply`，避免再通过 `report_hunter_damage` 重复上报。独立显示插件继续使用 `combat::damage::observe_hunter_damage`。详见[结算回放](../../../plugins/mhgu-sdk-runtime/tests/verify_hit_lifecycle.py)。

## 怪物服务迁移

旧版分散怪物 Rust 入口、`MonsterContext` 的角色转发方法以及 19 个旧怪物端点（`SPC7`、`MNT1`、`MHB1`、`MHB2`、`MHQ1`、`MHD1`、`MCB1`、`MHH1`、`MDM1`、`MAI1`、`MAD1`、`MRP1`、`MRC1`、`MWA1`、`MPW1`、`MAA1`、`MAA2`、`MWH2`、`MWS1`）已移除。内容插件统一使用现行分组服务与 `MonsterDefinition` 登记；旧运行时缺少插件明确要求的能力时，`monster::register` 返回 `RegisterError::Unavailable`。同一进程只加载一份运行时。[猎人交互](#猎人交互)需同批更新运行时与使用方。

### 注册单个物种

用 [MonsterDefinition](../src/monster/registration.rs) 汇总插件的物种，每个 `MonsterEntity` 对应一个完整物种号。下面沿用插件已有的 `SPECIES`、`HOOKS`、`NOTE` 和 `CODEC` 常量。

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

`MonsterEntity::new` 默认只登记物种，行为选择器精确匹配变种。省略的能力不注册。`SpeciesManager` 仍可用于物种查询、狩猎记录和单独登记。`BehaviorRegistry` 保留原生物种扩展、谓词、效果、中间件和运行时替换接口。

边境插件将上例中的 `monster::register` 换为 [mhfz_sdk::monster::register_port](../../mhfz-sdk/src/monster.rs)，由该入口在物种登记成功后启用边境粒子渲染。`EMD_AILMENTS` 仍由边境插件显式选择。参见[单实体示例](../../../plugins/em057_11-howling-zinogre/src/lib.rs)。

### 物种回调与任务演出

在 [MonsterEntity](../src/monster/registration.rs) 上声明 `combat: Some(&COMBAT)` 和 `behavior_ext: Some(&BEHAVIOR)`，对应 [CombatHooks](../src/monster/hit.rs) 与 [BehaviorExt](../src/monster/behavior.rs)。两项按需独立填写，限 `CommonLarge` 和 `CommonLargeNoTerrain`。具体组合见[双蛇实体](../../../plugins/em090-dalamadur/src/common/mod.rs)及[回调表](../../../plugins/em090-dalamadur/src/common/reaction.rs)。旧运行时缺少任何一项所需服务时，在登记首个物种前返回 `RegisterError::Unavailable`。

物种登记成功后再登记[猎人交互](#猎人交互)，并通过 [QuestManager](../src/quest/mod.rs) 调用 `register_intro`，逐项检查返回值。旧运行时可继续通过 `QST4` 查询解锁、登记分组和读取文件，不能登记登场演出。

### 多实体与清理

将本体、尾部等分别放入 `entities`，各自填写物种、回调、异常和同步方式。运行时先检查编号、重复项和所需服务，再按数组顺序登记所有物种，最后绑定回调。`on_destroy` 放在定义顶层，只登记一次。它会收到所有怪物的析构通知，回调必须按实例筛选后再释放句柄。共享血量、联动阶段和所有权仍由插件管理。参见[双实体示例](../../../plugins/em090-dalamadur/src/lib.rs)。

在同一插件中只排队一次。新旧就绪入口共用 `MBS1`，每次调用都会独立排队。不要在 `monster::register` 之后重复登记同一项能力。空清单、重复编号、编号不匹配、已占用物种和缺失能力在写入前返回错误。后续底层注册若拒绝某项配置，已经登记的项目会保留。记录错误并停止后续初始化，修正配置后重启游戏。

### 已移除旧接口对照

以下旧 Rust 入口已移除。迁移时保持回调签名不变，将原来分散的参数填入同一份定义。

| 原调用（已移除） | 现行调用或字段 |
| --- | --- |
| `species::when_ready`、`behavior::when_ready`、`mhfz_sdk::monster::when_ready` | `mhgu_sdk::monster::when_ready` |
| `mhfz_sdk::monster::MonsterPort`、`register`、`RegisterError` | `MonsterDefinition`、`MonsterEntity`、`mhfz_sdk::monster::register_port` 和 `mhgu_sdk::monster::RegisterError` |
| `hooks: Some((&SELECTOR, &HOOKS))` | `hooks: Some(&HOOKS)`。有额外地图、等级或变种条件时填写 `selector` |
| `behavior::register_emc_query`、`behavior::observe_destroy` | `MonsterEntity::emc_query`、`MonsterDefinition::on_destroy` |
| `direction::register`、`ailments::register`、`hit::register` | `directions`、`ailments`、`on_hunter_hit` |
| `hit::register_damage_queued`、`register_damage_credit`、`register_attack_rate_bonus` | `on_damage_queued`、`on_damage_credit`、`attack_rate_bonus` |
| `network::register`、`network::register_checked` | `replication: Some(Replication::Native(&CODEC))` 或 `Some(Replication::Checked(&CODEC))`。`network::send` 不变 |
| `monster::hit` 的 `HunterDamage`、`DamageSource`、订阅和上报函数 | [combat::damage](../src/combat/damage.rs) |
| `monster::world` 的 `GatherNodeHandle`、`GatherNodeSpec`、`GatherKind`、`GatherDropRow` | [gather](../src/gather.rs) |

### 运行时 ABI 对照

[分组服务](../src/monster/services.rs)和[世界攻击服务](../src/monster/world.rs)仅发布以下现行分组端点，旧单项端点及 `MHB2`、`MCB1` 不再发布。

| 主服务 | 说明 |
| --- | --- |
| `MonsterRegistryV1` / `MGR1` | 物种与图鉴 |
| `MonsterBehaviorV3` / `MHB3` | 行为、EMC 查询、析构与 `BehaviorExt` |
| `MonsterCombatV2` / `MCB2` | 命中、伤害、异常、方向与 `CombatHooks` |
| `MonsterWorldV1` / `MWD1` | 世界攻击、俯仰、绑骨、句柄、HDE 扫掠与 HDS 成组扫掠；半径调整单独发布 `MWR1` |
| `MonsterNetworkV1` / `MNW1` | 普通编解码/快照与可拒绝动作编解码 |
| `MonsterRewards` / `MRW1` | 原服务和 `monster::rewards::register` 不变 |

[兼容回放](../../../plugins/mhgu-sdk-runtime/tests/verify_monster_services.py)会核对全部旧端点不再发布，并检查现行分组、任务服务 `QST5`/`QST4` 回退、物种预检与缺失能力拒绝。

`HunterDamageV2` / `HDM2` 和 `GatherNodeV1` / `GTN1` 独立发布。`MonsterContext` 的世界攻击方法不变，`MonsterWorldV1` 同时提供布尔和句柄两个绑骨入口。

构建运行时后，在仓库根目录运行以下[兼容性回放](../../../plugins/mhgu-sdk-runtime/tests/verify_monster_services.py)，检查启动顺序、函数表地址、新旧端点单独可见和能力缺失时的拒绝路径。

```sh
python3 plugins/mhgu-sdk-runtime/tests/verify_monster_services.py --sdk plugins/mhgu-sdk-runtime/mhgu_sdk_runtime.nro
```

### 猎人交互

动态地面和远端搬运只使用 [`HunterInteractionV1`（`HIN1`）](scene.md#猎人交互)，旧服务名不再发布或查询。[蛇王龙与蛇帝龙](../../../plugins/em090-dalamadur/src/common/walk.rs)调用 `hunter::interaction::register_ground`，[炎角龙](../../../plugins/em007_11-varusaburosu/src/lib.rs)调用 `hunter::interaction::register_peer_carry`。搬运动作句柄、名册和网络数据布局不变。

同批构建并替换 `mhgu-sdk.nro` 和正在使用的 `em090_dalamadur.nro`、`em007_11_varusaburosu.nro`。同时安装两种插件时，在整合目录上运行 [猎人交互回放](../../../plugins/mhgu-sdk-runtime/tests/verify_hunter_interaction.py)。

```sh
python3 plugins/mhgu-sdk-runtime/tests/verify_hunter_interaction.py --mods dist/mods
```

---

以下章节记录活体角色句柄与场景模块迁移。对应的 `ARV1`、`PRL1`、`PUR1`、`PMD1`、`AHS1`、`IMEL`、`SCN1`、`SRG4` 等 ABI 和原生回退保持不变。

## 一、新模块与句柄结构

| 模块或类型 | 源码 | 职责 |
| --- | --- | --- |
| `character::Character<'a>` | [character.rs](../src/character.rs) | 对应 GU `uFestaChar`（`uPlayerBase`、`uPlWeapon`、`uEnemy` 的公共基类）的零开销借用句柄，不可跨回调保存 |
| `hunter::Hunter<'a>` | [hunter.rs](../src/hunter.rs) | 组合 `Character<'a>`，封装猎人装备、体力、任务类型、主手部件挂点与表面/防具接触音效 |
| `motion::MotionFrame` | [motion/mod.rs](../src/motion/mod.rs) | 主动作层（`actor + 1200`）时间采样值类型，宿主机工具与 ARM32 均可使用 |
| `particle` | [particle.rs](../src/particle.rs) | 顶层粒子库 `Bank`、锚点 `Anchor`、`TrackedUnits`、单元操作、释放订阅与 `ModelRenderer` |
| `sound` | [sound.rs](../src/sound.rs) | 顶层音库 `Bank`，按猎人（组 7）与怪物（组 8）提供类型安全播放入口 |
| `archive` | [archive.rs](../src/archive.rs) | 顶层私有 ARC 路由登记（`mhgu::ResourceArchiveV1`） |
| `scene::camera` / `scene::random_u32` | [camera.rs](../src/scene/camera.rs) · [runtime.rs](../src/scene/runtime.rs) | 主相机方向、中心射线、1280×720 HUD 投影与 GU `27C8F8` 场景随机源 |
| `combat::{hitstop, melee}` | [hitstop.rs](../src/combat/hitstop.rs) · [melee.rs](../src/combat/melee.rs) | 独立近战、刀身接触/肉质/弹刀回调与场景时钟停顿规则 |

上下文句柄通过零开销借用视图组合 `Character` 与 `Hunter`：

- `MonsterContext::character(&self) -> Character<'_>`
- `hurt::Monster::character(&self) -> Character<'_>`
- `HurtScene::hunter(&self) -> Hunter<'_>`
- `AttackScene::hunter(&self) -> Hunter<'_>`
- `HunterHit::hunter(&self) -> Hunter<'_>`

---

## 二、旧接口与新接口对照

### 1. 角色公共属性与动作采样

其中 `MonsterContext` 上的旧转发方法已移除，直接通过 `ctx.character()` 访问。

| 旧接口 | 新接口 | 说明 |
| --- | --- | --- |
| `MonsterContext::class_name(&self)` | `ctx.character().class_name()` | 读取 DTI 类型名 |
| `MonsterContext::area(&self)` | `ctx.character().area()` | 读取 `actor + 4180` |
| `MonsterContext::position(&self)` | `ctx.character().position()` | 模型根坐标（`+64`），非模拟坐标 |
| `MonsterContext::has_model(&self)` | `ctx.character().has_model()` | 检查 `rModel` 绑定（`+240`） |
| `MonsterContext::scale(&self)` | `ctx.character().scale()` | 三轴模型缩放（`+96`） |
| `MonsterContext::motion_sample(&self)` | `ctx.character().motion_sample()` | 主动作层当前帧（`+1280`） |
| `MonsterContext::motion_ended(&self)` | `ctx.character().motion_ended()` | 原生结束标志（`+1206 & 4`） |
| `MonsterContext::joint_position(&self, j)` | `ctx.character().joint_position(j)` | 映射关节位置（`0..=254`，`vtable + 208`） |
| `MonsterContext::joint_transform(&self, j)` | `ctx.character().joint_transform(j)` | 映射关节矩阵（`0..=254`，`vtable + 208`） |
| `MonsterContext::floor_at(&self, pos)` | `ctx.character().floor_at(pos)` | 按角色自身碰撞掩码探测地面 |
| `weapon::style::movement::position(actor)` | `Character::from_raw(actor)` → `.position()` | 模型根坐标 |
| `weapon::style::movement::scene_frames(actor)` | `Character::from_raw(actor)` → `.scene_frames()` | 未乘移动倍率的场景帧增量 |
| `weapon::style::action::MotionFrame` | `mhgu_sdk::motion::MotionFrame` | 类型身份不变；活体采样可用 `Character::motion_frame()` |
| `weapon::style::action::packed_motion(actor)` | `Character::from_raw(actor)` → `.packed_motion()` | 主动作层打包动作号（`+1204`） |

### 2. 粒子与骨骼挂点

| 旧接口 | 新接口 | 说明 |
| --- | --- | --- |
| `weapon::style::particle::{Bank, Anchor, TrackedUnits, ModelRenderer, DrawModel, OnRelease}` | `mhgu_sdk::particle::*` | 同一类型重导出 |
| `weapon::style::particle::{on_release, observe_release, bind_model, stop_unit, move_world_unit, pose_world_unit, model_path_starts_with, random_u32, transform_offset}` | `mhgu_sdk::particle::*` | 与风格解耦 |
| `weapon::style::particle::parent(actor)` | `Character::from_raw(actor)?.particle_parent()` | 适用于猎人、怪物与武器部件 |
| `weapon::style::particle::joint_matrix(actor, j)` | `Character::from_raw(actor)?.direct_joint_matrix_addr(j)` | 直调 `0xC1628`，绕过 `53AAD8` |
| `weapon::style::particle::joint_position(actor, j)` | `Character::from_raw(actor)?.direct_joint_position(j)` | 直调 `0xC1628` 并读取平移分量 |
| `weapon::style::particle::ground_heights(actor, pos)` | `Character::from_raw(actor)?.ground_heights(pos)` | 虚分派到角色碰撞掩码 |
| `weapon::style::particle::ground_heights_with_tolerance(actor, pos, d)` | `Character::from_raw(actor)?.ground_heights_with_tolerance(pos, d)` | 指定浅水/特殊表面容差 |
| `weapon::style::particle::weapon_parent(actor)` | `mhgu_sdk::hunter::weapon_parent(actor)` 或 `Hunter::weapon_parent()` | 读取 `uPlayerBase + 9120` |
| `weapon::style::particle::weapon_joint_pose(actor, j)` | `mhgu_sdk::hunter::weapon_joint_pose(actor, j)` 或 `Hunter::weapon_joint_pose(j)` | 采样主手武器关节矩阵 |
| `weapon::style::particle::world_offset(actor, off)` | `mhgu_sdk::hunter::world_offset(actor, off)` 或 `Character::model_world_offset(off)` | 按模型根坐标与模型朝向偏移 |

### 3. 声音与随机源

| 旧接口 | 新接口 | 说明 |
| --- | --- | --- |
| `weapon::style::sound::Bank` | `mhgu_sdk::sound::Bank` | 同一类型重导出 |
| `Bank::play(actor, id)` | `Bank::play_hunter(hunter, id)` | 猎人混音组 7，使用猎人当前模型根坐标 |
| `Bank::play_at(actor, id, pos)` | `Bank::play_hunter_at(hunter, id, pos)` | 猎人混音组 7，指定世界坐标 |
| `Bank::play_monster_at(ctx, id, pos)` | `mhgu_sdk::sound::Bank::play_monster_at(ctx, id, pos)` | 怪物混音组 8；默认位置可用新增的 `play_monster(ctx, id)` |
| `weapon::style::sound::random_u32()` | `mhgu_sdk::scene::random_u32()` | GU `27C8F8` 场景随机源（区别于 `particle::random_u32`） |
| `weapon::style::sound::{ContactSound, contact}` | `mhgu_sdk::hunter::{ContactSound, contact}` 或 `Hunter::play_contact_sound` | 猎人表面脚步与防具音效 |

### 4. 猎人、归档与相机

| 旧接口 | 新接口 | 说明 |
| --- | --- | --- |
| `weapon::style::hunter::*` | `mhgu_sdk::hunter::*` 或 `Hunter::from_raw(actor)` 方法 | 自由函数与句柄方法均可用 |
| `weapon::style::archive::{Route, bind}` | `mhgu_sdk::archive::{Route, bind}` | 通用私有归档路由 |
| `weapon::style::movement::camera_direction()` | `mhgu_sdk::scene::camera::direction()` | 主相机归一化视线方向 |
| `weapon::style::movement::camera_center_ray()` | `mhgu_sdk::scene::camera::center_ray()` | 主相机视点与中心单位射线 |
| `weapon::style::movement::hud_projection(pos)` | `mhgu_sdk::scene::camera::hud_projection(pos)` | 世界坐标到 1280×720 HUD 中心偏移 |

### 5. 战斗判定与停顿

| 旧接口 | 新接口 | 说明 |
| --- | --- | --- |
| `weapon::style::action::hitstop::*` | `combat::hitstop` 的帧数编码与 `combat::hit::HitHooks::hitstop` | 旧的单独登记函数已弃用 |
| `weapon::style::action::melee::*` | `combat::melee` 的类型与 `combat::hit` 的提交及回调 | `Strike` 和 `BLADE_CONTACT_OFFSETS` 保留在 `melee`，见[猎人攻击结算迁移](#猎人攻击结算迁移) |

### 6. 场景与任务查询（历史弃用项）

| 旧接口 | 新接口 | 说明 |
| --- | --- | --- |
| `stage::active_area()`、`MonsterContext::active_area()`（已移除） | `scene::Scene::active_area()` | 轻量读取当前显示区域，不复制怪物名单 |
| `HurtScene::has_active_quest()` | `scene::Scene::has_quest_data()` | 仅表示任务描述符已加载；判断是否身处任务请匹配 `Scene::Quest` |
| `HurtScene::quest_rank()` | `scene::Scene::quest_rank()` | 返回 `Option<QuestRank>` |
| `MonsterContext::quest_rank_raw()`（已移除） | `scene::Scene::quest_rank().map_or(0, \|rank\| rank as u8)` | 保留原有从零开始的等级编码与缺省值 |

---

## 三、迁移示例

### 1. 猎人粒子、骨骼与地面采样

在同一函数内只需构造一次 `Character`（或 `Hunter`），即可复用坐标、朝向、关节与地面查询，无需重复调用多个 `unsafe` 自由函数：

```rust
// 迁移前
use mhgu_sdk::weapon::style::{movement, particle::{self, Anchor}};

let parent = unsafe { particle::parent(actor)? };
let pos = unsafe { particle::joint_position(actor, 2)? };
let floor = unsafe { particle::ground_heights(actor, pos) }
    .map_or_else(|| unsafe { movement::position(actor)[1] }, |(h, _)| h);

// 迁移后
use mhgu_sdk::{character::Character, particle::Anchor};

let character = unsafe { Character::from_raw(actor)? };
let parent = character.particle_parent()?;
let pos = character.direct_joint_position(2)?;
let floor = character.floor_at(pos).unwrap_or_else(|| character.position()[1]);
```

### 2. 猎人与怪物私有音库

```rust
// 迁移前
use mhgu_sdk::weapon::style::sound::{self, Bank, ContactSound};

unsafe { bank.play(actor, cue) };
unsafe { sound::contact(actor, ContactSound::Armour) };
bank.play_monster_at(ctx, cue, ctx.position());

// 迁移后
use mhgu_sdk::{
    hunter::{ContactSound, Hunter},
    sound::Bank,
};

if let Some(hunter) = unsafe { Hunter::from_raw(actor) } {
    bank.play_hunter(hunter, cue);
    hunter.play_contact_sound(ContactSound::Armour);
}
bank.play_monster(ctx, cue);
```

### 3. 怪物回调与碰撞场景

```rust
// 迁移前（MonsterContext）
let area = ctx.area();
let pos = ctx.joint_position(joint).unwrap_or_else(|| ctx.position());
let floor = ctx.floor_at(pos);

// 迁移后（MonsterContext）
let character = ctx.character();
let area = character.area();
let pos = character.joint_position(joint).unwrap_or_else(|| character.position());
let floor = character.floor_at(pos);

// 迁移前（HurtScene）
let origin = unsafe { mhgu_sdk::weapon::style::movement::position(scene.owner()) };

// 迁移后（HurtScene，无需 unsafe）
let origin = scene.hunter().character().position();
```

---

## 四、语义边界与注意事项

1. **区分模型姿态与模拟/目标姿态**
   - `Character::position()` 读取模型根坐标（`+64`），怪物身上包含 GU `A8138` 视觉偏移；需要模拟坐标时继续使用 `MonsterContext::simulation_position()`（`status + 64`）。
   - `Character::model_yaw()` 读取模型朝向（`+4076`）；怪物模拟朝向继续使用 `MonsterContext::yaw()`（`status + 84`），猎人目标朝向使用 `Hunter::target_yaw()`（`+5280`）。
   - `MonsterContext::world_offset()` 按模拟朝向旋转，保持保留不弃用。

2. **保留三种关节查询语义，切勿混用**
   - `Character::joint_position` / `joint_transform`：预检 `joint <= 254` 与映射表，再调用 `vtable + 208`（`53AAD8`），对应原 `MonsterContext::joint_*`。
   - `Character::direct_joint_*`：直接调用 `0xC1628` 并过滤根矩阵 `actor + 176`，绕过 `53AAD8` 钩子，对应原 `particle::joint_*` 及运行时武器扩展关节查询。
   - `hurt::Monster::joint_position`：碰撞通道 `< 1000` 虚表查询并过滤非有限坐标，继续保留在 `hurt::Monster` 上。

3. **保留各自的区域可见性与可变写入边界**
   - `MonsterContext::in_active_area()`（允许区号 `255` 且场景缺失时放行）、`Hunter::in_displayed_area()`（场景缺失时回退本机猎人）、`Hunter::visible_to()`（额外核对观察者同区）和 `hurt::Monster::in_displayed_area()`（使用碰撞通道缓存区号）语义互不相同，请按场景选用。
   - `MonsterContext::set_draw_group_visible(&mut self, ...)` 保留安全 `&mut` 入口不弃用；`Character::set_draw_group_visible` 因句柄可复制而保留 `unsafe`。
   - `Hunter::{has_skill, has_food_skill, evasion_level}` 仍为 `unsafe fn`，调用方须保证装备指针已初始化且技能编号合法。
   - 动作播放与倍速设置（猎人 `action::play_motion` / `set_motion_rate`、怪物 `MonsterContext::play_clip*` / `set_motion_speed`）底层机制差异大，刻意不在 `Character` 上合并。

4. **重新生成本地怪物资源绑定**
   - [边境怪物转换器](../../../tools/mhfz-monster-port/src/effects.rs) 为[私有粒子库](monsters.md#私有粒子库)生成 `const EFFECTS: mhgu_sdk::particle::BankSource`。移除创建回调中的 `EFFECTS.preload()`，重新运行怪物的 `package.py` 生成绑定和 NRO。沿用旧的 `target/assets/bindings.rs` 会在首次发射时继续缓存 PEL。

---

## 五、迁移后验证

> [!IMPORTANT]
> Rust 编译器对经由弃用模块重导出的类型与常量（例如 `weapon::style::particle::Anchor` 或 `weapon::style::action::MotionFrame`）不一定触发 `deprecated` 告警。验收时必须同时执行 **`-Ddeprecated` 编译检查** 和 **源码静态扫描**。

```sh
# 1. 在目标插件目录执行 ARM32 严格弃用检查
RUSTFLAGS="-Ddeprecated -Wunused-imports -Wunused-unsafe" cargo check --release

# 2. 若插件或 crate 有宿主机测试，同步执行
RUSTFLAGS="-Ddeprecated" cargo test --manifest-path Cargo.toml

# 3. 源码静态扫描旧路径（含多行分组导入）
rg -n -U 'weapon::style::(\{[^}]*\b(particle|sound|archive|hunter)\b|(particle|sound|archive|hunter)\b)|action::(\{[^}]*\b(hitstop|melee|MotionFrame|packed_motion)\b|(hitstop|melee|MotionFrame|packed_motion)\b)|movement::(\{[^}]*\b(position|scene_frames|camera_direction|camera_center_ray|hud_projection)\b|(position|scene_frames|camera_direction|camera_center_ray|hud_projection)\b)' src/

# 4. 在仓库根目录运行 Character / Hunter 专项离线回放
python3 plugins/mhgu-sdk-runtime/tests/verify_character.py
```
