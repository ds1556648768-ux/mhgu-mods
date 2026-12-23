# mhxr-resource

探险的 Android 归档读取与资源转换库，基于 **knivesphere** 的实现，见[许可](../../plugins/accel-axe/LICENSE)与[致谢](../../plugins/accel-axe/CREDITS.md)。[武器转换器](../mhxr-weapon-port/README.md)负责选择爆速斧的资源、处理部件骨骼、适配动作与生成 HUD。

旧工具路径和依赖的替换方法见[资源转换器迁移指南](../../docs/porting/resource-migration.md)。

| 模块 | 职责 |
| --- | --- |
| [arcc](src/arcc.rs) | 读取 ARCC v7 目录，按调用方提供的类型和路径筛选成员，校验输出路径与解压长度 |
| [mod_v5](src/mod_v5.rs) | 读取 MOD v5 骨架、原始材质名和独立网格，支持 24 和 28 字节蒙皮顶点 |
| [mrl](src/mrl.rs) | 按材质名 CRC 解析 MRL v0x32，读取 `tAlbedoMap` 的一基贴图槽、采样、面剔除、透明度和自发光，处理可选的 `bEmissionEnable` |
| [lmt](src/lmt.rs) | 解码 LMT v67 的 64 位偏移、旋转轨和位移轨 |
| [tex_v9](src/tex_v9.rs) | 将 TEX v9 纹理解码为 RGBA |
| [sound](src/sound.rs) | 解码 FWSE 和 CAFF 音频，生成 GU 音库与 DSP ADPCM 波形 |

变调在编码前完成。[GU 私有音库写入器](../../crates/mhgu-resource/src/sound.rs)按输出波形生成播放组，保留原请求号和音库号。爆速斧的开合音使用同一录音的两种音高，输出为独立波形，连续触发时各自播放。参见[音频验收](../../plugins/accel-axe/docs/implementation.md#音频)。

```sh
cargo test --release --manifest-path tools/mhxr-resource/Cargo.toml
```
