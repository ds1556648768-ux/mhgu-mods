# mhfz-weapon-port

转换 Frontier 武器的动作、粒子、音频和 HUD，供 GU 1.4 风格插件打包使用。支持震动的武器各自包含 `feedback.vib`，其中的三种手柄波形按 FZ 原版的强度和持续时间生成。CLI 还支持检查 PAC、导出通用模型和动作，以及构建包含外观资源的 ARC。

```sh
cargo run --release --manifest-path tools/mhfz-weapon-port/Cargo.toml -- --help
cargo test --release --manifest-path tools/mhfz-weapon-port/Cargo.toml
```

武器资源的选择、动作编排、[自定义粒子](src/hunter_fx/weapon.rs)、音效映射和手柄震动在本工具中实现。底层格式、通用模型与动作转换、音库和[粒子编译](../mhfz-resource/README.md#粒子转换与换模验证)由 [mhfz-resource](../mhfz-resource/README.md) 提供。

[武器音效](src/sound/mod.rs)把公共库、武器类别库、模型及语音分别交给[边境音库转换器](../mhfz-resource/README.md#私有音库)。公共槽跨猎人和武器，同一武器类别共享类别槽，模型、试作和语音按猎人跨库匹配。大剑 128–130 继承 14 的完整请求参数。铳枪补充的五条模型音使用替代音库中对应请求的参数。验收时检查移入 `common.arc` 后的波形引用及[跨库释放](../../docs/reference/sound-requests.md#验证)。

武器构建使用各插件的打包脚本，输入为 Frontier 的 `dat` 目录及 GU RomFS。见[开发指引](../../docs/build.md#本地输入和构建)和[武器风格移植流程](../../docs/reference/weapon-runtime.md#动作资源与时序)。

## 主要子命令与模块

| 子命令 / 模块 | 用途 |
| --- | --- |
| `equipment` | 按源装备行号、主副手比例和资源名转换近战武器模型、材质动画与模型粒子。 |
| `weapon-model` | 从 MHA 武器包按成员名取出 PAC，将 FMOD/FSKL/贴图转为 GU 的 MOD/MRL/TEX。 |
| `magnet-spike-icon` | 从 `mhf.bin` 导出磁斩锤 64×64 武器图标 TEX。 |
| `magnet-spike-battle` | 导出磁斩锤动作/武器 ARC（内含 HTS）、音效表 `frontier_ms_sound.flse`、状态表 `magnet_spike.fmsa` 及粒子路由。 |
| `tonfa` | 导出穿龙棍动作/武器 ARC、状态表 `tonfa.ftfa`、音效与粒子路由。 |
| 极之型与通用转换（`src/hunter.rs`、`inspect`/`model`/`motion`/`package`） | 导出六种原生武器极之型的动作、音效、粒子、HUD、松散 HTS 与 `feedback.vib`，以及通用 PAC 检查与打包。 |

`weapon-model` 从 MHA 武器包按成员名取出 PAC，将 FMOD 网格、FSKL 骨骼和原贴图转换为 GU 的 MOD、MRL 和 TEX。磁斩锤打包脚本提供资源路径与材质模板。[磁斩锤构建](../../plugins/magnet-spike/README.md)

[武器粒子和刀轨](src/hunter_fx.rs)按 FMOD 的颜色来源和采样状态直接生成 GU 粒子 MRL。EFL 按[源网格的光照和染色开关](../mhfz-resource/README.md#粒子转换与换模验证)设置绘制参数，换模时各段独立取值。刀带组 4 的手轨和脚轨都使用线性过滤与重复寻址，脚轨合并接缝后保留跨整数边界的 UV。`--gu-weapon` 指向的 `w00.arc` 仍提供 PEL 记录和 EFL 布局。`--material-template` 只用于装备本体。

## 装备模型与特效

[`equipment`](src/equipment.rs)读取 `mhfdat.bin`、`extend` 下的武器与 `efeq` 模型库。每项参数是源装备行号、主手比例和可选的副手比例。省略最后一项时两手同尺度。`--bank` 使用英文字母、数字或下划线，决定资源目录和粒子命名空间后缀。

```sh
cargo run --release --manifest-path tools/mhfz-weapon-port/Cargo.toml -- \
  equipment "$MHFZ_DAT" --romfs "$MHGU_ROMFS" --bank "$BANK" -o "$OUTPUT_ARC" \
  "$ROW:$SCALE" "$SECOND_ROW:$MAIN_SCALE:$OFFHAND_SCALE"
```

目前支持边境大剑、片手剑和双剑。转换器按源模型拆分主副手，合并不同等级的绘制组，转换透明度与 UV 轨，输出每组粒子对应的选择器区间、源行、关节和条件。内容插件在清单中定义目标等级、显示状态和模板。参见[装备打包示例](../../plugins/frontier-equipment/package.py)和[武器清单](../../plugins/frontier-equipment/weapon/)。

## 各武器的转换依据

- [磁斩锤的动作、贴图和音库](../../plugins/magnet-spike/docs/implementation.md#模型音库与粒子产物)
- [穿龙棍的循环与握把](../../plugins/tonfa/docs/implementation.md#动画转换)
- [穿龙棍的格挡粒子与音库](../../plugins/tonfa/docs/implementation.md#防御和回避反馈)
- [铳枪的炮击与声音](../../plugins/gunlance-extreme/docs/implementation.md#转换产物)

## 武器的斩打权重

[动作转换器](src/hunter.rs)读取解码后 `mhfdat.bin` 中 `0x65c` 指向的武器参数表。每行 228 字节，`+2`、`+3` 是斩、打百分比。动作目录后写入 `HZ` 和这两个原始字节，文件头 `+12` 仍指向第一条 40 字节 SDT 判定。保留 `mhfsdt.bin` 行内的部位积蓄标记（`+15`）、形状（`+16`）和眩晕值（`+33`）。

| 武器 | FZ 编号 | 动作文件版本 | 基础斩 / 打 | 结算范围 |
| --- | ---: | --- | ---: | --- |
| 大剑 | 0 | FGSA 3 | 100 / 0 | 刀身与蓄力。原版状态 4 的 SDT 第 4 行跳过普通肉质计算，回放单列该行。 |
| [片手剑](../../plugins/sword-shield-extreme/docs/implementation.md#斩打判定) | 4 | FSNS 3 | 125 / 0 | 剑击和极之型真空波。盾击单独使用 0 / 100。 |
| 双剑 | 6 | FDBA 3 | 100 / 0 | 左右手各自结算，刃打加成另算。 |
| 太刀 | 7 | FLSA 3 | 100 / 0 | 刀身、瞬斩、放出波和解放追击。满练气另走攻击力修正。 |
| 铳枪 | 9 | FGLA 3 | 100 / 0 | 枪刃和点火追加近战。炮击及龙击炮沿用固定伤害。 |
| [穿龙棍](../../plugins/tonfa/docs/implementation.md#初始化与龙气) | 11 | FTFA 3 | 0 / 100 | 长棍和短棍。 |
| 斩斧 F | 12 | FSAA 5 | 100 / 0 | 斧、光剑和放出，瓶效果另算。 |
| [磁斩锤](../../plugins/magnet-spike/docs/battle.md#斩打判定) | 13 | FMSA 8 | 100 / 100 | 按动作形态保留一项，磁缚终结按起手形态选择。 |

Vita `8184722E` 把基础权重写入猎人 `+3149/+3150`。普通分支 `816FD534` 比较斩肉质乘斩权重和打肉质乘打权重，取较高项。两项无需归一化。由动作决定的例外留在武器插件，GU 原生狩技和固定伤害沿用各自的计算路径。

一起重建 SDK 和八个武器 NRO。按[解码原表](../../docs/build.md#解码原表)准备输入后运行以下命令。可省略 `--csv`。回放按事件枚举 SDT 行，大剑事件 18、19 展开各档候选行。每条普通判定使用斩 20 打 60、斩 60 打 20 两组肉质，以固定动作值和攻击力核对权重、弱点特效、伤害及部位积蓄。CSV 中的加权结果不含斩味和会心。

```sh
python3 tools/tests/verify_frontier_hitzones.py "$MHFZ_DECODED_DAT" "$MHFZ_DECODED_SDT" --csv dist/mhfz-hitzone-weights-all.csv
```
