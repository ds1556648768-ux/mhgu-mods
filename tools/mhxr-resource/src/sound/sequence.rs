//! XR cMHSoundSequence weapon calls (197B788, opcode 166).
use crate::read::{i16_le, u16_le, u32_le};
use anyhow::{Context, Result, ensure};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WeaponEvent {
    pub motion: u16,
    pub frame: u16,
    pub bank: u16,
    pub request: u16,
    pub joint: i16,
    pub route: u16,
}

/// Keep the source order within a frame. Other command families (e.g. ground
/// contact) have their own dispatchers and are not weapon-bank requests.
pub fn weapon_events(data: &[u8]) -> Result<Vec<WeaponEvent>> {
    const DIRECTORY: usize = 16 + 2048 * 2;
    ensure!(
        data.starts_with(b"MSS\0\x04\x04\x11\x20"),
        "expected XR MSS 20110404"
    );
    let count = usize::from(u16_le(data, 8)?);
    ensure!(
        count <= 2048 && DIRECTORY + 8 * count <= data.len(),
        "invalid XR sound directory"
    );
    let mut events = Vec::new();
    for i in 0..count {
        let entry = DIRECTORY + 8 * i;
        let id = u32_le(data, entry)?;
        let motion = u16::try_from(id)?;
        ensure!(
            motion < 2048 && usize::from(u16_le(data, 16 + 2 * usize::from(motion))?) == i,
            "invalid XR sound index for motion {motion}"
        );
        let start = usize::try_from(u32_le(data, entry + 4)?)?;
        let track = data.get(start..).context("missing XR sound track")?;
        ensure!(
            u32_le(track, 0)? == id,
            "mismatched XR sound track {motion}"
        );
        // The leading key at +12 precedes the per-frame key directory.
        for k in 0..=usize::from(u16_le(track, 4)?) {
            let at = usize::try_from(u32_le(track, 12 + 8 * k)?)?;
            let key = track.get(at..).context("missing XR sound frame")?;
            let frame = u16_le(key, 0)?;
            for j in 0..usize::from(u16_le(key, 2)?) {
                let off = usize::try_from(u32_le(key, 4 + 4 * j)?)?;
                let command = key.get(off..).context("missing XR sound command")?;
                if u16_le(command, 0)? != 0x166 {
                    continue;
                }
                ensure!(
                    command.get(2) == Some(&8),
                    "unsupported XR weapon sound arguments"
                );
                let args = command
                    .get(36..49)
                    .context("short XR weapon sound arguments")?;
                ensure!(
                    args[8..] == [0; 5],
                    "conditional XR weapon sound in motion {motion} at {frame}"
                );
                events.push(WeaponEvent {
                    motion,
                    frame,
                    bank: u16_le(args, 0)?,
                    request: u16_le(args, 2)?,
                    joint: i16_le(args, 4)?,
                    route: u16_le(args, 6)?,
                });
            }
        }
    }
    Ok(events)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_command_offsets_and_rejects_truncation() -> Result<()> {
        let mut data = vec![255; 4112];
        data[..8].copy_from_slice(b"MSS\0\x04\x04\x11\x20");
        data[8..10].copy_from_slice(&1u16.to_le_bytes());
        data[2016..2018].fill(0);
        for word in [1000u32, 4120, 1000, 0, u32::MAX, 16, 0x10014, 8] {
            data.extend(word.to_le_bytes());
        }
        data.extend([0x66, 1, 8, 0]);
        data.extend([0; 32]);
        data.extend([1, 0, 6, 0, 255, 255, 2, 0, 0, 0, 0, 0, 0]);
        assert_eq!(
            weapon_events(&data)?,
            [WeaponEvent {
                motion: 1000,
                frame: 20,
                bank: 1,
                request: 6,
                joint: -1,
                route: 2
            }]
        );
        data.pop();
        assert!(weapon_events(&data).is_err());
        Ok(())
    }
}
