# eldenring-motion-port

将 Elden Ring 人形 HKX 动作重定向到 MHGU 猎人骨架，生成 Switch LMT v67。每次转换指定一套源骨架、一份猎人身体 MOD 和一张动作槽表。男、女猎人分别用对应身体转换。

## 生成 LMT

从仓库根目录运行。先查源骨名、动画 ITEM、绑定的骨架名、源帧数和时长，再按 [example.toml](example.toml) 填写需要的动作。主包已包含动作时省略分包参数。

```sh
cargo build --release --locked --manifest-path tools/eldenring-motion-port/Cargo.toml
port=tools/eldenring-motion-port/target/release/eldenring-motion-port
"$port" list --bones "$ANIBND" "$MOTION_ANIBND"
"$port" bake "$ANIBND" "$MOTION_ANIBND" \
  --body "$MHGU_ROMFS/nativeNX/arc/player/com/m/001/body.arc" \
  --config tools/eldenring-motion-port/example.toml \
  --output dist/eldenring/hunter_m.lmt
```

- 支持 ANIBND、ANIBND.DCX 和单独的 HKX、compendium 文件。输入拆分包时同时提供含 `skeleton.hkx` 的主包。类型表按 TCID 选择，动画和绑定按同一 HKX 的 ITEM 关联，骨架名以绑定为准。
- 已知明文 DCX 的十进制偏移时，可以用 `--bdt "$BDT" --offset "$MAIN_OFFSET" --offset "$MOTION_OFFSET"` 代替包路径。单个输入、单次解压、选中的 HKX 与类型表合计、每个动作库暂存的姿势各限 512 MiB。
- `--body` 接受 MOD 0xd4 或只有一份 MOD 的 ARC。女猎人可用 `nativeNX/arc/player/com/f/001/body.arc`。转换器核对 MOD 的逻辑骨号、物理父骨索引和重映射表，从局部矩阵取得骨长与参考旋转。
- `--output` 写入新动作库，拒绝覆盖输入文件。通过回读并写完临时文件后替换目标。槽数为最大槽号加一，未指定的槽偏移为零。四组事件为空。TAE 事件、武器挂点、碰撞、动作派生和运行时注册另行处理。

## 骨骼映射

默认按下表匹配，忽略 ASCII 大小写。GU 逻辑骨号跳过 13。源骨架允许在已映射的关节间插入辅助骨，也允许 `Pelvis` 和 `Spine` 共同挂在 `Root` 下。

| GU 骨号 | 配置键 | 默认 HKX 骨名 |
| --- | --- | --- |
| 0、1、2 | `pelvis`、`waist`、`chest` | `Pelvis`、`Spine`、`Spine2` |
| 3、4 | `neck`、`head` | `Neck`、`Head` |
| 5～8 | `left_clavicle`、`left_upper_arm`、`left_forearm`、`left_hand` | `L_Clavicle`、`L_UpperArm`、`L_Forearm`、`L_Hand` |
| 9～12 | `right_clavicle`、`right_upper_arm`、`right_forearm`、`right_hand` | `R_Clavicle`、`R_UpperArm`、`R_Forearm`、`R_Hand` |
| 14～16 | `left_thigh`、`left_calf`、`left_foot` | `L_Thigh`、`L_Calf`、`L_Foot` |
| 17～19 | `right_thigh`、`right_calf`、`right_foot` | `R_Thigh`、`R_Calf`、`R_Foot` |

骨名不同时，在第一项 `[[clips]]` 前加覆盖项。下面的例子适用于胸骨为 `Spine1`、双锁骨挂在该骨下、颈链从 `Neck01` 开始的骨架。先核对层级。缺骨、重名、重复使用同一源骨、错误祖先和循环引用会报错。

```toml
[profile.bones]
chest = "Spine1"
neck = "Neck01"

[profile.rotation_degrees]
right_hand = [0, 15, 0]
```

[重定向](src/retarget.rs)先沿完整源层级累积平移、旋转和缩放。人形坐标以 Y 向上、+X 为左，将源前进方向 −Z 转到 GU 的 +Z，旋转同步转换手性。用两套参考姿势校准骨轴和扭转，再用逐帧关节连线校正肢体指向。最后按 GU 层级求局部旋转，可在对应骨骼的局部空间后乘 XYZ 欧拉角校正。手部参考方向随前臂校准。

用双腿大腿和小腿总长之比换算单位。双髋中心定位骨盆，保留 GU 的肩宽和肢体长度。骨号 255 的用途 4 保存相对首帧的角色位移，骨号 0 的用途 1 保存骨盆位置，其余 19 条用途 0 轨道保存各骨局部旋转。

## 动作参数

每个 `[[clips]]` 对应一个槽。按秒采样，以 60 Hz 时钟取最接近的整段帧间隔数，包含首尾两帧。正时长至少一个间隔，零时长输出一帧。循环点和锁脚区间均使用从零开始的 GU 帧号。

| 字段 | 默认值 | 含义 |
| --- | --- | --- |
| `hkx`、`slot` | 必填 | 带扩展名的文件名与 0～255 的 GU 槽号。重复槽和歧义输入会报错 |
| `item` | 自动 | 同一 HKX 有多个动画时指定动画 ITEM |
| `loop_frame` | 不循环 | 重启帧须早于末帧。保留原始末帧，检查循环接缝 |
| `root_scale` | `1.0` | 在腿长比例上再乘非负倍率。设为零可去掉提取的位移 |
| `yaw` | `true` | 将提取的相对转向烘焙到姿势中。关闭后只保留骨骼自身转动 |
| `ground` | `true` | 将整段姿势的最低脚踝移到 `profile.ankle_height`，默认 10.3 个 GU 单位。全程离地的片段可关闭 |
| `height_offset` | `0.0` | 校准后额外施加的骨盆高度偏移，单位为 GU 模型单位 |
| `plants` | 空 | 可选的双脚支撑区间 |

按动作实际触地时段在对应的 `[[clips]]` 中增加以下设置。示例帧号只演示参数用法。

```toml
plants = [
  { foot = "left", start = 8, end = 32, blend = 5 },
  { foot = "right", start = 64, end = 88, blend = 5 },
]
```

[锁脚](src/foot.rs)取包含首尾帧的支撑区间内脚踝世界位置均值作为固定点。区间两端各用 `blend` 个额外采样渐入和渐出。同一只脚的区间连同过渡不能重叠。双段反解保持骨长、脚部朝向和根位移。超出腿长时取可达点，检查剩余偏差后调整时段或位移倍率。

## 验证

```sh
cargo test --release --locked --manifest-path tools/eldenring-motion-port/Cargo.toml
cargo clippy --locked --manifest-path tools/eldenring-motion-port/Cargo.toml --all-targets -- -D warnings
cargo test --locked --manifest-path crates/mhgu-resource/Cargo.toml --features motion-read --test motion_read
```

`bake` 在写盘前[回读](src/bank/verify.rs)成品。检查槽表、帧数、循环点、四组空事件、根位移终点、轨道类型、时间增量、四元数符号连续性和量化误差。常量类型为 1、2，逐帧类型为 4、6。[GU 读取模块](../../crates/mhgu-resource/src/lmt/baked.rs)通过 `motion-read` 启用，只支持上述稠密编码与常量。

- `max_error` 对比重定向完成的姿势和回读结果。报告根位移、骨盆、局部旋转角度、双腕和双踝的最大编码误差。腕踝通过正向运动学重建，单位为 GU 模型单位。
- `loop_gap` 为重启帧到末帧的最大关节位置差，扣除角色累计位移。`loop_degrees` 为对应的最大局部旋转角差。
- `ankle_y` 为角色空间最低脚踝高度。锁脚的 `before` 和 `decoded` 分别是修正前和成品回读后到固定点的最大距离，包含角色位移。
- 先用待机、前进、转身、翻转和攻击检查左右、朝向、循环和落地。动作表现、实际装备握持和游戏内碰撞仍需结合目标动作验证。
