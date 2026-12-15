# mhgu-utilities-api

[MHGU 实用插件](../../plugins/mhgu-utilities/README.md)的可选客户端绑定，用于为 `mhgu::HunterDamageV2` 中携带自定义 `DamageSource` 的追加伤害登记声明式配色、字号缩放、会心角标隐藏以及 Forge UI 自动开关。

- 仅依赖 [mhgu-sdk](../mhgu-sdk/README.md)，不引入 ImGui 或 `mhgu-utilities` 的绘制实现。
- `no_std` 兼容；值类型与 C ABI 布局（`DamageStyle`、`RawDamageStyle`、`flags`）在宿主与 ARM32 目标均可用，运行时 MT 类型表调用在 Switch ARM32 目标启用。
- 未安装 `mhgu-utilities` 时，`when_ready` 保持静默且 `register_style` 返回 `false`，不影响调用方正常运行。

## Rust 用法

```rust
use mhgu_sdk::combat::damage::{self, DamageSource, HunterDamage};
use mhgu_utilities_api::damage_numbers::{self, DamageStyle};

const NS: u32 = u32::from_le_bytes(*b"MYMD");
const BONUS_GROUP: DamageSource = DamageSource::new(NS, 0);
const FIRE_BONUS: DamageSource = DamageSource::new(NS, 1);

extern "C" fn register_styles() {
    // 命名空间级开关（kind == 0），控制该命名空间下所有来源的显示与默认属性
    damage_numbers::register_style(
        &DamageStyle::new(BONUS_GROUP)
            .label(c"My Bonus Damage")
            .hide_crit_mark(),
    );
    // 细分来源专用配色与字号（不传 label，共用上面的命名空间开关）
    damage_numbers::register_style(
        &DamageStyle::new(FIRE_BONUS)
            .color([255, 110, 40])
            .scale_pct(90),
    );
}

// 在 #[forge::entry] 或 scene::when_ready 中调用，任意插件加载顺序均可生效
damage_numbers::when_ready(register_styles);
```

随后上报追伤时在 `HunterDamage.source` 中填入 `FIRE_BONUS` 即可通过 `damage::report_hunter_damage` 触发自定义显示。完整 C ABI 布局、标志位和启动队列约定见 [plugins/mhgu-utilities/README.md](../../plugins/mhgu-utilities/README.md#外部-mod-样式与开关注册)。
