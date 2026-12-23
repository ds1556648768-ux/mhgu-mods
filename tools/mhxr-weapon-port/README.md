# mhxr-weapon-port

基于 **knivesphere** 的探险武器转换库。归档、模型、材质、动作轨道、贴图和声音由 [mhxr-resource](../mhxr-resource/README.md) 解析，本库负责骨骼适配、特效格式转换和成品组装。见[许可](../../plugins/accel-axe/LICENSE)与[致谢](../../plugins/accel-axe/CREDITS.md)。正常构建从[插件入口](../../plugins/accel-axe/README.md#构建与验证)运行，单独构建资源时向[爆速斧资源入口](../../plugins/accel-axe/assets/src/main.rs)传入三个目录。

旧工具路径和依赖的替换方法见[资源转换器迁移指南](../../docs/porting/resource-migration.md)。

```sh
cargo run --release --manifest-path plugins/accel-axe/assets/Cargo.toml -- "$MHXR_DAT" "$MHGU_ROMFS" "$OUT"
```

- Android 资源根包含 `arc_cmn` 和 `arc_adrd`。工具在临时目录展开所需的 ARCC v7，读取武器 001 和公共库的 SRQR、SBKR、FWSE 以及 `pl_wp15.mss`。沿用 001 的 5 份录音和公共库的 20 份录音。两库保留原来的 7、31 条请求。
- 也接受已展开的 `weapon/acaxe`、`player/mot/w15`、`effect` 和 `sound`，支持原工具的 `ios_v0316` 与 `android_v0282` 贴图补充目录，以及 CAFF 音频。展开目录须含 `sound/se/pl/wp/acaxe/001/snd_wp_acaxe001` 与 `sound/se/pl/wp/acaxe/com/snd_wp_acaxe_com` 各自的 `.srqr`、`.sbkr`，对应采样和 `sound/call/pl/pl_wp15.mss`。仅有采样文件时无法恢复请求表。
- GU 1.4 RomFS 的 `nativeNX/arc/enemy/em030_00.arc` 提供装备材质，`nativeNX/arc/player/quest/w00.arc` 提供 PEL 记录。
- 转换器编译时嵌入 [64×64 类型图标](icon_64x64.rgba) 和 [Plan D 双槽图集](hud_plan_d_atlas.rgba)。如需自定义 HUD，可用 `$MHXR_DAT/hud_plan_d_atlas.rgba` 覆盖内置图集。格式为 1280×1024 的无头 RGBA8，按 8 列、16 行排列 160×64 的单元。

## 收招回正

[回正处理](src/lmt64_to_32/recovery.rs) 供移植动作和合成的地面冲刺斩共用。先在 XR 骨架中调整躯干和骨盆倾角，再根据脚踝目标反解双腿，最后转换到 GU 骨架。只处理会回到持刀待机的指定片段。各招式的收招时段和验收见[收招回正](../../plugins/accel-axe/docs/implementation.md#收招回正)。

横扫 1402 与地面冲刺斩共用球面三次插值。横扫收招时先对齐左右手握斧方向，运行时按身体骨架校准握点。更改第 98 帧附近的动作需同时核对[换手轨迹](../../plugins/accel-axe/docs/implementation.md#横扫收招换手)。

## 喷射冲刺步态

[步态转换](src/lmt64_to_32/gait.rs) 从 XR 1026 的 23 帧步态生成一段连续减速动作，末段从第 115 帧循环到第 138 帧。转换器按步幅累计根位移，调整脚踝轨迹、骨盆高度、上身前倾和摆臂，反解腿部关节。第 70～108 帧继续缩短脚步的前后距离，保持抬脚高度。插件按当前动画帧补偿步频，修改时需同步更新 NRO 和 ARC。

## 冲刺斩动作

[握斧换手](src/lmt64_to_32/recovery.rs) 同时处理横扫收招和第三刀重斩。动作库 4 的槽 55 生成晚接重斩 1455，从横扫第 80 帧的上身姿势衔接原重斩，和 1403 都在第 17 帧换手。修改腕部轨道后需用成品复核挂点偏移，并同时更新 NRO 与 ARC。

[转身横扫](src/lmt64_to_32/burst_sweep.rs) 在动作库 4 的槽 54 生成 1454。以 1104 第 80 帧和 1102 第 24 帧为端点，用两次换步衔接爆破连斩与横扫。第 16 帧换支撑脚，逐帧解算膝踝，握斧手随躯干抬起再压回横扫起手。需同时更新 NRO 与 ARC。

[动作转换](src/lmt64_to_32.rs) 在动作库 4 的槽 53 生成地面冲刺斩 1453，保留空中动作 1451。[地面冲刺斩](src/lmt64_to_32/ground_dash.rs) 将 1301 的回旋、1106 的起步与落地、原地 A（1104）的收斧衔接起来。转换器按冲刺斩的站距缩放骨盆位移，按支撑脚位置反解腿部姿势，在角色坐标系中衔接握斧方向。后脚承重后，躯干和骨盆在前脚落稳前逐渐对齐持刀待机 1001 的倾角，保留水平转身。末帧对齐全身姿势。转换时检查原始帧数和目标槽占用，升级时同时替换 NRO 与 ARC。收脚时机和验证方法见[冲刺斩收招](../../plugins/accel-axe/docs/implementation.md#rx-与冲刺斩收招)。

## 攻击判定

[判定转换](src/hts_gen.rs) 输出 16 份 HTS。标准斩击按换手前后分组。Android 归档含 `arc_cmn/shell/shell.arc` 时，从 `shell/118` 与 `shell/008` 的 `shl_hitdata.htd` 读取形状组，再从 `shl_hitsize.hts` 取半径。缺少整个表对的旧版展开目录沿用已核对的原作半径。模型关节 4、5 保留爆破挂点，伸缩杆动画与顶点权重共用独立关节 7。各招对应表见[爆速斧判定](../../plugins/accel-axe/docs/implementation.md#攻击判定)。

## 输出与特效

生成 `accel_axe.arc`、`icon.tex`、`routes.bin`、`routes.rs` 和 `sounds.rs`。打包器将后三份放在插件 `target/assets/`，由 Rust 编译进 NRO。更新声音、路由或判定后同批替换 NRO 与 ARC。游戏文件和生成资源只留本地。

[音效入口](src/sound.rs)将 MSS 的原武器调用映射到移植片段，按帧合入状态函数触发的请求。音区、命令和并发规则见[原生请求](../../docs/reference/sound-requests.md#探险)。`python3 plugins/accel-axe/tests/verify_port.py --sound-only` 检查两张成品请求表、25 份 ADPCM 和本地及远端的实际入队顺序。

[爆速斧插件](../../plugins/accel-axe/assets/src/main.rs)声明路由、选择器、发生器遮罩、接入帧和局部调整。[转换器](src/fx_gen.rs)按路径和变体分别收集依赖，按贴图、动画、材质、模型、EFL、PEL 的顺序入包。输出使用 `particles`、`e编号`、`m编号`、`t编号` 和 `a编号`。每条路由写入两个小端 u16，分别为首个选择器与数量。选择器 31–35 按动作接入帧缩短四份 EFL 的关节等待，拔刀爆破的两种遮罩共用同一份。

模型粒子按 MOD 材质名查找 [XR MRL](../mhxr-resource/src/mrl.rs)，由 [GU 粒子材质写入器](../../crates/mhgu-resource/src/mrl/particle.rs)直接生成贴图绑定、采样、剔除、透明度和自发光。XR `0x26C5EB0` 在提交时用粒子颜色写入漫反射，转换后保留 EFL 的动态颜色，光照、混合和深度由 GU 的模型粒子绘制处理。转换器不再对贴图、发生器或顶点施加全局亮度和透明度预设。

MOD v5 的顶点地址为缓冲起点加流的字节偏移，再加流内首顶点序号乘步长。`particle_rgba` 将线性颜色编码为 GU 顶点色，`particle_parts` 保留各组及材质索引。冲刺气流、喷口和月牙的调整及对应回放见[爆速斧粒子时序与模型](../../plugins/accel-axe/docs/implementation.md#粒子时序与模型)。

使用 Android 09.03.06 数据设置 `MHXR_DAT` 后，可用以下命令逐库核对 25 个型号和公共库。检查 206 条原请求的命令、分组、优先级、并发上限、音区选择字段和变调值。测试在临时目录转换，插件选库保持不变。

```sh
cargo test --release --manifest-path tools/mhxr-weapon-port/Cargo.toml all_local_w15_sound_banks -- --ignored
```

运行 `cargo test --manifest-path tools/mhxr-resource/Cargo.toml` 检查 MRL 材质绑定、FWSE 采样数、预测值、截断输入和 DSP 编码。成品检查见 [verify_port.py](../../plugins/accel-axe/tests/verify_port.py)。扩展素材时要同时检查材质引用、判定挂点、音库请求、私有命名空间和实际加载顺序。
