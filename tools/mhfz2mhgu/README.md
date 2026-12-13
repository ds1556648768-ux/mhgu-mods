# mhfz2mhgu

转换 Frontier 武器的动作、粒子、音频和 HUD，供 GU 1.4 风格插件打包使用。七把武器各自包含 `feedback.vib`，其中的三种手柄波形按 FZ 原版的强度和持续时间生成。CLI 还支持检查 PAC、导出通用模型和动作，以及构建包含外观资源的 ARC。

```sh
cargo run --release --manifest-path tools/mhfz2mhgu/Cargo.toml -- --help
cargo test --workspace --manifest-path tools/mhfz2mhgu/Cargo.toml
```

`effects` 模块也供[怪物转换器](../mhfz-monster-port/docs/presentation.md#粒子与原生回调)使用，可将 Frontier 发射器、粒子网格及纹理写成 GU PEL、EFL 及其依赖。特效网格省略 FMOD 渲染参数块时，导出为线性过滤、重复寻址的 GU 材质。

`sound::MonsterRequests` 解码共用请求表，在各怪物 SNP 中定位唯一有效的程序并按音符查找音区。每条波形按自身采样率编码为 GU 单声道 DSP ADPCM，同时生成 SBKR 和 SRQR。极吼的私有路径、绑定和原版触发时序见[怪物音效](../mhfz-monster-port/docs/presentation.md#怪物音效)。

武器构建使用各插件的打包脚本，输入为 Frontier 的 `dat` 目录及 GU RomFS。见[开发指引](../../docs/build.md#本地输入和构建)和[武器风格移植流程](../../docs/reference/weapon-runtime.md#动作资源与时序)。

[mhf-resource](crates/mhf-resource) 读取 Frontier 的 PAC、模型、骨架、动作、场地表与 NSO 场景包（`stage`）及场地碰撞（`hits`）。[mhgu-resource](../../crates/mhgu-resource) 读写对应的 GU 资源（含任务二进制编解码 `quest`、场景碰撞 `sbc`、场景元数据 `stage` 及带顶点色静态场景模型/材质编码）。工具使用本地游戏输入，生成物由调用方指定输出路径。独立场地移植见 [mhfz-stage-port](../mhfz-stage-port/README.md)。

## 粒子转换与换模验证

[粒子转换器](src/hunter_fx/native.rs)按同一目录拆分发射器、向量、颜色、整数键、短定义和宽定义。短定义把位移轨首值加到出生位置，后续交给 GU 积分。纯竖向移动保留相机基底。标记为 `0x40` 的粒子用区域尘色替换 RGB，Alpha 沿用源轨。目前使用构建时的基础区域色。

短、宽定义的换模分别对照 Vita `81F4BF40` 和 `81F4ED5E`。[整数键取样](src/hunter_fx/tracks.rs)按发射倍率缩放键时间，在每个双帧刻选择首个时间不小于当前年龄的模型。对循环轨先取余。连续相同模型合并为一段。GU 单层 EFL 只绑定一个模型，拆出的各段共享出生延迟与随机姿态。GU 从年龄 1 画到寿命末帧，源区间 `[start, end)` 对应 GU 的 `(start, end]`。等待中的段通过 `FZF` 第 4 位跳过零缩放绘制。

[宽定义](src/hunter_fx/wide.rs)按 Vita `81F47A58` 读取速度、角速度和缩放增量的基值与随机范围，三组起点分别在 +20、+44、+68，范围在各自基值后 12 字节。`81F4F50E` 与 `81F4F9B6` 每两帧先累加当前值，再应用 +14、+16、+18 的倍率轨。构建时写入基准曲线和随机偏差的累计系数。GU 在出生时提供随机样本，渲染每一帧时沿用这些样本。

[模型转换](src/effects.rs)按 FMOD 渲染块的第 1 号字选择顶点色或逐材质漫反射色。前者按 0–255 归一化，后者写入 GU 的 `CBMaterial` 并把顶点色设为中性。第 8 号字为 1 或 2 的层关闭雾。换模、分格图和烘焙图集按原始网格编号绑定。粒子定义的混合模式优先于网格的默认混合。

| 模型参数偏移 | 用途 |
| --- | --- |
| +114、+116 至 +127 | `FZR` 标记、共享缩放、宽定义系数表相对偏移、换模组和分段顺序。短路径须在 +114 前结束 |
| +128 至 +135 | 原有 `FZD1` 镜头偏移轨 |
| +136 至 +143 | `FZF`、绘制标志和深度淡化阈值。标志位 5 关闭雾，位 6 禁止写深度，位 7 在缺少深度图时只绘制一次 |

构建大剑、穿龙棍、斩斧和 SDK 后，在仓库根目录运行 `python3 tools/tests/verify_frontier_mesh_tracks.py`。回放从本地 `target/assets` 读取原表，在 Vita 执行取样函数，逐帧核对 GU 成品的模型、空帧、重叠和结束时间。覆盖 `4011:0` 的两种倍率、`4012:0` 的延迟宽定义和 `4014:26` 的 0.6 倍率。

## 主要子命令与模块

| 子命令 / 模块 | 用途 |
| --- | --- |
| `weapon-model` | 从 MHA 武器包按成员名取出 PAC，将 FMOD/FSKL/贴图转为 GU 的 MOD/MRL/TEX。 |
| `magnet-spike-icon` | 从 `mhf.bin` 导出磁斩锤 64×64 武器图标 TEX。 |
| `magnet-spike-battle` | 导出磁斩锤动作/武器 ARC、HTS、音效表 `frontier_ms_sound.flse`、状态表 `magnet_spike.fmsa` 及粒子路由。 |
| 通用武器转换（`src/hunter.rs` 等） | 导出各极之型武器动作、音效、粒子、HUD 与 `feedback.vib` 手柄震动波形。 |

`weapon-model` 从 MHA 武器包按成员名取出 PAC，将 FMOD 网格、FSKL 骨骼和原贴图转换为 GU 的 MOD、MRL 和 TEX。磁斩锤打包脚本提供资源路径与材质模板。[磁斩锤构建](../../plugins/magnet-spike/README.md)

## 各武器的转换依据

- [磁斩锤的动作、贴图和音库](../../plugins/magnet-spike/docs/implementation.md#模型音库与粒子产物)
- [穿龙棍的循环与握把](../../plugins/tonfa/docs/implementation.md#动画转换)
- [铳枪的炮击与声音](../../plugins/gunlance-extreme/docs/implementation.md#转换产物)
