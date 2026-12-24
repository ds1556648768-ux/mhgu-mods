# MHGU SDK · 迁移指南

[返回 SDK 首页](../README.md) · [场景与活体角色](scene.md) · [武器风格](style.md) · [战斗接口](combat.md) · [装备与道具](equipment.md)

本页仅记录当前仓库中仍保留 `#[deprecated]` 转调的旧 Rust 接口替换表与检查命令。已移除的旧怪物分散接口与旧端点不再列举，现行注册方式见[怪物统一注册](monsters.md#统一注册)。

## 猎人攻击结算迁移

[猎人攻击结算](combat.md#猎人攻击结算)统一使用 `mhgu::HunterHitV1`（`HIT1`）。运行时继续发布旧函数表供旧成品兼容，旧 Rust 入口保留并标记弃用。迁移时将每个风格的回调收拢到一份 `HitHooks`，在风格注册成功后调用一次 `hit::bind` 并移除旧逐项登记。

| 旧调用 | 新调用 |
| --- | --- |
| `Attack::submit`、`submit_with_hitstop`、`stun::submit` | `HitPolicy::DEFAULT` 按需链上 `hitstop`、`stun`，最后 `submit(actor, &attack)` |
| `Strike::submit`、`submit_group`、`submit_targeted` | 用 `group(group, tag)` 或 `targeted()` 设置参数，最后 `strike(actor, &strike, &shape)` |
| `Contact::prepare_world_attack`、`prepare_world_strike`、`prepare_fixed_damage` | `HitPolicy::world`、`world_strike`、`fixed`（返回失败时接触已停用） |
| `bind_world_strike_power` | 提交时保存威力和归属；重复命中使用 `Contact::renew_hit_serial` |
| `bind_cut_priority`、`bind_sphere_priority` | `prioritize(PartPriority::BestCut)` 等或 `HitHooks::select_part` |
| `bind_strike_weights`、`physical::bind`、`hitstop::bind` | `HitHooks` 的 `weights`、`physical`、`hitstop` |
| `Rules::deflection`、`melee::take_deflection` | `HitHooks::deflection` 与 `hit::take_deflection` |
| `melee::first_impact`、`melee::bind_contact` | 提交刀身时配置 `first_impact`；逐次物理接触用 `on_contact` |
| `bind_strike_target`、`bind_strike_contact`、`bind_part_impact` | `HitHooks` 的 `target`、`on_strike`、`on_part` |
| `bind_monster_strikes` | `begin_hunt`、`on_monster` |
| `world_contact::bind_pass`、`bind`、`bind_impact` | `enqueue`、`expand`、`on_resolved` |
| `bind_attack`、`bind_hurt`、`observe_hurt`、`observe_resolved_hurt` | `attack_pass`、`hurt_pass`、`observe_hurt`、`finish_pass` |

命中位置和会心倍率在 `on_resolved` 可用，确实产生伤害的效果放在 `on_damage`。已知部位的立即或延迟伤害用 `DirectHit::apply`。独立显示插件继续使用 `combat::damage::observe_hunter_damage`。详见[结算回放](../../../plugins/mhgu-sdk-runtime/tests/verify_hit_lifecycle.py)。

## 装备管理迁移

[装备管理服务](equipment.md#装备管理服务)统一使用 `mhgu::EquipmentManagerV1`（`EQM1`），兼容既有 `NWP1`、`ARM1`、`AML1`、`EEF1`、`ETR1` 与 `WPN9` 插件。

| 旧调用或模块 | 新调用或模块 |
| --- | --- |
| `equipment_effect::*`、`equipment_trait::*` | `equipment::effects::*`、`equipment::traits::*`，共享参数类型从 `equipment` 导入 |
| `NativeWeaponRegistry::current` / `when_ready`、`ArmorRegistry::current` / `when_ready`、`AmuletRegistry::current` / `when_ready` | `equipment::when_ready` 与 `EquipmentManager::current()` 下的 `weapons().native()`、`armor()`、`amulets()` |
| `EquipmentTarget::{native_weapon, extended_weapon}` | `EquipmentManager::weapons().target(id)` |
| `WeaponRegistry::{equipment, level, model, grant, upgrade, instance, equipped_instance, equipped}` | `EquipmentManager::weapons()` 的 `definition(id)`、`level`、`model`、`grant`、`upgrade`、`instance`、`equipped_instance`、`equipped` |

## 活体角色与顶层公共模块迁移

以下旧入口保留 `#[deprecated]` 转调，底层 ABI 与原生回退不变。语义边界见[活体角色与场景公共模块](scene.md#活体角色与场景公共模块)。

### 角色、粒子与声音

| 旧接口 | 新接口 |
| --- | --- |
| `weapon::style::movement::{position, scene_frames}` | `Character::from_raw(actor)` → `.position()` / `.scene_frames()` |
| `weapon::style::action::{MotionFrame, packed_motion}` | `mhgu_sdk::motion::MotionFrame`、`Character::packed_motion()` |
| `weapon::style::particle::{Bank, Anchor, TrackedUnits, ModelRenderer, DrawModel, OnRelease, on_release, observe_release, bind_model, stop_unit, move_world_unit, pose_world_unit, model_path_starts_with, random_u32, transform_offset}` | `mhgu_sdk::particle::*` |
| `weapon::style::particle::{parent, joint_matrix, joint_position, ground_heights, ground_heights_with_tolerance}` | `Character::{particle_parent, direct_joint_matrix_addr, direct_joint_position, ground_heights, ground_heights_with_tolerance}` |
| `weapon::style::particle::{weapon_parent, weapon_joint_pose, world_offset}` | `mhgu_sdk::hunter::{weapon_parent, weapon_joint_pose, world_offset}` 或 `Hunter` / `Character::model_world_offset` |
| `weapon::style::sound::Bank`、`play`、`play_at` | `mhgu_sdk::sound::Bank`、`play_hunter`、`play_hunter_at` |
| `weapon::style::sound::random_u32` | `mhgu_sdk::scene::random_u32` |
| `weapon::style::sound::{ContactSound, contact}` | `mhgu_sdk::hunter::{ContactSound, contact}` 或 `Hunter::play_contact_sound` |

### 猎人、归档、相机、战斗与场景

| 旧接口 | 新接口 |
| --- | --- |
| `weapon::style::hunter::*` | `mhgu_sdk::hunter::*` 或 `Hunter::from_raw(actor)` |
| `weapon::style::archive::{Route, bind}` | `mhgu_sdk::archive::{Route, bind}` |
| `weapon::style::movement::{camera_direction, camera_center_ray, hud_projection}` | `mhgu_sdk::scene::camera::{direction, center_ray, hud_projection}` |
| `weapon::style::action::{hitstop, melee}` | `combat::hitstop`、`combat::melee` 与 `combat::hit` |
| `stage::active_area()` | `scene::Scene::active_area()` |
| `HurtScene::{has_active_quest, quest_rank}` | `scene::Scene::{has_quest_data, quest_rank}` |

## 迁移后验证

> [!IMPORTANT]
> Rust 编译器对经由弃用模块重导出的类型与常量不一定触发 `deprecated` 告警，验收时需同时执行 **`-Ddeprecated` 编译检查** 和 **源码静态扫描**。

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
