# MHGU 实用插件

独立的 Forge 插件，按功能拆分。当前提供任务内的伤害数字。仅依赖 Forge 和 [MHGU SDK 运行时](../mhgu-sdk-runtime/README.md)，可配合原生装备和扩展风格使用。

## 伤害数字

默认只显示自己的伤害，**队友伤害默认关闭**。数字从命中点附近上浮并淡出。视野外和相机背后的命中不显示，转动镜头时，已经出现的数字留在原屏幕位置继续上浮。

| 显示 | 含义 |
| --- | --- |
| 黄色数字 | 本次攻击对应的物理肉质达到 45 |
| 米白数字 | 物理肉质为 25–44，或 SDK 返回 0（含肉质数据不可用） |
| 灰色数字 | 物理肉质为 1–24 |
| 右上角的红色尖角 | 普通正会心 |
| 红色尖角左侧的蓝翼 | 属性会心 |
| 红色尖角右下的青色弯钩 | 异常会心（特殊会心），本次异常状态蓄积经会心修正并取整后提高。蓄积不计入伤害数字 |
| 右上角的紫色反向尖角 | 负会心 |

会心标记贴在最后一位数字的右上角。同一击触发属性会心和异常会心时，蓝翼、红色尖角和青色弯钩合成一枚角标。

字色按 GU 弱点特效的判定选择斩、打或弹肉质，不要求装备弱点特效。物理与属性部分分别计算，数字显示合计值。开启队友显示后，队友伤害使用较小字号，沿用肉质字色，省略会心标记。

在 Forge 中展开 `Plugin UI → MHGU Utilities`。子菜单默认收起，收起时伤害数字照常显示。用 `Damage numbers` 切换显示，`Show party hits` 控制队友伤害，`Size (%)` 可调到 75%–150%。外部 Mod 通过 `mhgu::DamageNumbersV1` 登记了标签的自定义伤害来源会自动在 `Damage numbers` 下生成独立勾选框。设置在本次运行期间有效，重启恢复默认。

- 逐击读取 [GU 接受的伤害](../../crates/mhgu-sdk/docs/combat.md#猎人伤害事件)及内容插件通过 `mhgu::HunterDamageV2` 显式上报的猎人追加伤害（如穿龙棍穿极拳舞终结追击与龙气引爆），包含怪物防御、睡眠等修正。最后一击可能超过目标剩余体力。毒与出血等持续扣血、爆桶、爆破异常、怪物互伤、随从攻击和未上报的直接部位写入不在此范围内。联机显示取决于本机收到的命中或同步事件，无法据此统计全队总伤害。
- 数字采用微斜窄体和深色细描边，连同角标一起向两侧或上方错开。附近已显示两笔时，后续数字停留时间从 0.88 秒缩短为 0.58 秒，取消弹出放大，角标与数字保持相同比例。同一小片区域最多保留 6 个数字，全屏上限 20 个，拥挤时优先保留自己的命中。

## 外部 Mod 样式与开关注册

外部 Mod 通过 `mhgu::HunterDamageV2` 上报带有非零 `DamageSource { namespace, kind }` 的伤害后，可按需向 `mhgu-utilities` 注册纯数据样式描述符，自定义数字颜色、字号缩放、会心角标显示，并在 Forge UI 自动注册对应开关。未安装 `mhgu-utilities` 时注册静默跳过，不影响外部 Mod 正常运行。`mhgu-utilities` 不向外部插件暴露 ImGui 绘制回调，渲染线程仅读取注册时拷贝的静态数据。

- **Rust 客户端库**：依赖 [crates/mhgu-utilities-api](../../crates/mhgu-utilities-api/README.md)（仅依赖 `mhgu-sdk`，无 ImGui 依赖），通过 `damage_numbers::when_ready` 与 `damage_numbers::register_style` 使用安全构建器 `DamageStyle`。
- **直接调用 C ABI（非 Rust / 独立仓库）**：通过 GU 1.4 的 MT 类型表（`0x7CBDB4` 计算名称 CRC 后 `& 0x7FFFFFFF`，调用 `0x7AEF68` 查找描述符；偏移 `+32` 为小端 4 字节 magic，`+36` 为服务结构体指针）访问以下两个可选服务，所有调用须在 GU 游戏线程执行：
  - **`mhgu::DamageNumbersV1`**（magic `DMN1` / `0x314E4D44`）：表项为 `struct { bool (*register_style)(const RawDamageStyle *); }`，由 `mhgu-utilities` 在 `forge_onInit` 发布。
  - **`mhgu::DamageNumbersStartupV1`**（magic `DNS1` / `0x31534E44`）：表项为 `struct { void (*enqueue)(void (*init)(void)); void (*drain)(void); }`，供早于 `mhgu-utilities` 加载的外部 Mod 排队等待；`mhgu-utilities` 发布 `DMN1` 后会立即调用 `drain()` 排空队列。

### `RawDamageStyle`（ARM32，24 字节，4 字节对齐）

| 偏移 | 类型 | 字段 | 说明 |
| --- | --- | --- | --- |
| `0` | `u32` | `struct_size` | 结构体字节数，须满足 `24 <= struct_size <= 256` |
| `4` | `u32` | `source.namespace` | 非零命名空间标识（`0` 保留给 GU 原生命中，注册时拒绝） |
| `8` | `u32` | `source.kind` | 非零精确匹配单个类型；`0` 作为该命名空间的通配回退与分组总开关 |
| `12` | `u32` | `flags` | `1 << 0` `USE_COLOR`、`1 << 1` `DEFAULT_DISABLED`、`1 << 2` `HIDE_CRIT_MARK`；未知位返回 `false` |
| `16` | `u8[3]` | `color` | RGB 主色（仅 `USE_COLOR` 置位时生效；顶部高光按主色自动提亮插值） |
| `19` | `u8` | `scale_pct` | 字号百分比倍率；`0` 沿用默认 100%，非零值钳制到 `50..=150` |
| `20` | `const char *` | `label` | 可选 UTF-8 NUL 结尾开关标签，注册时拷贝（上限 64 字节可见文本）；空指针、空串或无可见文本则只改样式不生成 UI 开关，非法 UTF-8 返回 `false` |

规则说明：
- 同时存在精确规则 `(ns, kind)` 与通配规则 `(ns, 0)` 时：任一开关关闭即隐藏该来源（因此可用 `(ns, 0)` 作为整组总开关，细分子类只传颜色不传 `label`）；颜色和字号优先取精确规则，未指定时回退到通配规则；`HIDE_CRIT_MARK` 任一置位即隐藏正/负/属性/特殊会心角标。
- `mhgu-utilities` 在生成 ImGui 勾选框时会自动截断用户文本中的 `##` 并追加 `##{namespace:08x}:{kind:x}`，避免不同 Mod 重名冲突。
- 重复注册同一 `(namespace, kind)` 会更新标签与外观参数，不重复生成开关，且保留玩家当前的开关状态。最多登记 64 条独立规则。

## 构建与安装

按[环境准备](../../docs/build.md#本地输入和构建)配置 Rust 与 Forge，在仓库根目录执行。构建无需移植资源。

```sh
python3 plugins/mhgu-sdk-runtime/package.py
python3 plugins/mhgu-utilities/package.py
```

[整合包](../../docs/build.md#整合包与归档)在组装与验证时加 `--include-utilities`，即可生成独立的 `5-mhgu-utilities` 目录。使用整合包时，启用配套的 `0-mhgu-sdk` 和 `5-mhgu-utilities`。停用其他伤害数字插件，避免重复显示。

单独安装时使用以下两个目录。只启用一份 SDK 和一份实用插件。

- `plugins/mhgu-sdk-runtime/dist/mhgu-sdk/` 提供 `mhgu::HunterDamageV2` 和 `mhgu::SceneV1`。伤害事件合并了订阅与显式上报接口，请同时更新 SDK、实用插件以及使用新服务的武器与怪物插件。
- `plugins/mhgu-utilities/dist/mhgu-utilities/` 提供 `romfs/nativeNX/plugins/mhgu-utilities.nro`。

## 验证

```sh
cargo test --manifest-path crates/mhgu-utilities-api/Cargo.toml
cargo test --manifest-path plugins/mhgu-utilities/Cargo.toml
python3 plugins/mhgu-utilities/tests/verify_damage_numbers.py
```

宿主测试覆盖默认开关、排版、密集命中、边缘、帧率，以及 `DamageStyle` 构建器、样式匹配/命名空间总开关、非法参数校验、重名 ImGui ID 隔离与自定义颜色高光推导。成品回放使用 `research/mhgu/main.elf`、两个 NRO 与 Unicorn。它保留 GU 的伤害计算与提交，指定会心倍率和镜头，记录 ImGui 绘制调用，并模拟 Switch 版 Forge 对 `177290` / `177334` 双指令覆盖。用模拟的属性与异常混合命中检查不同窗口尺寸下组合角标的位置和大小。另验证 SDK 单独加载、两种插件加载顺序、同帧多段、显式上报（`HDM2.report`，含可选 `DamageSource::NONE` 与自定义 `(namespace, kind)` 透传）与非法输入过滤、`mhgu::DamageNumbersV1`（`DMN1`）样式与 Forge UI 自动开关注册（含颜色、派生高光、字号缩放、`HIDE_CRIT_MARK`、`DEFAULT_DISABLED`、命名空间分组开关、幂等更新与非法调用拒绝）、`mhgu::DamageNumbersStartupV1`（`DNS1`）早载启动队列排空、投射物归属、怪物控制权、子菜单展开与收起、队友开关、非任务场景、相机背后与过期清理。

实机检查可用单次命中、连续多段和两人联机，在亮天、暗处及屏幕边缘分别观察。确认队友默认隐藏、切换时旧数字清空、换区和返村后无残留，并核对窗口缩放时命中点位置及 Forge 菜单可读性。
