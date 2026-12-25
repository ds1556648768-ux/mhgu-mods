# eldenring-motion-port

将 Elden Ring 人形 HKX 动作重定向到 MHGU 猎人骨架，生成 Switch LMT v67。用 `bake` 单独生成动作库，或用 [`pack`](#生成资源包) 关联模型、材质、粒子、音频和判定，输出 ARC v17 与事件索引。男、女猎人分别用对应身体转换。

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

- 支持 ANIBND、ANIBND.DCX 和单独的 HKX、compendium 文件。[输入层](src/input.rs)通过[虚拟文件系统](../eldenring-resource/README.md#虚拟文件系统)遍历包内目录，只解压需要的成员。输入拆分包时同时提供含 `skeleton.hkx` 的主包。类型表按 TCID 选择，动画和绑定按同一 HKX 的 ITEM 关联，骨架名以绑定为准。
- 可用 `--bdt "$ELDENRING_DAT/Data3.bdt" --path chr/c0000.anibnd.dcx --path chr/c0000_a0x.anibnd.dcx` 通过同目录 `.bhd` 索引按游戏路径直接解密读取归档成员，或用 `--bdt "$BDT" --offset "$MAIN_OFFSET" --offset "$MOTION_OFFSET"` 读取已知明文 DCX 的十进制偏移。单个输入、单次解压、选中的 HKX 与类型表合计、每个动作库暂存的姿势各限 512 MiB。
- `--body` 接受 MOD 0xd4 或只有一份 MOD 的 ARC。女猎人可用 `nativeNX/arc/player/com/f/001/body.arc`。转换器核对 MOD 的逻辑骨号、物理父骨索引和重映射表，从局部矩阵取得骨长与参考旋转。
- `--output` 写入新动作库，拒绝覆盖输入文件。通过回读并写完临时文件后替换目标。槽数为最大槽号加一，未指定的槽偏移为零。四组 LMT 事件为空。`pack` 将 TAE 时间轴写到配套索引。动作派生和运行时注册由内容插件处理。

## 生成资源包

先用 [inspect](../eldenring-resource/README.md#验证) 查看 BND4 的成员名、FLVER 材质与网格、FXR 的配置和纹理号、BNK 的媒体号。按 [assets.toml](assets.toml) 改写对应字段，只保留要生成的部分。配置里的 `file` 写成员名或单文件名，命令行提供实际输入。允许混合 BND4、DCX、已知明文记录和单文件。

```sh
"$port" pack "$ANIBND" "$MOTION_ANIBND" "$MODEL_BND" "$TEXTURE_BND" \
  "$FXR" "$FX_TEXTURE" "$WEM" "$ATTACK_PARAM" "$BEHAVIOR_PARAM" \
  --romfs "$MHGU_ROMFS" \
  --body "$MHGU_ROMFS/nativeNX/arc/player/com/m/001/body.arc" \
  --config "$PACK_TOML" --output dist/eldenring/hunter_demo.arc
```

- `[pack].name` 使用 1～32 位 ASCII 字母、数字、下划线或连字符，作为包内 `er\<name>\` 路径的命名空间。输出 `hunter_demo.arc` 和 `hunter_demo.index.toml`。同一路径的 MOD、MRL 通过不同资源类型区分。
- `[[clips]]` 沿用动作配置。只有动作或 `hunter = true` 的模型需要 `--body`。生成网格材质或粒子时提供 `--romfs`，也可设置 `MHGU_ROMFS`。读取 GU 的 MRL、PEL、EFL 模板，只向输出路径写入成品。
- 用 `--bdt` 和 `--offset` 选取独立的明文 DCX 时，若解压后没有 BND4 目录，按十进制偏移和资源类型命名，例如 `123456.flver`。单独传入带扩展名的文件时使用原名，去掉末尾的 `.dcx`。
- `[pack].scale` 是模型、挂点、特效和攻击半径共用的单位倍率。省略时优先使用动作的腿长比例，只有猎人模型时按 FLVER 节点计算，其余默认 100。显式倍率不改变 LMT 的姿势和根运动。自定义挂点已使用 GU 单位。
- `[[pack.timelines]]` 通过 TAE 文件、动画 ID 和目标槽关联动作。有 LMT 时按槽的实际帧数裁剪。窗口使用 60 Hz 的 `[start, end)`，边界向上取整，瞬时事件占一帧。事件同时保留原始参数的十六进制字节。未配置来源的音效、特效和攻击仍保留源编号，不能据此断定已经生成了对应资源。

### 模型和材质

`[pack.model]` 选择一份 FLVER。`meshes` 省略或为空时处理所有网格的主面组。转换器翻转 Z 和三角形绕序，烘焙第一套 UV，保留切线手性。单个 GU 绘制组最多 65535 个顶点。材质名与目标槽、贴图、网格、顶点及三角形数记录在索引的 `geometry`。

- `hunter = true` 沿用 [骨骼映射](#骨骼映射) 和校准方向。辅助骨权重合并到最近的映射祖先，同关节权重合并后归一化。未映射的布料、头发等附属骨随祖先运动。
- 默认刚性模式生成单根骨的武器模型。可用 `pivot = "R_Hand"` 选择 FLVER 中的握持节点，按该节点的参考位置与朝向变换顶点和挂点。省略时保留模型自身原点。通过 `inspect --sample` 查询节点名和网格序号。
- `sockets_only = true` 只为动作或判定提取 dummy，可省略材质和贴图。先用父节点变换位置与方向，再按挂接节点换到目标关节空间。索引 `sockets` 保留同号挂点。猎人根锚点为 255，主武器根为 `0x4000`。
- 底色依次查找显式配置、FLVER 采样器路径、同名 MATBIN 默认值、材质名前缀和 `P[部件名]_shader.mtd` 的方括号内容。部件材质可用通用名称并留空采样器路径，例如 `P[WP_A_0454]_metal.mtd` 对应 `WP_A_0454_a`。同组贴图支持 `_a` 底色、`_n` 法线、`_m` 遮罩和 `_l` 低分辨率后缀。单独的 DDS 可覆盖 TPF 内同名贴图。若底色仍无匹配，按报错中的材质名填写 `[pack.model.materials."材质名"]`，可用 `"*"` 指定未列名材质的默认设置。
- `albedo`、`normal`、`specular` 指定贴图。`diffuse` 指定 RGBA 乘数，`uv_scale` 缩放第一套 UV，`double_sided` 覆盖源面组的双面标记。支持 `cutout` 透明测试和 `blend = "alpha"`、`"add_alpha"`、`"add"` 混合。透明混合使用无独立法线采样器的 GU 材质。法线从 XY 重建 Z，遮罩按红通道近似高光强度。源着色器的多层混合、动态布料和材质动画未转换。

### 特效和音效

- 每个 `[[pack.effects]]` 读取一份 FXR v5。按需用 `configs = [0, 2]` 选择配置，省略时转换所有配置中的 600 点精灵、603 广告板、604 水平/定向世界面片、605 3D 特效 FLVER 网格（自动查找 `s{id:05}.flver` / `s{id:08}.flver`）与 606 竖直交叉电柱。纹理按 `textures` 的十进制 ID 映射，或查找 `s{id:05}`、`s{id:05}_a`、`s{id:08}`；可用 `max_texture_dim` 限制贴图最大边长、`scale` 为单条 FXR 乘以额外尺寸倍率。粒子寿命来自动作 129，非正或缺失时填写 `duration` 秒。
- 每层按渲染器类型生成面向相机（600/603）或世界空间定向（604/605/606）的 MOD、MRL、TEX 与 EFL，共用一份 PEL。HDR 颜色按保色相方式压限到 `[0, 255]`。烘焙位移、尺寸、旋转、颜色和分格 UV，长曲线上限为 255 键，保留首尾帧。TAE 96 按 FXR ID 关联 `selectors`。EFL 表示单次发射，周期、次数及并发上限另存到索引供调用方调度。只取基础属性，不执行状态切换、随机修饰器和完整粒子物理。其他渲染动作及近似处理见 `notes`。
- 每个 `[[pack.sounds]]` 用 `sound_type` 和 `sound_id` 关联 TAE 129，`request` 从 4096 起分配。单独的 WEM 只填文件名。读取 BNK 时加 `media`，读取音频数据包内的明文 RIFF 时加 `offset`，命令行直接传入该数据包路径。相同媒体只生成一份单声道 DSP ADPCM，保留采样率并写入 SBKR 和 SRQR。
- 可用 `event = { file = "character.moaei", id = 1234 }` 另行关联音频事件设置。索引保留键值对和 TAE 的基础播放事件名。媒体 ID、事件 ID 和 TAE 编号分别指定。未求值运行时的编号偏移、随机分支和混音状态。

### 攻击判定

`[pack.combat]` 读取明文 PARAM 或直接传入发行版 `regulation.bin`（自动 AES-256-CBC 解密并解压其中的 BND4）。TAE 1 的判定号与 `variation` 共同选择行为表的攻击引用，再取攻击行。可用 `rows = { "42" = 1234 }` 覆盖单个判定号。所有攻击都显式指定时可省略 `behavior` 和 `variation`。

- 选取半径为正的形状，第二个 dummy 为负时生成球体，有两个端点时生成胶囊。同号起点和终点按顺序配对，单端只有一个实例时复用。只含球体和同关节胶囊的判定号复用一个 HTS 组，`sampled_frames = 0`。
- 两端位于不同猎人关节时，使用 LMT 回读姿势逐帧计算端点，写入以 255 为锚点的角色空间胶囊。根位移由角色运动提供。索引的 `group` 为第一个组，`sampled_frames` 为持续帧数，窗口内按 `group + (当前帧 - start)` 取组。组内其余形状同时保留。调用方应在同一次攻击内更新形状并复用命中身份。没有同槽 LMT 或跨越独立武器骨架时，需要提供可用的 `[[pack.combat.anchors]]`。
- `hits` 保存行为行、攻击行、原始形状序号、类型、优先级、五项伤害、精力、命中停顿、击退、特殊效果和拖尾。伤害依次为物理、魔力、火、雷、圣。转换器保留源数值，GU 动作值、伤害结算、命中响应和投射物模拟由内容插件决定。单独提供时间轴而不配置战斗表时，攻击事件只记录判定号。
- 用 `toml::from_str::<eldenring_motion_port::pack::Manifest>` 可在构建内容插件时读回索引。当前工具没有将资源写入原版归档，也没有注册游戏内攻击、声音或粒子回调。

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

固定挂点用 `Retargeter::hand_socket` 转成 GU 手腕坐标。武器子骨另有旋转曲线时，在创建 `Bank` 前调用 `bind_hand_socket`，传入手腕、直属子骨名和持刀姿势。返回的挂点保留持刀时的偏移和朝向，每帧相对持刀姿势的旋转写入手腕轨。模型、特效和判定共用该变换。子骨的独立平移仍取持刀时的值。见[双剑挂点](../../plugins/tarnished/assets/src/blades.rs)。

可用 `Bank::with_hand_clearance` 为地面动作启用[手持武器避让](src/bank/clearance.rs)。`HandClearance` 的 `right`、`left` 是已应用挂点和缩放的手腕局部顶点，`wrist_height` 和 `head_radius` 分别指定手腕目标最低高度与头部避让半径，单位与 GU 模型一致。腰部抬手、前臂避让时反向补偿手腕以保留武器朝向，再从肩部调整武器最低点。修正在锁脚后、LMT 编码前执行，保留根位移和腿部轨道。省略设置或指定 `ground = false` 时跳过。头部按关节球体近似，地面按角色空间的 Y = 0 平面近似，仍需检查具体防具和坡面。

将男女猎人分别加入两个 `Bank`，再用 `finish_variants` 一次编码。两个库须含相同的 0–127 槽号，第二套身体写入对应槽号加 128。每段按自身骨架回读验证。见[成对烘焙](../../plugins/tarnished/assets/src/motion.rs)。

组合多个片段时用 `Bank::sample` 得到重定向后的 `Pose`，或用 `Bank::poses` 读取已处理的槽。前者尚未执行锁脚和手持武器避让。`Pose::local` 按 `Joint` 索引局部旋转。`Hunter::transforms` 给出不含根位移的角色空间位置和旋转，`Hunter::place_limb` 按同一空间的目标放置手腕或脚踝，保持骨长和原有弯曲方向。用 `Pose::interpolate` 插值，按实际持刀区间调用 `HandClearance::apply`。最后用 `Bank::add_poses` 写入准备好的 60 Hz 非循环片段，编码时保留四元数连续性和回读检查。见[双手取剑和反向收刀](../../plugins/tarnished/assets/src/motion/draw.rs)。

## 动作参数

每个 `[[clips]]` 对应一个槽。按秒采样，以 60 Hz 时钟取最接近的整段帧间隔数，包含首尾两帧。正时长至少一个间隔，零时长输出一帧。循环点和锁脚区间均使用从零开始的 GU 帧号。

对含固定变速的动作，内容转换器可以用 [`Timing::from_animation`](src/timing.rs) 读取 TAE 608，再把同一份时钟传给 `Bank::add_timed`。每个输出帧用 `source` 反查 HKX 采样时间，事件用 `elapsed` 换算为播放秒数。速度区间之外为原速。`Bank::add` 和命令行默认按原速采样。蓄力、命中停顿等依赖战斗状态的变速由插件决定。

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
cargo test --locked --manifest-path crates/mhgu-resource/Cargo.toml --features motion-read,particle
```

`bake` 在写盘前[回读](src/bank/verify.rs)成品。检查槽表、帧数、循环点、四组空事件、根位移终点、轨道类型、时间增量、四元数符号连续性和量化误差。常量类型为 1、2，逐帧类型为 4、6。[GU 读取模块](../../crates/mhgu-resource/src/lmt/baked.rs)通过 `motion-read` 启用，只支持上述稠密编码与常量。

- `max_error` 对比重定向完成的姿势和回读结果。报告根位移、骨盆、局部旋转角度、双腕和双踝的最大编码误差。腕踝通过正向运动学重建，单位为 GU 模型单位。
- `loop_gap` 为重启帧到末帧的最大关节位置差，扣除角色累计位移。`loop_degrees` 为对应的最大局部旋转角差。
- `ankle_y` 为角色空间最低脚踝高度。锁脚的 `before` 和 `decoded` 分别是修正前和成品回读后到固定点的最大距离，包含角色位移。
- 先用待机、前进、转身、翻转和攻击检查左右、朝向、循环和落地。动作表现、实际装备握持和游戏内碰撞仍需结合目标动作验证。
- [联包测试](tests/pack.rs)从合成事件和资源生成 ARC，回读 HTS 端点与半径、PEL 选择器、EFL 寿命、TEX、DSP 采样信息与请求路由。另按索引核对模型绘制组、材质和贴图引用，核对实际播放的粒子层、音效和攻击有效帧。
