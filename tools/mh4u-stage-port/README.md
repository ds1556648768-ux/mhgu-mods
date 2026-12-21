# `mh4u-stage-port`

将 MH4U 千剑山（`m08`：营地 `m08a00`、主战场 `m08a01`、天空与风暴云层、3 处可破坏地貌 `k00`–`k02`、全部碰撞 SBC、小地图图集和双区环境音流）转换为 MHGU 1.4 独立自定义地图（默认 `m60`）。

地形与场景模型分别导出。营地附属物和战斗区的天空、云层、闪电由区域 `-a00..-a04` 槽中的 SDL 控制。光照表、附属场景和可破坏地貌都走 [SDL 转换器](../mh4u-resource/src/sdl.rs)，地图工具负责分配槽位和改写资源路径。

[场景材质转换器](../mh4u-resource/src/mrl/stage.rs)从 MRL 绘制状态、材质常量和关联的 MOD 顶点生成 GU 材质，按源字段处理高光遮罩、混合、深度测试与写入、剔除和透明测试。模型保留 UV 平铺，带法线贴图的岩壁、可破坏地貌和风暴云使用 GU 的双 UV 顶点格式和法线采样器。光照及场景材质无需 GU 地图模板，音频、公共物件和小地图界面仍需 GU RomFS。详见[千剑山场景](../../plugins/mh4u-maps/docs/speartip-crag.md)。

[区域音效转换](src/area_sound.rs)直接读取原版区域 ARC 的 SNDB、SREQ、MADP 和 SES，按 GU 的区域路径和音源布局写入。静态场景模型与演出模型共用[场景转换](../mh4u-resource/src/scene.rs)。

## 用法

```sh
cargo run --release --manifest-path tools/mh4u-stage-port/Cargo.toml -- \
  --dat "$MH4U_DAT" \
  --romfs "$MHGU_ROMFS" \
  --output /path/to/nativeNX \
  --map-id 60
```

通常通过 [mh4u-maps](../../plugins/mh4u-maps/package.py) 自动调用并生成完整 Forge 模组目录。

## 测试

```sh
cargo test --release --manifest-path tools/mh4u-resource/Cargo.toml
cargo test --release --manifest-path tools/mh4u-stage-port/Cargo.toml
```
