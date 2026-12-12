# MHXR → MHGU 资源转换

基于 **knivesphere** 的爆速斧转换工具。见[许可](../../plugins/accel-axe/LICENSE)与[致谢](../../plugins/accel-axe/CREDITS.md)。正常构建从[插件入口](../../plugins/accel-axe/README.md#构建与验证)运行，工具单独调用时传入三个目录。

```sh
cargo run --release --manifest-path tools/mhxr2mhgu/Cargo.toml -- "$MHXR_DAT" "$MHGU_ROMFS" "$OUT"
```

- Android 资源根包含 `arc_cmn` 和 `arc_adrd`。工具只在临时目录展开所需的 ARCC v7，使用 FFmpeg 解码 FWSE。源表中 5 个武器音和 20 个共用音按文件名排序，开合音用同一采样的两种音高，最终音库分别为 5、21 个请求。
- 也接受已展开的 `weapon/acaxe`、`player/mot/w15`、`effect` 和 `sound`，支持原工具的 `ios_v0316` 与 `android_v0282` 贴图补充目录，以及 CAFF 音频。
- GU 1.4 RomFS 提供 `nativeNX/arc/enemy/em030_00.arc`、`em003_00.arc` 和 `nativeNX/arc/player/quest/w00.arc` 模板。
- 转换器编译时嵌入 [64×64 类型图标](icon_64x64.rgba) 和 [Plan D 双槽图集](hud_plan_d_atlas.rgba)。如需自定义 HUD，可用 `$MHXR_DAT/hud_plan_d_atlas.rgba` 覆盖内置图集。格式为 1280×1024 的无头 RGBA8，按 8 列、16 行排列 160×64 的单元。

## 输出与特效

生成 `accel_axe.arc`、`icon.tex`、`routes.bin` 和 `routes.rs`。打包器将后两份放在插件 `target/assets/`，由 Rust 编译进 NRO。更新路由后同批替换 NRO 与 ARC。游戏文件和生成资源只留本地。

[fx_gen.rs](src/fx_gen.rs) 用一张表声明逻辑名、源 EFL 和发生器遮罩。输出遵循边境武器的 `particles`、`e编号`、`m编号`、`t编号` 约定，另用 `a编号` 表示 EAN。路由记录为两个小端 u16，依次为首个选择器与数量。31 条路由引用 25 份多层 EFL。贴图、动画、材质、模型、EFL、PEL 按依赖顺序入包。亮度与月牙宽度按源资源判断，不依赖转换后的编号。环境变量 `VFX_PRESET` 可选 A、B、C，默认 A+。

成品检查见 [verify_port.py](../../plugins/accel-axe/tests/verify_port.py)。扩展素材时要同时检查材质引用、判定挂点、音库请求、私有命名空间和实际加载顺序。
