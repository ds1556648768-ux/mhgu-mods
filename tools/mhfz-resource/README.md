# mhfz-resource

[武器](../mhfz-weapon-port/README.md)、[怪物](../mhfz-monster-port/README.md)和[场地](../mhfz-stage-port/README.md)转换器共用的 Frontier 资源库。提供源数据读取和跨内容复用的转换，GU 文件格式由 [mhgu-resource](../../crates/mhgu-resource) 读写。各转换器选择资源、分配槽位并组装成品。

旧工具路径和依赖的替换方法见[资源转换器迁移指南](../../docs/porting/resource-migration.md)。

| 输入或用途 | 模块 |
| --- | --- |
| PAC、MHA、压缩包与图像 | [pac](src/pac.rs)、[jkr](src/jkr.rs)、[image](src/image.rs) |
| 模型、骨骼与动作 | [fmod](src/fmod.rs)、[fskl](src/fskl.rs)、[rig](src/rig.rs)、[motion](src/motion.rs) |
| 网格和动作转换 | [model](src/model.rs)、[lmt](src/lmt.rs) |
| 粒子、材质和音库 | [effects](src/effects.rs)、[sound](src/sound/mod.rs) |
| 场地表、NSO 场景包与碰撞 | [stage](src/stage.rs)、[hits](src/hits.rs) |

```sh
cargo test --release --manifest-path tools/mhfz-resource/Cargo.toml
```

本地样本检查使用 [MHFZ_DAT](../../docs/build.md#本地输入和构建)。设置为绝对路径后，可运行 `cargo test --release --manifest-path tools/mhfz-resource/Cargo.toml --lib local_monster_programs_and_sample_rates -- --ignored` 核对音库。

`effects` 模块供[怪物转换器](../mhfz-monster-port/docs/presentation.md#粒子与原生回调)使用，可将 Frontier 发射器、粒子网格及纹理写成 GU PEL、EFL 及其依赖。特效网格省略 FMOD 渲染参数块时，导出为线性过滤、重复寻址的 GU 材质。

`sound::MonsterRequests` 解码共用请求表，在各怪物 SNP 中定位唯一有效的程序并按音符查找音区。每条波形按自身采样率编码为 GU 单声道 DSP ADPCM，同时生成 SBKR 和 SRQR。极吼的私有路径、绑定和原版触发时序见[怪物音效](../mhfz-monster-port/docs/presentation.md#怪物音效)。

## 粒子转换与换模验证

[粒子转换器](src/effects/native.rs)按同一目录拆分发射器、向量、颜色、整数键、短定义和宽定义。短定义把位移轨首值加到出生位置，后续交给 GU 积分。纯竖向移动保留相机基底。标记为 `0x40` 的粒子用区域尘色替换 RGB，Alpha 沿用源轨。目前使用构建时的基础区域色。

短、宽定义的换模分别对照 Vita `81F4BF40` 和 `81F4ED5E`。[整数键取样](src/effects/native/tracks.rs)按发射倍率缩放键时间，在每个双帧刻选择首个时间不小于当前年龄的模型。对循环轨先取余。连续相同模型合并为一段。GU 单层 EFL 只绑定一个模型，拆出的各段共享出生延迟与随机姿态。GU 从年龄 1 画到寿命末帧，源区间 `[start, end)` 对应 GU 的 `(start, end]`。等待中的段通过 `FZF` 第 4 位跳过零缩放绘制。

[宽定义](src/effects/native/wide.rs)按 Vita `81F47A58` 读取速度、角速度和缩放增量的基值与随机范围，三组起点分别在 +20、+44、+68，范围在各自基值后 12 字节。`81F4F50E` 与 `81F4F9B6` 每两帧先累加当前值，再应用 +14、+16、+18 的倍率轨。构建时写入基准曲线和随机偏差的累计系数。GU 在出生时提供随机样本，渲染每一帧时沿用这些样本。

[模型转换](src/effects.rs)按 FMOD 渲染块的第 1 号字选择顶点色或逐材质漫反射色。前者按 0–255 归一化，后者写入 GU 的 `CBMaterial` 并把顶点色设为中性。第 8 号字为 1 或 2 的层关闭雾。换模、分格图和烘焙图集按原始网格编号绑定。粒子定义的混合模式优先于网格的默认混合。

| 模型参数偏移 | 用途 |
| --- | --- |
| +114、+116 至 +127 | `FZR` 标记、共享缩放、宽定义系数表相对偏移、换模组和分段顺序。短路径须在 +114 前结束 |
| +128 至 +135 | 原有 `FZD1` 镜头偏移轨 |
| +136 至 +143 | `FZF`、绘制标志和深度淡化阈值。标志位 5 关闭雾，位 6 禁止写深度，位 7 在缺少深度图时只绘制一次 |

构建大剑、穿龙棍、斩斧和 SDK 后，在仓库根目录运行 `python3 tools/tests/verify_frontier_mesh_tracks.py`。回放从本地 `target/assets` 读取原表，在 Vita 执行取样函数，逐帧核对 GU 成品的模型、空帧、重叠和结束时间。覆盖 `4011:0` 的两种倍率、`4012:0` 的延迟宽定义和 `4014:26` 的 0.6 倍率。
