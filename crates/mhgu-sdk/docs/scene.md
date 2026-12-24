# MHGU SDK · 场景与怪物查询

[返回 SDK 首页](../README.md) · [独立插件示例](../../../plugins/mhgu-sdk-runtime/examples/plugins/scene.rs) · [成品回放](../../../plugins/mhgu-sdk-runtime/tests/verify_scene.py)

## 读取当前场景

普通 Forge 模组可以直接在 GU 游戏线程的回调里调用 [`Scene::current()`](../src/scene/runtime.rs)。安装提供 `mhgu::SceneV1` 的 [SDK 运行时](../../../plugins/mhgu-sdk-runtime/README.md) 即可，无需登记武器风格、物种或碰撞观察器。需要在服务发布时初始化的插件可在 Forge 入口调用 `scene::when_ready`，回调执行时游戏可能还没有进入场景。

```rust
use mhgu_sdk::scene::Scene;

fn visible_health() -> Option<(u64, u64)> {
    let Scene::Quest(quest) = Scene::current()? else {
        return None;
    };
    let mut total = (0u64, 0u64);
    for monster in quest.displayed_monsters() {
        let (hp, max_hp) = monster.health();
        total.0 += u64::from(hp);
        total.1 += u64::from(max_hp);
    }
    Some(total)
}
```

每次读取会复制一份固定容量的快照，不分配堆内存，也不保留游戏对象指针。同一帧有多个读者时可共用一份。刷新数据时重新调用，退出任务时清空按出生标识保存的记录。

| 返回值 | 可读取的数据 |
| --- | --- |
| `Some(Scene::Quest(quest))` | `number()` 任务号、`map_id()` 地图基础编号、`is_night()` 夜间标志、`rank()` 等级、`area()` 当前显示区域和怪物列表 |
| `Some(Scene::Village(place))` | 村庄侧场景的 `id`、`area` 和 GU 原始 `mode` |
| `Some(Scene::Lobby(place))` | 集会所侧场景的相同字段，包括离线访问 |
| `Some(Scene::Other { mode })` | 标题等其他模式或未识别地点。即使任务描述符仍在，也不会读取怪物 |
| `None` | 运行时缺少此服务、当前线程不符、场景尚未建立或任务描述符尚不可用 |

[场景分类](../src/scene/runtime.rs)按 GU `3F8634` 和 `3F8678` 读取 `sScene + 28`。模式 5、6、8 读取任务描述符及 `+73` 区号。模式 2–4 使用 `+76` 的地点编号与 `+77` 的区号，地点 0、7 对应有 Offline 和 Online 两类的 `aVillage00`、`aVillage07`，地点 1–6 归到村庄侧。显示区取值与 `4DF890` 一致。任务号、地图编码和等级来自 `sQuest + 164` 指向的描述符，分别位于 `+8`、`+16`、`+44`。夜间地图编码增加 100，等级按 `3A8BDC` 解释。

## 读取怪物

- `quest.monsters()` 按 GU 的 10 个本地槽顺序遍历已初始化、仍存活的个体，包含其他区域仍驻留的原生怪物和扩展变种。跳过空槽、未激活或没有状态的对象和体力耗尽的个体。尚未生成、已卸载的任务目标不在其中。
- `quest.displayed_monsters()` 按显示区筛选，区号 255 匹配任意区。这里不判断相机视锥、遮挡或能否命中。
- `quest.monster_at(slot)` 按本地槽查询。槽号可复用，也可能与队友不同。跨帧跟踪同一只怪物时保存 `monster.spawn()`，下一次用 `quest.find_spawn(spawn)` 核对物种、配置编号及复活序号。配置编号为 `0xffff` 时无法唯一识别，返回 `None`。
- [`entity::Monster`](../src/entity.rs) 提供 `kind()`、`health()`、`area()`、`position()`、`yaw()`、`current_action()` 和怒态、疲劳、狞猛化、控制权、识别猎人掩码。位置使用模拟坐标，朝向一圈为 65536。异区个体的数据由本机 GU 的更新频率决定。
- `parts()` 对应 GU 的 8 条部位记录，提供破坏状态、已完成的破坏阶段及本轮硬直剩余耐久。部位含义由物种决定，未使用的记录可能全零。

[槽表读取](../src/entity/roster.rs)沿用 GU `5CEB4`、`5D410` 的顺序。`5CE64` 开启槽表，`5CE8C` 关闭。任务描述符可用但槽表尚未开启时，任务快照的名单为空。

## 活体角色与场景公共模块

[Scene](scene.md) 与 [entity::Monster](../src/entity.rs) 只复制不保留原生指针的只读值快照。在游戏线程回调内操作活体场景角色时，SDK 按 GU 1.4 的 `uFestaChar` 共同基类提供零开销借用句柄（不持有资源所有权，禁止跨回调保存）：

- [`character::Character<'a>`](../src/character.rs)：对应 GU `uFestaChar`（猎人 `uPlayerBase`、武器部件 `uPlWeapon`、怪物 `uEnemy` 的公共基类），提供 `position()`（模型根坐标）、`scale()`、`has_model()`、`area()`、`model_yaw()`、`scene_frames()`、`motion_frame()` / `motion_sample()` / `packed_motion()` / `motion_ended()`、`draw_group_visible()` / `set_draw_group_visible()`、`particle_parent()`、`joint_position()` / `joint_transform()`（映射关节 `vtable + 208`）、`direct_joint_*()`（直调 `0xC1628`，绕过 `53AAD8`）、`ground_heights*()` 与 `floor_at()`。
- [`hunter::Hunter<'a>`](../src/hunter.rs)：组合 `Character<'a>`，封装猎人专属的装备、当前攻击力（`attack_power`）、体力、任务类型判定（`is_quest`）、目标朝向（`target_yaw`）、主手武器部件挂点（`weapon_parent` / `weapon_joint_pose`）、回避无敌与表面/防具接触音效（`ContactSound`）。
- [`MonsterContext<'a>`](../src/monster/context.rs) 通过 `character()` 借出同一个 `Character<'_>` 视图，并保留怪物专有的模拟坐标（`simulation_position`）、模拟朝向（`yaw`）与区域可见性（`in_active_area`）；[`hurt::Monster<'a>`](../src/combat/collision/hurt.rs) 同样提供 `character()`，同时保留碰撞通行专用的 `in_displayed_area()` 与碰撞关节查询语义。
- [`scene::camera`](../src/scene/camera.rs) 提供主相机方向（`direction`）、中心射线（`center_ray`）和 1280×720 HUD 投影（`hud_projection`）；[`scene::random_u32`](../src/scene/runtime.rs) 提供 GU `27C8F8` 场景随机源。
- [`particle`](../src/particle.rs)、[`sound`](../src/sound.rs)、[`archive`](../src/archive.rs) 与 [`motion::MotionFrame`](../src/motion/mod.rs) 位于顶层，供猎人、怪物与工具插件共用。

`Character::floor_zone` 读取 GU `1815A4` 解码的当前地面区域号。`secondary_floor_zone` 仅在 `1819B8` 记录了第二处接触时返回其区域号。两者都来自活体角色的地面记录。`Hunter::airborne` 读取当前跳跃标志。

[`stage::trace_segment`](../src/stage.rs) 以区域、起点、终点和两组原生筛选位调用 `1838FC`。命中时返回 `TerrainHit { position, kind }`，由调用方解释碰撞位。无碰撞管理器、无命中、零长度、输入坐标非有限或区域越界时返回 `None`。

### 语义边界与注意事项

- **模型姿态 vs 模拟/目标姿态**：`Character::position()`（`+64`）与 `model_yaw()`（`+4076`）读取模型姿态（怪物含 GU `A8138` 视觉偏移）；怪物模拟姿态继续使用 `MonsterContext::simulation_position()`（`status + 64`）与 `yaw()`（`status + 84`），猎人目标朝向使用 `Hunter::target_yaw()`（`+5280`）。
- **三种关节查询语义**：`Character::joint_position` / `joint_transform` 预检 `joint <= 254` 并经 `vtable + 208`（`53AAD8`）；`Character::direct_joint_*` 直调 `0xC1628` 并过滤根矩阵 `actor + 176`（绕过 `53AAD8`）；`hurt::Monster::joint_position` 为碰撞通道 `< 1000` 虚表查询并过滤非有限坐标。三者语义不同，切勿混用。
- **区域可见性与写入边界**：`MonsterContext::in_active_area()`（允许区号 `255` 且场景缺失时放行）、`Hunter::in_displayed_area()`（场景缺失时回退本机猎人）、`Hunter::visible_to()`（额外核对观察者同区）与 `hurt::Monster::in_displayed_area()`（使用碰撞通道缓存区号）各自适用不同场景。`MonsterContext::set_draw_group_visible(&mut self, ...)` 保留安全 `&mut` 入口；`Character::set_draw_group_visible` 与 `Hunter::{has_skill, has_food_skill, evasion_level}` 维持 `unsafe`。

### 猎人交互

动态地面和远端搬运共用 [`hunter::interaction`](../src/hunter/interaction.rs)。运行时只发布一张 `mhgu::HunterInteractionV1`（`HIN1`）函数表。两个入口均在游戏线程上登记，回调须常驻。服务缺失或线程不符时返回 `false`，重复登记同一提供者返回 `true`，不会重复派发。

| ARM32 偏移 | 注册入口 | 按需启用的行为 |
| --- | --- | --- |
| `+0` | `register_ground(&'static ground::Provider)` | [动态地面](../src/hunter/ground.rs)提供位移、落脚高度和法向。第一个有效提供者收到本次地面判定结果 |
| `+4` | `register_peer_carry(carry::PeerProvider)` | [远端搬运](../src/hunter/carry.rs)在 GU 分配道具模型前按登记顺序检查，首次匹配即停止 |

两路独立启用。只登记地面时，搬运道具由 GU 处理。只登记搬运时，猎人查地沿用 GU 原生逻辑。名册、角色身份和代次仍由 [`HunterPartyV1`](../../../plugins/mhgu-sdk-runtime/docs/hunter-party.md) 管理。

### 场内搬运

内容插件可以在游戏线程上显式调用 [`FieldCarry::begin`](../src/hunter/carry.rs)，为收刀、站定或移动中的本地玩家和模拟猎人进入原生搬运动作。外部对象由调用者绘制，SDK 不向道具袋添加物品。持有返回值直至物体消失或脱手。调用 `release()` 发起原生放手动作，通过 `Hunter::field_carry_state` 区分抱持、放手中和已脱手。进入动作和释放句柄都可能触发猎人回调，应在状态锁外执行。

远端无需读取输入。通过 `hunter::interaction::register_peer_carry` 登记确认函数。第一次登记才启用 [GU 2FFD60 的转接](../../../plugins/mhgu-sdk-runtime/src/hunter_interaction.rs)。仅为符合确认条件的远端空手搬运动作预置状态 2。已有模型、道具 2105–2115、非匹配角色和没有登记时都沿用原生流程。内容插件决定交互范围、归属、表现和结算。见[四槽回放](../../../plugins/mhgu-sdk-runtime/tests/verify_hunter_party.py)。

## 旧接口迁移

旧 `Scene`、活体角色及已提升至顶层的模块均保留转调并标记弃用，完整新旧对照表、迁移示例与验收命令见[迁移指南](migration.md)。

[`HurtScene`](combat.md#碰撞场景与怪物状态) 继续提供同区碰撞对象借用，支持关节查询、命中测试和受制操作（并可通过 `hunter()` 借出所属猎人）。怪物行为回调仍使用 `MonsterContext`。这两类借用不能跨回调保存。[出生标识](../src/entity.rs)与原有 `combat::collision::hurt::MonsterSpawn` 为同一类型。

## 非 Rust 模组接入

通过 [MT 服务表](../src/service.rs)查找 `mhgu::SceneV1`，校验标记 `SCN1`。服务表首项是 ARM32 C ABI 函数 `uint32_t read(void *out)`。调用方提供 4 字节对齐、可写且至少 692 字节的独立缓冲区。只在 GU 游戏线程调用。返回 0 时数据不可用，必须放弃本次结果。1、2、3、4 依次表示任务、村庄、集会所和其他场景。

所有数值为小端，偏移以字节计。头部 `+0`、`+4` 为两个 `u32`，分别是模式和任务号。`+8` 到 `+11` 依次为地点或昼夜地图编码、显示区号、有效记录数、GU 等级编码（1–4，0 表示未知）。仅在任务中读取怪物记录。记录从 `+12` 开始连续存放，每条 68 字节，最多 10 条。

| 记录内偏移 | 类型 | 内容 |
| --- | --- | --- |
| 0、2、4 | `u16, u16, u8` | 打包物种号、配置编号、复活序号。跳过填充字节 5 |
| 6、7 | `u8, u8` | 本地槽号、怪物区号 |
| 8、12 | `u32, u32` | 当前体力、最大体力 |
| 16、28 | `f32[3], u16` | 模拟坐标、朝向 |
| 30、31 | `u8, u8` | 动作组、动作槽 |
| 32 | `u8` | 位 0–3 分别表示本机控制、发怒、疲劳和狞猛化 |
| 33、34 | `u8, u8` | 控制成员槽号（255 表示无）、识别猎人掩码。跳过保留字节 35 |
| 36 | 8 组 `u8, u8, i16` | 破坏状态、破坏阶段、剩余硬直耐久 |

## 验证

在仓库根目录构建运行时并运行离线检查。把[示例源码](../../../plugins/mhgu-sdk-runtime/examples/plugins/scene.rs)放入独立 ARM32 Forge 插件的 `src/lib.rs`，以 `mhgu-sdk` 和 `mhgu-forge` 为依赖。构建示例后传入其 NRO 可另查两种加载顺序。

```sh
python3 plugins/mhgu-sdk-runtime/package.py
python3 plugins/mhgu-sdk-runtime/tests/verify_scene.py
python3 plugins/mhgu-sdk-runtime/tests/verify_character.py
python3 plugins/mhgu-sdk-runtime/tests/verify_scene.py --example "$SCENE_EXAMPLE_NRO"
```

实机检查时分别进入村庄、离线和联机集会所，接受任务但先不出发，然后进任务、换区、返回并重接同一个任务。核对场景分类、怪物离区前后的位置和体力、重生后的身份及返回集会所后的空名单。
