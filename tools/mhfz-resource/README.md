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

`effects` 模块供[武器转换器](../mhfz-weapon-port/README.md)和[怪物转换器](../mhfz-monster-port/docs/presentation.md#粒子与原生回调)使用，可将 Frontier 发射器、粒子网格及纹理写成 GU PEL、EFL 及其依赖。特效网格省略 FMOD 渲染参数块时，导出为线性过滤、重复寻址的 GU 材质。

## 私有音库

`sound::MonsterRequests` 解码共用请求表，在各怪物 SNP 中定位唯一有效的程序并按音符查找音区。每条波形按自身采样率编码为 GU 单声道 DSP ADPCM。极吼的私有路径、绑定和原版触发时序见[怪物音效](../mhfz-monster-port/docs/presentation.md#怪物音效)。

[请求解析](src/sound/source.rs)保留 `dbsT` 的匹配标志、优先级、两个标签和并发上限。[Bank::assets](src/sound/mod.rs)按调用方提供的 `Channel` 生成每条请求的 GU 原生匹配模式与三键。[GU 写入器](../../crates/mhgu-resource/src/sound.rs)分别写录音、音区和请求。释放命令没有音区。上限为零的播放、未知标志和带后继的边境请求会中止转换，详见[适用范围](../../docs/reference/sound-requests.md#表达范围)。

[整合包验证](../tests/verify_packed_release.py)检查 SRQR、SBKR 和 ADPCM 的引用。[并发回放](../../docs/reference/sound-requests.md#验证)用合包后的请求核对跨库声部、抢占与释放。修改写入器后，重新转换音效所在的 ARC。定位提前停播见[声音和渲染](../../docs/troubleshooting.md#声音和渲染)。

## 粒子转换与换模验证

[近战装备表](src/effects/equipment.rs)按 Vita `0x816D609C` 与 `0x816D5AF2` 的类别和等级定位模型与特效组。`0x819382F8` / `0x8193847C` 负责资源加载，`0x819428A8` 查材质控制器，`0x8193C0A4` 处理延迟，`0x819445D2` 判定触发条件。转换器将发射器的 30 Hz 位移、旋转、缩放、颜色、透明度与 UV 轨编入 GU 粒子。有限的起始段和持续循环段分别生成，按组输出 PEL，网格可共享。场景条件和目标强化等级由内容清单负责。

[粒子转换器](src/effects/native.rs)按同一目录拆分发射器、向量、颜色、整数键、短定义和宽定义。短定义把位移轨首值加到出生位置，后续交给 GU 积分。纯竖向移动保留相机基底。标记为 `0x40` 的粒子用区域尘色替换 RGB，Alpha 沿用源轨。目前使用构建时的基础区域色。

短、宽定义的换模分别对照 Vita `81F4BF40` 和 `81F4ED5E`。[整数键取样](src/effects/native/tracks.rs)按发射倍率缩放键时间，在每个双帧刻选择首个时间不小于当前年龄的模型。对循环轨先取余。连续相同模型合并为一段。GU 单层 EFL 只绑定一个模型，拆出的各段共享出生延迟与随机姿态。GU 从年龄 1 画到寿命末帧，源区间 `[start, end)` 对应 GU 的 `(start, end]`。等待中的段通过 `FZF` 第 4 位跳过零缩放绘制。

[宽定义](src/effects/native/wide.rs)按 Vita `81F47A58` 读取速度、角速度和缩放增量的基值与随机范围，三组起点分别在 +20、+44、+68，范围在各自基值后 12 字节。`81F4F50E` 与 `81F4F9B6` 每两帧先累加当前值，再应用 +14、+16、+18 的倍率轨。构建时写入基准曲线和随机偏差的累计系数。GU 在出生时提供随机样本，渲染每一帧时沿用这些样本。

[模型转换](src/effects.rs)读取 FMOD 渲染块，按网格生成[GU 1.4 粒子材质](../../crates/mhgu-resource/src/mrl/particle.rs)。武器、刀轨、怪物本地图集和共用图集都直接生成 MRL 的贴图表、绘制命令与常量缓冲区。`w00.arc` 提供 PEL 记录和 EFL 布局。分格图和烘焙图集沿用原网格的颜色，采样限制在新图集内。

- 第 1 号字为 0 时，顶点 RGB 先除以 255 得到 `c`，再按 `round(255 × 1.001 × c / (1 + c))` 写入 MOD。GU 着色器对归一化字节 `x` 执行 `x / (1.001 − x)`，Alpha 保留原值。
- 第 1 号字为 1 时，顶点填中性白。未受光网格的漫反射 RGB 写入 `$Globals.fAlbedoColor`，Alpha 写入 `CBMaterial.fTransparency`。GU `C90B50` 会将 `CBMaterial.fDiffuseColor` 乘入发射器颜色，因此该项保持白色。
- 第 5 号字按 Vita `8172CC02` 的 `8258BCA0` 表转换。0 关闭光照，1 取一盏方向光，2、3、4 最多取三盏。`81011C08` 的顶点色路径用顶点 RGB 同时调制环境光和漫反射。`81012112` 的材质色路径分别取 FMOD 的 `color_00` 和 `color_10`。每通道取两者较大值写入 `fAlbedoColor`，两项相对该值的系数按材质槽写入 EFL。两者都为零时系数为零。Alpha 始终取漫反射的原值。
- 第 8 号字为 1 或 2 的层关闭雾。第 9 号字为 0 时沿用运行时 RGBA，为 1 时按 `81013748` 固定为白色、不透明。固定白色只针对共享染色，纹理、顶点和材质仍能提供颜色和透明度。GU `A956D8` 会在提交前跳过零透明度粒子，所以转换时将生效期的颜色键写成不透明白色，保留出场前的透明等待帧。烘焙滚动图集时也跳过这层染色。
- `FEmissionConstantEflEmu` 保留发射器的 `CBPrimEflEmu` 绑定，边境自发光常量为零。混合方式独立于网格光照和染色开关，不改变提交的 RGB。

[边境绘制适配](../../crates/mhfz-sdk/src/effects/model_light.rs)读取 GU 当前场景的环境光和方向光，按粒子最终姿态和法线计算顶点 RGB。沿用 GU 1.4 原有粒子着色器及其雾和体积透明度绑定。场景光源来自 GU，光源数量上限和着色规则来自边境。

受光网格在 EFL 的模型参数中选择场景光源组。GU `A9AF40 → C90094 → C9016C` 将组掩码传给环境光绑定 `BD0DAC` 和动态光筛选 `BD2ADC → BD25BC`。两者都检查掩码与 `uLight.mGroup` 的交集。掩码为零时仍可能得到已绑定的全黑环境光缓冲区。排查[极吼地裂](../../plugins/em057_11-howling-zinogre/docs/presentation.md#地裂与碎岩)等受光层时，先核对成品掩码和场景光源，再检查顶点颜色。

设置 `MHGU_ROMFS` 后，运行 `cargo test --release --manifest-path crates/mhgu-resource/Cargo.toml particle_bindings_match_gu_shader_dictionary -- --ignored`，核对 GU 着色器字典中的状态、功能、采样器和缓冲区。常规构建无需读取这份字典。

| 模型参数偏移 | 用途 |
| --- | --- |
| +8 至 +11 | GU 光源组掩码。单光源和三光源层均写 `0x04`，选择场景光。无光照层保持零。与发射器公共参数的 +8 独立 |
| +112 至 +113 | 受光材质系数表相对模型参数的字节偏移。表追加在 EFL 关节之后，先写 32 位槽数，每槽依次写环境光和漫反射各三个浮点数。使用时路径须在 +112 前结束 |
| +114 至 +118、+120 至 +127 | 宽定义系数表相对偏移、`FZR` 标记、换模组和分段顺序。使用时路径须在 +114 前结束 |
| +119 | 位 0、1 分别表示共享缩放和宽定义偏差。位 2–3 为方向光数量 0、1、3，位 4 固定白色染色，位 5 表示存在材质系数表。光照和染色位随 `FZF` 生效 |
| +128 至 +135 | 原有 `FZD1` 镜头偏移轨 |
| +136 至 +143 | `FZF`、绘制标志和深度淡化阈值。标志位 5 关闭雾，位 6 禁止写深度，位 7 在缺少深度图时只绘制一次 |

构建 SDK、大剑、极吼雷狼龙、霸种冥雷龙和红莲狮子后，运行 `python3 tools/tests/verify_frontier_lighting.py`。该回放执行 Vita 的光照与染色分支、雷球场地色回调，以及 GU 的光源绑定和成品绘制入口。检查单光源、三光源、关闭染色、多材质、深度淡化和顶点缓冲区复用。极吼六组地裂另从成品 EFL 走 GU 原生选光，逐层对照正常掩码与零掩码的顶点色。[合包检查](../tests/verify_packed_release.py)核对所有边境模型粒子的受光标志与组掩码。

构建大剑、穿龙棍、斩斧和 SDK 后，在仓库根目录运行 `python3 tools/tests/verify_frontier_mesh_tracks.py`。回放从本地 `target/assets` 读取原表，在 Vita 执行取样函数，逐帧核对 GU 成品的模型、空帧、重叠和结束时间。覆盖 `4011:0` 的两种倍率、`4012:0` 的延迟宽定义和 `4014:26` 的 0.6 倍率。
