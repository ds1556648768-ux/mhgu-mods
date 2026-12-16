# `mh4u-stage-port`

将 MH4U 千剑山（`m08`：营地 `m08a00`、主战场 `m08a01`、天空与风暴云层、3 处可破坏地貌 `k00`–`k02`、全部碰撞 SBC、小地图图集和双区环境音流）转换为 MHGU 1.4 独立自定义地图（默认 `m60`）。

地形与场景模型分别导出。营地附属物和战斗区的天空、云层、闪电由区域 `-a00..-a04` 槽中的 SDL 控制。两区都从 4U 的 `-f` 表读取光源、雾、天空渐变、泛光与色彩校正，从空表生成 GU 光照节点和阴影绑定。按每个材质的 `CBMaterialStd` 生成 GU 着色器命令和常量。光照及场景材质无需 GU 地图模板，音频、公共物件和小地图界面仍需 GU RomFS。模型保留 UV 平铺，材质按原始混合状态和透明测试标志转换。带法线贴图的岩壁、可破坏地貌和风暴云使用 GU 的双 UV 顶点格式和法线采样器，保留 4U 原图分辨率。详见[千剑山场景](../../plugins/mh4u-maps/docs/speartip-crag.md)。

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
cargo test --release --manifest-path tools/mh4u-stage-port/Cargo.toml
```
