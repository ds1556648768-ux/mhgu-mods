# MHGU SDK · 迁移指南

[返回 SDK 首页](../README.md) · [场景与活体角色](scene.md) · [武器风格](style.md) · [战斗接口](combat.md) · [怪物与任务](monsters.md)

本页说明 `mhgu-sdk` 引入活体角色句柄（`character::Character`、`hunter::Hunter`）并将场景通用模块提升至顶层后的接口迁移方式，同时汇总历史 `Scene` 查询接口的迁移路径。

本次重构**不改变**运行时 C ABI、服务标签（`ARV1`、`PRL1`、`PUR1`、`PMD1`、`AHS1`、`IMEL`、`SCN1`、`SRG4` 等）与原生回退行为。所有旧路径与旧方法当前均已保留并标记 `#[deprecated]`，外部插件可逐步迁移。

---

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
| `weapon::style::action::hitstop::*` | `mhgu_sdk::combat::hitstop::*` | 宿主机编码函数与 ARM32 服务均已提升 |
| `weapon::style::action::melee::*` | `mhgu_sdk::combat::melee::*` | `Strike`、`BLADE_CONTACT_OFFSETS`、弹刀与命中订阅 |

### 6. 场景与任务查询（历史弃用项）

| 旧接口 | 新接口 | 说明 |
| --- | --- | --- |
| `stage::active_area()`、`MonsterContext::active_area()` | `scene::Scene::active_area()` | 轻量读取当前显示区域，不复制怪物名单 |
| `HurtScene::has_active_quest()` | `scene::Scene::has_quest_data()` | 仅表示任务描述符已加载；判断是否身处任务请匹配 `Scene::Quest` |
| `HurtScene::quest_rank()` | `scene::Scene::quest_rank()` | 返回 `Option<QuestRank>` |
| `MonsterContext::quest_rank_raw()` | `scene::Scene::quest_rank().map_or(0, \|rank\| rank as u8)` | 保留原有从零开始的等级编码与缺省值 |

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
   - 怪物打包器 [tools/mhfz-monster-port/src/effects.rs](../../../tools/mhfz-monster-port/src/effects.rs) 已更新为生成 `mhgu_sdk::particle::Bank`。若本地缓存的 `plugins/em*/target/assets/bindings.rs` 是旧版本生成，请重新运行对应怪物的 `package.py` 以消除旧路径引用。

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
