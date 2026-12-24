//! Game-relative paths on rust-vfs. BHD5/BDT pairs and BND4 binders each
//! expose a read-only root. Opening a member reads only that member.
mod region;

use crate::{
    bhd5::{self, Bhd5Error, Index},
    bnd4::{Binder, Bnd4Error, FileRecord},
    dcx::{Dcx, DcxError},
    regulation::{self, RegulationError},
};
use ::vfs::{FileSystem, SeekAndRead, SeekAndWrite, VfsFileType, VfsMetadata, VfsResult};
pub use ::vfs::{MemoryFS, OverlayFS, PhysicalFS, VfsError, VfsPath, error::VfsErrorKind};
use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet, HashSet},
    io::{self, Cursor, Read},
    ops::Range,
    path::Path,
    sync::Arc,
};

#[derive(Debug, thiserror::Error)]
pub enum FileError {
    #[error(transparent)]
    Vfs(#[from] VfsError),
    #[error("cannot read {path}")]
    Read {
        path: String,
        #[source]
        source: io::Error,
    },
    #[error("{path} exceeds {limit} bytes")]
    Limit { path: String, limit: usize },
    #[error(transparent)]
    Compression(#[from] DcxError),
    #[error(transparent)]
    Binder(#[from] Bnd4Error),
    #[error(transparent)]
    Index(#[from] Bhd5Error),
    #[error(transparent)]
    Regulation(#[from] RegulationError),
    #[error("ambiguous archive path {0}")]
    Duplicate(String),
    #[error("invalid archive path {0}")]
    InvalidPath(String),
    #[error("expected a file name in {0}")]
    Filename(std::path::PathBuf),
}

type Result<T> = std::result::Result<T, FileError>;

/// Bind a single CLI input to its containing directory.
pub fn physical_file(path: &Path) -> Result<VfsPath> {
    let name = path
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or_else(|| FileError::Filename(path.into()))?;
    let root: VfsPath = PhysicalFS::new(path.parent().unwrap_or(Path::new("."))).into();
    Ok(root.join(name)?)
}

/// Read one file as stored. For large containers use VfsPath::open_file
/// and seek to the requested record instead.
pub fn read(path: &VfsPath, limit: usize) -> Result<Vec<u8>> {
    let mut data = vec![];
    path.open_file()?
        .take((limit as u64).saturating_add(1))
        .read_to_end(&mut data)
        .map_err(|source| FileError::Read {
            path: path.as_str().into(),
            source,
        })?;
    if data.len() > limit {
        return Err(FileError::Limit {
            path: path.as_str().into(),
            limit,
        });
    }
    Ok(data)
}

/// Read a resource, decoding its DCX envelope if present.
pub fn read_asset(path: &VfsPath, limit: usize) -> Result<Vec<u8>> {
    unpack(read(path, limit)?, limit)
}

/// Accept a standalone file or a plain record already read from a container.
pub fn unpack(data: Vec<u8>, limit: usize) -> Result<Vec<u8>> {
    Ok(if data.starts_with(b"DCX\0") {
        Dcx::parse(&data)?.unpack(limit)?
    } else {
        data
    })
}

/// Resolve known game paths against a BHD5. Only the index is loaded
/// up front. Missing names are omitted so multiple archives can be overlaid.
pub fn archive(
    index: &VfsPath,
    data: &VfsPath,
    names: &[&str],
    index_limit: usize,
) -> Result<VfsPath> {
    mount_bdt(index, data, names, index_limit, true)
}

/// For consumers that open every file they enumerate. Omit entries with
/// unreadable protection tables and report why a matched set is empty.
pub fn readable_archive(
    index: &VfsPath,
    data: &VfsPath,
    names: &[&str],
    index_limit: usize,
) -> Result<VfsPath> {
    mount_bdt(index, data, names, index_limit, false)
}

fn mount_bdt(
    index: &VfsPath,
    data: &VfsPath,
    names: &[&str],
    index_limit: usize,
    include_unreadable: bool,
) -> Result<VfsPath> {
    let bytes = read(index, index_limit)?;
    let bytes = bhd5::index_bytes(&index.filename(), &bytes)?;
    let index = Index::parse(&bytes)?;
    let mut tree = Archive::new();
    let mut unreadable = None;
    let mut wanted = HashSet::with_capacity(names.len());
    for &name in names {
        let hash = bhd5::path_hash(name);
        if !wanted.insert(hash) {
            return Err(FileError::Duplicate(name.into()));
        }
        if let Some(record) = index.lookup_hash(hash) {
            let protection = match index.aes(record) {
                Ok(None) => BdtProtection::Plain,
                Ok(Some(aes)) => BdtProtection::Aes(aes),
                Err(err) => {
                    let invalid = InvalidProtection::from_error(&err, record);
                    if !include_unreadable {
                        unreadable.get_or_insert(err);
                        continue;
                    }
                    BdtProtection::Invalid(invalid)
                }
            };
            tree.insert(
                name,
                Entry::Bdt {
                    data: data.clone(),
                    record: *record,
                    protection,
                },
            )?;
        }
    }
    if tree.files.is_empty()
        && let Some(err) = unreadable
    {
        return Err(err.into());
    }
    Ok(tree.into())
}

/// Mount a BND4 or BND4.DCX without writing any members to disk.
pub fn binder(path: &VfsPath, limit: usize) -> Result<VfsPath> {
    mount_binder(read_asset(path, limit)?, limit)
}

/// Mount a retail encrypted `regulation.bin` (or an already decrypted DCX/BND4)
/// as a read-only virtual tree of `.param` members.
pub fn regulation(path: &VfsPath, limit: usize) -> Result<VfsPath> {
    let raw = read(path, limit)?;
    let plain = if raw.starts_with(b"DCX\0") || raw.starts_with(b"BND4") {
        raw
    } else {
        regulation::decrypt(&raw)?
    };
    mount_binder(unpack(plain, limit)?, limit)
}

/// Mount an already decoded BND4. Keep the original names in Binder::parse;
/// the virtual tree uses slash-separated, lowercase game paths.
pub fn mount_binder(bytes: Vec<u8>, limit: usize) -> Result<VfsPath> {
    let bytes = Arc::new(bytes);
    let mut tree = Archive::new();
    for member in Binder::parse(&bytes)?.members {
        tree.insert(
            &member.path(),
            Entry::Binder {
                bytes: bytes.clone(),
                record: member.record,
                limit,
            },
        )?;
    }
    Ok(tree.into())
}

#[derive(Debug)]
struct Archive {
    files: BTreeMap<String, Entry>,
    dirs: BTreeMap<String, BTreeSet<String>>,
}

impl Archive {
    fn new() -> Self {
        Self {
            files: BTreeMap::new(),
            dirs: BTreeMap::from([(String::new(), BTreeSet::new())]),
        }
    }

    fn insert(&mut self, path: &str, entry: Entry) -> Result<()> {
        let path = path.replace('\\', "/").to_ascii_lowercase();
        let path = path
            .split_once("interroot_win64/")
            .map_or(path.as_str(), |(_, tail)| tail);
        let mut full = String::new();
        for part in path.split('/').filter(|s| !s.is_empty()) {
            if matches!(part, "." | "..") {
                return Err(FileError::InvalidPath(path.into()));
            }
            if self.files.contains_key(&full) {
                return Err(FileError::Duplicate(full));
            }
            self.dirs
                .entry(full.clone())
                .or_default()
                .insert(part.into());
            full.push('/');
            full.push_str(part);
        }
        if self.dirs.contains_key(&full) || self.files.insert(full.clone(), entry).is_some() {
            return Err(FileError::Duplicate(full));
        }
        Ok(())
    }
}

#[derive(Debug)]
enum BdtProtection {
    Plain,
    Aes(bhd5::AesKey),
    Invalid(InvalidProtection),
}

#[derive(Debug, Clone, Copy)]
enum InvalidProtection {
    Metadata { hash: u64, offset: u64 },
    MetadataRange {
        hash: u64,
        offset: u64,
        start: i64,
        end: i64,
    },
}

impl InvalidProtection {
    fn from_error(err: &Bhd5Error, record: &bhd5::FileRecord) -> Self {
        match *err {
            Bhd5Error::Metadata { hash, offset } => Self::Metadata { hash, offset },
            Bhd5Error::MetadataRange {
                hash,
                offset,
                start,
                end,
            } => Self::MetadataRange {
                hash,
                offset,
                start,
                end,
            },
            _ => Self::Metadata {
                hash: record.path_hash,
                offset: record.protected_data_offset,
            },
        }
    }

    fn into_error(self) -> Bhd5Error {
        match self {
            Self::Metadata { hash, offset } => Bhd5Error::Metadata { hash, offset },
            Self::MetadataRange {
                hash,
                offset,
                start,
                end,
            } => Bhd5Error::MetadataRange {
                hash,
                offset,
                start,
                end,
            },
        }
    }
}

#[derive(Debug)]
enum Entry {
    Binder {
        bytes: Arc<Vec<u8>>,
        record: FileRecord,
        limit: usize,
    },
    Bdt {
        data: VfsPath,
        record: bhd5::FileRecord,
        protection: BdtProtection,
    },
}

impl Entry {
    fn len(&self) -> u64 {
        match self {
            Self::Binder { record, .. } => record.unpacked_size,
            Self::Bdt { record, .. } => record.read_size().into(),
        }
    }

    fn open(&self) -> VfsResult<Box<dyn SeekAndRead + Send>> {
        match self {
            Self::Bdt {
                data,
                record,
                protection,
            } => {
                let aes = match protection {
                    BdtProtection::Plain => None,
                    BdtProtection::Aes(key) => Some(key.clone()),
                    BdtProtection::Invalid(err) => {
                        return Err(io::Error::new(
                            io::ErrorKind::InvalidData,
                            err.into_error(),
                        )
                        .into());
                    }
                };
                let data_len = data.metadata()?.len;
                let range = if aes.is_some() {
                    record
                        .stored_range(data_len)
                        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
                    record.offset..record.offset + u64::from(record.read_size())
                } else {
                    record
                        .plain_range(data_len)
                        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?
                };
                Ok(Box::new(region::Region::new(
                    data.open_file()?,
                    range,
                    aes,
                )?))
            }
            Self::Binder {
                bytes,
                record,
                limit,
            } => {
                // Binder::parse checked this range against the same bytes.
                let start = record.data_offset as usize;
                let range = start..start + record.stored_size as usize;
                let data = record
                    .unpack(&bytes[range.clone()], *limit)
                    .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
                Ok(match data {
                    Cow::Borrowed(_) => Box::new(Cursor::new(Slice {
                        bytes: bytes.clone(),
                        range,
                    })),
                    Cow::Owned(bytes) => Box::new(Cursor::new(bytes)),
                })
            }
        }
    }
}

// Cursor owns a view, so uncompressed members need no second buffer and
// remain readable after the path and the rest of the mount are dropped.
struct Slice {
    bytes: Arc<Vec<u8>>,
    range: Range<usize>,
}

impl AsRef<[u8]> for Slice {
    fn as_ref(&self) -> &[u8] {
        &self.bytes[self.range.clone()]
    }
}

impl FileSystem for Archive {
    fn read_dir(&self, path: &str) -> VfsResult<Box<dyn Iterator<Item = String> + Send>> {
        let entries = self
            .dirs
            .get(&path.to_ascii_lowercase())
            .ok_or(VfsErrorKind::FileNotFound)?;
        Ok(Box::new(entries.clone().into_iter()))
    }

    fn open_file(&self, path: &str) -> VfsResult<Box<dyn SeekAndRead + Send>> {
        self.files
            .get(&path.to_ascii_lowercase())
            .ok_or(VfsErrorKind::FileNotFound)?
            .open()
    }

    fn metadata(&self, path: &str) -> VfsResult<VfsMetadata> {
        let path = path.to_ascii_lowercase();
        let (file_type, len) = if let Some(file) = self.files.get(&path) {
            (VfsFileType::File, file.len())
        } else if self.dirs.contains_key(&path) {
            (VfsFileType::Directory, 0)
        } else {
            return Err(VfsErrorKind::FileNotFound.into());
        };
        Ok(VfsMetadata {
            file_type,
            len,
            created: None,
            modified: None,
            accessed: None,
        })
    }

    fn exists(&self, path: &str) -> VfsResult<bool> {
        let path = path.to_ascii_lowercase();
        Ok(self.files.contains_key(&path) || self.dirs.contains_key(&path))
    }

    fn create_dir(&self, _: &str) -> VfsResult<()> {
        Err(VfsErrorKind::NotSupported.into())
    }
    fn create_file(&self, _: &str) -> VfsResult<Box<dyn SeekAndWrite + Send>> {
        Err(VfsErrorKind::NotSupported.into())
    }
    fn append_file(&self, _: &str) -> VfsResult<Box<dyn SeekAndWrite + Send>> {
        Err(VfsErrorKind::NotSupported.into())
    }
    fn remove_file(&self, _: &str) -> VfsResult<()> {
        Err(VfsErrorKind::NotSupported.into())
    }
    fn remove_dir(&self, _: &str) -> VfsResult<()> {
        Err(VfsErrorKind::NotSupported.into())
    }
}
