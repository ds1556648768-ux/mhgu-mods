# `mh4u-resource`

MH4U（3DS MT Framework Mobile）资源解析与 MHGU Switch 转换基础库，供 `mh4u-stage-port` 与 `mh4u-monster-port` 共用。

## 已实现格式

[ARM ELF](src/arm.rs) 按 ELF32 的 `PT_LOAD` 将虚拟地址映射到文件，提供 ARM 分支、立即数、字面量和有界跳转表读取。[怪物转换器](../mh4u-monster-port/README.md#选招与动作派生)负责解释 4U 的物种工厂和动作函数。

[敌人参数](src/etd.rs)的 `EmdFile::encode_gu_dtb(shiny_count)` 接收与 PSB 配套的地面掉落次数。传 0 时省去次数行，非零时 GU `538BC` 在墙体球之前读取一个字节。

- `arc`：MH4U ARC v19 读取与按路径/类型查找
- `tex`：3DS PICA200 8×8 分块 RGB888（`0x11`）、ETC1（`0x0B`）与 ETC1A4（`0x0C`）解码（含 6 面立方体贴图 `TEX 0xA5`）
- [model](src/model.rs) 解析 MOD `0xE6` 静态地形（`82917009` / `59DC400B` / `3F78800C`）、静态切线（`6180300A`）与二至四权重蒙皮（`D6784014`、`01B36016`、`F606F017`、`866B6018`、`CE5A801C`），保留稀疏绘制组号、骨骼重映射表及顶点 RGBA。`6180300A` 和 `F606F017` 从顶点 `+28` 读取有符号切线及副切线方向。`F606F017` 还从 `+15` 提取顶点透明度。`866B6018` 从 `+36` 读取第二组 UV，两套模型 UV 统一转为 GU 的 `(U, 1 − V)`，贴图解码和 UI 图集不翻转。
- [mrl](src/mrl.rs) 读取 MRL `0x20` 的贴图绑定、采样、混合、深度、剔除和 UV 滚动。[场景材质转换](src/mrl/stage.rs)按 `CBMaterialStd`、`CBMaterialConstant`、法线绑定和绘制状态选择 GU 材质。混合、深度写入、背面剔除、深度偏移和透明测试阈值分别转换。
- `MrlMaterial::stage_surface` 接收引用该材质的 MOD 绘制组。`LtShaderPackage.lfx` 的 `CBMaterialStd +0x94` 是 `iMaterialStdSpecularMaskExType`，值 5、6、7 分别取顶点 RGB 通道。GU 场景材质用高光常量和 UV 贴图，平铺的同一 UV 可能对应不同顶点遮罩。转换时以三角形面积加权，将归一化通道均值乘入高光色，近似保留整体强度。跳过重启索引和零面积面片，无顶点遮罩的材质保留原高光色。
- `sbc`：MH4U `SBC v2010091000` → MHGU `SBC v2015021600` 无损分组重建
- [镜头](src/camera.rs)转换 LCM 4 到 5。[场景](src/scene.rs)负责静态地形和演出模型的共同写出。`sdl::decode` 可在写入前重排演员与依赖，资源轨道的零偏移保留为空引用。跨地图检查逐键比较空引用、类型哈希和改写后的路径。
- [MRL 动画](src/mrl/animation.rs)读出材质分组、名称、常量、透明度、UV、高光和贴图切换轨道，配合 [GU 编码器](../../crates/mhgu-resource/src/mrl/animation.rs)写出。保留超出播放时长的插值键和空的具名片段，检查时间顺序、轨道类型与纹理索引。`EmdFile::tracking` 从 EMD `+0x8C` 读取类型 1 追踪骨，校验数量和终止符。4U `0x9342B8` 和 GU `0xA7BAC` 的模式 3 都能逐槽覆盖权重。缺表返回空列表，零权重的骨骼仍占原槽位。
- [sdl](src/sdl.rs) 的 `convert_v21_to_v22` 将静态属性和多关键帧轨道统一转为 [GU SDL v22](../../crates/mhgu-resource/src/sdl.rs)，保留插值位、数组索引、资源路径的 4 字节类型哈希与 16 字节值对齐。[光照转换](src/sdl/lighting.rs)按对象类、光源组和 `StageDataSet` 识别场景主光，重建玩家、怪物和阴影绑定，并重排对象引用。辅助场景可以独立控制动态光。
- 对照 4U 与 GU 的 `m03a08 → m13a08`、`m04a04 → m14a04`、`m10a01 → m25a01`，仅将 `BloomFilter.mThrethold` 在第 0 帧的单键默认值 `0.5` 转为 `0.9`。其他阈值和动画曲线保留源值。
- `effect` 解析 MEF v9 与 LMT 动作事件，转换 EFL 与 EAN，重写粒子模型、纹理及动画路径，将生成器层和地表遮罩分别写入 GU PEL v15 的 `+72` 和 `+76`。`surface_mask` 处理 MEF 地表覆盖及通用位。`encode_actor_pel` 给 GU 演出猎人写入第 2 组，保留效果编号和关节号。`lmt_clip_end` 读取 LMT v67 指定片段头 `+8` 的末帧，用于核对提前收招的采样帧。槽号越界、空槽、与目录重叠或片段头不完整时返回错误。
- [emc](src/emc.rs) 将 4U 23 表脚本转为 GU 21 表。4U `FFE9F4` 与 GU `1732C8C` 的前 `0x92` 项长度描述一致。`instructions` 按原生指令长度检查分支、循环和结束标记。`fold_species_checks` 按物种折叠 `0x46`，保留嵌套跳出。
- 读取脚本、移动额外事件前和写出 GU 表时都检查引用。`0x14` 调用宏，只有主表内的 `0x20` 引用状态。零长度槽不可调用，只有 `FF` 的脚本可直接返回。额外事件在宏表末尾分配，容量不足时保留原表并报错。单区场地、固定派生和条件派生见[怪物转换器](../mh4u-monster-port/README.md#选招与动作派生)。
- `etd` 按 EMD `+0x0C`、`+0x10`、`+0x11` 读取缩放、互推和区域优先级。`+0x50` 与 `+0x54` 分别指向 52 字节墙体与互推球，`+0x58` 指向识别时间。GU `538BC` 读取两条墙体记录、互推球和时间行。特殊优先级 9 转为 11。缺失或无效球体中止转换。
- `EmdFile::breaks` 从 EMD `+0x80` 读取 32 字节的部位破坏行，保留部位、次数和 4U 条件编号。部位 `0xff` 终止，读取范围止于 `+0x84` 或 `+0x88` 指向的下一张表。
- ETD 提供部位、切断阈值、肉质、HDE、HTS，以及 `+0x24` 感知、`+0x28` 距离和 `+0x44..0x64` 异常参数。GU `57740` 的 32 字节感知行在源行前四字节后插入一个零字。`BADAC` 初始索敌使用第一组源距离。攻击行第 18 字节的 4U 专用标志未映射。插件补充的攻击不写入解析库。
- [sound](src/sound.rs) 解析 STRQ v34 战斗曲目和波形引用，转换 SNDB、SREQ 与动作音效 MSS。`event_mss` 保留演出角色的 `0x68 / 0x83` 指令，区分猎人声库与改号后的场景怪物请求。普通演出模型不能使用实战大型怪物的 MSS 类型。
- `audio`：单声道 `MADP v5` 无损重打包为 Switch `0x79C47B59` DSP ADPCM，及立体声 `.mca` DSP ADPCM 解码
- `lmd`：MH4U UTF-16LE `lmd\0` 本地化文本表解析

## 测试

有本地 MH4U 数据时，[跨地图检查](tests/verify_mh4u_assets.rs)遍历 `loc/data/m??a??.arc` 中的 SDL 和 MRL，检查轨道布局、资源引用和材质绘制状态，并用其他地图的模型验证顶点高光遮罩和透明法线材质。

```sh
cargo test --release --manifest-path tools/mh4u-resource/Cargo.toml
python3 tools/tests/verify_mh4u_ports.py --all
```
