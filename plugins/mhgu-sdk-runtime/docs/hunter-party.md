# 任务猎人与多实例

[返回运行时首页](../README.md) · [Rust 接口](../../../crates/mhgu-sdk/src/hunter/party.rs) · [控制器组](styles.md#控制器组) · [联机约定](network.md)

`mhgu::HunterPartyV1`（`HPT1`）让插件用同一个 `Member` 查询任务里的玩家、模拟猎人和远端猎人。它使用 GU 已有的 4 个位置。加载运行时本身不会增加猎人，也没有内置 AI。

## 身份和控制权

| 身份 | 动作来源 | 玩家专属功能 |
| --- | --- | --- |
| `Role::Player` | GU 手柄、原生动作和玩家选择的控制器 | HUD、镜头、菜单、角色存档和主动发送猎人状态 |
| `Role::Simulated` | 插件逐帧输入，按本槽装备运行 GU 原生动作或已启用多实例的控制器 | 不取得玩家身份，不发送猎人动作、装备或位置扩展 |
| `Role::Remote` | GU 网络数据、已注册的武器回放或独立组报文 | 不读取本机手柄，独立组的 `Input` 为中性值 |

`Member.slot` 是 GU 管理器中的位置（0 到 3）。单人任务通常由玩家占用 0 号位。联机时以 `276278 → 3F8398` 查询的实际玩家为准。`Role::controlled()` 同时包含玩家和模拟猎人。需要显示计量槽、控制镜头或发包时只选 `Role::Player`。怪物的同步权限仍按 GU 的怪物控制权判断。

在游戏线程通过 `party::member(actor)` 或 `Hunter::member()` 查询当前任务猎人。`unsafe { Roster::current() }` 在任务玩家就绪后返回当前名册，`iter` 遍历非空位置，`get` 按槽查询，`find` 按地址查询。`peer` 和 `peer_index` 只匹配远端。快照不跨引擎调用保留。跨帧可保存 `Member`，使用前调用 `current()`。地址相同的重建猎人有新的 `generation`。

- `Member::loadout()` 返回武器类型、装备编号、风格和强化阶段。原版装备沿用 `cEquip +30` 的一基编号。注册装备保留完整的 `EquipmentId`。独立武器返回实际类型，不暴露底板类型。
- `Member::style()` 查询当前生效的注册风格。原生风格、未声明风格的远端或由独立组接管时返回 `None`。`party::controls_style(actor, id)` 适用于多个风格共用同一 GU 入口的情况。
- `Member::aim()` 返回模拟输入提供的有限世界坐标。新一帧未提供时清空。

## 创建模拟猎人

在任务准备阶段，等 GU 确定玩家和联机位置后再预约空位。调用方负责选择时机、放置、后续任务初始化和决策。可直接交给 GU 创建，也可在适合调用 GU `274CF0(slot, 0)` 的阶段使用 `Ticket::spawn`。以下示例只展示创建和一次输入采样。

```rust
use mhgu_sdk::{
    hunter::party::{self, Member, Role, Sample, Simulation},
    weapon::style::input::PadButton,
};

unsafe extern "C" fn poll(member: &Member, sample: &mut Sample) {
    if member.role == Role::Simulated && member.current() {
        sample.press(PadButton::X);
        sample.aim_at([1., 2., 3.]);
    }
}

unsafe fn create(slot: u8, template: Member, equipment: u16, style: u16) -> Option<Member> {
    let config = Simulation {
        equipment,
        style,
        poll: Some(poll),
        ..Simulation::default()
    };
    let ticket = if let Some(source) = party::quest_equipment(slot) {
        unsafe { config.prepare(slot, source) }?
    } else {
        unsafe { config.prepare_from(slot, template) }?
    };
    unsafe { ticket.spawn() }
}
```

| 需求 | `Simulation` 设置 |
| --- | --- |
| 保留 GU 原生武器和原生风格 | `equipment = 0`、`style = 0`。原生类型与风格来自本槽 `cEquip`，不套用玩家的菜单偏好 |
| 原生武器配独立风格 | `equipment = 0`，`style` 指定与该类型匹配且已启用多实例的注册 ID |
| 原生类型的注册装备 | 用 `with_equipment(id, upgrade)` 或设置 `equipment` 和 `upgrade`。可选匹配的注册风格 |
| 独立扩展近战武器 | 设置注册装备 ID 和从 0 开始的强化阶段。`style = 0` 自动选用随武器登记的风格。显式风格必须匹配 |

注册装备可用 `jewels` 指定三枚装饰品，零表示空。未指定注册装备时，升级和珠子参数留零。风格 ID 与装备 ID 分别校验，不能用武器类型编号代替装备编号。`prepare_from` 只复制模板的原生装备底板，不继承玩家的扩展实例、存档引用或自定义风格。

`prepare` 仅接受该槽已就绪的任务记录。`prepare_from` 仅填充未就绪的空记录。玩家、已连接的队友、已有猎人、重复预约、错槽记录或无效配置都会被拒绝。创建前再次检查归属。放弃创建时调用 `ticket.cancel()`。如果外部插件将自行调用 `275A68`，保留该预约并交给这一次工厂调用消费，同一张票不能再创建第二人。撤销模板预约时只释放自己准备的记录。原生重建 `27697C` 沿用原槽配置并更换身份。退场、换人和管理器重置会清理相应绑定。回调所在 NRO 必须保持加载。

## 输入和武器状态

`poll` 获取本帧清零的 `Sample`。按住按键需每次采样都提供，松开时省略。`held` 使用 GU 翻译后的低 16 位，`yaw` 是世界方向，一圈 65536，`strength` 上限 128。`common` 与 `weapon` 各为四个 32 位命令字，在 GU 映射后合入本槽。`arts` 低三位请求狩技，接受条件和蓄积由游戏处理。输入被禁用时不轮询提供者。

[输入转接](../src/weapon/party/input.rs) 在首次预约时安装。任务更新 `29B8E8` 经 `27C97C` 轮询模拟猎人，接着调用 `27EBBC`、`27CA28` 和该武器的虚表 `+556`。仅在 `29B514`、`2E9B7C`、`2E9C50`、`2E9D54` 的命令判断处允许模拟猎人通过 `27BCD0`。`actor +5068` 的玩家标志、全局手柄和 GU 的原生玩家查询保持原样。

风格在 `registry::when_ready` 中注册一次。把角色可变状态迁到 `HunterStates<T>` 后，由风格所有者调用 `unsafe { party::enable_style(STYLE.id) }`。未声明支持的旧风格不能分配给模拟猎人。`StyleRegistryV4`、`WeaponRegistryV9` 和 `ControllerManagerV1` 描述符布局不变，使用新接口的内容需配套更新运行时。

```rust
use mhgu_sdk::hunter::party::HunterStates;

static COMBO: HunterStates<u16> = HunterStates::new(|| 0);

fn record_hit(actor: u32) {
    COMBO.with(actor, |count| *count = count.saturating_add(1));
}

fn exit(actor: u32) {
    COMBO.remove(actor);
}
```

同一人的同一份状态在回调内重入时，`try_with` 返回 `None`，`with` 返回结果类型的默认值。需要明确区分缺失和数值 0 时用 `try_with`。各槽可独立进入。`Retired` 只用回调提供的旧地址调用 `take` 或 `remove`，不读取猎人内存。动作、输入、计量、接触和持续效果按人持有。怪物状态和全场时钟仍按目标或场景持有。

`bind_pass` 每场碰撞执行一次，`bind_hurt` 和 `bind_attack` 按当前受控猎人分发。`observe_hurt` 与 `observe_resolved_hurt` 给玩家传递所有订阅，给模拟猎人仅传递当前风格的订阅。全场时钟在玩家回调或场景回调中推进一次。`PartContact.local` 表示本机控制，`PartContact.owned` 表示本机拥有怪物。详见[战斗接口](../../../crates/mhgu-sdk/docs/combat.md)。

## 验证

按[构建说明](../../../docs/build.md)准备 GU 1.4 导出、RomFS、Forge、Python 与 Unicorn。先构建运行时、八把边境武器和爆速斧，再从仓库根目录运行。

```sh
python3 plugins/mhgu-sdk-runtime/tests/verify_hunter_party.py
python3 plugins/mhgu-sdk-runtime/tests/verify_controllers.py
```

[四槽回放](../tests/verify_hunter_party.py) 编译[外部插件](../tests/hunter_party_probe.rs)，覆盖两种加载顺序、原生 14 类武器和六种原生风格的命令选样、注册装备、九个武器插件、同址复用、交错格挡、双手命中与停顿、控制器和联机边界。混合阵容同时加载九个武器插件，用极之型大剑玩家、穿龙棍和磁斩锤模拟猎人、爆速斧远端队友验证相同底板的分发。回放替代了模型分配等场景服务。实机仍需检查任务进出、同区与异区、实际命中、镜头和双机收发。
