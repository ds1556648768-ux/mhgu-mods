use mhfz_sdk::action::{BranchRules, Cursor, Step};
use mhgu_sdk::weapon::style::action::Actions;

const DATA: &[u8] = include_bytes!("../target/assets/tonfa.ftfa");
pub const HITZONE_WEIGHTS: u16 = mhfz_sdk::action::hitzone_weights(DATA);
const PARAMS: usize = DATA.len() - 152;
const CONTACTS: usize = 117;
const fn word(at: usize) -> usize {
    u32::from_le_bytes([DATA[at], DATA[at + 1], DATA[at + 2], DATA[at + 3]]) as usize
}
pub const fn param(offset: usize) -> u16 {
    let i = PARAMS + offset - 1400;
    u16::from_le_bytes([DATA[i], DATA[i + 1]])
}

pub const fn real_param(offset: usize) -> f32 {
    f32::from_bits(word(PARAMS + offset - 1400) as u32)
}
pub const ACTIONS: Actions = {
    assert!(word(0) == u32::from_le_bytes(*b"FTFA") as usize);
    assert!(word(4) == (153 << 16 | 3) && word(8) == CONTACTS);
    assert!(word(PARAMS - 4) == u32::from_le_bytes(*b"TFPR") as usize);
    assert!(word(MARTIAL_KING - 4) == u32::from_le_bytes(*b"TFMK") as usize);
    let mut set = Actions::new(0);
    let mut id = 0u8;
    while id < 153 {
        if word(16 + 24 * id as usize) != 0 {
            set = set.with(id);
        }
        id += 1;
    }
    let mut hop = HOP;
    while hop <= LAST_HOP {
        set = set.with(hop);
        hop += 1;
    }
    set.with(SPRINT).with(BRAKE)
};

fn records(id: u8, field: usize, stride: usize) -> &'static [u8] {
    let entry = 16 + 24 * usize::from(id) + 8 * field;
    let start = word(entry + 4);
    &DATA[start..start + stride * word(entry)]
}

pub const SPRINT: u8 = 200;
// 8181C818 and 8181C880 initialize both hunter+2856 and w11 work+478 to 2.
pub const INITIAL_FORM: u8 = 2;
pub const BRAKE: u8 = 201;
// Private slots for FZ common 107..110 and their second-hop variants 126..129.
pub const HOP: u8 = 202;
pub const LAST_HOP: u8 = HOP + 7;
pub fn hop_clip(id: u8) -> Option<u16> {
    (HOP..=LAST_HOP)
        .contains(&id)
        .then(|| [1011, 1013, 1014, 1012][usize::from((id - HOP) % 4)])
}
pub fn step(id: u8, index: u8) -> Option<Step> {
    if matches!(id, SPRINT | BRAKE) {
        // Common weapon table 825901F4, w11. The stop clip starts at zero.
        return (index == 0).then_some(Step {
            op: if id == SPRINT { 5 } else { 3 },
            clip: if id == SPRINT { 1008 } else { 1015 },
            start: 0,
            blend: 2,
            until: 0,
            loops: 1,
        });
    }
    if let Some(clip) = hop_clip(id) {
        return (index == 0).then_some(Step {
            op: 3,
            clip,
            start: 0,
            blend: 2,
            until: 0,
            loops: 1,
        });
    }
    Step::read(records(id, 0, 12), index)
}

pub fn eligible(condition: u16, form: u8, stamina: bool, ex: bool, charged: bool) -> bool {
    // 81ECBDB8 with 8182E032 == 3 (Extreme). Conditions 2/3 test length.
    match condition {
        0 | 7 | 21..=23 => true,
        1 | 24 => stamina,
        14 | 19 => charged,
        15 | 16 | 20 => ex,
        2 | 17 => form == 0,
        3 | 18 => form == 2,
        _ => false,
    }
}

static RULES: BranchRules = BranchRules {
    order: &[
        23, 12, 1, 0, 9, 13, 14, 15, 16, 18, 24, 25, 8, 6, 2, 21, 4, 7, 3, 19, 5, 10, 11, 20,
    ],
    combo_override: None,
    art_commands: (1 << 0) | (1 << 2) | (1 << 3),
};
pub fn cursor(id: u8) -> Cursor {
    if id >= SPRINT {
        Cursor::new(id, &[], &[], &RULES)
    } else {
        Cursor::new(id, records(id, 1, 40), records(id, 2, 12), &RULES)
    }
}

pub fn contact(id: u16) -> &'static [u8] {
    let p = word(12) + 40 * usize::from(id);
    &DATA[p..p + 40]
}

pub const fn gain(tier: u16, evaded: bool) -> u16 {
    let at = PARAMS - 52 + 4 * tier as usize + 2 * evaded as usize;
    u16::from_le_bytes([DATA[at], DATA[at + 1]])
}
pub const fn bonus(tier: u16) -> u8 {
    (word(PARAMS - 28 + 4 * tier as usize) - 100) as u8
}

const PUNCHES: usize = PARAMS - 52 - 25 * 3;
const MARTIAL_KING: usize = PUNCHES - 51 * 2 - CONTACTS;

pub fn martial_king_power(id: u16) -> u16 {
    u16::from(DATA[MARTIAL_KING + usize::from(id)])
}
pub fn punch_power(sequence: u8) -> u16 {
    u16::from(DATA[PUNCHES + usize::from(sequence.min(24)) * 3])
}
pub fn finishing_damage(hits: u8) -> u16 {
    let i = PUNCHES - 51 * 2 + 2 * usize::from(hits.min(50));
    u16::from_le_bytes([DATA[i], DATA[i + 1]])
}
