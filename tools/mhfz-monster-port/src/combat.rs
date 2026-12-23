//! Convert FZ actor-local collision volumes, SDT strikes and EMD hitzone banks.
use super::Vita;
use anyhow::{Context, Result, bail, ensure};
use mhfz_resource::{pac, rig::Rig};
use mhgu_resource::{arc::Asset, hts::ShapeGroups};
use serde::Deserialize;
use std::{collections::BTreeSet, fmt::Write, fs, path::Path};

/// Per-entity EMD rank and optional base HP before GU quest multipliers.
#[derive(Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Parameters {
    pub rank: usize,
    pub base_hp: Option<i16>,
}

/// The two GU states follow the banks selected by the monster's native hitzone callback.
/// The attack order is also the order of the compact HDE and direction table.
pub struct Combat {
    pub hitzones: [u8; 2],
    /// GU DTB +105, the relative priority among monsters in one area.
    pub area_priority: u8,
    pub promoted_reactions: bool,
    pub attacks: Vec<Attack>,
}

/// 8183F946 / 8183F9B2 take a descriptor immediately following a packed table of
/// 40-byte strikes. The shell initializer supplies its separate shape directory.
#[derive(Clone, Copy)]
pub struct LegacyStrikes {
    rows: u32,
    row_count: u16,
    geometry: u32,
    radius_scale: f32,
}

impl LegacyStrikes {
    pub fn read(vita: &Vita<'_>, descriptor: u32, geometry: u32) -> Result<Self> {
        let rows = vita.ptr(descriptor)?;
        let len = descriptor
            .checked_sub(rows)
            .context("invalid legacy strike directory")?;
        ensure!(len > 0 && len % 40 == 0, "unaligned legacy strike table");
        ensure!(
            vita.at(rows)?.len() >= len as usize,
            "short legacy strike table"
        );
        vita.ptr(geometry)?;
        Ok(Self {
            rows,
            row_count: u16::try_from(len / 40)?,
            geometry,
            radius_scale: 1.,
        })
    }

    /// The family initializer can scale every radius without moving any endpoints.
    pub fn with_radius_scale(mut self, scale: f32) -> Self {
        self.radius_scale = scale;
        self
    }

    pub fn strike(self, name: impl Into<String>, row: u16) -> Attack {
        Attack {
            legacy: Some(self),
            ..Attack::sdt(name, row)
        }
    }
}

/// One call to an original attack allocator. The source owns the stats and shapes.
/// A callback may supply a different active lifetime or a shell-local transform.
pub struct Attack {
    name: String,
    source_row: u16,
    legacy: Option<LegacyStrikes>,
    duration: Option<u16>,
    shell_joint: Option<u16>,
    world_endpoints: bool,
    windup: bool,
    radius_scale: Option<f32>,
    power_bonus: i16,
    attribute: Option<u8>,
}

impl Attack {
    pub fn sdt(name: impl Into<String>, row: u16) -> Self {
        Self {
            name: name.into(),
            source_row: row,
            legacy: None,
            duration: None,
            shell_joint: None,
            world_endpoints: false,
            windup: false,
            radius_scale: None,
            power_bonus: 0,
            attribute: None,
        }
    }

    /// Active 30 Hz ticks remaining after the source creation callback.
    pub fn lasting(mut self, ticks: u16) -> Self {
        self.duration = Some(ticks);
        self
    }

    pub fn at_shell_joint(mut self, joint: u16) -> Self {
        self.shell_joint = Some(joint);
        self
    }

    /// For shell classes that use both endpoints, a coincident pair is a
    /// sphere. Preserve the source kind for all other classes.
    pub fn with_world_endpoints(mut self) -> Self {
        self.world_endpoints = true;
        self
    }

    pub fn with_windup(mut self) -> Self {
        self.windup = true;
        self
    }

    /// Override the shell or strike radius multiplier when the source callback supplies it.
    pub fn with_radius_scale(mut self, scale: f32) -> Self {
        self.radius_scale = Some(scale);
        self
    }

    /// Add a native callback power delta (e.g. enraged EMD melee bonus) to SDT +4.
    pub fn with_power_bonus(mut self, bonus: i16) -> Self {
        self.power_bonus = bonus;
        self
    }

    /// Override the raw Frontier SDT attribute byte (+15) when a callback sets it dynamically.
    pub fn with_attribute(mut self, attribute: u8) -> Self {
        self.attribute = Some(attribute);
        self
    }
}

pub(super) fn word(data: &[u8], at: usize) -> Result<usize> {
    Ok(u32::from_le_bytes(
        data.get(at..)
            .and_then(|s| s.first_chunk())
            .copied()
            .context("short FZ pointer")?,
    ) as usize)
}
fn half(b: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([b[at], b[at + 1]])
}

fn attack_direction(row: &[u8]) -> String {
    let flags = half(row, 10);
    // 816F3816 applies the hunter-relative override after reading the direction mode.
    if flags & 0x100 != 0 {
        "RelativeToHunter(-16384)".into()
    } else if flags & 2 != 0 {
        let offset = (f32::from(row[12] as i8) * 65536. / 360. + 0.5) as i32 as i16;
        format!("OwnerAtSpawn({offset})")
    } else {
        "Native".into()
    }
}

fn attack_reaction(source: u16, promoted: bool) -> Result<u8> {
    // 8183F4DE upgrades these reactions for eligible quest variants before contact.
    let reaction = match (promoted, source) {
        (true, 4) => 21,
        (true, 5) => 38,
        (true, 15) => 4,
        (true, 18) => 53,
        _ => source,
    };
    match reaction {
        1 => Ok(1),
        // 128 -> 81747dd4 (sp+12=2) -> 817471b6 -> 817445E8(2) -> 2:2 blow-away.
        2 | 3 | 31 | 48 | 52 | 76 | 128 | 150 => Ok(2),
        // 156 -> 81749dfa (2:0x94/0x95 -> 818038F2) and 170 -> 817473d4 (2:0xC1) launch upward.
        156 | 170 => Ok(3),
        4 | 18 | 20 | 21 | 34 | 50 | 53 => Ok(18),
        38 => Ok(43),
        151 => Ok(24),
        _ => bail!("SDT reaction {source} requires a GU mapping"),
    }
}

fn damage_flags(attribute: u8) -> Result<u32> {
    // 8183F4DE copies +15 to the live strike. GU 178B00 uses the elemental
    // mask without Frontier's physical bit. Reject unverified attributes.
    match attribute {
        0 | 1 => Ok(0),
        0x04 | 0x05 => Ok(0x04),
        0x21 => Ok(0x20),
        0x40 => Ok(0x40),
        _ => bail!("unsupported SDT attack attribute {attribute:#04x}"),
    }
}

fn attack_guard_fields(row: &[u8]) -> (u8, u8, u8) {
    let flags = half(row, 10);
    // Vita 816F3816 mode 4 -> GU 16DA88 HDE +8 bit 0x10 (mode 2 takes precedence).
    let mut hde8 = if flags & 6 == 4 { 0x10 } else { 0 };
    // Vita 8174277A: bit 0x80 requires Guard Up -> GU 2F2BA0 HDE +8 bit 0x20.
    if flags & 0x80 != 0 {
        hde8 |= 0x20;
    }
    // Vita 8174277A: bit 0x400 is completely unguardable; bit 0x200 is unblockable
    // by all normal guards, Guard Up, and weapon GPs -> GU 2F2BA0 HDE +9 bit 0x01.
    let hde9 = if flags & 0x600 != 0 { 0x01 } else { 0 };
    // SDT +14 guard knockback -> GU 168BE8 / 2F0670 HDE +11.
    (hde8, hde9, row[14])
}

struct Shape<'a> {
    source: &'a [u8],
    joint: u16,
    gate: u16,
}
// Vita 816F2A60: a broken-part mask skips the next N source records.
// Limit this parser to the non-nested conditional and local volumes GU can represent.
fn shapes<'a>(bytes: &'a [u8], rig: &Rig, body: bool) -> Result<Vec<Shape<'a>>> {
    let mut out = Vec::new();
    let mut gate = 0;
    let mut remaining = 0;
    for s in bytes.as_chunks::<40>().0 {
        let id = half(s, 0);
        if id == u16::MAX {
            ensure!(remaining == 0, "unterminated conditional");
            return Ok(out);
        }
        if id == 125 {
            ensure!(remaining == 0, "nested conditional geometry");
            gate = half(s, 2);
            remaining = half(s, 4);
            ensure!(
                gate.is_power_of_two() && remaining > 0,
                "unsupported part mask"
            );
            continue;
        }
        let mask = if remaining == 0 {
            0
        } else {
            remaining -= 1;
            gate
        };
        // Vita 81F3F788 excludes helper volumes with bits 2,9 or 12.
        let flags = half(s, 8);
        if body && flags & 0x1204 != 0 {
            continue;
        }
        ensure!(
            flags & !(if body { 0x0802 } else { 0x0800 }) == 0
                && half(s, 2) <= 1
                && (id < 118 || !body && matches!(id, 121 | 126 | 127) && flags == 0 && mask == 0),
            "unsupported FZ volume joint {id} type {} flags {flags:#06x}",
            half(s, 2)
        );
        ensure!(
            (12..40)
                .step_by(4)
                .all(|p| f32::from_le_bytes(s[p..p + 4].try_into().unwrap()).is_finite())
                && f32::from_le_bytes(s[12..16].try_into()?) > 0.,
            "invalid FZ volume"
        );
        let joint = match id {
            121 => u16::MAX - 1,
            126 | 127 => u16::MAX,
            _ => u16::try_from(*rig.by_id.get(&id).context("unknown FSKL joint")?)?,
        };
        out.push(Shape {
            source: s,
            joint,
            gate: mask,
        });
    }
    bail!("missing FZ volume terminator")
}
// Each Frontier bank consists of seven ten-byte rows (e.g. 81B36344).
// GU has an eighth, unused row. Never infer the stride from visible shapes.
const ZONES: usize = 7;

fn body_data(rows: &[Shape<'_>]) -> Result<Vec<u8>> {
    ensure!(!rows.is_empty(), "body has no targetable volumes");
    let mut data = b"BDD\0\x19\x02\x11\x20".to_vec();
    data.extend(u32::try_from(rows.len())?.to_le_bytes());
    data.extend([0; 4]);
    for r in rows {
        let s = r.source;
        ensure!(
            usize::from(half(s, 4)) < ZONES && half(s, 6) < 8,
            "unrepresentable body zone or stagger part"
        );
        data.extend(r.joint.to_le_bytes());
        data.extend(u16::MAX.to_le_bytes());
        data.extend(&s[2..8]);
        data.extend([0; 2]);
        data.extend(r.gate.to_le_bytes());
        data.extend([0; 2]);
        data.extend(&s[12..40]);
    }
    data.extend(u16::MAX.to_le_bytes());
    data.extend(u16::MAX.to_le_bytes());
    data.extend([0; 40]);
    Ok(data)
}
fn collision_sphere_row(vita: &Vita<'_>, address: u32) -> Result<[u8; 52]> {
    let source = vita
        .at(address)?
        .get(..16)
        .context("short collision sphere row")?;
    let floats: [f32; 4] =
        core::array::from_fn(|i| f32::from_le_bytes(source[i * 4..i * 4 + 4].try_into().unwrap()));
    ensure!(
        floats.iter().all(|v| v.is_finite()) && floats[3] > 0.0,
        "invalid collision sphere row at {address:#x}"
    );
    let mut row = [0u8; 52];
    row[..12].copy_from_slice(&source[..12]);
    row[48..52].copy_from_slice(&source[12..16]);
    Ok(row)
}

/// Vita 8168D472 selects a common row by PAC species, independently of quest rank.
struct CommonParameters {
    push_priority: u8,
    recognition_frames: i16,
    capture_enabled: bool,
    pitfall_ticks: i16,
}

pub(super) fn common_row(emd: &[u8], species: u8) -> Result<&[u8; 52]> {
    let base = word(emd, 8)?;
    ensure!(
        base != 0 && species < 177,
        "missing EMD common row for species {species}"
    );
    emd.get(base..)
        .and_then(|table| table.as_chunks::<52>().0.get(usize::from(species)))
        .context("short EMD common row")
}

impl CommonParameters {
    fn read(emd: &[u8], species: u8) -> Result<Self> {
        let row = common_row(emd, species)?;
        // 816B107E initializes actor +1823. Preserve the order around the hunter
        // (Vita 8183C376: 1, GU 17F188: 4). GU 11 bypasses equal-priority contacts.
        let push_priority = *[3, 4, 5, 6, 8, 9]
            .get(usize::from(row[11]))
            .with_context(|| format!("unsupported FZ push priority {}", row[11]))?;
        // 8169C722 refreshes each hunter's counter at +2688 or decrements
        // it at 30 Hz. The -1 sentinel gives no positive retention time.
        let ticks = half(row, 44) as i16;
        ensure!(ticks >= -1, "invalid EMD recognition duration {ticks}");
        let recognition_frames = ticks
            .max(0)
            .checked_mul(2)
            .context("hunter recognition duration exceeds the GU signed frame field")?;
        Ok(Self {
            push_priority,
            recognition_frames,
            capture_enabled: half(row, 38) as i16 >= 0,
            pitfall_ticks: half(row, 48) as i16, // 816A073E
        })
    }
}

fn base_parameters(
    common: &CommonParameters,
    area_priority: u8,
    wall_row: [u8; 52],
    push_row: Option<[u8; 52]>,
) -> Vec<u8> {
    // GU 538BC reads a packed stream, including the unaligned float at +21.
    // The exported MOD already uses Frontier model units. Keep its native size.
    let mut data = b"DTB\0".to_vec();
    data.extend(0x15022601u32.to_le_bytes());
    let mut sections = [0; 13];
    sections[0] = 16; // GU 9E454 indexes 16 direction/yaw pairs, including ground death at 11.
    sections[9] = 2; // 712A4 selects the second 52-byte row for set 103.
    sections[10] = u8::from(push_row.is_some()); // 712E8 returns the 52-byte actor push sphere.
    sections[11] = 1; // GU C3144 and C8DDC read the pair returned by 71304
    data.extend(sections);
    data.extend(1.0f32.to_le_bytes());
    // 538BC loads bytes 25/26 into +104/+105. AA278 uses the former;
    // B75F4 compares the latter across monsters in the same area via C1750.
    data.extend([common.push_priority, area_priority, 0, 0]);
    let mut flags = 0x02u32; // enable the EMD part stagger thresholds
    if common.pitfall_ticks > 0 {
        flags |= 0x20; // 81A14 / 8208C, pitfall contact types 8 and 69
    }
    data.extend(flags.to_le_bytes()); // 9CE0C -> status +936
    data.extend([0; 1 + 20]);
    data.extend(wall_row);
    data.extend(wall_row);
    if let Some(row) = push_row {
        data.extend(row);
    }
    data.extend(common.recognition_frames.to_le_bytes()); // C4194: per-hunter recognition timer
    data.extend([0; 2]); // C8DDC: extra battle phase time after recognition expires
    data.extend([0; 32]); // native neutral direction, retain actor yaw
    data
}

fn perception_row(vita: &Vita<'_>, address: u32) -> Result<[u8; 32]> {
    // 81695866 selects a 32-byte profile. 816951A6 tests the distance band,
    // signed height difference and horizontal half-angle for each hunter.
    let source = vita
        .at(address)?
        .get(..32)
        .context("short perception row")?;
    let field = |offset: usize| f32::from_le_bytes(source[offset..offset + 4].try_into().unwrap());
    let (far, near, above, below) = (field(0), field(4), field(8), field(12));
    ensure!(
        [far, above, below].iter().all(|x| x.is_finite() && *x > 0.) && near == 0.,
        "unsupported Frontier perception limits"
    );
    let mut row = [0; 32];
    row[..4].copy_from_slice(&u32::MAX.to_le_bytes()); // GU actor-relative eye
    row[12..16].copy_from_slice(&far.to_le_bytes());
    row[16..20].copy_from_slice(&above.to_le_bytes());
    row[20..24].copy_from_slice(&below.to_le_bytes());
    row[24..26].copy_from_slice(&source[16..18]);
    Ok(row)
}

fn append_ailments(
    dtt: &mut Vec<u8>,
    emd: &[u8],
    species: u8,
    rank: usize,
    common: &CommonParameters,
    record: &[u8],
) -> Result<()> {
    // Vita 8169E5BC / 8169E606 select an 80-byte row by quest rank and species.
    let directory = word(emd, 16)?;
    ensure!(directory != 0, "missing EMD ailment directory");
    let bank = word(emd, directory + 4 * rank)?;
    ensure!(bank != 0, "missing EMD ailment bank");
    let start = bank + 80 * usize::from(species);
    let row = emd
        .get(start..start + 80)
        .context("short EMD ailment row")?;
    let frames = |ticks: u16| -> Result<i16> {
        i16::try_from(i32::from(ticks) * 2).context("ailment duration exceeds GU frame field")
    };
    let field = |offset| i16::from_le_bytes([row[offset], row[offset + 1]]);
    let maximum = |initial: i16, step: i16, cap: u8| -> Result<i16> {
        ensure!(
            initial > 0 && step >= 0,
            "invalid source ailment thresholds"
        );
        Ok((i32::from(initial) + i32::from(step) * i32::from(cap)).min(30000) as i16)
    };
    fn section(dtt: &mut Vec<u8>, flag: usize, values: &[i16]) {
        dtt[flag] = 0;
        for v in values {
            dtt.extend(v.to_le_bytes());
        }
    }
    // 57740 reads poison, sleep, paralysis, stun, tranq, blast, then trap timers.
    for (flag, offset, time, growth, cap) in [
        (36, 0, 8, 12, 70),
        (37, 34, 40, 42, 68),
        (38, 14, 20, 22, 71),
        (39, 24, 30, 32, 72),
    ] {
        let initial = field(offset);
        if initial <= 0 {
            continue;
        }
        let step = field(growth);
        let values = [
            initial,
            frames(half(row, offset + 2))?,
            field(offset + 4),
            frames(half(row, time))?,
            step,
            maximum(initial, step, row[cap])?,
        ];
        section(dtt, flag, &values);
        if flag == 36 {
            ensure!(field(10) > 0, "invalid source poison tick interval");
            // The poison reader takes two additional halfwords in the same row.
            dtt.extend(field(6).to_le_bytes());
            dtt.extend(frames(half(row, 10))?.to_le_bytes());
        }
    }
    if field(44) > 0 {
        // Vita 8169FD78 uses the species' rank HP fraction plus 10% for capture.
        let fraction = f32::from_bits(word(record, 120 + 4 * rank)? as u32);
        ensure!(
            (-1.0..=1.0).contains(&fraction),
            "invalid EMD capture HP fraction"
        );
        let percent = (100. * fraction).round() as i16;
        let weak = u8::try_from(percent).unwrap_or(255);
        let capture = if common.capture_enabled {
            u8::try_from((percent + 10).min(100)).unwrap_or(255)
        } else {
            255
        };
        let pair = i16::from_le_bytes([weak, capture]);
        section(dtt, 43, &[field(44), pair, pair, pair, pair, pair]);
    }
    let blast = field(54);
    if blast > 0 {
        let step = field(58);
        section(
            dtt,
            44,
            &[
                blast,
                0,
                0,
                0,
                step,
                maximum(blast, step, row[73])?,
                field(56),
            ],
        );
    }
    if common.pitfall_ticks > 0 {
        let duration = frames(common.pitfall_ticks as u16)?;
        dtt[45] = 0;
        section(dtt, 46, &[duration; 3]);
    }
    Ok(())
}

// 81D93444 selects one bank per actor. Keep the same conversion for DTT and
// additional banks supplied by a content plugin through the GU status pointers.
pub(super) fn hitzone_bank(
    b: &[u8],
    species: u8,
    rank: usize,
    bank: u8,
) -> Result<[[u8; 10]; ZONES]> {
    ensure!(rank < 12, "invalid EMD rank");
    let meta = word(b, 12)? + 192 * usize::from(species);
    let record = b
        .get(meta..meta + 192)
        .context("missing species parameters")?;
    let base = word(record, 12 + 4 * rank)?;
    ensure!(base != 0, "missing hitzone bank for rank {rank}");
    ensure!(bank < record[60 + rank], "missing hitzone bank {bank}");
    let width = 10 * ZONES;
    let start = base + usize::from(bank) * width;
    let rows = b.get(start..start + width).context("short hitzone bank")?;
    let mut result = [[0; 10]; ZONES];
    for (dst, row) in result.iter_mut().zip(rows.chunks_exact(10)) {
        ensure!(
            row[4..9].iter().all(|v| *v < 128),
            "signed FZ absorption requires a runtime rule"
        );
        dst[..9].copy_from_slice(&row[1..10]);
    }
    Ok(result)
}

fn tune_data(
    b: &[u8],
    p: &Parameters,
    hitzones: [u8; 2],
    source: u8,
    vita: &Vita<'_>,
    cut_part: Option<u8>,
    used_parts: u8,
    common: &CommonParameters,
) -> Result<Vec<u8>> {
    ensure!(p.rank < 12, "invalid EMD rank");
    let species = usize::from(source);
    let meta = word(b, 12)? + 192 * species;
    let record = b
        .get(meta..meta + 192)
        .context("missing species parameters")?;
    let hp = i16::from_le_bytes(record[168..170].try_into()?);
    let hp = p.base_hp.unwrap_or(hp);
    ensure!(hp > 0, "invalid base HP");
    let parts = word(b, word(b, 4)? + 4 * p.rank)?;
    ensure!(parts != 0, "missing stagger bank for rank {}", p.rank);
    let parts = parts + 34 * species;
    let parts = b
        .get(parts..parts + 18)
        .context("missing EMD stagger thresholds")?;
    // GU 57740: 10 section counts and 35 inverted presence flags at header +8/+18.
    let mut dtt = vec![0; 56];
    dtt[..4].copy_from_slice(b"DTT\0");
    dtt[4..8].copy_from_slice(&20160620u32.to_le_bytes());
    dtt[18..53].fill(1);
    dtt[18] = 0;
    dtt[9] = 1; // GU 57740, perception rows at rEnemyDtTune+120
    dtt.extend(i32::from(hp).to_le_bytes());
    for (part, pair) in parts[..16].as_chunks::<2>().0.iter().enumerate() {
        let threshold = i16::from_le_bytes(*pair);
        let encoded = if threshold >= 0 {
            threshold
        } else if threshold == -1 && used_parts & (1 << part) == 0 {
            // Unreferenced EMD part slots use -1 (e.g. species 158 slot 7).
            0
        } else {
            bail!("unsupported negative stagger threshold");
        };
        dtt.extend(encoded.to_le_bytes());
        if cut_part == Some(part as u8) {
            ensure!(
                i16::from_le_bytes(parts[16..18].try_into()?) > 0,
                "missing EMD sever threshold"
            );
            dtt.extend([1, 0, 1, 255]); // one break stage, cut channel
            dtt.extend(&parts[16..18]); // separate ninth EMD durability
            dtt.extend([0; 2]);
        } else {
            dtt.extend([0; 8]);
        }
    }
    if cut_part.is_some() {
        dtt[8] = 3;
        dtt.extend([1, 255, 255]); // 710F0 can inspect all three channel slots
    }
    for bank in hitzones {
        for row in hitzone_bank(b, source, p.rank, bank)? {
            dtt.extend(row);
        }
        dtt.resize(dtt.len() + (8 - ZONES) * 10, 0);
    }
    let eye = vita.ptr(super::body_descriptor(source) + 12)?;
    dtt.extend(perception_row(vita, eye)?);
    // GU 57740: flags 19/20 allocate the targeting block and its four distances.
    // BADAC dereferences both before the first EMC action. Flag 21 keeps GU weights.
    dtt[19..=20].fill(0);
    for limit in vita.distances(source, 4)? {
        dtt.extend(limit.to_le_bytes());
    }
    append_ailments(&mut dtt, b, source, p.rank, common, record)?;
    dtt.extend([0; 20]);
    Ok(dtt)
}

/// 81D935DC and 81D9360E index 200 rows of 40 bytes per action bank.
#[derive(Clone, Copy)]
pub struct ActionRow {
    pub multipliers: [f32; 4],
    pub floats: [f32; 4],
    pub shorts: [i16; 4],
}

impl ActionRow {
    fn read(emd: &[u8], base: usize, row: usize) -> Result<ActionRow> {
        ensure!(row < 200, "invalid EMD parameter row");
        let at = base + row * 40;
        let bytes = emd.get(at..at + 40).context("short EMD action row")?;
        let mut values = [0.; 8];
        for (chunk, v) in bytes[..32].as_chunks::<4>().0.iter().zip(&mut values) {
            *v = f32::from_le_bytes(*chunk);
            ensure!(v.is_finite(), "non-finite EMD float in action row {row}");
        }
        Ok(ActionRow {
            multipliers: values[..4].try_into()?,
            floats: values[4..].try_into()?,
            shorts: [32, 34, 36, 38].map(|n| half(bytes, n) as i16),
        })
    }

    pub(super) fn for_species(emd: &[u8], species: u8, row: usize) -> Result<Self> {
        let base = action_base(emd, species)?.context("missing EMD action parameters")?;
        Self::read(emd, base, row)
    }
}

fn action_base(emd: &[u8], species: u8) -> Result<Option<usize>> {
    let directory = word(emd, 12)?;
    ensure!(directory != 0, "missing EMD species directory");
    let base = word(emd, directory + 192 * usize::from(species) + 176)?;
    if base == 0 {
        return Ok(None);
    }
    ensure!(
        emd.get(base..base + 8000).is_some(),
        "short EMD action table"
    );
    Ok(Some(base))
}

#[derive(Clone, Copy)]
pub struct ShellRow {
    pub turn: f32,
    pub scale: f32,
    pub windup: u16,
}

/// The same decoded EMD and SDT back both combat conversion and plugin callbacks.
pub struct MonsterTables {
    pub(super) emd: Vec<u8>,
    action_base: Option<usize>,
    sdt: Vec<u8>,
    family: Option<[u8; 28]>,
}

impl MonsterTables {
    pub(super) fn load(
        combat_species: Option<u8>,
        dat: &Path,
        native: Option<&Combat>,
        needs_emd: bool,
    ) -> Result<Self> {
        let emd = if combat_species.is_some() || needs_emd {
            pac::decode(fs::read(dat.join("mhfemd.bin"))?)?
        } else {
            Vec::new()
        };
        let mut base = None;
        let mut sdt = Vec::new();
        let mut family = None;
        if let Some(species) = combat_species {
            base = action_base(&emd, species)?;
            if native.is_none_or(|c| c.attacks.iter().any(|a| a.legacy.is_none())) {
                sdt = pac::decode(fs::read(dat.join("mhfsdt.bin"))?)?;
                // Old shell classes have no species family in the SDT directory.
                family = sdt
                    .as_chunks::<28>()
                    .0
                    .iter()
                    .take_while(|h| half(&h[..], 2) < 0x8000)
                    .find(|h| half(&h[..], 2) == u16::from(species))
                    .copied();
            }
        }
        Ok(Self {
            emd,
            action_base: base,
            sdt,
            family,
        })
    }

    pub fn action_row(&self, row: usize) -> Result<ActionRow> {
        ActionRow::read(
            &self.emd,
            self.action_base.context("missing EMD action parameters")?,
            row,
        )
    }

    pub fn shell_row(&self, row: u16) -> Result<ShellRow> {
        let family = self.family.as_ref().context("missing SDT family")?;
        let stats = word(family, 20)?;
        ensure!(
            stats != 0 && usize::from(row) < word(family, 24)?,
            "missing SDT shell parameters"
        );
        let at = stats + 32 * usize::from(row);
        let bytes = self.sdt.get(at..at + 32).context("short SDT shell row")?;
        Ok(ShellRow {
            turn: f32::from_bits(word(bytes, 0)? as u32),
            scale: f32::from_bits(word(bytes, 12)? as u32),
            windup: half(bytes, 16),
        })
    }

    /// 81898B32 / 8115F82C: 16-byte auxiliary row at family+12 holds radius percent in word 0.
    pub fn aux_scale(&self, row: u16) -> Result<f32> {
        let family = self.family.as_ref().context("missing SDT family")?;
        let aux = word(family, 12)?;
        ensure!(
            aux != 0 && row < half(family, 4),
            "missing SDT auxiliary parameters"
        );
        let at = aux + 16 * usize::from(row);
        let bytes = self.sdt.get(at..at + 16).context("short SDT aux row")?;
        let percent = i32::from_le_bytes(bytes[..4].try_into()?);
        Ok(percent as f32 * 0.01)
    }

    // Preserve row identity. The meaning of each column belongs to the callback.
    fn action_bindings(&self, out: &mut String) -> Result<()> {
        if self.action_base.is_none() {
            return Ok(());
        }
        out.push_str("#[derive(Clone, Copy)]\npub struct ActionRow { pub floats:[f32;4], pub shorts:[i16;4] }\n");
        out.push_str("pub const EMD: [ActionRow; 200] = [\n");
        for i in 0..200 {
            let ActionRow { floats, shorts, .. } = self.action_row(i)?;
            writeln!(
                out,
                "ActionRow {{ floats: {floats:?}, shorts: {shorts:?} }},"
            )?;
        }
        out.push_str("];\n");
        Ok(())
    }

    fn strike_row(&self, row: u16) -> Result<&[u8; 40]> {
        let family = self.family.as_ref().context("missing species SDT family")?;
        let base = word(family, 8)?;
        ensure!(
            base != 0 && row < half(family, 4),
            "invalid SDT attack {row}"
        );
        self.sdt
            .get(base + 40 * usize::from(row)..)
            .and_then(|b| b.first_chunk())
            .context("short SDT attack")
    }

    fn strike_shapes(&self, id: u16) -> Result<&[u8]> {
        let family = self.family.as_ref().context("missing species SDT family")?;
        let base = word(family, 16)?;
        ensure!(
            base != 0 && id < half(family, 6),
            "invalid SDT shape index {id}"
        );
        // 81E1B136 takes the first list in the 32-byte shape descriptor.
        let ptr = word(&self.sdt, base + 32 * usize::from(id))?;
        ensure!(ptr != 0, "missing SDT attack shapes");
        self.sdt
            .get(ptr..)
            .filter(|s| s.len() >= 40)
            .context("short SDT attack shapes")
    }

    /// Standalone resource export. Only bind complete source windows. Native
    /// callers explicitly request their attacks and always fail on invalid data.
    fn standalone(&self, species: u8, params: &Parameters) -> Result<Combat> {
        let meta = word(&self.emd, 12)? + 192 * usize::from(species);
        let count = *self
            .emd
            .get(meta + 60 + params.rank)
            .context("missing EMD hitzone count")?;
        let mut attacks = Vec::new();
        if let Some(family) = &self.family {
            for index in 0..half(family, 4) {
                let row = self.strike_row(index)?;
                if half(row, 2) < 2 {
                    continue;
                }
                if let Err(reason) =
                    attack_reaction(half(row, 6), false).and_then(|_| damage_flags(row[15]))
                {
                    eprintln!("SDT {species}:{index} omitted: {reason}");
                    continue;
                }
                let shape = self.strike_shapes(half(row, 16))?;
                if f32::from_le_bytes(shape[12..16].try_into()?) <= 0. {
                    eprintln!("SDT {species}:{index} requires a shell callback");
                    continue;
                }
                if matches!(half(shape, 0), 121 | 127) {
                    let has_shell = self
                        .shell_row(index)
                        .is_ok_and(|p| p.scale.is_finite() && p.scale > 0.);
                    let has_aux = self.aux_scale(index).is_ok_and(|s| s.is_finite() && s > 0.);
                    if !has_shell && !has_aux {
                        eprintln!("SDT {species}:{index} requires a shell callback");
                        continue;
                    }
                }
                attacks.push(Attack::sdt(format!("SDT_{index}"), index));
            }
        }
        Ok(Combat {
            hitzones: [0, u8::from(count > 1)],
            area_priority: 3,
            promoted_reactions: false,
            attacks,
        })
    }
}

// Both table formats feed the same GU encoders.
struct Strike<'a> {
    row: &'a [u8; 40],
    shapes: &'a [u8],
    shell: Option<ShellRow>,
}

impl Attack {
    fn read<'a>(&self, tables: &'a MonsterTables, vita: &Vita<'a>) -> Result<Strike<'a>> {
        if let Some(table) = self.legacy {
            ensure!(
                self.source_row < table.row_count,
                "invalid legacy attack {}",
                self.source_row
            );
            let s = vita
                .at(table.rows + 40 * u32::from(self.source_row))?
                .first_chunk::<40>()
                .context("short legacy attack")?;
            let address = table
                .geometry
                .checked_add(4 * u32::from(half(s, 16)))
                .context("invalid legacy geometry index")?;
            let ptr = vita.ptr(address)?;
            let len = table
                .rows
                .checked_sub(ptr)
                .context("invalid legacy geometry pointer")?;
            let bytes = vita
                .at(ptr)?
                .get(..len as usize)
                .context("short legacy geometry")?;
            Ok(Strike {
                row: s,
                shapes: bytes,
                shell: None,
            })
        } else {
            let s = tables.strike_row(self.source_row)?;
            let bytes = tables.strike_shapes(half(s, 16))?;
            let shell = if matches!(half(bytes, 0), 121 | 127) {
                if let Some(scale) = self.radius_scale {
                    ensure!(scale.is_finite() && scale > 0., "invalid SDT shell scale");
                    if self.windup {
                        let mut params = tables.shell_row(self.source_row)?;
                        params.scale = scale;
                        Some(params)
                    } else {
                        Some(ShellRow {
                            turn: 0.,
                            scale,
                            windup: 0,
                        })
                    }
                } else if let Ok(params) = tables.shell_row(self.source_row)
                    && params.scale.is_finite()
                    && params.scale > 0.
                {
                    Some(params)
                } else {
                    let scale = tables.aux_scale(self.source_row)?;
                    ensure!(scale.is_finite() && scale > 0., "invalid SDT shell scale");
                    Some(ShellRow {
                        turn: 0.,
                        scale,
                        windup: 0,
                    })
                }
            } else {
                None
            };
            Ok(Strike {
                row: s,
                shapes: bytes,
                shell,
            })
        }
    }
}

fn attack_shapes(
    rows: &[Shape<'_>],
    shell_joint: Option<u16>,
    radius_scale: f32,
    world_endpoints: bool,
) -> Result<Vec<[u8; 48]>> {
    let mut group = Vec::with_capacity(rows.len());
    ensure!(
        rows.iter().all(|r| r.joint >= 0xfffe) || rows.iter().all(|r| r.joint < 0xfffe),
        "mixed actor and world anchors in SDT shape group"
    );
    for r in rows {
        let mut g = [0; 48];
        let joint = if let Some(local) = shell_joint {
            ensure!(
                half(r.source, 0) == local && r.gate == 0,
                "expected shell-local volume"
            );
            u16::MAX
        } else {
            r.joint
        };
        g[..2].copy_from_slice(&joint.to_le_bytes());
        g[2..4].copy_from_slice(&u16::MAX.to_le_bytes());
        let kind = if world_endpoints {
            ensure!(joint >= 0xfffe, "expected a world-space shell");
            u16::from(r.source[16..28] != r.source[28..40])
        } else if half(r.source, 0) == 126 && r.source[16..28] == r.source[28..40] {
            0
        } else {
            half(r.source, 2)
        };
        g[4..6].copy_from_slice(&kind.to_le_bytes());
        g[8..10].copy_from_slice(&r.gate.to_le_bytes());
        g[12..28].copy_from_slice(&r.source[12..28]);
        if radius_scale != 1. {
            let radius = f32::from_bits(word(r.source, 12)? as u32) * radius_scale;
            ensure!(
                radius.is_finite() && radius > 0.,
                "invalid scaled shell radius"
            );
            g[12..16].copy_from_slice(&radius.to_le_bytes());
        }
        g[32..44].copy_from_slice(&r.source[28..40]);
        group.push(g);
    }
    ensure!(!group.is_empty(), "empty attack shapes");
    Ok(group)
}

fn hit_record(
    s: &[u8; 40],
    duration: u16,
    group: u8,
    promoted: bool,
    power_bonus: i16,
    attribute_override: Option<u8>,
) -> Result<[u8; 32]> {
    ensure!(duration > 0, "attack needs a callback lifetime");
    let mut row = [0; 32];
    let delay = (half(s, 0) / 2) * 2;
    row[..2].copy_from_slice(&delay.to_le_bytes());
    row[2..4].copy_from_slice(&i16::try_from(u32::from(duration) * 2)?.to_le_bytes());
    let power = i32::from(half(s, 4)) + i32::from(power_bonus);
    let power = u16::try_from(power).context("SDT attack power overflow")?;
    row[4..6].copy_from_slice(&power.to_le_bytes());
    row[6] = attack_reaction(half(s, 6), promoted)?;
    let (hde8, hde9, hde11) = attack_guard_fields(s);
    row[8] = hde8;
    row[9] = hde9;
    row[11] = hde11;
    let attribute = attribute_override.unwrap_or(s[15]);
    row[12..16].copy_from_slice(&damage_flags(attribute)?.to_le_bytes());
    // 816F6514 takes stun from SDT +33. GU 168BE8 reads a signed byte.
    row[29] = s[33].min(i8::MAX as u8);
    // 816F42C6 submits SDT mask 4 and its independent +24 amount
    // to the hunter paralysis accumulator. GU 178B00 uses mask 4 too.
    if word(s, 20)? & 4 != 0 {
        row[16..20].copy_from_slice(&4u32.to_le_bytes());
        row[24] = u8::try_from(word(s, 24)?).context("SDT paralysis exceeds HDE amount")?;
    }
    row[25] = group;
    // GU `sub_16CF28` indexes `byte_173EC24 = [0, 5, 15, 25, 40, 50, 100, 200]`
    // by HDE +31 (`a2 + 158`) to deal destructible stage-object (`uKowareObj`) damage.
    row[31] = match power {
        0..=34 => 0,
        35..=54 => 3,
        55..=74 => 4,
        75..=94 => 5,
        _ => 6,
    };
    Ok(row)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn convert(
    monster: &super::Monster<'_>,
    params: &Parameters,
    native: Option<Combat>,
    has_tail: bool,
    body_gate: u16,
    vita: &Vita<'_>,
    tables: &MonsterTables,
    assets: &mut Vec<Asset>,
) -> Result<String> {
    let species = monster.species;
    let em = monster.tag;
    let rig = monster.rig;
    ensure!(params.rank < 12, "invalid EMD rank");
    let emd = &tables.emd;
    let common = CommonParameters::read(emd, species)?;
    let combat = match native {
        Some(combat) => combat,
        None => tables.standalone(species, params)?,
    };
    let mut bindings = String::new();
    tables.action_bindings(&mut bindings)?;
    let descriptor = super::body_descriptor(species);
    let mut body = shapes(vita.at(vita.ptr(descriptor)?)?, rig, true)?;
    if body_gate != 0 {
        ensure!(
            body_gate.is_power_of_two() && body.iter().all(|s| s.gate & body_gate == 0),
            "overlapping body gate"
        );
        for shape in &mut body {
            shape.gate |= body_gate;
        }
    }
    let mut cut_part = None;
    if has_tail {
        let rule = vita
            .at(vita.ptr(super::species_tables(species) + 32)?)?
            .get(..2)
            .context("missing sever rule")?;
        ensure!(rule[0] < 8 && rule[1] == 2, "unsupported sever rule");
        ensure!(
            body.iter()
                .any(|s| s.gate & 1 != 0 && half(s.source, 6) == u16::from(rule[0])),
            "missing gated tail volume"
        );
        cut_part = Some(rule[0]);
        writeln!(bindings, "pub const TAIL_PART: u8 = {};", rule[0])?;
    }
    assets.push(Asset {
        kind: 0x1ac7b52d,
        name: format!(r"enemy\hit_data\{em}_bodydata"),
        data: body_data(&body)?,
    });
    let sphere = |offset| -> Result<Option<[u8; 52]>> {
        let ptr = vita.ptr(descriptor + offset)?;
        (ptr != 0)
            .then(|| collision_sphere_row(vita, ptr))
            .transpose()
    };
    let wall_row = sphere(4)?.unwrap_or([0; 52]);
    let push_row = sphere(8)?;
    assets.push(Asset {
        kind: 0x59d9c3da,
        name: format!(r"enemy\dt_base\{em}_dtbase"),
        data: base_parameters(&common, combat.area_priority, wall_row, push_row),
    });
    let mut used_parts = 0u8;
    for shape in &body {
        let part = half(shape.source, 6);
        if part < 8 {
            used_parts |= 1 << part;
        }
    }
    assets.push(Asset {
        kind: 0x48e8ac29,
        name: format!(r"enemy\data\{em}_dttune"),
        data: tune_data(
            emd,
            params,
            combat.hitzones,
            species,
            vita,
            cut_part,
            used_parts,
            &common,
        )?,
    });
    if !combat.attacks.is_empty() {
        combat.encode_attacks(em, rig, vita, tables, assets, &mut bindings)?;
    }
    Ok(bindings)
}

impl Combat {
    fn encode_attacks(
        &self,
        em: &str,
        rig: &Rig,
        vita: &Vita<'_>,
        tables: &MonsterTables,
        assets: &mut Vec<Asset>,
        bindings: &mut String,
    ) -> Result<()> {
        let attacks = &self.attacks;
        let mut groups = Vec::new();
        let mut geo_ids = Vec::new();
        ensure!((1..=256).contains(&attacks.len()), "bad number of strikes");
        let mut hde = b"HDE\0\x21\x01\x16\x20".to_vec();
        hde.extend((attacks.len() as u32).to_le_bytes());
        hde.extend([0; 4]);
        let mut names = BTreeSet::new();
        let mut directions = Vec::with_capacity(attacks.len());
        let mut scales = None;

        for (index, atk) in attacks.iter().enumerate() {
            ensure!(
                !atk.name.is_empty()
                    && atk
                        .name
                        .bytes()
                        .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
                    && names.insert(&atk.name),
                "invalid or duplicate attack name {}",
                atk.name
            );
            let Strike {
                row: s,
                shapes: bytes,
                shell,
            } = atk
                .read(tables, vita)
                .with_context(|| format!("attack {} source row {}", atk.name, atk.source_row))?;
            directions.push(attack_direction(s));
            let duration = atk.duration.unwrap_or(half(s, 2) / 2);
            writeln!(
                bindings,
                "pub const ATTACK_{}: (u16, u32) = ({index}, {duration}); // source row {}",
                atk.name, atk.source_row
            )?;
            let id = half(s, 16);
            // 8183AD9E / 8183AFA2 only scale radii. GU scales the endpoints
            // too, so bake the radius for any non-centred sphere or capsule.
            let rows = shapes(bytes, rig, false)?;
            let radius_scale = if let Some(family) = atk.legacy {
                family.radius_scale
            } else if rows
                .iter()
                .any(|r| r.source[16..40].iter().any(|b| *b != 0))
            {
                atk.radius_scale
                    .or_else(|| shell.map(|params| params.scale))
                    .unwrap_or(1.)
            } else if shell.is_none() {
                atk.radius_scale.unwrap_or(1.)
            } else {
                1.
            };
            let shell_joint = atk.shell_joint;
            let geometry = (
                id,
                bytes.as_ptr(),
                radius_scale.to_bits(),
                shell_joint,
                atk.world_endpoints,
            );
            let group = if let Some(i) = geo_ids.iter().position(|v| *v == geometry) {
                i
            } else {
                let group = attack_shapes(&rows, shell_joint, radius_scale, atk.world_endpoints)?;
                groups.push(group);
                geo_ids.push(geometry);
                groups.len() - 1
            };
            let mut row = hit_record(
                s,
                duration,
                u8::try_from(group)?,
                self.promoted_reactions,
                atk.power_bonus,
                atk.attribute,
            )?;
            let delay = half(&row, 0);
            if delay != 0 && atk.duration.is_some() {
                writeln!(bindings, "pub const DELAY_{}: f32 = {delay}.0;", atk.name)?;
            }
            ensure!(
                !atk.windup || shell.is_some(),
                "shell windup needs SDT parameters"
            );
            if let Some(params) = shell {
                let degrees = params.turn;
                if degrees != 0. {
                    ensure!(degrees.is_finite(), "invalid shell turn rate");
                    writeln!(bindings, "pub const TURN_{}: f32 = {degrees:?};", atk.name)?;
                }
                if atk.windup {
                    let ticks = params.windup;
                    let windup = ticks
                        .checked_mul(2)
                        .and_then(|n| n.checked_add(delay))
                        .context("shell windup overflow")?;
                    row[..2].copy_from_slice(&windup.to_le_bytes());
                }
                let rows = scales.get_or_insert_with(String::new);
                // Centred shells carry their source scale. HTS already contains the
                // scaled radius of offset capsules, so those use the unit default.
                if radius_scale == 1. && params.scale != 1. {
                    writeln!(rows, "        {index} => {:?},", params.scale)?;
                }
            }
            hde.extend(row);
        }
        writeln!(
            bindings,
            "pub static ATTACK_DIRECTIONS: [mhgu_sdk::monster::direction::AttackDirection; {}] = [",
            directions.len()
        )?;
        for direction in directions {
            writeln!(
                bindings,
                "    mhgu_sdk::monster::direction::AttackDirection::{direction},"
            )?;
        }
        writeln!(bindings, "];")?;
        if let Some(rows) = scales {
            if rows.is_empty() {
                bindings.push_str("pub const fn shell_scale(_: (u16, u32)) -> f32 { 1. }\n");
            } else {
                bindings.push_str(
                    "pub const fn shell_scale(attack: (u16, u32)) -> f32 {\n    match attack.0 {\n",
                );
                bindings.push_str(&rows);
                bindings.push_str("        _ => 1.,\n    }\n}\n");
            }
        }
        assets.push(Asset {
            kind: 0x70bb64ba,
            name: format!(r"enemy\hit_data\{em}_attackdata"),
            data: hde,
        });
        assets.push(Asset {
            kind: 0x5653c1b0,
            name: format!(r"enemy\hit_data\{em}_hitsize"),
            data: ShapeGroups::new(groups).encode()?,
        });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{attack_direction, attack_guard_fields, attack_reaction, damage_flags};

    #[test]
    fn endpoint_geometry_is_opt_in_and_world_only() {
        fn kind(
            id: u16,
            source_kind: u16,
            end: f32,
            joint: u16,
            infer: bool,
        ) -> anyhow::Result<u16> {
            let mut row = [0; 40];
            row[..2].copy_from_slice(&id.to_le_bytes());
            row[2..4].copy_from_slice(&source_kind.to_le_bytes());
            row[12..16].copy_from_slice(&100f32.to_le_bytes());
            row[28..32].copy_from_slice(&end.to_le_bytes());
            let volumes = super::attack_shapes(
                &[super::Shape {
                    source: &row,
                    joint,
                    gate: 0,
                }],
                None,
                1.,
                infer,
            )?;
            Ok(super::half(&volumes[0], 4))
        }
        assert_eq!(kind(127, 1, 0., 0xffff, false).unwrap(), 1);
        assert_eq!(kind(127, 1, 0., 0xffff, true).unwrap(), 0);
        assert_eq!(kind(121, 0, 30., 0xfffe, false).unwrap(), 0);
        assert_eq!(kind(121, 0, 30., 0xfffe, true).unwrap(), 1);
        assert_eq!(kind(126, 1, 0., 0xffff, false).unwrap(), 0);
        assert!(kind(43, 0, 0., 43, true).is_err());
    }

    #[test]
    fn attack_guard_fields_map_knockback_and_guard_bits() {
        let mut row = [0u8; 40];
        row[10] = 0x84; // mode 4 (0x04) + Guard Up (0x80)
        row[14] = 45;
        assert_eq!(attack_guard_fields(&row), (0x30, 0x00, 45));

        row[10..12].copy_from_slice(&0x0214u16.to_le_bytes()); // SDT 9 / 29 (0x200 + 0x10 + 0x04)
        row[14] = 30;
        assert_eq!(attack_guard_fields(&row), (0x10, 0x01, 30));

        row[10..12].copy_from_slice(&0x0414u16.to_le_bytes()); // SDT 22 (0x400 + 0x10 + 0x04)
        assert_eq!(attack_guard_fields(&row), (0x10, 0x01, 30));

        row[10..12].copy_from_slice(&0x0002u16.to_le_bytes()); // mode 2 overrides mode 4
        assert_eq!(attack_guard_fields(&row), (0x00, 0x00, 30));
    }

    #[test]
    fn elemental_mask_strips_only_verified_physical_combinations() {
        for (raw, flags) in [
            (0, 0),
            (1, 0),
            (0x04, 0x04),
            (0x05, 0x04),
            (0x21, 0x20),
            (0x40, 0x40),
        ] {
            assert_eq!(damage_flags(raw).unwrap(), flags);
        }
        assert!(damage_flags(0x82).is_err());
    }

    #[test]
    fn direction_modes_follow_vita_precedence_and_signed_rounding() {
        let mut row = [0u8; 40];
        row[10] = 4;
        assert_eq!(attack_direction(&row), "Native");
        row[10] = 6;
        row[12] = 90;
        assert_eq!(attack_direction(&row), "OwnerAtSpawn(16384)");
        row[12] = (-90i8) as u8;
        assert_eq!(attack_direction(&row), "OwnerAtSpawn(-16383)");
        row[11] = 1;
        assert_eq!(attack_direction(&row), "RelativeToHunter(-16384)");
    }

    #[test]
    fn sdt_reaction_uses_the_entire_halfword_and_source_promotion() {
        assert_eq!(attack_reaction(2, false).unwrap(), 2);
        assert_eq!(attack_reaction(18, false).unwrap(), 18);
        assert_eq!(attack_reaction(128, false).unwrap(), 2);
        assert_eq!(attack_reaction(156, false).unwrap(), 3);
        assert_eq!(attack_reaction(170, false).unwrap(), 3);
        assert!(attack_reaction(0x102, false).is_err());
        assert!(attack_reaction(5, false).is_err());
        assert_eq!(attack_reaction(5, true).unwrap(), 43);
        for source in [4, 15, 18, 34, 50] {
            assert_eq!(attack_reaction(source, true).unwrap(), 18);
        }
    }

    #[test]
    fn contact_fields_and_duration_limits() {
        let mut row = [0u8; 40];
        row[0] = 3;
        row[4] = 80;
        row[6] = 2;
        row[15] = 0x21;
        row[20] = 4;
        row[24] = 15;
        row[33] = 255;
        let hde = super::hit_record(&row, 9, 7, true, 0, None).unwrap();
        assert_eq!(hde[..7], [2, 0, 18, 0, 80, 0, 2]);
        assert_eq!(hde[12..20], [0x20, 0, 0, 0, 4, 0, 0, 0]);
        assert_eq!((hde[24], hde[25], hde[29]), (15, 7, 127));
        let boosted = super::hit_record(&row, 9, 7, true, 20, Some(0x05)).unwrap();
        assert_eq!(&boosted[4..6], &100u16.to_le_bytes());
        assert_eq!(&boosted[12..16], &0x04u32.to_le_bytes());
        assert_eq!(boosted[31], 6);
        assert!(super::hit_record(&row, 0, 7, true, 0, None).is_err());
        assert!(super::hit_record(&row, 16384, 7, true, 0, None).is_err());
    }

    #[test]
    fn action_columns_keep_their_offsets_and_signedness() {
        let mut emd = vec![0; 200 * 40];
        let last = &mut emd[199 * 40..];
        last[12..16].copy_from_slice(&1.5f32.to_le_bytes());
        last[16..20].copy_from_slice(&(-2.5f32).to_le_bytes());
        last[38..40].copy_from_slice(&(-45i16).to_le_bytes());
        let tables = super::MonsterTables {
            emd,
            action_base: Some(0),
            sdt: Vec::new(),
            family: None,
        };
        let row = tables.action_row(199).unwrap();
        assert_eq!(row.multipliers[3], 1.5);
        assert_eq!(row.floats[0], -2.5);
        assert_eq!(row.shorts[3], -45);
    }

    #[test]
    fn source_rows_cannot_spill_into_the_next_table() {
        let mut family = [0; 28];
        family[4] = 1;
        family[6] = 1;
        family[8] = 32;
        family[16] = 72;
        family[20] = 104;
        family[24] = 1;
        let mut tables = super::MonsterTables {
            emd: vec![0; 8040],
            action_base: Some(0),
            sdt: vec![0; 176],
            family: Some(family),
        };
        assert!(tables.action_row(199).is_ok());
        assert!(tables.action_row(200).is_err());
        assert!(tables.strike_row(0).is_ok());
        assert!(tables.strike_row(1).is_err());
        assert!(tables.shell_row(0).is_ok());
        assert!(tables.shell_row(1).is_err());
        assert!(tables.strike_shapes(0).is_err()); // null pointer
        tables.sdt[72] = 136;
        assert!(tables.strike_shapes(0).is_ok());
        assert!(tables.strike_shapes(1).is_err());
        tables.sdt[72] += 1;
        assert!(tables.strike_shapes(0).is_err()); // truncated first volume
    }

    fn common_table(push: u8, ticks: i16) -> Vec<u8> {
        let mut emd = vec![0; 16 + 2 * 52];
        emd[8..12].copy_from_slice(&16u32.to_le_bytes());
        let row = &mut emd[16 + 52..];
        row[11] = push;
        row[38..40].copy_from_slice(&(-1i16).to_le_bytes());
        row[44..46].copy_from_slice(&ticks.to_le_bytes());
        row[48..50].copy_from_slice(&240i16.to_le_bytes());
        emd
    }

    #[test]
    fn common_row_preserves_hunter_order_and_converts_signed_ticks() {
        use super::CommonParameters;
        for (fz, gu) in [(0, 3), (1, 4), (2, 5), (3, 6), (4, 8), (5, 9)] {
            let common = CommonParameters::read(&common_table(fz, 1800), 1).unwrap();
            assert_eq!(common.push_priority, gu);
            assert_eq!(common.recognition_frames, 3600);
            assert!(!common.capture_enabled);
            assert_eq!(common.pitfall_ticks, 240);
        }
        for (ticks, frames) in [(-1, 0), (0, 0), (2970, 5940), (16383, 32766)] {
            let common = CommonParameters::read(&common_table(4, ticks), 1).unwrap();
            assert_eq!(common.recognition_frames, frames);
        }
        for (push, ticks) in [(6, 1), (4, -2), (4, 16384)] {
            assert!(CommonParameters::read(&common_table(push, ticks), 1).is_err());
        }
        let mut emd = common_table(4, 1800);
        emd.pop();
        assert!(CommonParameters::read(&emd, 1).is_err());
        emd.resize(16 + 178 * 52, 0);
        assert!(CommonParameters::read(&emd, 177).is_err());
        emd[8..12].fill(0);
        assert!(CommonParameters::read(&emd, 1).is_err());
    }

    #[test]
    fn base_parameters_packs_wall_and_push_spheres_before_recognition() {
        let mut wall_row = [0u8; 52];
        wall_row[4..8].copy_from_slice(&160.0f32.to_le_bytes());
        wall_row[48..52].copy_from_slice(&600.0f32.to_le_bytes());
        let mut push_row = [0u8; 52];
        push_row[4..8].copy_from_slice(&200.0f32.to_le_bytes());
        push_row[48..52].copy_from_slice(&300.0f32.to_le_bytes());

        let common = super::CommonParameters::read(&common_table(3, 900), 1).unwrap();
        let dtb = super::base_parameters(&common, 1, wall_row, Some(push_row));
        assert_eq!(&dtb[25..29], &[6, 1, 0, 0]);
        assert_eq!(dtb.len(), 246);
        assert_eq!(dtb[8 + 9], 2);
        assert_eq!(dtb[8 + 10], 1);
        assert_eq!(dtb[8 + 11], 1);
        assert_eq!(&dtb[54..106], &wall_row);
        assert_eq!(&dtb[106..158], &wall_row);
        assert_eq!(&dtb[158..210], &push_row);
        assert_eq!(&dtb[210..212], &1800i16.to_le_bytes());
        let dtb = super::base_parameters(&common, 1, wall_row, None);
        assert_eq!(dtb[8 + 10], 0);
        assert_eq!(&dtb[158..160], &1800i16.to_le_bytes());
    }
}
