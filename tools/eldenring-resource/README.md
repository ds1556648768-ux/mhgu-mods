# eldenring-resource

Elden Ring PC 资源的离线 Rust 库。读取角色包、动作、模型、材质、贴图、特效、音频和判定表。按帧或秒采样骨骼姿势、浮点轨道和根运动。[猎人资源转换器](../eldenring-motion-port/README.md)负责骨骼重定向、单位换算、GU 资源编码和时间轴关联。本库不依赖 GU SDK、运行时或插件。

## 读取顺序

发行包中的 `Data0` 至 `Data3` 各有一份 BHD 索引和一份 BDT 数据文件。[虚拟文件系统](#虚拟文件系统)将展开文件、BHD5/BDT 和 BND4 成员表示为 `VfsPath`。只需要读取某个格式的原始记录时，可以直接使用下表的解析器。

| 层 | 入口 | 可取得的数据 |
| --- | --- | --- |
| [BHD5](src/bhd5/mod.rs) | `bhd5::index_bytes` → `Index::parse` → `lookup`、`metadata`、`aes` | [发行版归档索引](#发行版归档索引)（`Data0`～`Data3`、`DLC`、`sd`、`sd_dlc02`）和明文 PC 目录、桶、64 位路径编号、BDT 偏移、两种长度、摘要、区间表与 AES 密钥 |
| [regulation](src/regulation.rs) | `regulation::decrypt` 或 `vfs::regulation` | 发行版 `regulation.bin` 的 AES-256-CBC 解密，输出 DCX 包裹的全局 PARAM BND4 |
| [归档内的明文记录](src/dcx.rs) | `dcx::read_record(&mut reader, offset, limit)` | 在指定字节偏移读取一条 DCX，限制包含包头和压缩流的总长度，读到下一条记录前停止 |
| [DCX](src/dcx.rs) | `Dcx::parse` → `unpack(max_size)` | 大端 0x4c 包头、压缩流和尾部。支持 KRAK、DFLT、ZSTD，未知算法仍可读取包头和原始流 |
| [BND4](src/bnd4.rs) | `Binder::parse` → `members` → `Member::unpack` | PC 小端、格式字节 0x74、0x24 字节目录项、UTF-16LE 原名、成员 ID、路径哈希桶与索引。未压缩成员借用原始切片 |
| [TAE](src/tae/mod.rs) | `Tae::parse` → `animations` | 64 位偏移、版本 0x1000d。动作范围表、文件名、标准与引用动作、浮点秒值、事件和分组。分组成员按事件头的绝对偏移查找 |
| [TAE 参数](src/tae/params.rs) | `event.decode(tae.header.event_bank)` | 事件库 37 的 0、1、2、16、66、67、96、129、198、224、608、792。608 记录起止速率和两个未知字。其他事件或事件库返回完整原始参数 |
| [HKX](src/hkx/mod.rs) 和 [类型表](src/hkx/types.rs) | `Compendium::parse` → `Hkx::parse` | Havok 20180100 的 TAG0、TCM0、TYPE、ITEM 与 PTCH。按类型名和继承链确定对象及步长 |
| [骨架与动作](src/hkx/animation.rs) | `hkx.animation_container()` | 从根对象追踪引用。父骨索引、骨名、参考姿势、变换轨道与骨骼绑定、混合提示、根运动样本和样条块目录 |
| [压缩轨道](src/hkx/spline.rs) | `animation.block(i)` | 按块读取变换掩码、常量、量化区间、节点、平移与缩放控制点、压缩四元数和各段对齐字节 |
| [曲线采样](src/hkx/sample/mod.rs) | `animation.decode()` → `sample_frame(i)` 或 `sample(seconds)` | 轨道顺序的变换和浮点值。按骨骼及浮点槽顺序取样前先调用 `bind` |
| [模型](src/flver/mod.rs) | `Flver::parse` → `world_matrices`、`vertices`、`triangles` | 小端 FLVER2 0x2001a。节点、两套骨表、dummy、材质和 GX、包围盒、索引与多流顶点布局。三角带遇重启标记后重新计算奇偶性 |
| [材质](src/matbin.rs) | `Matbin::parse` → `params`、`samplers` | MAB v2 着色器、参数键和类型、布尔值、整数与浮点向量、采样器名称和默认路径 |
| [贴图](src/tpf.rs) | `Tpf::parse` → `Dds::parse` → `rgba8` | PC UTF-16 TPF、附加浮点块、DDS 与 DX10 扩展。解码首个二维表面的第零级，支持 RGBA8、BGRA8、BC1～5 和 BC7 的常用无符号格式。保留源色彩编码 |
| [特效](src/fxr/mod.rs) | `Fxr::parse` → `config_actions`、`action_properties` → `curve` → `sample(t)` | FXR v5 的状态机、节点、动作、属性、修饰器、字段表和外部引用。使用文件偏移定位主次属性。支持零、一、常量、阶梯、线性与三次曲线 |
| [音频](src/sound.rs) | `Bank::parse` → `wem(media_id)`，或 `Wem::parse` → `mono` | BNK 的 BKHD、DIDX、DATA、HIRC 对象和其他块。WEM 支持 PCM16 和带 66 字节 fmt 的 Wwise Vorbis。Vorbis 先用浮点等权混声，整段峰值超过满幅时等比衰减，再转为单声道 PCM16。通过 `EventInfo::parse` 读取 MOAEI 事件属性 |
| [战斗参数](src/param.rs) | `Param::parse` → `behavior(variation, judge)` → `attack(reference_id)` | 带 64 位偏移和外置类型名的明文 PARAM。行为表按变体和判定号找到唯一的攻击引用。攻击表 v4 包含两段共 16 个碰撞形状、8 条轨迹、伤害和命中特性 |

先在同一 BND4 中收集 `.compendium`。把候选表传给 `Hkx::parse(bytes, &compendia)`，由 TCRF 的 ID 匹配 TCID。自带 TYPE 的文件可以传空数组 `[]`。分包有各自的类型表，主包中可能只有骨架和 TAE。引用动作可能没有名字，不能按目录序号配对 TAE 与 HKX。

TAE 偏移从 TAE 文件头起算。HKX 的 ITEM 和 PTCH 指向 DATA 内部，零号 ITEM 代表空引用。样条 `block_offsets` 从压缩数据首字节起算，`float_block_offsets` 相对各自的块。

在上述 HKX 布局中，`hkaSplineCompressedAnimation` 长 184 字节，帧数位于 0x40，数据数组位于 0xa0。可通过 TNA1、TBDY 核对类型名、记录长度和字段偏移。

## 发行版归档索引

构建本库及其宿主工具需要 OpenSSL 开发库。可用 `pkg-config --modversion openssl` 检查本机安装。程序运行时无需调用外部命令。只查目录时可单独提供 `.bhd`。

```rust
use eldenring_resource::bhd5::{self, Bhd5Error, Index};

fn inspect_player(input: &[u8]) -> Result<(), Bhd5Error> {
    let directory = bhd5::index_bytes("Data3.bhd", input)?;
    let index = Index::parse(&directory)?;
    if let Some(file) = index.lookup("chr/c0000.anibnd.dcx") {
        let info = index.metadata(file)?;
        println!("{} bytes, {} hash slots", file.read_size(), info.hash_ranges.len());
    }
    Ok(())
}
```

- [外层读取](src/bhd5/envelope.rs)优先借用带 `BHD5` 文件头的明文。发行版签名封装按文件名识别（忽略大小写），支持 `Data0.bhd`～`Data3.bhd`、`DLC.bhd`、`sd.bhd` 和 `sd_dlc02.bhd`。使用 [UXM 公布的归档公钥](https://github.com/Nordgaren/UXM-Selective-Unpack/blob/9501be87e272b6dae55e60a13c3f4753ca6fb3bb/UXM/ArchiveKeys.cs#L148-L217)和 [OpenSSL 的消息恢复接口](https://docs.rs/openssl/latest/openssl/pkey_ctx/struct.PkeyCtx.html#method.verify_recover)读取目录，检查完整块和末块零填充。目录往返只比较 `file_size` 内的 BHD5 字节，不生成外层签名，也不验证 BDT 内容的真实性。
- 目录项按 [SoulsFormatsNEXT 的 Elden Ring 布局](https://github.com/soulsmods/SoulsFormatsNEXT/blob/b46b0cf7b5a252b422afd8c6f87f53b9f466bf60/SoulsFormats/Formats/BHD5.cs#L472-L481)读取，每条 40 字节。文件名只存 64 位编号。`lookup` 统一斜杠、补前导斜杠并转小写，按 UTF-16 单元以 133 为基数计算编号。`lookup_hash` 用编号对桶数取余，再在桶内核对完整编号。错桶、重复编号、表重叠和越界会报错。
- `resolve_names` 接受本地 UTF-8 文本，每行一个路径，忽略空行和以 `#` 开头的行。可使用 [UXM 的路径表](https://github.com/Nordgaren/UXM-Selective-Unpack/blob/9501be87e272b6dae55e60a13c3f4753ca6fb3bb/UXM/res/EldenRingDictionary.txt)。同一编号命中多个候选时全部保留。字典与归档版本可能不同，未匹配的编号仍可通过 `files()` 枚举。
- `size` 保留原始值。与 [fstools-rs 的长度处理](https://github.com/soulsmods/fstools-rs/blob/1931951a9937e900a6071e5b29dc6c190774430c/crates/dvdbnd/src/lib.rs#L158-L162)一致，未给出有效长度时（`size == 0`），`read_size()` 使用 `padded_size`，可能包含末尾填充。`stored_range(bdt_len)` 检查含填充的存储区间，`plain_range(bdt_len)` 只允许未加密的明文成员。
- [附加表](src/bhd5/metadata.rs)按条目读取，保留 32 字节摘要、两组相对成员起点的左闭右开区间以及受保护条目的 `AesKey`。参照 [fromsoft-formats 的区间检查与解密](https://github.com/Kalmarv/fromsoft-formats/blob/7c6399ac96ff6adc2177b4507795f71c7e4872b5/src/bhd.rs#L450-L481)和 [SoulsFormatsNEXT 的 `AESKey.Decrypt`](https://github.com/soulsmods/SoulsFormatsNEXT/blob/b46b0cf7b5a252b422afd8c6f87f53b9f466bf60/SoulsFormats/Formats/BHD5.cs#L645-L706)，`(-1, -1)` 表示禁用槽，活动区间按 16 字节对齐并使用无填充 AES-128-ECB 解密。`AesKey::decrypt` 可原地解密整条存储数据，诊断输出不打印密钥字节。附加表损坏时，其他条目仍能列出。摘要只读出，不重算。

## 虚拟文件系统

[资源路径](src/vfs/mod.rs)使用 `rust-vfs`。同时读取展开的角色包和归档时，把展开目录放在覆盖层的第一位。拿到虚拟根目录后，调用方按游戏路径访问文件。

```rust
use eldenring_resource::vfs::{self, FileError, OverlayFS, PhysicalFS, VfsPath};
use std::path::Path;

fn player_binder(dir: &Path) -> Result<VfsPath, FileError> {
    let root: VfsPath = PhysicalFS::new(dir).into();
    let name = "chr/c0000.anibnd.dcx";
    let limit = 512 << 20;
    let data3 = vfs::archive(
        &root.join("Data3.bhd")?, &root.join("Data3.bdt")?, &[name], limit,
    )?;
    let game: VfsPath = OverlayFS::new(&[root, data3]).into();
    vfs::binder(&game.join(name)?, limit)
}
```

- 仅有展开目录时可直接调用 `vfs::binder(&root.join(name)?, limit)`。单文件命令行输入用 `vfs::physical_file`，测试可用 `MemoryFS`。
- `vfs::archive` 只读入索引与命中条目的加密表。挂载时按候选路径匹配，未命中的路径不出现在目录里。打开 BDT 成员时才定位到对应区间，对活动加密区间按需分块执行 AES-128-ECB 解密，读取和定位以成员开头为原点，长度取 `read_size()`。每次打开都有独立游标。
- 保护表损坏的条目可查询大小，但打开时返回对应的 `Bhd5Error::Metadata` 或 `MetadataRange`，不阻塞其他条目。批量遍历可用 `vfs::readable_archive` 排除元数据损坏的条目；若命中的条目全部不可读，该入口返回首个错误，调用方可以继续使用展开目录。
- `vfs::binder` 解开外层 DCX 并建立只读 BND4 目录。已有解包字节时调用 `vfs::mount_binder`。成员名去掉 `INTERROOT_win64/` 及其前缀，统一为小写和正斜杠，保留子目录。可用 `read_dir()`、`walk_dir()` 或 `join()` 选取成员，选中后才解压。原名和全部记录由 `Binder::parse` 保留。
- `vfs::read` 返回当前文件的字节，`vfs::read_asset` 还会解开一层 DCX。大文件用 `open_file()` 取得支持 `Read + Seek` 的句柄，按偏移读取单条记录。
- `vfs::regulation` 解密发行版 `regulation.bin`（或读取已解密的 DCX/BND4）并挂载为只读虚拟目录，可直接按路径读取其中的 `.param` 表。
- 未知文件名的归档仍要求明文 `BHD5` 文件头。已知明文 DCX 偏移时可单独用 `dcx::read_record`。

## 模型与事件关联

- 用 `asset_name` 取得支持的配套资源文件名，可处理两种路径分隔符和末尾的 `.dcx`。
- FLVER 的面组、顶点流、骨骼调色板按网格间接引用。面组的索引和顶点流偏移以数据区起点为基准。用 `face_sets(mesh)` 和 `is_primary()` 选常规绘制面。顶点的骨骼索引仍属于源调色板。刚性顶点的附着信息在法线第四分量。
- FXR 的 `Curve::sample` 返回四分量，标量取第一项。输入按属性语义选择粒子年龄、激活时间或发射时间，单位为秒。模式 6 只记录切线角，采样近似采用归一化的控制柄长度。结果包含基础曲线，不执行依赖游戏状态的修饰器。
- 音效的类型和编号可由 `sound::play_event_name` 格式化为基础事件名。`0x140DC37A0` 按类别查表，`0x140DBC9F0` 生成九位编号，`0x140397DF0` 加入播放前缀。运行时编号修正、MOAEI 事件 ID、BNK 媒体 ID 和文件偏移需要分别确认。
- 在攻击表中调用 `Attack::hits()`，保留形状原始下标、半径、两端 dummy、类型和优先级。行为表只接受 `reference_type = 0`。投射物引用不会误读为近战攻击行。

## 错误处理

库内使用 `thiserror`。单一格式的调用方可直接匹配各模块的错误，如 `DcxError`、`SampleError`、`FlverError`、`TpfError`、`FxrError`、`SoundError`、`ParamError`。MATBIN 的记录和偏移错误使用 `LayoutError`。跨格式读取时，返回 [`eldenring_resource::Result<T>`](src/lib.rs)，用 `?` 将各阶段的错误转为 `eldenring_resource::Error`。

```rust
use eldenring_resource::{Result, bnd4::Binder, dcx::Dcx};

fn member_count(bytes: &[u8], limit: usize) -> Result<usize> {
    let data = Dcx::parse(bytes)?.unpack(limit)?;
    Ok(Binder::parse(&data)?.members.len())
}
```

例如 `Error::Dcx(DcxError::SizeLimit { size, limit })` 表示输出超过调用方给出的限制。`HkxError::MissingCompendium { id }` 给出缺少的类型表 ID。[布局错误](src/layout.rs)保留偏移和长度，成员解压、动作解析及曲线采样失败时还可通过 `std::error::Error::source` 追踪原因。按错误变体处理分支，避免解析报错文本。

`anyhow` 仅作为开发依赖供 [inspect](examples/inspect.rs) 运行时补充输入路径、归档偏移和帧号。

## 逐帧采样

对每个动作调用一次 `decode()`。返回的 `Sampler` 拥有解码后的控制点和根运动采样，释放原包后仍可使用。按动画 ITEM 在同一 HKX 内选择绑定，按绑定记录的骨架名核对主包骨架。角色目录名可与骨架名不同。

```rust
use eldenring_resource::hkx::{
    animation::{Binding, Skeleton, SplineAnimation},
    sample::{Frame, SampleError},
};

fn visit_frames(
    animation: &SplineAnimation<'_>,
    skeleton: &Skeleton<'_>,
    binding: &Binding<'_>,
    mut visit: impl FnMut(Frame),
) -> Result<(), SampleError> {
    let clip = animation.decode()?;
    for issue in clip.invalid_components() {
        eprintln!("neutral component {issue:?}");
    }
    let pose = clip.bind(skeleton, binding)?;
    for frame in pose.frames() {
        visit(frame?);
    }
    Ok(())
}
```

- `frames()` 从第 0 帧迭代到末帧。相邻块共享边界帧，步长为 `max_frames_per_block - 1`。整数帧越界返回错误。秒数按动作时长映射到帧区间，超出范围取最近端点，非有限时间返回错误。
- `sample_track(track, seconds)` 和 `sample_track_frame(track, frame)` 只求一条变换轨。[曲线](src/hkx/sample/curve.rs)支持 8、16 位标量和 Polar32、ThreeComp40、ThreeComp48、ThreeComp24、Straight16、未压缩四元数。按节点求 B 样条值，保留控制点的符号，最后归一化旋转。
- `Frame::transforms` 使用源坐标和单位，包含相对父骨的平移、XYZW 四元数和缩放。`Frame::floats` 存放浮点值。[绑定后](src/hkx/sample/pose.rs)，空映射按序对应，目标为 -1 的轨道不写入，未覆盖的骨骼和浮点槽保留参考值。普通动作直接覆盖目标。叠加动作以参考姿势为底，按完整权重合成，父空间使用增量乘参考，子空间使用参考乘增量。需要原始增量时直接采样未绑定的 `Sampler`。
- `sample_root_motion(seconds)` 按根运动自己的时长和样本数线性插值，返回位移、绕 `up` 轴的累计弧度和旋转。没有根运动时返回 `None`。`Frame::root_motion` 独立保留该结果，不叠加到根骨。
- 非有限标量或量化上下界只影响对应分量。平移和浮点值取 0，缩放取 1。通过 `invalid_components()` 查看块、轨道、通道和轴。无效四元数、损坏的曲线、非法索引及绑定不匹配返回[可匹配的错误](src/hkx/sample/error.rs)，压缩数据保持原样。

## 未知字段与回写

- 固定记录用 `binrw` 的 `BinRead` 和 `BinWrite` 表示。语义不明的字按记录内偏移命名为 `unknown_XX`。保留标志原值、浮点位模式、变长整数编码宽度、字符串终止符和未知枚举值。新增布局时先确认长度，避免用跳读、自动填零或布尔归一化替代原字段。
- [Layout](src/layout.rs) 检查表长、范围和重叠。BHD5、BND4、TAE 的间隙和尾部通过 `gaps` 暴露偏移与字节。BHD5 的附加数据保留在原位置。TAE 参数区到下一事件数据、分组表、下一动作文件头或文件末尾为止。解读后剩余的部分在 `Decoded::tail`。不能确定参数与对齐的分界时整段保留。
- 事件 198 的 `unknown_04` 可取非零值。事件 112 和 700 的参数区长度可变，可能包含对齐字节，整段保留。
- FLVER、MATBIN、TPF、FXR、PARAM 和 MOAEI 借用原文件。MATBIN 的 `Parameter::raw` 包含类型值后的额外存储，未知类型仍可访问全部字节。PARAM 的 `Row::data` 保留行尾。FXR 的数值区保留原始 32 位字。BNK 和 WEM 保留块体及对齐数据，WEM 的 RIFF 后缀在 `trailing`。这些视图支持读取固定记录和导出目标资源，未提供整包重排。
- DCX 的 `to_bytes` 复用压缩流。BHD5、BND4、TAE 的 `to_bytes` 按原位置写回记录和间隙，适合往返检查和等宽字段修改，不重排记录或重建哈希。TAE 的 `times`、`event_offsets` 和原始参数是写回来源，派生的秒值、索引和 `Decoded` 是读取视图。
- HKX 的 `TagFile::to_bytes` 从分节树和原始叶子写回，未知分节也在树内。类型和对象解析结果是只读视图，修改视图不会同步到树。`Block::to_bytes` 另从轨道字段重建样条块，检查量化值及非零对齐字节。遇到无法确定长度的格式或量化编码会报错。

## 验证

从仓库根目录运行。自动测试只使用合成数据，覆盖[容器](tests/archives.rs)、[事件与引用](tests/tae.rs)、[类型表和样条](tests/havok.rs)、[解码和姿势采样](tests/sampling.rs)以及[模型、材质、特效、音频与判定](tests/assets.rs)。

```sh
cargo test --release --locked --manifest-path tools/eldenring-resource/Cargo.toml
cargo clippy --locked --manifest-path tools/eldenring-resource/Cargo.toml --all-targets -- -D warnings
```

[inspect](examples/inspect.rs) 接受发行版 `Data0`～`Data3`/`DLC`/`sd` 的 `.bhd` 与 `.bdt`、加密 `regulation.bin`、明文 BHD5、BND4、包裹 DCX 的资源、单独的 TAE 和上表列出的[配套资源](examples/inspect/assets.rs)。PARAM 文件名须带 `.param`。单个输入和解压输出各限 512 MiB，不导出文件。

```sh
cargo run --release --locked --manifest-path tools/eldenring-resource/Cargo.toml --example inspect -- "$ELDENRING_DAT/Data3.bhd" chr/c0000.anibnd.dcx chr/c0000_a0x.anibnd.dcx
cargo run --release --locked --manifest-path tools/eldenring-resource/Cargo.toml --example inspect -- "$ELDENRING_DAT/Data3.bhd" --dictionary "$ER_PATH_LIST"
cargo run --release --locked --manifest-path tools/eldenring-resource/Cargo.toml --example inspect -- "$ELDENRING_DAT/Data3.bdt" chr/c0000.anibnd.dcx chr/c0000_a0x.anibnd.dcx
cargo run --release --locked --manifest-path tools/eldenring-resource/Cargo.toml --example inspect -- "$ELDENRING_DAT/regulation.bin"
cargo run --release --locked --manifest-path tools/eldenring-resource/Cargo.toml --example inspect -- "$ANIBND"
cargo run --release --locked --manifest-path tools/eldenring-resource/Cargo.toml --example inspect -- --sample "$ANIBND"
cargo run --release --locked --manifest-path tools/eldenring-resource/Cargo.toml --example inspect -- "$BDT" "$DCX_OFFSET"
cargo run --release --locked --manifest-path tools/eldenring-resource/Cargo.toml --example inspect -- --sample "$MODEL_BND"
cargo run --release --locked --manifest-path tools/eldenring-resource/Cargo.toml --example inspect -- "$FXR"
cargo run --release --locked --manifest-path tools/eldenring-resource/Cargo.toml --example inspect -- --animation 3000 "$ANIBND"
```

[索引检查](examples/inspect/index.rs)会检查全部目录项和附加表。同目录存在同名 `.bdt` 时只查询其文件长度，逐条核对存储边界。`.bhd` 后可列出多个游戏路径，输出的区间数为非空槽数与总槽数。省略路径时默认只显示统计，加 `--sample` 列出全部记录。用 `--dictionary` 指定本地路径表时列出每条记录的候选路径及匹配统计，未命中显示 `<unknown>`。`.bdt` 后传入游戏路径时自动读取同目录同名 `.bhd` 并透明解密读取成员（支持 `--sample` 和 `--animation ID`）；传入十进制数时仍按明文 DCX 偏移读取。

`inspect` 会逐字节比对容器、事件参数和重建的样条块，包括非零对齐字节和 NaN 的原始位模式。动作包加上 `--sample` 后，逐帧检查未绑定轨道的有限值、旋转归一化、根运动和按时间取样的一致性，并列出使用中性值的分量。分包的骨骼映射需要将主包骨架传给 `bind` 另行检查。

模型包默认列出材质、贴图路径和关联网格，特效列出配置、动作类型和纹理号，音频库列出媒体号。加上 `--sample` 可展开节点名、顶点、三角形和挂点统计，解码贴图与单独的 WEM，列出 PARAM 行号和长度。`--animation ID` 可直接查询主包或单个 TAE 的动作事件、时间、判定号、特效和音效编号，未知事件显示原始字节。
