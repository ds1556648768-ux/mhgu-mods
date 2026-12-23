# eldenring-resource

Elden Ring PC 动作资源的离线 Rust 库。读取角色主包和拆分动作包，解码曲线，按帧或秒采样骨骼姿势、浮点轨道和根运动。[猎人动作转换器](../eldenring-motion-port/README.md)负责骨骼重定向、坐标与单位换算、GU 动作槽和 LMT 输出。本库不依赖 GU SDK、运行时或插件。

## 读取顺序

| 层 | 入口 | 可取得的数据 |
| --- | --- | --- |
| [DCX](src/dcx.rs) | `Dcx::parse` → `unpack(max_size)` | 大端 0x4c 包头、压缩流和尾部。支持 KRAK、DFLT，未知算法仍可读取包头和原始流 |
| [BND4](src/bnd4.rs) | `Binder::parse` → `members` → `Member::unpack` | PC 小端、格式字节 0x74、0x24 字节目录项、UTF-16LE 原名、成员 ID、路径哈希桶与索引。未压缩成员借用原始切片 |
| [TAE](src/tae.rs) | `Tae::parse` → `animations` | 64 位偏移、版本 0x1000d。动作范围表、文件名、标准与引用动作、浮点秒值、事件和分组。分组成员按事件头的绝对偏移查找 |
| [TAE 参数](src/tae/params.rs) | `event.decode(tae.header.event_bank)` | 事件库 37 的 0、1、2、16、66、67、96、129、198、224、792。其他事件或事件库返回完整原始参数 |
| [HKX](src/hkx/mod.rs) 和 [类型表](src/hkx/types.rs) | `Compendium::parse` → `Hkx::parse` | Havok 20180100 的 TAG0、TCM0、TYPE、ITEM 与 PTCH。按类型名和继承链确定对象及步长 |
| [骨架与动作](src/hkx/animation.rs) | `hkx.animation_container()` | 从根对象追踪引用。父骨索引、骨名、参考姿势、变换轨道与骨骼绑定、混合提示、根运动样本和样条块目录 |
| [压缩轨道](src/hkx/spline.rs) | `animation.block(i)` | 按块读取变换掩码、常量、量化区间、节点、平移与缩放控制点、压缩四元数和各段对齐字节 |
| [曲线采样](src/hkx/sample/mod.rs) | `animation.decode()` → `sample_frame(i)` 或 `sample(seconds)` | 轨道顺序的变换和浮点值。按骨骼及浮点槽顺序取样前先调用 `bind` |

先在同一 BND4 中收集 `.compendium`。把候选表传给 `Hkx::parse(bytes, &compendia)`，由 TCRF 的 ID 匹配 TCID。自带 TYPE 的文件可以传空数组 `[]`。分包有各自的类型表，主包中可能只有骨架和 TAE。引用动作可能没有名字，不能按目录序号配对 TAE 与 HKX。

TAE 偏移从 TAE 文件头起算。HKX 的 ITEM 和 PTCH 指向 DATA 内部，零号 ITEM 代表空引用。样条 `block_offsets` 从压缩数据首字节起算，`float_block_offsets` 相对各自的块。

在上述 HKX 布局中，`hkaSplineCompressedAnimation` 长 184 字节，帧数位于 0x40，数据数组位于 0xa0。可通过 TNA1、TBDY 核对类型名、记录长度和字段偏移。

## 错误处理

库内使用 `thiserror`。单一格式的调用方可以直接匹配 `DcxError`、`Bnd4Error`、`TaeError`、`HkxError`、`SplineError` 或 `SampleError`。跨格式读取时，返回 [`eldenring_resource::Result<T>`](src/lib.rs)，用 `?` 将各阶段的错误转为 `eldenring_resource::Error`。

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
- [Layout](src/layout.rs) 检查表长、范围和重叠。BND4、TAE 的间隙和尾部通过 `gaps` 暴露偏移与字节。TAE 参数区到下一事件数据、分组表、下一动作文件头或文件末尾为止。解读后剩余的部分在 `Decoded::tail`。不能确定参数与对齐的分界时整段保留。
- 事件 198 的 `unknown_04` 可取非零值。事件 112 和 700 的参数区长度可变，可能包含对齐字节，整段保留。
- DCX 的 `to_bytes` 复用压缩流。BND4、TAE 的 `to_bytes` 按原位置写回记录和间隙，适合往返检查和等宽字段修改，不重排记录或重建哈希。TAE 的 `times`、`event_offsets` 和原始参数是写回来源，派生的秒值、索引和 `Decoded` 是读取视图。
- HKX 的 `TagFile::to_bytes` 从分节树和原始叶子写回，未知分节也在树内。类型和对象解析结果是只读视图，修改视图不会同步到树。`Block::to_bytes` 另从轨道字段重建样条块，检查量化值及非零对齐字节。遇到无法确定长度的格式或量化编码会报错。

## 验证

从仓库根目录运行。自动测试只使用合成数据，覆盖[容器](tests/archives.rs)、[事件与引用](tests/tae.rs)、[类型表和样条](tests/havok.rs)、[解码和姿势采样](tests/sampling.rs)。

```sh
cargo test --release --locked --manifest-path tools/eldenring-resource/Cargo.toml
cargo clippy --locked --manifest-path tools/eldenring-resource/Cargo.toml --all-targets -- -D warnings
```

[inspect](examples/inspect.rs) 接受单独的 ANIBND、ANIBND.DCX 或 TAE。也可指定一个或多个已知的明文 DCX 十进制偏移，直接在 BDT 中读取。示例按单个输入和解压输出各 512 MiB 限制，不解析受保护的归档索引，不导出文件。

```sh
cargo run --release --locked --manifest-path tools/eldenring-resource/Cargo.toml --example inspect -- "$ANIBND"
cargo run --release --locked --manifest-path tools/eldenring-resource/Cargo.toml --example inspect -- --sample "$ANIBND"
cargo run --release --locked --manifest-path tools/eldenring-resource/Cargo.toml --example inspect -- "$BDT" "$DCX_OFFSET"
```

`inspect` 会逐字节比对容器、事件参数和重建的样条块，包括非零对齐字节和 NaN 的原始位模式。加上 `--sample` 后，逐帧检查未绑定轨道的有限值、旋转归一化、根运动和按时间取样的一致性，并列出使用中性值的分量。分包的骨骼映射需要将主包骨架传给 `bind` 另行检查。
