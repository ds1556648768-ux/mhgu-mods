# MHF-Z 怪物转换工具

`mhfz-monster-port` 从标准画质的 Frontier 怪物 PAC 生成 GU 1.4 敌人 ARC，同时生成物种插件可直接包含的 Rust 绑定。每个怪物使用一份 TOML 资源配置。模型、骨骼动作、战斗表和粒子可独立转换。需要物种原生选招和动作分派时，通过构建入口注册 `Extensions::behavior`，生成 GU EMC 和动作映射。

旧清单请先按[资源转换器迁移指南](../../docs/porting/resource-migration.md)更新。

[mhfz-resource](../mhfz-resource/README.md) 提供 PAC、模型、骨架、动作、粒子和音库的共用读写能力。本工具处理怪物的资源发现、通道绑定、战斗表和插件绑定。

标准画质 PAC 的成员 0–5 依次存放本体模型与骨架、贴图、动作、特效模型、特效贴图和特效库。动作按 MOT 通道绑定到 FSKL 第一棵根骨架上的对应标签。

首次移植按[怪物移植流程](../../docs/porting/monsters.md)推进。本目录记录参数、表结构和转换约束。

| 文档 | 适用场景 |
| --- | --- |
| [模型与动作](docs/model.md) | FMOD、MOT、FSKL、空槽和曲线回归 |
| [行为与战斗](docs/behavior.md) | 选表、跟踪、EMC、SDT、感知与耐性 |
| [粒子与声音](docs/presentation.md) | 发射器、网格、子轨、SNP、音轨与条件行 |
| [剥取与任务](docs/rewards.md) | 尾部对象、产物权重、主报酬、任务图标 |

## 转换另一个怪物

在仓库根目录运行。这个示例读取物种 143 的原始 PAC，把内部路径和 SDK 资源声明写为目标编号 109。

```sh
cargo run --release --manifest-path tools/mhfz-monster-port/Cargo.toml -- \
  --profile tools/mhfz-monster-port/examples/em143.toml \
  --dat "$MHFZ_DAT" --romfs "$MHGU_ROMFS" --output dist/em109_00.arc
```

复制 [em143.toml](examples/em143.toml)，按[公共配置](../monster-port/README.md)填写 `source`、`target` 和可选 `target_variant`。`source = "em146_b"` 自动定位 `emmodel/em146_b.pac`。

- `--output` 指定主实体 ARC。附属实体按目标名写入同一目录。每份 ARC 都有独立的 `*.bindings.rs`，声明 `SPECIES` 和 `RESOURCES`。打包时主实体写入 `target/assets/bindings.rs`，其他角色写入 `target/assets/bindings.<角色名>.rs`。
- 在 [port.toml](../../plugins/em057_11-howling-zinogre/port.toml) 的 `[combat]` 或 `[entities.<角色名>.combat]` 指定源 EMD 等级和可选基础体力。此时自动提取根位移，并使用 GU 空区域表，保留单区地图的巡逻回退。只导出模型和动作时可省略 `[combat]`。两种模式都无需 `quest.json`。
- [剥取清单](docs/rewards.md)只配置次数和物品。转换器按骨架和权重查找独立的尾部对象。姿态、动作、粒子和声音规则见[行为与战斗](docs/behavior.md)。需要 Vita 动作跟踪的插件使用可导入 Unicorn 2 的 Python。

## 验证转换结果

独立资源检查见[模型与动作](docs/model.md#动作通道与空槽)。按[构建说明](../../docs/build.md)导出 `MHFZ_DAT` 和 `MHGU_ROMFS`，用对应插件的 `package.py` 生成开发成品。

第一项检查四份成品绑定的 `BankSource` 路径与 `EffectUnique` 一致，并核对源 PAC 的可绘制编号和各层发射延时。动作特效回归独立扫描 PAC，比对极吼雷狼龙 5 个片段的 32 条事件、霸种冥雷龙 6 个片段的 69 条事件、红莲狮子 17 个主通道片段的 99 条事件和[炎角龙](../../plugins/em007_11-varusaburosu/README.md#验证)进食片段 147 的 7 条事件。

```sh
cargo test --manifest-path tools/mhfz-monster-port/Cargo.toml --test effect_catalog -- --ignored
```

下列检查需要极吼和霸种的成品。核对独立 CLI 无需动作跟踪即可导出资源、命令表仅随插件生成、包内 EMC 与独立文件一致，同时比较 EMD 动作行、身体与耐性数据、攻击窗口和粒子。极吼的 708 层仅允许移动子层循环和雷球深度策略有差异。霸种的 3,269 个 PAC 层与插件包逐字节一致，插件另加 52 层，其中 23 层用于普通爆破。

```sh
cargo test --release --manifest-path tools/mhfz-monster-port/Cargo.toml --test standalone -- --ignored
```
