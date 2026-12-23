# 怪物转换 · 模型与动作

[返回怪物转换器首页](../README.md)

## 身体材质与显隐

本体资源按 GU 怪物 ARC 的依赖顺序写入，依次为纹理、材质（MRL）和模型（MOD）。后两项共用内部路径，由资源类型区分。没有局部骨骼映射表时直接用顶点的骨骼编号查 FSKL。GU 隐式计算第四权重，转换器会对接近 100% 的蒙皮权重修正舍入误差，超出半精度容差时仍报错。FMOD 的 `ONE / ONE` 加法、反向减法和 `ONE / SRCALPHA` 加法分别使用 GU `AppShaderPackage.mfx` 的 `BSAdd`、`BSRevSub`、`BSInvComposite`。

通用转换器从 FMOD 读取对象、局部材质槽、纹理索引、混合系数和顶点颜色。独立 CLI 保留原始材质和基础分组，支持透明、加法和反源色混合。反源色层的源图由材质引用确定，转换时反转 RGB，并从灰度顶点色恢复强度。原版依赖物种回调的动态外观由插件通过 `Extensions::appearance` 注册，构建时提供 `--vita`。

FMOD 的 `SRC_ALPHA / INV_SRC_ALPHA`、`SRC_ALPHA / ONE` 和 `ONE / SRC_ALPHA` 都依赖源 Alpha。贴图存在低于 255 的 Alpha 时选用 `FAlbedoMap` 和 `FTransparencyAlpha`，在半透明通道保留透明度，开启深度测试并关闭深度写入。独立 CLI 和插件生成的各阶段材质都按实际引用的贴图判断。见[霸种翼膜](../../../plugins/em110-supremacy-doragyurosu/docs/research.md#身体材质与部位显隐)。

若模型已为翼膜建好两个面，局部贴图只需要透明边缘，可用 `Plan::cutout_objects` 指定 FMOD 对象，启用深度写入和透明度测试。先按对象核对材质用途，保留半透明和发光叠加层原有的混合方式。[炎角龙](../../../plugins/em007_11-varusaburosu/assets/src/main.rs)只指定翼膜对象 4，并用成品 MRL 检查 18/19 与 28/29 的不同深度状态。

物种插件还可用 `Plan::opacity` 为指定对象的局部槽提供线性循环曲线，写入对应材质的 `CBMaterial` 漫反射 Alpha。共用材质的槽必须使用相同的混合状态和曲线。未指定曲线时保持静态。见[极吼常驻背光](../../../plugins/em057_11-howling-zinogre/docs/presentation.md#常驻背光)。

`Plan::colors` 按原 FMOD 对象编号列出每个阶段掩码和 RGBA 倍率。转换器为不同颜色分配独立材质与绘制组，用 `SkinMaps::diffuse` 写标准蒙皮的 `CBMaterial`。未声明的材质保持模板值，非有限倍率会报错。[炎角龙构建入口](../../../plugins/em007_11-varusaburosu/assets/src/main.rs)将对象 0 和 7 分别按三种和两种颜色输出。

- [显隐表读取和绘制组生成](../src/appearance.rs)按 `816B7778` 和 `81D92E74` 遍历当前模型的有效槽位。插件用 `Source::table` 读每张表，把回调的选表条件转为 `Plan::visibility`，通过 `Plan::textures` 选择阶段贴图。共享同一张图的阶段合并成一次绘制，独立显隐的材质分配连续的 GU 绘制组。
- [极吼构建入口](../../../plugins/em057_11-howling-zinogre/assets/src/appearance.rs)选择满电、眼睑、头角、前爪和断尾表，另按部位回调指定的地址和条数调用 `Source::break_rows`。插件在运行时分别处理破坏登记和外观。
- [霸种构建入口](../../../plugins/em110-supremacy-doragyurosu/assets/src/appearance.rs)按物种回调选择成对的破坏显隐表、阶段图和起身后的叠加层。详见[源表与绘制回放](../../../plugins/em110-supremacy-doragyurosu/docs/research.md#身体材质与部位显隐)。

## 动作通道与空槽

[动作转换器](../src/motion.rs)按照 Vita `81695980`、`817315F8` 的编号规则，每两组 MOT 对应一个通道，每组 100 槽。通道 0 使用根节点的主标签，其余通道按通道号查找标签。只处理有动作数据的通道，按 `81007FA2 → 81007F54` 的骨架遍历顺序绑定。同一标签下的节点才消耗轨道。多通道动作合并到同一份 200 槽 LMT。例如源槽 68、268、468 同时驱动片段 68 的三组骨骼。

- 所有通道都空时，保留空槽。只有部分通道有动作时，其余参与绑定的通道用各自的片段 1 补齐姿势。音轨只派发该片段实际存在的通道事件。每个 MOT 帧对应一个 LMT 采样间隔，短曲线保持末值。
- 同一通道按节点顺序消耗轨道。多出的尾轨只参与时长计算，不分配给其他标签。若有数据的通道缺少对应标签，或轨道少于绑定节点，整个片段留空。诊断信息包含片段号、通道号、源槽号、轨道数和节点数。缺失所需的待机片段、损坏的 MOT 数据、无法解析的曲线或所有非空片段均不兼容时，转换失败。
- 如果原始目录的所有槽都为空，只输出模型等已有资源，不生成或注册空 LMT。启用 `[combat]`、断尾或行为回调时仍要求有效片段。
- 行为脚本的 `Program.motions` 引用空槽、越界起始帧或越界续接帧时，构建失败。物种运行时自行选择的片段还需用插件回放核对。运行 `cargo test --manifest-path tools/mhfz-monster-port/Cargo.toml --lib motion::` 检查通道绑定、待机补齐和错误路径。

原始 `em143.pac` 有 38 个骨骼和 23 个有效片段。`em144.pac` 的 48 个节点分属 21 轨和 27 轨两组标签，合成 27 个有效片段。`em144` 的完整资源导出仍会在粒子库 1221 找不到子轨 30，动作目录解析可单独验证。

Vita `8100101A → 81003292 → 810031F6` 先取各轨末帧的最大值。单轨允许小数帧，导出的片段末帧必须是可表示的整数。`8100311A` 分派以下采样规则。

- `0x11` 在 `81002BDE` 先按原始整数值计算直线斜率和截距，`81007858` 再换算角度或坐标。
- `0x12/0x22` 以及模式字段为 `0x0002_0000` 的 `0x13/0x23` 使用 Hermite 插值。`810027EE`、`81002D2E` 按左键出切线和右键入切线计算。
- `81002A26` 先检查首尾键。正向播放遇到内部同刻键时，精确命中取第一个，离开该时刻从最后一个插值。保留重复键，时间倒退仍报错。

以标准画质 `emmodel` 目录为样本，303 个包中 302 个有动作，共导出 21,351 个片段。原先失败的 31 个包中，15 个有同刻键，11 个使用 `0x11` 或 `0x23`，3 个有小数末帧。`em161` 的主通道提供 45 轨，实际只绑定 37 个节点。`em171` 的 7 个目录项中，前 6 组的 600 个槽均为 `0xFFFFFFFF`，最后一组长度为零。Vita `8111B118` 对它另行操作模型矩阵。该 PAC 只导出模型资源。

离线对照时，对有曲线问题的 29 个 PAC，按通道读取原始键并调用 Vita `810031F6` 和 `8100311A`。共核对 2,396 条曲线的末帧和 17,645 个采样点。整数通道按原始单位比较，误差限为 `0.00005 + 0.000003 × |原值|`。例如 `em084` 片段 58 的轨道 1 有两个 0 帧键，原始值在第 0、0.5、1 帧依次为 `0`、`-32.40726`、`-39.62040`。

设置 `MHFZ_DAT` 可复扫动作。另设置 `MHGU_ROMFS` 可重建 36 个独立资源 ARC 并检查模型和 LMT。除上述 31 个包外，还覆盖高编号音效请求 `em085` 和[特效网格省略渲染参数](presentation.md#粒子与原生回调)的 `em104`、`em104_b`、`em112`、`em112_e`。两项检查都不验证物种行为或实机画面。

```sh
cargo test --release --manifest-path tools/mhfz-monster-port/Cargo.toml --lib all_local_motion_archives -- --ignored --nocapture
cargo test --release --manifest-path tools/mhfz-monster-port/Cargo.toml --test standalone motion_archive_regressions -- --ignored
```

霸种冥雷龙的源动画通道及特殊轨道布局见[移植调查](../../../plugins/em110-supremacy-doragyurosu/docs/research.md#动作包与转换状态)。

本体材质以 GU `weapon/w00/005.arc` 为模板。粒子转换从 `player/quest/w00.arc` 读取 PEL 记录和 EFL 布局，[粒子材质](presentation.md#粒子与原生回调)按源网格独立生成。源模型包含反源色层时还读取原版场景包 `m02d/a00.arc` 中的无光照材质模板。材质名与纹理引用在资源转换时生成，EMC 表随物种行为入口生成。绑定仅登记产物中的资源槽。攻击绑定包含生成的 HDE 行号和持续逻辑刻数。物种插件按原版动作回调决定开启的 MOT 帧和派生条件。极吼的攻击和充电回调见[插件源代码](../../../plugins/em057_11-howling-zinogre/src/combat.rs)。极吼构建入口为回调导出任务变种 `SOURCE_VARIANT` 和初始充电等级 `INITIAL_CHARGE`。
