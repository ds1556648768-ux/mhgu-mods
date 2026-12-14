//! MH4U attaches uEm083 to uEm024 joint 0 (89FE4C -> 9554C8, mode 4).
//! GU evaluates the two actors separately. Supply the missing parent tracks
//! before joint 200, keeping every original tail track and event in its bank.
use anyhow::{Context, Result, ensure};

const TRACK_BYTES: usize = 36;

fn word(bytes: &[u8], at: usize) -> Result<usize> {
    Ok(u32::from_le_bytes(
        bytes
            .get(at..at + 4)
            .context("short LMT word")?
            .try_into()?,
    ) as usize)
}

fn tracks(bytes: &[u8], clip: usize) -> Result<&[u8]> {
    let start = word(bytes, clip)?;
    let count = word(bytes, clip + 4)?;
    bytes
        .get(start..start + count * TRACK_BYTES)
        .context("truncated LMT tracks")
}

pub fn with_body_root(bytes: &[u8], bank: u16) -> Result<Vec<u8>> {
    ensure!(
        bytes.starts_with(b"LMT\0C\0") && bytes.len() >= 8,
        "expected LMT v67"
    );
    let slots = usize::from(u16::from_le_bytes(bytes[6..8].try_into()?));
    let mut out = bytes.to_vec();
    for slot in 100..slots {
        let tail = word(bytes, 8 + slot * 4)?;
        if tail == 0 {
            continue;
        }
        let motion = bank * 256 + u16::try_from(slot)?;
        // Independent sweeps and rock breaks use the stationary root of the
        // corresponding stance. Transitions, dives and reactions share timing.
        let parent_slot = match motion {
            613..=617 | 623 | 624 => 1, // 513, stance 0
            633 | 634 => 21,            // 533, stance 1
            653 => 41,                  // 553, stance 2
            _ => slot - 100,
        };
        let body = word(bytes, 8 + parent_slot * 4)?;
        ensure!(body != 0, "missing parent for tail motion {motion}");
        let original = tracks(bytes, tail)?;
        ensure!(
            original.chunks_exact(TRACK_BYTES).all(|t| t[3] != 0),
            "duplicate root in {motion}"
        );
        let root: Vec<_> = tracks(bytes, body)?
            .chunks_exact(TRACK_BYTES)
            .filter(|t| t[3] == 0)
            .collect();
        ensure!(
            root.len() == 2 && root[0][1] == 0 && root[1][1] == 1,
            "missing joint 0 rotation or translation for {motion}"
        );
        for t in &root {
            ensure!(
                word(t, 8)? == 0 || word(bytes, body + 8)? == word(bytes, tail + 8)?,
                "animated parent duration mismatch for {motion}"
            );
        }
        // Key buffers and compression parameters use absolute bank offsets.
        // Append only the descriptors, without moving those buffers.
        out.resize(out.len().next_multiple_of(16), 0);
        let offset = u32::try_from(out.len())?;
        let count = u32::try_from(original.len() / TRACK_BYTES + root.len())?;
        out[tail..tail + 4].copy_from_slice(&offset.to_le_bytes());
        out[tail + 4..tail + 8].copy_from_slice(&count.to_le_bytes());
        for t in root {
            out.extend_from_slice(t);
        }
        out.extend_from_slice(original);
    }
    Ok(out)
}
