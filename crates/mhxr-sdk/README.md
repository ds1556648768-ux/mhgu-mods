# mhxr-sdk

MHXR 内容插件使用的 `no_std` Rust 库，唯一直接依赖为 [mhgu-sdk](../mhgu-sdk/README.md)。运行时加载项目的 `mhgu-sdk.nro`。接入示例见[爆速斧](../../plugins/accel-axe/src/lib.rs)。

[多实例](../../plugins/mhgu-sdk-runtime/docs/hunter-party.md)武器在完成登记后调用 `party::enable_style`。`DrawnRoll` 在 ARM 运行时按猎人缓存本次回避片段，宿主工具用 `clip_for_yaw` 检查方向映射。

| 模块 | 职责 |
| --- | --- |
| [weapon](src/weapon.rs) | `MHXR` 装备组优先级为 0，成员 ID 等于风格 ID。类型登记成功后用 `Components::bind` 绑定私有归档、规则、手册、预读、收刀与远端回放 |
| [input](src/input.rs) | 在 GU 解析的 `Input` 上识别同向双推。每名猎人持有自己的 `StickFlick`，以 GU 场景帧推进 |
| [motion](src/motion.rs) | 将导出动作号 1000、1200、1400 三组映射到 GU 的动作库，保留模型变体选择。翻滚在 GU 接受动作前记录方向，拒绝或退出后清除 |
| [effects](src/effects.rs) | 为 `effect/xr_*` 的模型粒子登记 GU 绘制回调，沿用 XR 转换后的颜色与混合，绘制前后的状态由 GU 运行时保护 |

编号、按键派生、武器槽和资源清单由插件声明。[转换器](../../tools/mhxr-weapon-port/README.md)生成资源与选择表。来源及许可见 [knivesphere 的致谢](../../plugins/accel-axe/CREDITS.md)和 [MIT 许可证](../../plugins/accel-axe/LICENSE)。

```sh
cargo test --manifest-path crates/mhxr-sdk/Cargo.toml
python3 plugins/accel-axe/package.py
python3 plugins/accel-axe/tests/verify_port.py
```
