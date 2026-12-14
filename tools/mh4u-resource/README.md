# `mh4u-resource`

MH4U（3DS MT Framework Mobile）资源解析与 MHGU Switch 转换基础库，供 `mh4u-stage-port` 与 `mh4u-monster-port` 共用。

## 已实现格式

- `arc`：MH4U ARC v19 读取与按路径/类型查找
- `tex`：3DS PICA200 8×8 分块 ETC1（`0x0B`）与 ETC1A4（`0x0C`）解码（含 6 面立方体贴图 `TEX 0xA5`）
- `model`：MOD `0xE6` 静态地形（`82917009` / `59DC400B` / `3F78800C`）与骨骼蒙皮（`01B36016`）解析，保留稀疏绘制组号、骨骼重映射表及顶点 RGBA。模型 UV 在解析时统一转为 GU 的 `(U, 1 − V)`，贴图解码和 UI 图集不翻转
- `mrl`：MRL `0x20` 材质、贴图绑定、混合/深度状态与 UV 滚动动画解析
- `sbc`：MH4U `SBC v2010091000` → MHGU `SBC v2015021600` 无损分组重建
- `sdl`：MH4U `SDL v21` → MHGU `SDL v22` 转换（节点行扩充、类型重映射、保留资源路径 4 字节类型哈希前缀与 16 字节对齐）
- `effect` 解析 MEF v9 与 LMT 动作事件，转换 EFL 与 EAN，重写粒子模型、纹理及动画路径，并按生成器遮罩写入 GU PEL v15。
- `emc`：MH4U 23 表 `EMC` → MHGU 21 表 `EMC` 转换与指令校验
- `audio`：单声道 `MADP v5` 无损重打包为 Switch `0x79C47B59` DSP ADPCM，及立体声 `.mca` DSP ADPCM 解码
- `lmd`：MH4U UTF-16LE `lmd\0` 本地化文本表解析

## 测试

```sh
cargo test --release --manifest-path tools/mh4u-resource/Cargo.toml
```
