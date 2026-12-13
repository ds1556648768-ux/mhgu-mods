# MHGU 实用插件

独立的 Forge 插件，按功能拆分。当前提供任务内的伤害数字。仅依赖 Forge 和 [MHGU SDK 运行时](../mhgu-sdk-runtime/README.md)，可配合原生装备和扩展风格使用。

## 伤害数字

默认只显示自己的伤害，**队友伤害默认关闭**。数字从命中点附近上浮并淡出。视野外和相机背后的命中不显示，转动镜头时，已经出现的数字留在原屏幕位置继续上浮。

| 显示 | 含义 |
| --- | --- |
| 米白 | 普通命中 |
| 金色 | 正会心。单次命中略大，右上方带星光 |
| 淡紫 | 负会心 |
| 青色小字 | 开启队友显示后，本机收到的其他猎人命中 |

在 Forge 中展开 `Plugin UI → MHGU Utilities`。子菜单默认收起，收起时伤害数字照常显示。用 `Damage numbers` 切换显示，`Show party hits` 控制队友伤害，`Size (%)` 可调到 75%–150%。设置在本次运行期间有效，重启恢复默认。

- 逐击读取 [GU 接受的伤害](../../crates/mhgu-sdk/docs/combat.md#猎人伤害事件)，包含怪物防御、睡眠等修正。最后一击可能超过目标剩余体力。毒等持续扣血、怪物互伤、随从攻击和直接增加部位蓄积不在此范围内。联机显示取决于本机收到的命中，无法据此统计全队总伤害。
- 使用细描边矢量数字。附近已显示两笔时，后续数字停留时间从 0.88 秒缩短为 0.58 秒，取消弹出放大和星光。保留单次伤害值，优先向两侧和上方错开。同一小片区域最多保留 6 个数字，全屏上限 20 个，拥挤时优先保留自己的命中。

## 构建与安装

按[环境准备](../../docs/build.md#本地输入和构建)配置 Rust 与 Forge，在仓库根目录执行。构建无需移植资源。

```sh
python3 plugins/mhgu-sdk-runtime/package.py
python3 plugins/mhgu-utilities/package.py
```

[整合包](../../docs/build.md#整合包与归档)在组装与验证时加 `--include-utilities`，即可生成独立的 `5-mhgu-utilities` 目录。使用整合包时，启用配套的 `0-mhgu-sdk` 和 `5-mhgu-utilities`。停用其他伤害数字插件，避免重复显示。

单独安装时使用以下两个目录。只启用一份 SDK 和一份实用插件。

- `plugins/mhgu-sdk-runtime/dist/mhgu-sdk/` 提供 `mhgu::HunterDamageV1` 和 `mhgu::SceneV1`。
- `plugins/mhgu-utilities/dist/mhgu-utilities/` 提供 `romfs/nativeNX/plugins/mhgu-utilities.nro`。

## 验证

```sh
cargo test --manifest-path plugins/mhgu-utilities/Cargo.toml
python3 plugins/mhgu-utilities/tests/verify_damage_numbers.py
```

宿主测试覆盖默认开关、排版、密集命中、边缘和帧率。成品回放使用 `mhgu/main.elf`、两个 NRO 与 Unicorn。它保留 GU 的伤害计算与提交，指定会心倍率和镜头，记录 ImGui 绘制调用。分别验证 SDK 单独加载、两种插件加载顺序、同帧多段、投射物归属、怪物控制权、子菜单展开与收起、队友开关、非任务场景、相机背后与过期清理。

实机检查可用单次命中、连续多段和两人联机，在亮天、暗处及屏幕边缘分别观察。确认队友默认隐藏、切换时旧数字清空、换区和返村后无残留，并核对窗口缩放时命中点位置及 Forge 菜单可读性。
