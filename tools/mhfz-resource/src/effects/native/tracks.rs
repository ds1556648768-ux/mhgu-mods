//! The short and wide definition formats share 16-byte integer tracks.
use super::{half, word};
use anyhow::{Result, ensure};

/// 81F4BF40 (short) and 81F4ED5E (wide) use the first key whose scaled
/// timestamp is >= the current age. An end timestamp belongs to the old
/// mesh, even when several keys collapse onto the same 30 Hz update.
pub(super) fn mesh_windows(
    table: &[[u8; 16]],
    track: u16,
    initial: u16,
    rate: f32,
    life: u16,
    resolve: impl Fn(u16) -> Result<u16>,
) -> Result<Vec<(u32, u16)>> {
    let mut windows = vec![(0, initial)];
    if track == 0 {
        return Ok(windows);
    }
    let mut keys = Vec::new();
    let mut looping = false;
    for key in table {
        if half(key, 6)? != track {
            continue;
        }
        if keys.is_empty() {
            looping = half(key, 4)? & 1 != 0;
        }
        let time = (word(key, 0) as f32 * rate) as u32;
        ensure!(
            keys.last().is_none_or(|&(prev, _)| time >= prev),
            "unordered mesh track {track}"
        );
        keys.push((time, word(key, 8)));
    }
    let Some(&(end, _)) = keys.last() else {
        // 81F46CE6 leaves an unbound track at the definition's initial mesh.
        return Ok(windows);
    };
    for frame in (0..u32::from(life)).step_by(2) {
        let age = if looping {
            frame % end.max(1)
        } else {
            frame.min(end)
        };
        let index = keys.partition_point(|&(time, _)| time < age);
        let Ok(raw) = u16::try_from(keys[index].1) else {
            continue;
        };
        let id = resolve(raw)?;
        if frame == 0 {
            windows[0].1 = id;
        } else if windows.last().unwrap().1 != id {
            windows.push((frame, id));
        }
    }
    Ok(windows)
}

#[cfg(test)]
mod tests {
    use super::super::{put, short};
    use super::*;

    #[test]
    fn first_inclusive_end_on_even_ticks() -> Result<()> {
        let mut data = [[0; 16]; 5];
        for (n, k) in data.iter_mut().enumerate() {
            put(k, 0, n as u32 * 2);
            short(k, 6, 0x101);
            put(k, 8, 98 + n as u32);
        }
        let windows = |rate, life| mesh_windows(&data, 0x101, 0, rate, life, Ok);
        assert_eq!(windows(1., 8)?, [(0, 98), (2, 99), (4, 100), (6, 101)]);
        assert_eq!(windows(0.5, 6)?, [(0, 98), (2, 100), (4, 102)]);
        assert_eq!(windows(0.6, 6)?, [(0, 98), (2, 100), (4, 102)]);
        assert_eq!(mesh_windows(&data, 1, 17, 1., 6, Ok)?, [(0, 17)]);
        short(&mut data[0], 4, 1);
        assert_eq!(
            mesh_windows(&data, 0x101, 0, 1., 11, Ok)?,
            [(0, 98), (2, 99), (4, 100), (6, 101), (8, 98), (10, 99)]
        );
        Ok(())
    }
}
