//! PC long-offset PARAM tables and attack/behavior data. Accept unpacked rows
//! without requiring the containing regulation archive.
use crate::layout::{LayoutError, read, slice, table};
use binrw::{BinRead, BinWrite};

#[derive(Debug, thiserror::Error)]
pub enum ParamError {
    #[error(transparent)]
    Layout(#[from] LayoutError),
    #[error("expected {expected}, found {actual}")]
    Type {
        expected: &'static str,
        actual: String,
    },
    #[error("missing or ambiguous {table} row for {key}")]
    Lookup { table: &'static str, key: i32 },
    #[error("invalid PARAM type string")]
    Name,
}
type Result<T> = std::result::Result<T, ParamError>;

#[derive(Debug, BinRead, BinWrite)]
#[brw(little)]
pub struct Header {
    pub strings_offset: u32,
    pub unknown_04: u16,
    pub unknown_06: i16,
    pub data_version: i16,
    pub row_count: u16,
    pub unknown_0c: u32,
    pub type_offset: u64,
    pub unknown_18: [u8; 20],
    #[br(assert(big_endian==0))]
    pub big_endian: u8,
    #[br(assert(flags & 0x84 == 0x84))]
    pub flags: u8,
    pub name_flags: u8,
    pub format_version: u8,
    pub data_offset: u64,
    pub unknown_38: u64,
}

#[derive(Debug, BinRead, BinWrite)]
#[brw(little)]
pub struct RowRecord {
    pub id: i32,
    pub unknown_04: u32,
    pub data_offset: u64,
    pub name_offset: u64,
}

#[derive(Debug)]
pub struct Row<'a> {
    pub record: RowRecord,
    /// Retains the complete record, including fields added in later revisions.
    pub data: &'a [u8],
}

#[derive(Debug)]
pub struct Param<'a> {
    pub header: Header,
    pub kind: &'a str,
    pub rows: Vec<Row<'a>>,
    pub bytes: &'a [u8],
}

impl<'a> Param<'a> {
    pub fn parse(bytes: &'a [u8]) -> Result<Self> {
        let header: Header = read(slice(bytes, 0, 64)?)?;
        let text = bytes
            .get(header.type_offset as usize..)
            .ok_or(ParamError::Name)?;
        let end = text.iter().position(|&b| b == 0).ok_or(ParamError::Name)?;
        let kind = std::str::from_utf8(&text[..end]).map_err(|_| ParamError::Name)?;
        let mut records: Vec<RowRecord> = table(bytes, 64, header.row_count.into(), 24)?;
        records.sort_by_key(|r| r.data_offset);
        let last = records.last().map_or(0, |r| r.data_offset);
        let mut next = records
            .iter()
            .map(|r| r.name_offset)
            .chain([
                header.type_offset,
                header.strings_offset.into(),
                bytes.len() as u64,
            ])
            .filter(|&offset| offset > last && offset <= bytes.len() as u64)
            .min()
            .unwrap_or(bytes.len() as u64);
        let mut rows = Vec::with_capacity(records.len());
        for record in records.into_iter().rev() {
            let at = record.data_offset;
            let data = slice(bytes, at, next.saturating_sub(at))?;
            rows.push(Row { record, data });
            next = at;
        }
        rows.reverse();
        Ok(Self {
            header,
            kind,
            rows,
            bytes,
        })
    }

    fn expect(&self, expected: &'static str) -> Result<()> {
        if self.kind != expected {
            return Err(ParamError::Type {
                expected,
                actual: self.kind.into(),
            });
        }
        Ok(())
    }

    pub fn attack(&self, id: i32) -> Result<Attack> {
        self.expect("ATK_PARAM_ST")?;
        let mut rows = self.rows.iter().filter(|r| r.record.id == id);
        let row = rows
            .next()
            .filter(|_| rows.next().is_none())
            .ok_or(ParamError::Lookup {
                table: "AtkParam",
                key: id,
            })?;
        Attack::parse(row.data)
    }

    /// Resolve attack references by the actual variation and judge fields.
    /// Other reference kinds (e.g. projectiles) cannot select an attack row.
    pub fn behavior(&self, variation: i32, judge: i32) -> Result<(i32, Behavior)> {
        self.expect("BEHAVIOR_PARAM_ST")?;
        let mut matched = None;
        let err = || ParamError::Lookup {
            table: "BehaviorParam",
            key: judge,
        };
        for row in &self.rows {
            let key: [i32; 2] = read(slice(row.data, 0, 8)?)?;
            if key == [variation, judge] {
                let behavior: Behavior = read(slice(row.data, 0, 32)?)?;
                if behavior.reference_type == 0
                    && matched.replace((row.record.id, behavior)).is_some()
                {
                    return Err(err());
                }
            }
        }
        matched.ok_or_else(err)
    }
}

#[derive(Debug, BinRead, BinWrite)]
#[brw(little)]
pub struct Behavior {
    pub variation: i32,
    pub judge_id: i32,
    pub legacy_type: u8,
    pub reference_type: u8,
    pub unknown_0a: u16,
    pub reference_id: i32,
    pub consume_sa: f32,
    pub stamina: i32,
    pub durability: i32,
    pub category: u8,
    pub hero_point: u8,
    pub unknown_1e: u16,
}

#[derive(Debug, BinRead, BinWrite)]
#[brw(little)]
pub struct Trace {
    pub effect: i32,
    pub head: i32,
    pub tail: i32,
}

/// ATK_PARAM_ST v4. The two banks of shapes are not adjacent in a row.
#[derive(Debug, BinRead, BinWrite)]
#[brw(little)]
pub struct Attack {
    pub radii: [f32; 4],
    pub knockback: f32,
    pub hit_stop: f32,
    pub special_effects: [i32; 5],
    pub first: [i16; 4],
    pub second: [i16; 4],
    pub corrections: [u16; 9],
    pub subcategories: [u8; 2],
    pub physical: u16,
    pub magic: u16,
    pub fire: u16,
    pub lightning: u16,
    pub stamina: u16,
    pub guard_attack: u16,
    pub guard_break: u16,
    pub unknown_5e: u8,
    pub damage_bushes: u8,
    pub throw_escape: u16,
    pub object_damage: u16,
    pub guard_stamina_cut: i16,
    pub guard_rate: i16,
    pub throw_type: u16,
    pub hit_types: [u8; 4],
    pub priorities: [u8; 4],
    pub damage_level: u8,
    pub map_hit_type: u8,
    pub guard_cut_cancel: i8,
    pub attribute: u8,
    pub special_attribute: u8,
    pub attack_type: u8,
    pub material: u8,
    pub guard_range: u8,
    pub defense_sound_material: u16,
    pub hit_source: u8,
    pub throw_flag: u8,
    pub flags: u8,
    pub effect_power: i8,
    pub effect_direction: i8,
    pub target_flags: u8,
    pub behavior_id: u8,
    pub sound_power: i8,
    pub super_armor: f32,
    pub decals: [i32; 2],
    pub ai_sounds: [i32; 2],
    pub rumble: [i32; 4],
    pub traces: [Trace; 8],
    pub extra_radii: [f32; 12],
    pub extra_first: [i16; 12],
    pub extra_second: [i16; 12],
    pub extra_hit_types: [u8; 12],
    pub extra_priorities: [u8; 12],
    pub defense_fx_material: u16,
    pub defense_sound_material2: u16,
    pub defense_fx_material2: u16,
    pub holy_correction: u16,
    pub holy: u16,
    pub flags_18a: u8,
    pub player_damage_level: i8,
    pub status_corrections: [u16; 4],
    pub behavior_id2: u8,
    pub throw_damage_attribute: u8,
    pub status_correction_points: u16,
    pub element_correction_id: i32,
    pub decal_base_ids: [i16; 2],
    pub weapon_regain_scale: u16,
    pub regain_hp: u16,
    pub regain_time_scale: f32,
    pub regain_rate_scale: f32,
    pub regain_slot: i8,
    pub special_attribute_variation: u8,
    pub parry_offset: i16,
    pub super_armor_correction: f32,
    pub defense_fx_variation: u8,
    pub unknown_1b5: [u8; 19],
}

#[derive(Debug, Clone, Copy)]
pub struct Hit {
    pub index: u8,
    pub radius: f32,
    pub start: i16,
    pub end: i16,
    pub kind: u8,
    pub priority: u8,
}

impl Attack {
    pub fn parse(data: &[u8]) -> Result<Self> {
        Ok(read(slice(data, 0, 0x1c8)?)?)
    }

    pub fn hits(&self) -> impl Iterator<Item = Hit> + '_ {
        let first = self.radii.iter().enumerate().map(|(i, &radius)| Hit {
            index: i as u8,
            radius,
            start: self.first[i],
            end: self.second[i],
            kind: self.hit_types[i],
            priority: self.priorities[i],
        });
        first.chain(self.extra_radii.iter().enumerate().map(|(i, &radius)| Hit {
            index: (i + self.radii.len()) as u8,
            radius,
            start: self.extra_first[i],
            end: self.extra_second[i],
            kind: self.extra_hit_types[i],
            priority: self.extra_priorities[i],
        }))
    }
}
