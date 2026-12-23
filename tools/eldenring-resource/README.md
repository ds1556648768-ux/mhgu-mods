# eldenring-resource

Elden Ring PC 动作资源的离线 Rust 库。读取角色主包和拆分动作包，向转换器提供原始骨架、轨道、根运动和事件。骨骼重定向、坐标与单位换算、GU 动作槽和 LMT 输出留给后续转换器。本库不依赖 GU SDK、运行时或插件。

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

先在同一 BND4 中收集 `.compendium`。把候选表传给 `Hkx::parse(bytes, &compendia)`，由 TCRF 的 ID 匹配 TCID。自带 TYPE 的文件可以传空数组 `[]`。分包有各自的类型表，主包中可能只有骨架和 TAE。引用动作可能没有名字，不能按目录序号配对 TAE 与 HKX。

TAE 偏移从 TAE 文件头起算。HKX 的 ITEM 和 PTCH 指向 DATA 内部，零号 ITEM 代表空引用。样条 `block_offsets` 从压缩数据首字节起算，`float_block_offsets` 相对各自的块。当前保留浮点轨道区的原始字节，尚未做曲线采样。

在上述 HKX 布局中，`hkaSplineCompressedAnimation` 长 184 字节，帧数位于 0x40，数据数组位于 0xa0。可通过 TNA1、TBDY 核对类型名、记录长度和字段偏移。

## 未知字段与回写

- 固定记录用 `binrw` 的 `BinRead` 和 `BinWrite` 表示。语义不明的字按记录内偏移命名为 `unknown_XX`。保留标志原值、浮点位模式、变长整数编码宽度、字符串终止符和未知枚举值。新增布局时先确认长度，避免用跳读、自动填零或布尔归一化替代原字段。
- [Layout](src/layout.rs) 检查表长、范围和重叠。BND4、TAE 的间隙和尾部通过 `gaps` 暴露偏移与字节。TAE 参数区到下一事件数据、分组表、下一动作文件头或文件末尾为止。解读后剩余的部分在 `Decoded::tail`。不能确定参数与对齐的分界时整段保留。
- 事件 198 的 `unknown_04` 可取非零值。事件 112 和 700 的参数区长度可变，可能包含对齐字节，整段保留。
- DCX 的 `to_bytes` 复用压缩流。BND4、TAE 的 `to_bytes` 按原位置写回记录和间隙，适合往返检查和等宽字段修改，不重排记录或重建哈希。TAE 的 `times`、`event_offsets` 和原始参数是写回来源，派生的秒值、索引和 `Decoded` 是读取视图。
- HKX 的 `TagFile::to_bytes` 从分节树和原始叶子写回，未知分节也在树内。类型和对象解析结果是只读视图，修改视图不会同步到树。`Block::to_bytes` 另从轨道字段重建样条块，检查量化值及非零对齐字节。遇到无法确定长度的格式或量化编码会报错。

## 验证

从仓库根目录运行。自动测试只使用合成数据，覆盖[容器](tests/archives.rs)、[事件与引用](tests/tae.rs)、[类型表和样条](tests/havok.rs)。

```sh
cargo test --release --locked --manifest-path tools/eldenring-resource/Cargo.toml
cargo clippy --locked --manifest-path tools/eldenring-resource/Cargo.toml --all-targets -- -D warnings
```

[inspect](examples/inspect.rs) 接受单独的 ANIBND、ANIBND.DCX 或 TAE。也可指定一个或多个已知的明文 DCX 十进制偏移，直接在 BDT 中读取。示例按单个输入和解压输出各 512 MiB 限制，不解析受保护的归档索引，不导出文件。

```sh
cargo run --release --locked --manifest-path tools/eldenring-resource/Cargo.toml --example inspect -- "$ANIBND"
cargo run --release --locked --manifest-path tools/eldenring-resource/Cargo.toml --example inspect -- "$BDT" "$DCX_OFFSET"
```

`inspect` 会逐字节比对容器、事件参数和重建的样条块，包括非零对齐字节和 NaN 的原始位模式。验证分包时，分别检查主包和动作分包的类型引用、骨骼数量、轨道绑定及根运动采样数。
