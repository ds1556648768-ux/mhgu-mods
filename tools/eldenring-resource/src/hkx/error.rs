//! Failure modes of the tagfile, reflection tables and animation object graph.
use crate::LayoutError;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum HkxError {
    #[error(transparent)]
    Layout(#[from] LayoutError),
    #[error(transparent)]
    Binary(#[from] binrw::Error),
    #[error("invalid UTF-8 in HKX string")]
    Utf8(#[from] std::str::Utf8Error),
    #[error("excessive HKX nesting at {offset:#x}")]
    Nesting { offset: u64 },
    #[error("invalid HKX section length {size} at {offset:#x}")]
    SectionSize { offset: u64, size: u32 },
    #[error("missing HKX section {}", String::from_utf8_lossy(.0))]
    MissingSection([u8; 4]),
    #[error("expected a leaf section at {offset:#x}")]
    ExpectedLeaf { offset: u64 },
    #[error("HKX section at {offset:#x} changed size from {expected} to {actual}")]
    SectionSizeChanged {
        offset: u64,
        expected: usize,
        actual: u64,
    },
    #[error("expected {expected}, got {}", String::from_utf8_lossy(.actual))]
    RootTag {
        expected: &'static str,
        actual: [u8; 4],
    },
    #[error("unsupported Havok SDK version {}", String::from_utf8_lossy(.0))]
    UnsupportedVersion([u8; 8]),
    #[error("expected exactly one TYPE or TCRF section")]
    TypeSource,
    #[error("missing HKX compendium {id:#x}")]
    MissingCompendium { id: u64 },
    #[error("invalid TNA1 count {0}")]
    TypeCount(usize),
    #[error("invalid {table} index {index}")]
    TypeIndex { table: &'static str, index: usize },
    #[error("invalid field in type {owner}: name index {name}, type index {field_type}")]
    Field {
        owner: usize,
        name: u32,
        field_type: u32,
    },
    #[error("missing or zero size for type {index}")]
    Stride { index: usize },
    #[error("cyclic HKX inheritance at type {index}")]
    InheritanceCycle { index: usize },
    #[error("missing ITEM null slot")]
    NullItem,
    #[error("invalid data for ITEM {index} ({class})")]
    ItemData {
        index: usize,
        class: String,
        #[source]
        source: LayoutError,
    },
    #[error("bad PTCH reference {target} at {offset:#x}")]
    Patch { target: u64, offset: u32 },
    #[error("invalid ITEM reference {0}")]
    ItemReference(u64),
    #[error("ITEM {id} expected {expected}, found {actual}")]
    Class {
        id: u64,
        expected: &'static str,
        actual: String,
    },
    #[error("ITEM {id} expected {count} × {stride} bytes, found {size}")]
    ArraySize {
        id: u64,
        count: usize,
        stride: usize,
        size: usize,
    },
    #[error("unterminated string at ITEM {0}")]
    UnterminatedString(u64),
    #[error("missing hkaAnimationContainer")]
    MissingContainer,
    #[error("multiple animation containers")]
    MultipleContainers,
    #[error("binding refers to missing animation ITEM {0}")]
    UnresolvedAnimation(u64),
    #[error("animation ITEM {id} has {tracks} transform tracks but {bindings} bindings")]
    BindingCount {
        id: u64,
        tracks: u32,
        bindings: usize,
    },
    #[error(
        "skeleton ITEM {id} has {bones} bones, {parents} parent indices and {poses} reference transforms"
    )]
    SkeletonSize {
        id: u64,
        bones: usize,
        parents: usize,
        poses: usize,
    },
    #[error("skeleton ITEM {id} bone {bone} has invalid parent {parent}")]
    BoneParent { id: u64, bone: usize, parent: i16 },
    #[error(
        "animation ITEM {item} declares {count} blocks but has {transforms} transform offsets and {floats} float offsets"
    )]
    BlockCount {
        item: u64,
        count: u32,
        transforms: usize,
        floats: usize,
    },
    #[error("invalid spline block offsets in ITEM {0}")]
    BlockOffsets(u64),
}
