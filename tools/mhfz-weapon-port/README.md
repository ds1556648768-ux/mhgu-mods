# mhfz-weapon-port

转换 Frontier 武器的动作、粒子、音频和 HUD，供 GU 1.4 风格插件打包使用。支持震动的武器各自包含 `feedback.vib`，其中的三种手柄波形按 FZ 原版的强度和持续时间生成。CLI 还支持检查 PAC、导出通用模型和动作，以及构建包含外观资源的 ARC。

旧工具路径和依赖的替换方法见[资源转换器迁移指南](../../docs/porting/resource-migration.md)。

```sh
cargo run --release --manifest-path tools/mhfz-weapon-port/Cargo.toml -- --help
cargo test --release --manifest-path tools/mhfz-weapon-port/Cargo.toml
```

武器资源的选择、动作编排、[自定义粒子](src/hunter_fx/weapon.rs)、音效映射和手柄震动在本工具中实现。底层格式、通用模型与动作转换、音库和[粒子编译](../mhfz-resource/README.md#粒子转换与换模验证)由 [mhfz-resource](../mhfz-resource/README.md) 提供。

武器构建使用各插件的打包脚本，输入为 Frontier 的 `dat` 目录及 GU RomFS。见[开发指引](../../docs/build.md#本地输入和构建)和[武器风格移植流程](../../docs/reference/weapon-runtime.md#动作资源与时序)。

## 主要子命令与模块

| 子命令 / 模块 | 用途 |
| --- | --- |
| `weapon-model` | 从 MHA 武器包按成员名取出 PAC，将 FMOD/FSKL/贴图转为 GU 的 MOD/MRL/TEX。 |
| `magnet-spike-icon` | 从 `mhf.bin` 导出磁斩锤 64×64 武器图标 TEX。 |
| `magnet-spike-battle` | 导出磁斩锤动作/武器 ARC、HTS、音效表 `frontier_ms_sound.flse`、状态表 `magnet_spike.fmsa` 及粒子路由。 |
| `relics` | 为三条原生名剑路线生成 `relics.arc`。 |
| 通用武器转换（`src/hunter.rs` 等） | 导出各极之型武器动作、音效、粒子、HUD 与 `feedback.vib` 手柄震动波形。 |

`weapon-model` 从 MHA 武器包按成员名取出 PAC，将 FMOD 网格、FSKL 骨骼和原贴图转换为 GU 的 MOD、MRL 和 TEX。磁斩锤打包脚本提供资源路径与材质模板。[磁斩锤构建](../../plugins/magnet-spike/README.md)

[武器粒子和刀轨](src/hunter_fx.rs)按 FMOD 的颜色来源和采样状态直接生成 GU 粒子 MRL。EFL 按[源网格的光照和染色开关](../mhfz-resource/README.md#粒子转换与换模验证)设置绘制参数，换模时各段独立取值。刀带组 4 的手轨和脚轨都使用线性过滤与重复寻址，脚轨合并接缝后保留跨整数边界的 UV。`--gu-weapon` 指向的 `w00.arc` 仍提供 PEL 记录和 EFL 布局。`--material-template` 只用于装备本体。

## 各武器的转换依据

- [磁斩锤的动作、贴图和音库](../../plugins/magnet-spike/docs/implementation.md#模型音库与粒子产物)
- [穿龙棍的循环与握把](../../plugins/tonfa/docs/implementation.md#动画转换)
- [穿龙棍的格挡粒子与音库](../../plugins/tonfa/docs/implementation.md#防御和回避反馈)
- [铳枪的炮击与声音](../../plugins/gunlance-extreme/docs/implementation.md#转换产物)

## 名剑与烤肉斩锤

[边境装备打包脚本](../../plugins/frontier-equipment/package.py)调用 `relics` 生成 16 个主副手模型。转换器从本地 `extend/` 下的 `wf000.abn`、`wh000.abn`、`wi500.abn`、`wk000.abn` 提取部件。双剑和片手剑按骨架根节点拆分主副手，沿用原始 UV。

```sh
cargo run --release --manifest-path tools/mhfz-weapon-port/Cargo.toml -- relics "$MHFZ_DAT" --material-template "$MHGU_ROMFS/nativeNX/arc/enemy/em030_00.arc" -o target/relics.arc
```

[磁斩锤打包脚本](../../plugins/magnet-spike/package.py)调用 `magnet-spike-battle`，将 `wk000.abn` 的 `wk476.bin` 写入 `magnet_spike.arc`，保留 11 个骨骼节点。若客户端替换了该成员，磁斩锤打包脚本和该子命令均支持 `--wk476 "$WK476_BIN"` 指定原始文件。输入为 41,202 字节，CRC32 为 `5c6574db`。模型输入与生成资源只保留在本地。

## 批量武器外观

磁斩锤的 `magnet-spike-battle` 在传入 `--material-template` 时写入原版外观。再传入 `--designs DIR` 会导入目录中的 `M05.glb`、`M06.glb`、`M10.glb`，生成共用 w13w 骨架的三套外观。导入器针对这三份刚性绑定模型，使用 wk407 的绑定姿态。M10 的横向跨度保持不变，厚度方向离中轴超过 8 的部分缩至原来 65%，按逆转置变换法线。预览器的金属度和自发光效果不保证在 GU 中还原。

[打包脚本](../../plugins/magnet-spike/package.py)默认在临时目录执行以下两步，传入 `--designs DIR` 时直接读取该目录的三份 GLB。单独检查模型时，在仓库根目录运行下列命令。需要 Node.js 20+，无需安装 npm 依赖。

```sh
cargo run --release --manifest-path tools/mhfz-weapon-port/Cargo.toml -- magnet-spike-inputs "$MHFZ_DAT" -o target/magnet-designs
node plugins/magnet-spike/designs/generate.cjs target/magnet-designs
```

程序化建模和原作部件组合共用 wk407 的绑定姿态。M05 为狱狼龙双翼造型，M06 组合 wk407 与 wk405 的翼部，M10 使用 wk391 的拳面。转换器从客户端 `extend/wk000.abn` 和 `extend/wi500.abn` 读取模型和贴图。中间 JSON 和 RGBA 仅用于本地构建。

咒具【缚杀】（10059）使用单独设计的双根模型。打包脚本默认读取 `plugins/tonfa/models/wh989.bin`。直接运行转换器的 `tonfa` 子命令时，传入 `--wh989 plugins/tonfa/models/wh989.bin` 可替代默认的 `$MHFZ_DAT/weapon/wh989.bin`。已验证的输入为 32,972 字节，SHA-256 为 `59987ada5b4d6a78d8202b1b306f33ab26a59f91bbcdb67a8715adac4f3d1dbb`。

```sh
python3 plugins/tonfa/package.py "$MHFZ_DAT" "$MHGU_ROMFS" --wh989 plugins/tonfa/models/wh989.bin
python3 plugins/tonfa/tests/verify_port.py
```

打包后核对 `wh989` 和 `wh989_off` 各 466 个顶点、各自的材质和共用贴图。清单可分别引用不同来源的主手和 `_off` 副手。另一个模型 wi989 中没有纹理绑定的灰色小面使用纯色材质。

穿龙棍转换器从 wi500.abn 的 wi737.bin 同时生成迅龙与白疾风两套双手资源。白疾风使用独立路径 wi737_sw，在生成各级贴图前调整冷色区域，沿用原骨架、网格和透明度。


## 路线配色与双手导出

按 package.rs 的 variants 为同一边境来源生成独立材质、贴图和模型路径。穿龙棍同时导出主副手，wk007_claw 沿用 wk007 的双面设置，wi989_pale 保留 wi989 无纹理小面的处理。尾晶蝎棍从 wh500.abn 的 wh669.bin 提取。核对时以两个插件的 equipment.json 为准。

磁斩锤的迅龙和白疾风使用 wk419.bin（炼华之斩锤）的网格，分别生成 wk419_night 和 wk419_wind。保留原版 wk419 供赤甲兽使用。单件 `weapon-model` 和整包 `magnet-spike-battle` 共用同一份原模清单，均保留这些磁斩锤的贴图 V 坐标。
