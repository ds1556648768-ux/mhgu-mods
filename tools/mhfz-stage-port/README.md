# mhfz-stage-port

将 MHF-Z 场地包（当前支持古迹营地 `stage/st460.pac` 与主战斗区 `stage/st461.pac`）转换为独立的 MHGU 1.4 自定义地图资源包（边境移植约定 `m70`–`m89`，默认 `MapId = 70`，即 `m70`），供 [mhgu_sdk::stage](../../crates/mhgu-sdk/src/stage.rs) 运行时直接加载。

[场地转换步骤与验收](../../docs/porting/maps-and-quests.md) · [古迹的具体参数](../../plugins/frontier-maps/docs/ancient-ruins.md)

## 用法

生成包含古迹的 Forge 地图模组时，使用[边境地图打包入口](../../plugins/frontier-maps/README.md#构建与安装)。以下命令单独转换地图资源。

在仓库根目录运行，`STAGE_NATIVE_NX` 指向测试模组的 `nativeNX`。

```sh
cargo run --release --manifest-path tools/mhfz-stage-port/Cargo.toml -- \
  --dat "$MHFZ_DAT" \
  --romfs "$MHGU_ROMFS" \
  --output "$STAGE_NATIVE_NX" \
  --map-id 70
```

依次验证源格式、GU 编解码和场地转换。

```sh
cargo test --manifest-path tools/mhfz-resource/Cargo.toml
cargo test --manifest-path crates/mhgu-resource/Cargo.toml
cargo test --manifest-path tools/mhfz-stage-port/Cargo.toml
```

## 编解码入口

源格式由 [mhfz-resource](../mhfz-resource/README.md) 解析，目标格式由 [mhgu-resource](../../crates/mhgu-resource) 编码并往返核对。

| 环节 | 关键数据 |
| --- | --- |
| 场地与碰撞 | `stage::StageTableEntry`、`StagePac`、`hits::Hits`（40 字节头，每个三角面 56 字节）。`stage::read_map_txb_png` 从 `dat/map.txb` 提取小地图 |
| 场景对象 | `Entry[31]` 中的 `NsoBundle`、`NsoArchive`。检查 20 字节 `[0xff..0xf0]` 分块符号链接和类型列表。`NsoMeta` 解析 `meta.obj` 的 68 字节变换、广告牌、隐藏、样条动画、无光照、加法混合、UV 滚动与翻页标志 |
| 动画与材质 | `uv_period` 位于 +40/+42。另查 `alpha_ref`、`c1` 变换（`NsoTransformKey`）、`c2` 色彩与 `c4` 天气事件。FMOD `Material` 提供色值和贴图槽，`Attribute12` 对应切线 `tpn_vec` |
| GU 碰撞 | `SBC\xff` 版本 `2015021600`。顶层 `BVHC` QBVH、单或多对象 `grco` 网格、可开关 `group_id` 和多行 `StageAttr` |
| 区域资料 | `SIS\0` v6 记录出生、营地交互及换区门，配套 `rAreaInfo` v1.1、`rSetItemData` v1.0 和空的 `RPP\0`、`WAY\0`、`IPS\0`、`IPL\0` |
| GU 模型与贴图 | `model::static_stage_colored` 使用含顶点色的 `IANonSkinBC` 24 字节顶点。图集用 `tex::rgba8_mip_limit` 限制 mip 层数 |
| GU 材质 | `mrl::encode_stage` 写入受光 `MaterialStd`（`0x5fb0ebe4`）、无光照 `MaterialConstant`（`0x23823d1b`）及混合、深度与光栅化状态。`StageUvAnim` 写入 MRL v0x22 的 `CBMaterial`（`0x6c801214`，`target = 0x85008d01`）UV 动画 |
