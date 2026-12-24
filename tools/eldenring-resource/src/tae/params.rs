//! Optional projections of event bank 37. Field names describe the source data.
//! Trigger conditions and GU mappings belong to a consumer.
use super::{Event, Raw, Result, TaeError};
use binrw::{BinRead, BinWrite};
use std::io::Cursor;

#[derive(Debug, Clone, BinRead, BinWrite)]
#[brw(little)]
#[br(import(id:i32))]
pub enum Fields {
    #[br(pre_assert(id==0))]
    ActionFlag {
        flag_type: i32,
        arg_a: f32,
        arg_b: i32,
        arg_c: u8,
        arg_d: u8,
        state_info: i16,
    },
    #[br(pre_assert(id==1))]
    Attack {
        attack_type: i32,
        attack_index: i32,
        behavior_judge_id: i32,
        direction_type: u8,
        source: u8,
        state_info: i16,
    },
    #[br(pre_assert(id==2))]
    Bullet {
        dummy_poly_id: i32,
        attack_index: i32,
        behavior_judge_id: i32,
        attachment_type: u8,
        enabled: u8,
        state_info: i16,
        offset: i16,
        unknown_12: u8,
        source: u8,
        unknown_14: i32,
    },
    #[br(pre_assert(id==16))]
    Blend,
    #[br(pre_assert(matches!(id,66|67)))]
    AddSpEffect { sp_effect_id: i32, unknown_04: i32 },
    #[br(pre_assert(id==96))]
    OneShotEffect {
        effect_id: i32,
        dummy_poly_id: i32,
        slot_id: i32,
        ignore_angle: u8,
        follow: u8,
        restrict: u8,
        extra_condition: u8,
        state_info: i16,
        unknown_12: i16,
        unknown_14: i32,
    },
    #[br(pre_assert(id==129))]
    SlotSound {
        sound_type: i32,
        sound_id: i32,
        dummy_poly_id: i32,
        slot_id: i32,
        state_info: i16,
        playback_behavior: u8,
        unknown_13: u8,
        unknown_14: i32,
        unknown_18: i32,
        sound_id_offset_type: i8,
        unknown_1d: [u8; 3],
    },
    #[br(pre_assert(id==198))]
    ModelModifier {
        unknown_00: i16,
        unknown_02: u16,
        unknown_04: i32,
        unknown_08: [f32; 12],
        unknown_38: [u8; 4],
        unknown_3c: i32,
    },
    #[br(pre_assert(id==224))]
    TurnSpeed {
        speed: f32,
        lock_on_check: u8,
        unknown_05: u8,
        unknown_06: [u8; 2],
    },
    #[br(pre_assert(id == 608))]
    AnimSpeedGradient {
        speed_at_start: f32,
        speed_at_end: f32,
        unknown_08: [u32; 2],
    },
    #[br(pre_assert(id==792))]
    FootEffect {
        foot_effect_index: u16,
        unknown_02: u16,
        dummy_poly_id: i32,
        slot_id: i32,
        ignore_angle: u8,
        follow: u8,
        restrict: u8,
        extra_condition: u8,
    },
}

#[derive(Debug)]
pub struct Decoded<'a> {
    pub fields: Option<Fields>,
    /// Includes unclassified bytes before the following record. Never assume zero padding.
    pub tail: Raw<'a>,
}

impl<'a> Event<'a> {
    /// Decode only layouts checked for this bank. Other banks and types stay entirely raw.
    pub fn decode(&self, event_bank: u64) -> Result<Decoded<'a>> {
        let id = self.data.event_type;
        let mut cursor = Cursor::new(self.parameters.bytes);
        let fields = if event_bank == 37
            && matches!(id, 0..=2 | 16 | 66 | 67 | 96 | 129 | 198 | 224 | 608 | 792)
        {
            Some(Fields::read_le_args(&mut cursor, (id,)).map_err(|source| {
                TaeError::Parameters {
                    bank: event_bank,
                    event_type: id,
                    offset: self.parameters.offset,
                    source,
                }
            })?)
        } else {
            None
        };
        let n = cursor.position();
        let tail = Raw {
            offset: self.parameters.offset + n,
            bytes: &self.parameters.bytes[n as usize..],
        };
        Ok(Decoded { fields, tail })
    }
}
