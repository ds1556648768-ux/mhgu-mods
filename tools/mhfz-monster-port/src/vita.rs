//! Vita ELF and Frontier effect table readers used by content build tools.
use anyhow::{Context, Result, ensure};
use mhfz_resource::rig::Rig;

pub(super) fn word(data: &[u8], i: usize) -> Result<u32> {
    Ok(u32::from_le_bytes(
        data.get(i..)
            .and_then(|s| s.get(..4))
            .context("truncated word")?
            .try_into()?,
    ))
}

pub struct Vita<'a>(Vec<(u32, &'a [u8])>);
impl<'a> Vita<'a> {
    pub(super) fn new(elf: &'a [u8]) -> Result<Self> {
        ensure!(elf.starts_with(b"\x7fELF\x01\x01"), "expected Vita ELF32");
        let short = |at| -> Result<usize> {
            Ok(u16::from_le_bytes(elf.get(at..at + 2).context("ELF header")?.try_into()?) as usize)
        };
        let mut segments = Vec::new();
        for i in 0..short(44)? {
            let row = word(elf, 28)? as usize + i * short(42)?;
            if word(elf, row)? != 1 {
                continue;
            }
            let off = word(elf, row + 4)? as usize;
            segments.push((
                word(elf, row + 8)?,
                elf.get(off..off + word(elf, row + 16)? as usize)
                    .context("ELF segment")?,
            ));
        }
        Ok(Self(segments))
    }
    pub fn at(&self, addr: u32) -> Result<&'a [u8]> {
        self.0
            .iter()
            .find_map(|(base, s)| {
                s.get(addr.checked_sub(*base)? as usize..)
                    .filter(|p| !p.is_empty())
            })
            .context("address outside Vita image")
    }
    pub fn ptr(&self, addr: u32) -> Result<u32> {
        word(self.at(addr)?, 0)
    }

    pub(super) fn distances(&self, species: u8, count: usize) -> Result<Vec<f32>> {
        ensure!((1..=4).contains(&count), "unsupported FZ distance count");
        let table = self.at(self.ptr(super::species_tables(species))?)?;
        let mut limits = vec![0.; count];
        for (i, value) in limits.iter_mut().enumerate() {
            *value = f32::from_bits(word(table, 4 * i)?);
            ensure!(
                value.is_finite() && *value > 0.,
                "invalid FZ distance threshold"
            );
        }
        ensure!(
            limits.windows(2).all(|p| p[0] < p[1]),
            "unordered FZ distance thresholds"
        );
        Ok(limits)
    }

    /// 81FF1CE8 vector tracks end at a floating-point frame of -1.
    pub fn vector_track(&self, address: u32) -> Result<Vec<(u32, [f32; 3])>> {
        self.float_track(address, 16, |row| {
            let v = [4, 8, 12].map(|i| f32::from_le_bytes(row[i..i + 4].try_into().unwrap()));
            ensure!(
                v.iter().all(|x| x.is_finite()),
                "invalid effect vector at {address:#x}"
            );
            Ok(v)
        })
    }

    /// Scalar alpha and UV tracks use floating-point frames. UV tables also
    /// encode the end marker as the float conversion of unsigned -1.
    pub fn scalar_track(&self, address: u32) -> Result<Vec<(u32, f32)>> {
        self.float_track(address, 8, |row| {
            let v = f32::from_bits(word(row, 4)?);
            ensure!(v.is_finite(), "invalid effect scalar at {address:#x}");
            Ok(v)
        })
    }

    fn float_track<T>(
        &self,
        address: u32,
        stride: usize,
        value: impl Fn(&[u8]) -> Result<T>,
    ) -> Result<Vec<(u32, T)>> {
        self.track(
            address,
            stride,
            |bits| {
                let time = f32::from_bits(bits);
                if time == -1. || time == u32::MAX as f32 {
                    return Ok(None);
                }
                ensure!(
                    (0.0..=f32::from(u16::MAX)).contains(&time) && time.fract() == 0.,
                    "invalid effect frame at {address:#x}"
                );
                Ok(Some(time as u32))
            },
            value,
        )
    }

    pub fn color_track(&self, address: u32) -> Result<Vec<(u32, u32)>> {
        self.track(
            address,
            8,
            |time| Ok((time != u32::MAX).then_some(time)),
            |row| word(row, 4),
        )
    }

    fn track<T>(
        &self,
        address: u32,
        stride: usize,
        frame: impl Fn(u32) -> Result<Option<u32>>,
        value: impl Fn(&[u8]) -> Result<T>,
    ) -> Result<Vec<(u32, T)>> {
        let mut keys = Vec::new();
        let mut rows = self.at(address)?;
        while let Some(time) =
            frame(word(rows, 0).with_context(|| format!("unterminated track at {address:#x}"))?)?
        {
            let (row, rest) = rows
                .split_at_checked(stride)
                .context("truncated effect key")?;
            ensure!(
                keys.last().is_none_or(|(prev, _)| *prev < time),
                "unordered effect track at {address:#x}"
            );
            keys.push((time, value(row)?));
            rows = rest;
        }
        ensure!(!keys.is_empty(), "empty effect track at {address:#x}");
        Ok(keys)
    }

    /// Read 24-byte joint placement records up to the signed sentinel and map FSKL IDs.
    pub fn joint_group(&self, address: u32, rig: &Rig) -> Result<Vec<(i16, [f32; 3])>> {
        let mut points = Vec::new();
        for row in self.at(address)?.as_chunks::<24>().0 {
            if (word(row, 16)? as i32) < 0 {
                return Ok(points);
            }
            let source = u16::try_from(word(row, 12)?)?;
            let joint = rig
                .by_id
                .get(&source)
                .with_context(|| format!("unknown effect group joint {source}"))?;
            let offset = [0, 4, 8].map(|i| f32::from_le_bytes(row[i..i + 4].try_into().unwrap()));
            points.push((i16::try_from(*joint)?, offset));
        }
        anyhow::bail!("unterminated joint group at {address:#x}")
    }

    /// Static area palette used by 81F821CE. Store the returned RGBA bytes as ARGB.
    pub fn area_color(&self, area: u16) -> Result<u32> {
        let area_row = 0x8259c2c0 + u32::from(area) * 40;
        let index = u32::from(self.at(area_row + 14)?[0]);
        let [r, g, b, a] = *self
            .at(0x827b5d44 + index * 4)?
            .first_chunk()
            .context("short area colour")?;
        Ok(u32::from_be_bytes([a, r, g, b]))
    }
}
