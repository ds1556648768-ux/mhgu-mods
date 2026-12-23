use binrw::BinWrite;
use eldenring_resource::{
    Error, LayoutError,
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
