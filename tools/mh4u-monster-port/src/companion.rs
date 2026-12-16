//! Motion tracks shared by model attachment checks and static pose transfers.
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

/// Copy only constant local quaternion values, leaving translations,
/// timing, event groups and all animated tracks untouched.
pub(super) fn copy_static_rotations(
    src: &[u8],
    source: u8,
    dst: &mut [u8],
    target: u8,
    joints: &[u8],
) -> Result<()> {
    fn rotation(bytes: &[u8], slot: u8, joint: u8) -> Result<usize> {
        let count = u16::from_le_bytes(bytes.get(6..8).context("short LMT")?.try_into()?);
        ensure!(u16::from(slot) < count, "missing clip {slot}");
        let clip = word(bytes, 8 + 4 * usize::from(slot))?;
        ensure!(clip != 0, "empty clip {slot}");
        let index = tracks(bytes, clip)?
            .chunks_exact(TRACK_BYTES)
            .position(|t| t[0] == 2 && t[1] == 0 && t[3] == joint && t[8..12] == [0; 4])
            .with_context(|| format!("clip {slot} lacks a constant rotation for joint {joint}"))?;
        Ok(word(bytes, clip)? + index * TRACK_BYTES + 16)
    }
    for &joint in joints {
        let from = rotation(src, source, joint)?;
        let to = rotation(dst, target, joint)?;
        dst[to..to + 16].copy_from_slice(&src[from..from + 16]);
    }
    Ok(())
}

/// Shared MODs store the attachment as the physical parent of the
/// companion subtree. Resolve it back to the logical ID used by GU.
pub fn parent_joint(model: &mh4u_resource::model::ModFile, root: u8) -> Result<u8> {
    let subtree = model
        .bones
        .iter()
        .find(|b| b.id == root)
        .context("missing companion subtree")?;
    let index = subtree.parent.context("companion subtree has no parent")?;
    let parent = model
        .bones
        .get(usize::from(index))
        .context("invalid parent bone")?;
    ensure!(
        parent.parent.is_none() && parent.local.abs_diff_eq(glam::Mat4::IDENTITY, 1e-5),
        "relative motion needs an identity attachment root"
    );
    Ok(parent.id)
}

/// Both actors can use the same motion bank. Inspect tracks, not slot
/// numbers, to distinguish relative clips from the parent's own motions.
pub fn validate_relative_tracks(bytes: &[u8], root: u8, parent: u8) -> Result<()> {
    ensure!(
        bytes.starts_with(b"LMT\0C\0") && bytes.len() >= 8,
        "expected LMT v67"
    );
    let slots = u16::from_le_bytes(bytes[6..8].try_into()?);
    for slot in 0..usize::from(slots) {
        let clip = word(bytes, 8 + slot * 4)?;
        if clip == 0 {
            continue;
        }
        let rows = tracks(bytes, clip)?;
        let has = |joint| rows.chunks_exact(TRACK_BYTES).any(|r| r[3] == joint);
        ensure!(
            !has(root) || !has(parent),
            "slot {slot} animates both relative root and attachment"
        );
    }
    Ok(())
}
