//! rCameraList v4 -> v5. GU adds four words before each camera record.
//! Offsets in both formats address the whole LCM, not the current record.
use crate::u32_le;
use anyhow::{Result, ensure};

pub fn convert(data: &[u8]) -> Result<Vec<u8>> {
    const HEADER: usize = 8 + 256 * 4;
    const RECORD: usize = 156;
    ensure!(
        data.starts_with(b"LCM\0\x04\0\0\x01") && data.len() >= HEADER,
        "expected LCM v4"
    );
    let mut records = Vec::new();
    for i in 0..256 {
        let at = u32_le(data, 8 + i * 4)? as usize;
        if at != 0 {
            records.push((at, i));
        }
    }
    records.sort_unstable();
    let growth = records.len() * 16;
    let end = HEADER + records.len() * RECORD;
    ensure!(end <= data.len(), "truncated camera records");
    let mut out = data[..HEADER].to_vec();
    out[4] = 5;
    for (j, (at, index)) in records.into_iter().enumerate() {
        ensure!(at == HEADER + j * RECORD, "unexpected LCM record offset");
        let pos = 8 + index * 4;
        let ptr = u32::try_from(out.len())?;
        out[pos..pos + 4].copy_from_slice(&ptr.to_le_bytes());
        out.extend([0; 16]);
        let row = out.len();
        out.extend_from_slice(&data[at..at + RECORD]);
        for field in [40, 60, 76, 96, 112, 132, 152] {
            let offset = u32_le(data, at + field)? as usize;
            if offset != 0 {
                ensure!(
                    (end..data.len()).contains(&offset),
                    "invalid LCM channel pointer"
                );
                let value = u32::try_from(offset + growth)?;
                out[row + field..row + field + 4].copy_from_slice(&value.to_le_bytes());
            }
        }
    }
    out.extend_from_slice(&data[end..]);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moves_only_nonzero_channels_in_sparse_camera_lists() {
        let mut data = vec![0; 1032 + 156 + 4];
        data[..8].copy_from_slice(b"LCM\0\x04\0\0\x01");
        data[36..40].copy_from_slice(&1032u32.to_le_bytes());
        data[1072..1076].copy_from_slice(&1188u32.to_le_bytes());
        data[1188..].copy_from_slice(b"data");
        let out = convert(&data).unwrap();
        assert_eq!(u32_le(&out, 36).unwrap(), 1032);
        assert_eq!(u32_le(&out, 1088).unwrap(), 1204);
        assert_eq!(u32_le(&out, 1108).unwrap(), 0);
        assert_eq!(&out[1204..], b"data");
        assert!(convert(&data[..1188]).is_err());
    }
}
