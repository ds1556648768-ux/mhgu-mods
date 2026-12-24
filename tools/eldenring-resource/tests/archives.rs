use binrw::BinWrite;
use eldenring_resource::{
    Error, LayoutError,
    bhd5::{Bhd5Error, FileRange, Index, index_bytes, path_hash},
    bnd4::{Binder, Bnd4Error},
    dcx::{Dcx, DcxError, Header},
};
use flate2::{Compression, write::ZlibEncoder};
use std::io::{Cursor, Write};

fn dcx(codec: [u8; 4], packed: &[u8], size: u32) -> Vec<u8> {
    let h = Header {
        version: 0x11000,
        dcs_offset: 24,
        dcp_offset: 36,
        dca_offset: 68,
        payload_offset: 76,
        packed_size: packed.len() as u32,
        unpacked_size: size,
        codec,
        dcp_size: 32,
        level: 6,
        unknown_31: [3, 2, 1],
        unknown_34: 42,
        unknown_38: 0xdeadbeef,
        unknown_3c: 33,
        flags: 0x10100,
        dca_size: 8,
    };
    let mut cursor = Cursor::new(Vec::new());
    h.write_be(&mut cursor).unwrap();
    let mut bytes = cursor.into_inner();
    bytes.extend_from_slice(packed);
    bytes.extend_from_slice(&[0xcc, 0xdd]);
    bytes
}

#[test]
fn dcx_preserves_the_stream_and_enforces_size_limit() {
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::fast());
    encoder.write_all(b"BND4").unwrap();
    let packed = encoder.finish().unwrap();
    let bytes = dcx(*b"DFLT", &packed, 4);
    assert_eq!(&bytes[0x38..0x3c], &[0xde, 0xad, 0xbe, 0xef]);
    let d = Dcx::parse(&bytes).unwrap();
    let truncated = dcx(*b"DFLT", &packed[..packed.len() - 1], 4);
    assert!(Dcx::parse(&truncated).unwrap().unpack(4).is_err());
    assert_eq!(d.trailing, [0xcc, 0xdd]);
    assert_eq!(d.unpack(4).unwrap(), b"BND4");
    assert!(matches!(
        d.unpack(3),
        Err(DcxError::SizeLimit { size: 4, limit: 3 })
    ));
    assert_eq!(d.to_bytes().unwrap(), bytes);
    assert!(
        Dcx::parse(&dcx(*b"DFLT", &packed, 3))
            .unwrap()
            .unpack(4)
            .is_err()
    );
    assert!(Dcx::parse(&bytes[..bytes.len() - 3]).is_err());
}

#[test]
fn dcx_reads_uncompressed_kraken_block_and_keeps_unknown_codec() {
    let bytes = dcx(*b"KRAK", b"\x4c\x06TAE ", 4);
    assert_eq!(Dcx::parse(&bytes).unwrap().unpack(4).unwrap(), b"TAE ");
    let bytes = dcx(*b"TEST", b"raw", 10);
    let file = Dcx::parse(&bytes).unwrap();
    assert!(matches!(file.unpack(10),Err(DcxError::UnsupportedCodec(codec)) if codec==*b"TEST"));
    assert_eq!(file.to_bytes().unwrap(), bytes);
}

fn binder() -> Vec<u8> {
    let mut x = vec![0; 0x96];
    x[..4].copy_from_slice(b"BND4");
    x[4] = 0x7e;
    x[10] = 1;
    x[12] = 1;
    x[16] = 64;
    x[32] = 36;
    x[40] = 0x88;
    x[48..52].copy_from_slice(&[1, 0x74, 4, 0xfa]);
    x[56] = 0x68;
    x[64..72].copy_from_slice(&[0x40, 3, 2, 1, 0xff, 0xff, 0xff, 0xff]);
    x[72] = 4;
    x[80] = 4;
    x[88] = 0x90;
    x[92] = 42;
    x[96] = 0x64;
    x[100] = b'a';
    x[0x68] = 0x80;
    x[0x70] = 1;
    x[0x74..0x78].copy_from_slice(&[16, 8, 8, 0]);
    x[0x78] = 1;
    x[0x80] = 9;
    x[0x88..0x90].fill(0xaa);
    x[0x90..].copy_from_slice(b"TAE \xfe\xad");
    x
}

#[test]
fn binder_round_trip_includes_nonzero_gaps_and_path_index() {
    let mut x = binder();
    let mut b = Binder::parse(&x).unwrap();
    assert_eq!(b.members[0].path(), "a");
    assert_eq!(&*b.members[0].unpack(4).unwrap(), b"TAE ");
    assert_eq!(b.members[0].record.unknown_01, [3, 2, 1]);
    assert_eq!(b.hashes.as_ref().unwrap().entries[0].hash, 9);
    assert_eq!(b.gaps[0].bytes, [0xaa; 8]);
    assert_eq!(b.to_bytes().unwrap(), x);
    b.header.unknown_33 = 7;
    let rebuilt = b.to_bytes().unwrap();
    x[51] = 7;
    assert_eq!(rebuilt, x);
}

#[test]
fn binder_rejects_bad_hash_member_and_unbounded_counts() {
    for (offset, value) in [
        (0x84, 1),
        (0x78, 2),
        (0x58, 0x40),
        (0x60, 0x88),
        (15, 0xff),
        (79, 0xff),
    ] {
        let mut bytes = binder();
        bytes[offset] = value;
        assert!(Binder::parse(&bytes).is_err(), "offset {offset:#x}");
    }
}

#[test]
fn cross_format_result_retains_the_failing_stage() {
    fn unpack(bytes: &[u8]) -> eldenring_resource::Result<usize> {
        let data = Dcx::parse(bytes)?.unpack(1024)?;
        Ok(Binder::parse(&data)?.members.len())
    }
    fn assert_public_error<T: std::error::Error + Send + Sync + 'static>() {}
    assert_public_error::<Error>();
    assert!(matches!(
        unpack(&[]),
        Err(Error::Dcx(DcxError::Layout(LayoutError::OutOfBounds {
            offset: 0,
            size: 76,
            len: 0
        })))
    ));
    let mut bytes = binder();
    bytes[0x84] = 1;
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::fast());
    encoder.write_all(&bytes).unwrap();
    let input = dcx(*b"DFLT", &encoder.finish().unwrap(), bytes.len() as u32);
    assert!(matches!(
        unpack(&input),
        Err(Error::Bnd4(Bnd4Error::HashIndex(1)))
    ));
}

#[test]
fn compressed_member_preserves_the_id_and_codec_failure() {
    use std::error::Error as _;
    let mut bytes = binder();
    bytes[0x40] = 0xc0;
    bytes[0x90..0x94].copy_from_slice(b"DCX\0");
    let b = Binder::parse(&bytes).unwrap();
    let err = b.members[0].unpack(4).unwrap_err();
    assert!(matches!(err, Bnd4Error::Compression { id: 42, .. }));
    assert!(matches!(
        err.source().and_then(|e| e.downcast_ref::<DcxError>()),
        Some(DcxError::Layout(LayoutError::OutOfBounds {
            size: 76,
            len: 4,
            ..
        }))
    ));
}

#[test]
fn record_errors_retain_binary_causes_and_byte_ranges() {
    use std::error::Error as _;
    let mut data = binder();
    data[0] = 0;
    let err = Binder::parse(&data).unwrap_err();
    assert!(matches!(
        err,
        Bnd4Error::Layout(LayoutError::Read { offset: 0, .. })
    ));
    assert!(err.source().is_some_and(|e| e.is::<binrw::Error>()));
    data[0] = b'B';
    data[0x60] = 0x44;
    assert!(matches!(
        Binder::parse(&data),
        Err(Bnd4Error::Layout(LayoutError::Overlap {
            offset: 0x44,
            start: 0x40,
            ..
        }))
    ));
    data[0x60] = 0x64;
    let mut b = Binder::parse(&data).unwrap();
    b.members[0].record.data_offset = 0x95;
    assert!(matches!(
        b.to_bytes(),
        Err(Bnd4Error::Layout(LayoutError::Write { offset: 0x95, .. }))
    ));
}

fn directory(entries: &[(&str, &[u8], Option<u64>)]) -> Vec<u8> {
    let mut b = binder()[..64].to_vec();
    b[12..16].copy_from_slice(&(entries.len() as u32).to_le_bytes());
    b[50] = 0;
    b[56..64].fill(0);
    b.resize(64 + entries.len() * 36, 0);
    for (i, (path, _, _)) in entries.iter().enumerate() {
        let at = 64 + 36 * i;
        let offset = (b.len() as u32).to_le_bytes();
        b[at + 32..at + 36].copy_from_slice(&offset);
        b.extend(path.encode_utf16().chain([0]).flat_map(u16::to_le_bytes));
    }
    let start = (b.len() as u64).to_le_bytes();
    b[40..48].copy_from_slice(&start);
    for (i, (_, data, size)) in entries.iter().enumerate() {
        let at = 64 + 36 * i;
        let offset = (b.len() as u32).to_le_bytes();
        b[at] = if size.is_some() { 0xc0 } else { 0x40 };
        b[at + 8..at + 16].copy_from_slice(&(data.len() as u64).to_le_bytes());
        b[at + 16..at + 24].copy_from_slice(&size.unwrap_or(data.len() as u64).to_le_bytes());
        b[at + 24..at + 28].copy_from_slice(&offset);
        b[at + 28..at + 32].copy_from_slice(&(i as i32).to_le_bytes());
        b.extend_from_slice(data);
    }
    b
}

#[test]
fn virtual_binder_reads_distinct_members_and_defers_unrelated_failures() {
    use eldenring_resource::vfs::{self, MemoryFS, VfsPath};
    use std::io::{Read, Seek, SeekFrom};
    let mut compressed = ZlibEncoder::new(Vec::new(), Compression::fast());
    compressed.write_all(b"second").unwrap();
    let bnd = directory(&[
        (r"N:\GR\data\INTERROOT_win64\Chr\One\A.HKX", b"first", None),
        ("chr/two/a.hkx", &compressed.finish().unwrap(), Some(6)),
        ("chr/bad.hkx", b"DCX\0", Some(4)),
    ]);
    let mut outer = ZlibEncoder::new(Vec::new(), Compression::fast());
    outer.write_all(&bnd).unwrap();
    let root: VfsPath = MemoryFS::new().into();
    let path = root.join("player.anibnd.dcx").unwrap();
    path.create_file()
        .unwrap()
        .write_all(&dcx(*b"DFLT", &outer.finish().unwrap(), bnd.len() as u32))
        .unwrap();
    let tree = vfs::binder(&path, 4096).unwrap();
    let chr = tree.join("chr").unwrap();
    assert!(chr.is_dir().unwrap());
    assert_eq!(
        chr.read_dir()
            .unwrap()
            .map(|p| p.filename())
            .collect::<Vec<_>>(),
        ["bad.hkx", "one", "two"]
    );
    let a = chr.join("ONE/a.hkx").unwrap();
    let b = chr.join("two/A.HKX").unwrap();
    assert_eq!(b.metadata().unwrap().len, 6);
    assert_eq!(vfs::read_asset(&b, 6).unwrap(), b"second");
    assert!(matches!(
        vfs::read(&a, 4),
        Err(vfs::FileError::Limit { limit: 4, .. })
    ));
    assert!(chr.join("bad.hkx").unwrap().open_file().is_err());
    assert!(!chr.join("absent.hkx").unwrap().exists().unwrap());
    assert!(a.remove_file().is_err());
    let mut cursor = a.open_file().unwrap();
    drop((a, b, chr, tree));
    cursor.seek(SeekFrom::Start(1)).unwrap();
    let mut tail = vec![];
    cursor.read_to_end(&mut tail).unwrap();
    assert_eq!(tail, b"irst");
}

#[test]
fn overlay_shadows_only_the_selected_resource_and_supports_dcx_in_a_member() {
    use eldenring_resource::vfs::{self, MemoryFS, OverlayFS, VfsPath};
    let inner = dcx(*b"KRAK", b"\x4c\x06TAE ", 4);
    let base = vfs::mount_binder(
        directory(&[
            ("chr/clip.hkx", b"base", None),
            ("chr/a.tae.dcx", &inner, None),
        ]),
        4096,
    )
    .unwrap();
    let upper: VfsPath = MemoryFS::new().into();
    upper.join("chr").unwrap().create_dir().unwrap();
    upper
        .join("chr/clip.hkx")
        .unwrap()
        .create_file()
        .unwrap()
        .write_all(b"override")
        .unwrap();
    let root: VfsPath = OverlayFS::new(&[upper, base.clone()]).into();
    assert_eq!(
        vfs::read_asset(&root.join("chr/clip.hkx").unwrap(), 4096).unwrap(),
        b"override"
    );
    assert_eq!(
        vfs::read_asset(&base.join("chr/clip.hkx").unwrap(), 4096).unwrap(),
        b"base"
    );
    assert_eq!(
        vfs::read_asset(&root.join("chr/a.tae.dcx").unwrap(), 4096).unwrap(),
        b"TAE "
    );
    assert_eq!(root.join("chr").unwrap().read_dir().unwrap().count(), 2);
}

#[test]
fn virtual_paths_cannot_escape_the_binder_or_hide_a_sibling() {
    use eldenring_resource::vfs::{self, FileError};
    assert!(matches!(
        vfs::mount_binder(directory(&[("../other", b"x", None)]), 4096),
        Err(FileError::InvalidPath(_))
    ));
    let aliases = directory(&[(r"CHR\A", b"x", None), ("chr/a", b"y", None)]);
    assert!(matches!(
        vfs::mount_binder(aliases, 4096),
        Err(FileError::Duplicate(_))
    ));
}

const PLAYER: &str = "chr/c0000.anibnd.dcx";

// Two buckets. The file table starts after eight unknown bytes and an
// auxiliary block follows the records. The BDT starts with a separate file.
fn bhd(offset: u64, size: u32) -> Vec<u8> {
    let mut out = Cursor::new(vec![0xa5; 0x98]);
    out.write_all(b"BHD5\xff\x19\x13\x27").unwrap();
    [7u32, 0x98, 2, 0x20, 3].write_le(&mut out).unwrap();
    out.write_all(b"x\0y\xbc").unwrap();
    [1u32, 0x38, 1, 0x60].write_le(&mut out).unwrap();
    out.set_position(0x38);
    0x40e1_3950_3932_7096u64.write_le(&mut out).unwrap();
    [8u32, 4].write_le(&mut out).unwrap();
    [0u64, 0, 0].write_le(&mut out).unwrap();
    0xb5d7_9fd7_8638_3451u64.write_le(&mut out).unwrap();
    [size.next_multiple_of(16), size]
        .write_le(&mut out)
        .unwrap();
    [offset, 0x90, 0].write_le(&mut out).unwrap();
    out.into_inner()
}

#[test]
fn plain_index_keeps_unknown_fields_and_64_bit_offsets() {
    let offset = (1u64 << 32) + 64;
    let mut bytes = bhd(offset, 13);
    let mut index = Index::parse(&bytes).unwrap();
    assert_eq!(index.header.unknown_06, [0x13, 0x27]);
    assert_eq!(index.salt, b"x\0y");
    assert_eq!(index.gaps[0].bytes, [0xbc]);
    assert_eq!(index.gaps[2].bytes, [0xa5; 16]);
    let file = index.files().last().unwrap();
    assert_eq!(file.path_hash, path_hash(r"\CHR\C0000.ANIBND.DCX"));
    assert_eq!(file.metadata_offset, 0x90);
    assert_eq!(file.plain_range(offset + 16).unwrap(), offset..offset + 13);
    assert_eq!(index.to_bytes().unwrap(), bytes);
    index.header.unknown_05 = 34;
    let rebuilt = index.to_bytes().unwrap();
    bytes[5] = 34;
    assert_eq!(rebuilt, bytes);
}

#[test]
fn index_format_is_selected_by_magic_then_archive_name() {
    let bytes = bhd(8, 13);
    for name in ["Data3.bhd", "Data0.bhd", "DLC.bhd", "sd/sd.bhd", "custom"] {
        assert!(matches!(
            index_bytes(name, &bytes).unwrap(),
            std::borrow::Cow::Borrowed(_)
        ));
    }
    assert!(matches!(
        index_bytes("custom.bhd", &[0; 256]),
        Err(Bhd5Error::NotPlain)
    ));
    assert!(matches!(
        index_bytes(r"Game\DATA3.BHD", &[0; 257]),
        Err(Bhd5Error::BlockLength(257))
    ));
    for name in [
        "Data0.bhd",
        "Data1.bhd",
        "Data2.bhd",
        "dir/Data3.bhd",
        "DLC.bhd",
        "sd/sd.bhd",
        "sd/sd_dlc02.bhd",
    ] {
        assert!(
            matches!(index_bytes(name, &[0; 256]), Err(Bhd5Error::InvalidBlock(0))),
            "{name}"
        );
    }
}

#[test]
fn bucket_lookup_checks_membership_and_uniqueness() {
    let mut bytes = bhd(8, 13);
    let index = Index::parse(&bytes).unwrap();
    assert_eq!(index.lookup(r"\CHR\C0000.ANIBND.DCX").unwrap().size, 13);
    assert_eq!(index.lookup_hash(path_hash("/chr/next")).unwrap().size, 4);
    assert!(index.lookup("missing").is_none());
    bytes[0x60] ^= 1;
    assert!(matches!(
        Index::parse(&bytes),
        Err(Bhd5Error::Bucket {
            expected: 0,
            actual: 1,
            ..
        })
    ));
    bytes[0x20] = 2;
    bytes[0x28] = 0;
    bytes.copy_within(0x38..0x40, 0x60);
    assert!(matches!(Index::parse(&bytes), Err(Bhd5Error::Duplicate(_))));
    bytes[0x10] = 0;
    let empty = Index::parse(&bytes).unwrap();
    assert!(empty.lookup(PLAYER).is_none());
    assert_eq!(empty.to_bytes().unwrap(), bytes);
}

#[test]
fn path_dictionary_keeps_candidates_and_ignores_unrelated_archives() {
    let bytes = bhd(8, 13);
    let index = Index::parse(&bytes).unwrap();
    let names = index.resolve_names(
        "\u{feff}#Data0\r\n/parts/unrelated\r\n#data3\r\n  /chr/next  \n/chr/next\nCHR\\NEXT\n\n",
    );
    assert_eq!(names.len(), 1);
    assert_eq!(
        names[&path_hash("chr/next")]
            .iter()
            .copied()
            .collect::<Vec<_>>(),
        ["/chr/next", r"CHR\NEXT"]
    );
    assert!(!names.contains_key(&path_hash(PLAYER)));
}

#[test]
fn directory_length_excludes_trailing_bytes_and_bounds_all_records() {
    let mut bytes = bhd(8, 13);
    bytes[12] = 0x99;
    assert!(matches!(
        Index::parse(&bytes),
        Err(Bhd5Error::DirectorySize { .. })
    ));
    bytes[12] = 0x80; // File table would end at 0x88.
    assert!(Index::parse(&bytes).is_err());
    bytes[12] = 0x90;
    let index = Index::parse(&bytes).unwrap();
    assert_eq!(index.gaps.last().unwrap().offset, 0x90);
    assert_eq!(index.to_bytes().unwrap(), bytes);
    assert!(matches!(
        index.metadata(index.lookup(PLAYER).unwrap()),
        Err(Bhd5Error::Metadata { .. })
    ));
}

fn index_with_metadata() -> Vec<u8> {
    let mut bytes = bhd(8, 30);
    bytes.truncate(0x90);
    bytes.extend_from_slice(&[0x37; 32]);
    bytes.extend_from_slice(&3u32.to_le_bytes());
    for value in [0i64, 3, -1, -1, 17, 29] {
        bytes.extend_from_slice(&value.to_le_bytes());
    }
    let protected = bytes.len() as u64;
    bytes[0x80..0x88].copy_from_slice(&protected.to_le_bytes());
    bytes.extend_from_slice(&[0x45; 16]);
    bytes.extend_from_slice(&2u32.to_le_bytes());
    for value in [0i64, 16, -1, -1] {
        bytes.extend_from_slice(&value.to_le_bytes());
    }
    let size = bytes.len() as u32;
    bytes[12..16].copy_from_slice(&size.to_le_bytes());
    bytes
}

#[test]
fn metadata_retains_disabled_slots_and_uses_member_relative_ranges() {
    let bytes = index_with_metadata();
    let index = Index::parse(&bytes).unwrap();
    let file = index.lookup(PLAYER).unwrap();
    let info = index.metadata(file).unwrap();
    assert_eq!(info.digest, Some([0x37; 32]));
    assert_eq!(info.hash_ranges[0], FileRange { start: 0, end: 3 });
    assert!(info.hash_ranges[1].disabled());
    assert_eq!(info.hash_ranges[2], FileRange { start: 17, end: 29 });
    assert_eq!(info.protected_ranges[0], FileRange { start: 0, end: 16 });
    assert!(info.protected_ranges[1].disabled());
    assert_eq!(file.stored_range(40).unwrap(), 8..40);
    assert!(file.stored_range(39).is_err());
    assert!(matches!(file.plain_range(40), Err(Bhd5Error::Protected(_))));
    assert_eq!(index.to_bytes().unwrap(), bytes);
}

#[test]
fn malformed_metadata_cannot_consume_neighbors_or_block_siblings() {
    for (offset, value) in [
        (0x78, u64::MAX),        // out of bounds
        (0x78, 0x60),            // inside a file record
        (0x80, 0x90),            // aliases the hash table
        (0xb0, 4),               // count would extend into the next table
        (0xf4, u32::MAX as u64), // excessive count
        (0xb4, 4),               // inverted
        (0xbc, 33),              // beyond the member
        (0xc4, 0),               // half-disabled
        (0xd4, 2),               // overlaps the previous enabled range
        (0xf8, 1),               // unaligned protection range
    ] {
        let mut bytes = index_with_metadata();
        bytes[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
        let index = Index::parse(&bytes).unwrap();
        assert!(
            index.metadata(index.lookup(PLAYER).unwrap()).is_err(),
            "{offset:#x}"
        );
        let sibling = index.lookup("chr/next").unwrap();
        assert!(index.metadata(sibling).unwrap().digest.is_none());
        assert_eq!(sibling.plain_range(4).unwrap(), 0..4);
    }
}

#[test]
fn omitted_logical_size_uses_stored_length_in_directory_and_reader() {
    use eldenring_resource::vfs::{self, MemoryFS, VfsPath};
    let root: VfsPath = MemoryFS::new().into();
    let index = root.join("Data3.bhd").unwrap();
    let data = root.join("Data3.bdt").unwrap();
    let mut bytes = bhd(8, 7);
    bytes[0x6c..0x70].fill(0);
    let directory = Index::parse(&bytes).unwrap();
    let entry = directory.lookup(PLAYER).unwrap();
    assert_eq!((entry.size, entry.read_size()), (0, 16));
    assert!(entry.plain_range(23).is_err());
    assert_eq!(directory.to_bytes().unwrap(), bytes);
    index.create_file().unwrap().write_all(&bytes).unwrap();
    data.create_file()
        .unwrap()
        .write_all(b"next----0123456789abcdefend")
        .unwrap();
    let tree = vfs::archive(&index, &data, &[PLAYER], 4096).unwrap();
    let member = tree.join(PLAYER).unwrap();
    assert_eq!(member.metadata().unwrap().len, 16);
    assert_eq!(vfs::read(&member, 16).unwrap(), b"0123456789abcdef");
}

#[test]
fn plain_index_distinguishes_invalid_data_and_unsupported_entries() {
    assert!(matches!(Index::parse(b"other"), Err(Bhd5Error::NotPlain)));
    let mut bytes = bhd(u64::MAX, 16);
    bytes[0x80] = 0x90;
    let index = Index::parse(&bytes).unwrap();
    let mut file = index.buckets[1].files[0];
    assert!(matches!(file.plain_range(20), Err(Bhd5Error::Protected(_))));
    file.protected_data_offset = 0;
    assert!(matches!(
        file.plain_range(u64::MAX),
        Err(Bhd5Error::Range { .. })
    ));
    bytes[0x2c] = 0x38;
    assert!(matches!(
        Index::parse(&bytes),
        Err(Bhd5Error::Layout(LayoutError::Overlap { .. }))
    ));
}

#[test]
fn corrupt_protection_metadata_does_not_block_opening_plain_siblings() {
    use eldenring_resource::vfs::{self, MemoryFS, VfsErrorKind, VfsPath};
    let root: VfsPath = MemoryFS::new().into();
    let index = root.join("Data3.bhd").unwrap();
    let data = root.join("Data3.bdt").unwrap();
    let mut bytes = bhd(8, 4);
    bytes[0x80] = 0x90;
    index.create_file().unwrap().write_all(&bytes).unwrap();
    data.create_file()
        .unwrap()
        .write_all(b"next----test")
        .unwrap();
    let tree = vfs::archive(&index, &data, &[PLAYER, "chr/next"], 4096).unwrap();
    assert_eq!(
        tree.join("chr/next").unwrap().read_to_string().unwrap(),
        "next"
    );
    let err = tree.join(PLAYER).unwrap().open_file().err().unwrap();
    let VfsErrorKind::IoError(source) = err.kind() else {
        panic!("{err}")
    };
    assert!(matches!(
        source.get_ref().unwrap().downcast_ref::<Bhd5Error>(),
        Some(Bhd5Error::Metadata { .. })
    ));
    let readable = vfs::readable_archive(&index, &data, &[PLAYER, "chr/next"], 4096).unwrap();
    assert!(!readable.join(PLAYER).unwrap().exists().unwrap());
    assert_eq!(
        readable.join("chr/next").unwrap().read_to_string().unwrap(),
        "next"
    );
    assert!(matches!(
        vfs::readable_archive(&index, &data, &[PLAYER, "missing"], 4096),
        Err(vfs::FileError::Index(Bhd5Error::Metadata { .. }))
    ));
}

fn encrypt_aes_ecb(key: &[u8; 16], data: &mut [u8], ranges: &[(i64, i64)]) {
    use openssl::symm::{Cipher, Crypter, Mode};
    for &(start, end) in ranges {
        if (start, end) == (-1, -1) || start == end {
            continue;
        }
        let slice = &mut data[start as usize..end as usize];
        let mut crypter = Crypter::new(Cipher::aes_128_ecb(), Mode::Encrypt, key, None).unwrap();
        crypter.pad(false);
        let mut out = vec![0u8; slice.len() + 16];
        let n = crypter.update(slice, &mut out).unwrap();
        let tail = crypter.finalize(&mut out[n..]).unwrap();
        assert_eq!(n + tail, slice.len());
        slice.copy_from_slice(&out[..slice.len()]);
    }
}

fn bhd_with_aes(offset: u64, size: u32, padded_size: u32, key: &[u8; 16], ranges: &[(i64, i64)]) -> Vec<u8> {
    let mut bytes = bhd(offset, padded_size);
    bytes[0x68..0x6c].copy_from_slice(&padded_size.to_le_bytes());
    bytes[0x6c..0x70].copy_from_slice(&size.to_le_bytes());
    bytes[0x78..0x80].fill(0);
    bytes.truncate(0x90);
    let aes_offset = bytes.len() as u64;
    bytes[0x80..0x88].copy_from_slice(&aes_offset.to_le_bytes());
    bytes.extend_from_slice(key);
    bytes.extend_from_slice(&(ranges.len() as u32).to_le_bytes());
    for &(start, end) in ranges {
        bytes.extend_from_slice(&start.to_le_bytes());
        bytes.extend_from_slice(&end.to_le_bytes());
    }
    let dir_size = bytes.len() as u32;
    bytes[12..16].copy_from_slice(&dir_size.to_le_bytes());
    bytes
}

#[test]
fn encrypted_bdt_members_decrypt_ranges_with_random_seeks_and_nested_binders() {
    use eldenring_resource::vfs::{self, MemoryFS, VfsPath};
    use std::io::{Read, Seek, SeekFrom};

    let key = *b"0123456789abcdef";
    let inner = directory(&[("a/clip.hkx", b"player-clip-data", None)]);
    let mut compressed = ZlibEncoder::new(Vec::new(), Compression::fast());
    compressed.write_all(&inner).unwrap();
    let payload = dcx(*b"DFLT", &compressed.finish().unwrap(), inner.len() as u32);
    let logical_size = payload.len() as u32;
    let padded_size = logical_size.next_multiple_of(16);
    assert!(padded_size >= 64);

    // Encrypt two disjoint 16-byte-aligned ranges (including the final padded block)
    // with an unencrypted middle section and a disabled (-1, -1) slot.
    let ranges = [(0, 16), (-1, -1), (32, i64::from(padded_size))];
    let mut stored = payload.clone();
    stored.resize(padded_size as usize, 0xee);
    encrypt_aes_ecb(&key, &mut stored, &ranges);
    assert_ne!(&stored[..16], &payload[..16]);
    assert_eq!(&stored[16..32], &payload[16..32]);

    let index_bytes = bhd_with_aes(8, logical_size, padded_size, &key, &ranges);
    let parsed = Index::parse(&index_bytes).unwrap();
    let entry = parsed.lookup(PLAYER).unwrap();
    let meta = parsed.metadata(entry).unwrap();
    let aes = meta.aes.as_ref().unwrap();
    assert!(!format!("{aes:?}").contains("0123456789abcdef"));

    // Verify in-place decryption of the full padded entry.
    let mut decrypted = stored.clone();
    aes.decrypt(&mut decrypted).unwrap();
    assert_eq!(&decrypted[..payload.len()], payload.as_slice());

    // Mount through VFS and verify sequential, chunked, random-seek, and nested binder reads.
    let root: VfsPath = MemoryFS::new().into();
    let index = root.join("Data3.bhd").unwrap();
    let data = root.join("Data3.bdt").unwrap();
    index.create_file().unwrap().write_all(&index_bytes).unwrap();
    let mut bdt = b"next----".to_vec();
    bdt.extend_from_slice(&stored);
    data.create_file().unwrap().write_all(&bdt).unwrap();

    let tree = vfs::readable_archive(&index, &data, &[PLAYER, "chr/next"], 4096).unwrap();
    let file = tree.join(PLAYER).unwrap();
    assert_eq!(file.metadata().unwrap().len, u64::from(logical_size));
    assert_eq!(vfs::read(&file, 4096).unwrap(), payload);

    // Read in unaligned 7-byte chunks across encrypted and plaintext boundaries.
    let mut reader = file.open_file().unwrap();
    let mut chunked = Vec::new();
    let mut buf = [0u8; 7];
    loop {
        let n = reader.read(&mut buf).unwrap();
        if n == 0 {
            break;
        }
        chunked.extend_from_slice(&buf[..n]);
    }
    assert_eq!(chunked, payload);

    // Seek to unaligned offsets inside encrypted and plaintext ranges.
    reader.seek(SeekFrom::Start(5)).unwrap();
    let mut slice = [0u8; 31];
    reader.read_exact(&mut slice).unwrap();
    assert_eq!(&slice, &payload[5..36]);

    reader.seek(SeekFrom::End(-9)).unwrap();
    let mut tail = Vec::new();
    reader.read_to_end(&mut tail).unwrap();
    assert_eq!(tail, &payload[payload.len() - 9..]);

    // Open the encrypted DCX+BND4 player binder directly by path.
    let binder = vfs::binder(&file, 4096).unwrap();
    assert_eq!(
        vfs::read(&binder.join("a/clip.hkx").unwrap(), 64).unwrap(),
        b"player-clip-data"
    );
}

#[test]
fn dcx_unpacks_zstd_and_vfs_mounts_encrypted_regulation_bin() {
    use eldenring_resource::{
        regulation::ER_KEY,
        vfs::{self, MemoryFS, VfsPath},
    };
    use openssl::symm::{Cipher, Crypter, Mode};

    // Valid raw ZSTD frame encoding "BND4" (magic + frame header + raw block).
    let zstd_raw = [
        0x28, 0xb5, 0x2f, 0xfd, 0x20, 0x04, 0x21, 0x00, 0x00, b'B', b'N', b'D', b'4',
    ];
    let zstd_dcx = dcx(*b"ZSTD", &zstd_raw, 4);
    assert_eq!(Dcx::parse(&zstd_dcx).unwrap().unpack(4).unwrap(), b"BND4");

    // Build an encrypted regulation.bin (AES-256-CBC wrapping DFLT DCX + BND4).
    let bnd = directory(&[("param/AtkParam_Pc.param", b"PARAM", None)]);
    let mut compressed = ZlibEncoder::new(Vec::new(), Compression::fast());
    compressed.write_all(&bnd).unwrap();
    let mut plain = dcx(*b"DFLT", &compressed.finish().unwrap(), bnd.len() as u32);
    plain.resize(plain.len().next_multiple_of(16), 0);
    let iv = [0x22u8; 16];
    let mut crypter =
        Crypter::new(Cipher::aes_256_cbc(), Mode::Encrypt, &ER_KEY, Some(&iv)).unwrap();
    crypter.pad(false);
    let mut encrypted = vec![0u8; 16 + plain.len() + 16];
    encrypted[..16].copy_from_slice(&iv);
    let n = crypter.update(&plain, &mut encrypted[16..]).unwrap();
    let tail = crypter.finalize(&mut encrypted[16 + n..]).unwrap();
    encrypted.truncate(16 + n + tail);

    let root: VfsPath = MemoryFS::new().into();
    let reg = root.join("regulation.bin").unwrap();
    reg.create_file().unwrap().write_all(&encrypted).unwrap();
    let tree = vfs::regulation(&reg, 4096).unwrap();
    assert_eq!(
        vfs::read(&tree.join("param/atkparam_pc.param").unwrap(), 64).unwrap(),
        b"PARAM"
    );
}

#[test]
fn bdt_members_seek_independently_and_hide_padding() {
    use eldenring_resource::vfs::{self, MemoryFS, VfsPath};
    use std::io::{Read, Seek, SeekFrom};
    let root: VfsPath = MemoryFS::new().into();
    let index = root.join("Data3.bhd").unwrap();
    let data = root.join("Data3.bdt").unwrap();
    index.create_file().unwrap().write_all(&bhd(8, 5)).unwrap();
    let tree = vfs::archive(&index, &data, &[PLAYER, "/chr/next", "absent"], 4096).unwrap();
    // An index can be browsed before the companion data file is opened.
    assert!(!tree.join("absent").unwrap().exists().unwrap());
    assert_eq!(tree.join("chr").unwrap().read_dir().unwrap().count(), 2);
    let file = tree.join(PLAYER).unwrap();
    assert_eq!(file.metadata().unwrap().len, 5);
    assert!(file.append_file().is_err());
    data.create_file()
        .unwrap()
        .write_all(b"next----first-----------")
        .unwrap();
    let mut a = file.open_file().unwrap();
    let mut b = file.open_file().unwrap();
    assert_eq!(a.seek(SeekFrom::End(-2)).unwrap(), 3);
    assert!(a.seek(SeekFrom::Current(-4)).is_err());
    let mut buf = [0; 8];
    assert_eq!(a.read(&mut buf).unwrap(), 2);
    assert_eq!(&buf[..2], b"st");
    assert_eq!(a.read(&mut buf).unwrap(), 0);
    assert_eq!(b.read(&mut buf).unwrap(), 5);
    assert_eq!(&buf[..5], b"first");
    assert_eq!(b.seek(SeekFrom::Start(10)).unwrap(), 10);
    assert_eq!(b.read(&mut buf).unwrap(), 0);
    assert_eq!(b.seek(SeekFrom::Current(-9)).unwrap(), 1);
    assert_eq!(b.read(&mut buf).unwrap(), 4);
    assert_eq!(&buf[..4], b"irst");
    assert_eq!(
        vfs::read(&tree.join("chr/next").unwrap(), 4).unwrap(),
        b"next"
    );
}

#[test]
fn plain_archive_and_loose_files_share_a_root_with_nested_binders() {
    use eldenring_resource::vfs::{self, MemoryFS, OverlayFS, VfsPath};
    let inner = directory(&[("a/clip.hkx", b"clip", None)]);
    let mut compressed = ZlibEncoder::new(Vec::new(), Compression::fast());
    compressed.write_all(&inner).unwrap();
    let payload = dcx(*b"DFLT", &compressed.finish().unwrap(), inner.len() as u32);
    let root: VfsPath = MemoryFS::new().into();
    let index = root.join("Data3.bhd").unwrap();
    let data = root.join("Data3.bdt").unwrap();
    index
        .create_file()
        .unwrap()
        .write_all(&bhd(8, payload.len() as u32))
        .unwrap();
    let mut bdt = b"next----".to_vec();
    bdt.extend_from_slice(&payload);
    data.create_file().unwrap().write_all(&bdt).unwrap();
    root.join("chr").unwrap().create_dir().unwrap();
    root.join("chr/next")
        .unwrap()
        .create_file()
        .unwrap()
        .write_all(b"override")
        .unwrap();
    let base = vfs::archive(&index, &data, &[PLAYER, "chr/next"], 4096).unwrap();
    let game: VfsPath = OverlayFS::new(&[root, base]).into();
    assert_eq!(
        game.join("chr/next").unwrap().read_to_string().unwrap(),
        "override"
    );
    let binder = vfs::binder(&game.join(PLAYER).unwrap(), 4096).unwrap();
    assert_eq!(
        vfs::read(&binder.join("a/clip.hkx").unwrap(), 4).unwrap(),
        b"clip"
    );
}
