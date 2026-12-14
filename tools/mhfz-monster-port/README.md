# MHF-Z 怪物转换工具

`mhfz-monster-port` 从标准画质的 Frontier 怪物 PAC 生成 GU 1.4 敌人 ARC，同时生成物种插件可直接包含的 Rust 绑定。每个怪物使用一份 TOML 资源配置。模型、骨骼动作、战斗表和粒子可独立转换。需要物种原生选招和动作分派时，通过构建入口注册 `Extensions::behavior`，生成 GU EMC 和动作映射。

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

复制 [em143.toml](examples/em143.toml)，按源 PAC 填写以下字段。通用 CLI 使用 Rust。需要执行 Vita 动作跟踪的插件另需能导入 Unicorn 2 的 Python。

| 字段 | 如何选择 |
| --- | --- |
| `target` | GU 目标基础物种号（`1..=255`）。任务、插件和归档文件名应使用同一编号。 |
| `target_variant`（可选） | GU 目标变种号（`0..=15`，默认 `0`）。生成 `emXXX_YY` 资源路径与 `MonsterKind::large(target, target_variant)`。 |
| `pac` | 相对 Frontier `dat` 根目录的源文件。用任务变种实际加载的标准画质包。 |
| `motion_groups`（可选） | 仅导出指定的原始 MOT 组时使用，例如 `[0, 1]`。此模式按主标签绑定，保留原始槽号，其他组留空。完整转换省略此项。 |
| `root_motion`（可选） | 导出骨架根的第一个子节点相对起始姿势的平移到 GU 根轨。局部位移骨使用绑定平移，续段携带的绝对位移只参与根轨差分。 |
| `empty_area_tables`（可选） | 单区任务无物种专用路线时可启用。读取 GU `enemy/em013_00.arc` 的空区域表，以目标物种路径打包并登记槽 40–44，允许原生查询继续使用地图巡逻路线。默认关闭。 |

`--output` 指定 ARC 文件，旁边的 `*.bindings.rs` 声明 `SPECIES` 和 `RESOURCES`。插件将它们传给 `SpeciesManager::register`。转换后工具逐项解包核对 ARC。

`[tail]`、`[quest]` 及其配套文件见[剥取与任务](docs/rewards.md)和[战斗资源](docs/behavior.md#战斗资源)。自动读取的音效、特效和行为表无需在 TOML 重写。

## 验证转换结果

独立资源检查见[模型与动作](docs/model.md#动作通道与空槽)。以下两项回归需要先按[构建说明](../../docs/build.md)生成极吼和霸种的开发成品，并导出 `MHFZ_DAT` 和 `MHGU_ROMFS`。

第一项核对源 PAC 的可绘制编号、动作表引用和成品绑定。

```sh
cargo test --manifest-path tools/mhfz-monster-port/Cargo.toml --test effect_catalog -- --ignored
```

下列检查核对独立 CLI 无需动作跟踪即可导出资源、命令表仅随插件生成、包内 EMC 与独立文件一致，同时比较 EMD 动作行、身体与耐性数据、攻击窗口和粒子。极吼的 708 层仅允许移动子层循环和雷球深度策略有差异。霸种的 3,269 个 PAC 层与插件包逐字节一致，插件另加 52 层，其中 23 层用于普通爆破。动作特效回归独立扫描 PAC，比对极吼五个片段的 32 条事件和霸种六个片段的 69 条事件。

```sh
cargo test --release --manifest-path tools/mhfz-monster-port/Cargo.toml --test standalone -- --ignored
```
