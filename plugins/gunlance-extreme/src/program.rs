//! Frontier w09 action steps, input windows and melee rows.
use mhfz_sdk::action::{BranchRules, Cursor, Step};
use mhgu_sdk::weapon::style::action::Actions;

const DATA: &[u8] = include_bytes!("../target/assets/gunlance.fgla");
pub(super) const HITZONE_WEIGHTS: u16 = mhfz_sdk::action::hitzone_weights(DATA);
const STATES: u8 = 82;
pub const SPRINT: u8 = 82;
pub const BRAKE: u8 = 83;
pub const BACK_HOP: u8 = 84;
pub const LEFT_HOP: u8 = 85;
pub const RIGHT_HOP: u8 = 86;
const AIMED_WYVERN_FIRST: u8 = 87;
const AIMED_WYVERN_LAST: u8 = AIMED_WYVERN_FIRST + 18;

pub const LONG_BACK_HOP: u8 = AIMED_WYVERN_LAST + 1;

// Keep all three action-packet bits for the chamber count.
pub const SHORT_CHAMBER_LEVEL: u8 = LONG_BACK_HOP + 1;
pub const SHORT_CHAMBER_RAISED: u8 = LONG_BACK_HOP + 2;
pub const STRONG_GUARD: u8 = SHORT_CHAMBER_RAISED + 1;
pub const STRONG_GUARD_RELEASE: u8 = STRONG_GUARD + 1;
pub const STRONG_GUARD_IMPACT: u8 = STRONG_GUARD + 2;
pub const STRONG_GUARD_RESUME: u8 = STRONG_GUARD + 3;
pub const STRONG_GUARD_WALK: u8 = STRONG_GUARD + 4;
pub const STRONG_GUARD_REAR: u8 = STRONG_GUARD + 5;
// FZ 817CD616 opens the frontal guard before 817CD6A8 enables the full stance.
pub const STRONG_GUARD_FRONT: f32 = 20.;
pub const STRONG_GUARD_ACTIVE: f32 = 40.;
pub const STRONG_GUARD_EXIT: f32 = 108.;

pub const fn source_state(slot: u8) -> u8 {
    match slot {
        SHORT_CHAMBER_LEVEL => 48,
        SHORT_CHAMBER_RAISED => 50,
        _ => slot,
    }
}

pub fn common_hop(state: u8) -> bool {
    matches!(state, BACK_HOP..=RIGHT_HOP | LONG_BACK_HOP)
}

pub fn hop(yaw: Option<u16>) -> u8 {
    // FZ 812063F8 routes command 82 through common actions 107–110.
    match yaw {
        Some(0..=0x6000) => RIGHT_HOP,
        Some(0xa000..=0xffff) => LEFT_HOP,
        Some(_) => LONG_BACK_HOP,
        None => BACK_HOP,
    }
}
pub const DRAW: u8 = 20;
pub const DRAW_SWEEP: u8 = 29;
pub const PROPULSION_SWEEP: u8 = 70;

pub const EMPTY: u8 = 14;
pub const HEAT_BLADE: u8 = 28;
pub const RECOIL: u8 = 7;
const PARAMS: usize = DATA.len() - 220;

pub fn is_sweep(state: u8) -> bool {
    matches!(state, DRAW_SWEEP | 46 | PROPULSION_SWEEP | 76)
}

pub fn can_deflect(state: u8) -> bool {
    // 81207560 only consumes blade recoil in these w09 states.
    matches!(state, 0 | 2 | 4 | 6 | 8..=11 | 15..=18 | 20..=22 | 51 | 52 | 75)
}

pub fn shell_cancels_recoil(state: u8, destination: u16) -> bool {
    // 81207560 skips recoil during advancing/draw thrust when command 6 is queued.
    matches!(state, 6 | DRAW | 52) && matches!(destination, 91 | 94)
}

pub const QUICK_RELOAD: usize = 0;
pub const QUICK_RELOAD_POWER: f32 = half(PARAMS + 6) as f32 / 1000.;
pub const WYVERN_WINDUP: usize = 2;
pub const WYVERN_COOLDOWN: usize = 3;
pub const FIRST_CHAMBER: usize = 4;
pub const NEXT_CHAMBER: usize = 5;
pub const IGNITION: usize = 6;
pub const IGNITION_SHARPNESS_COST: i32 = half(PARAMS + 18) as i32;
// FZ 8181EE9E reads the same base value for the separate ignition timer.
pub const IGNITION_COOLDOWN: usize = WYVERN_COOLDOWN;
// FZ w09 parameters +284 and +288. The port maps these two reductions
// to GU's artillery skill levels.
pub const WYVERN_COOLDOWN_STRONG_REDUCTION: f32 = f32::from_bits(word(PARAMS + 20));
pub const WYVERN_COOLDOWN_WEAK_REDUCTION: f32 = f32::from_bits(word(PARAMS + 24));

pub fn timer(index: usize) -> f32 {
    // FZ timers tick at 30 Hz, while GU elapsed time is in 60 Hz frames.
    2. * f32::from(half(PARAMS + 4 + 2 * index))
}

pub fn burst_limit(shell_type: u32) -> u8 {
    [8, 4, 5][shell_type as usize] // FZ 824F0594.
}

pub fn burst_frames(state: u8, rounds: u8) -> &'static [u8] {
    // Vita 81207374 indexes 824F0594 by shell type, then by the
    // starting round count and the index of the next shot.
    match (state, rounds) {
        (30 | 31, 1..) => &[50],
        (42 | 44, 1) => &[50],
        (42 | 44, 2) => &[48, 50],
        (42 | 44, 3) => &[46, 48, 50],
        (42 | 44, 4) => &[44, 46, 48, 50],
        (43 | 45, 1) => &[36],
        (43 | 45, 2) => &[36, 38],
        (43 | 45, 3) => &[34, 36, 38],
        (43 | 45, 4) => &[32, 34, 36, 38],
        (43 | 45, 5) => &[32, 34, 36, 38, 40],
        _ => &[],
    }
}

pub fn fire_cooldown(shell_type: u32, charge: u8, barrage: bool) -> f32 {
    let scale = if charge == 0 {
        1.
    } else {
        let offset = PARAMS + 28 + 96 * usize::from(barrage);
        f32::from_bits(word(
            offset + 32 * shell_type as usize + 4 * usize::from(charge - 1),
        ))
    };
    // Frontier truncates the shell multiplier at 30 Hz before applying skills.
    2. * ((timer(WYVERN_COOLDOWN) * 0.5 * scale) as u16) as f32
}

const fn half(at: usize) -> u16 {
    u16::from_le_bytes([DATA[at], DATA[at + 1]])
}

const fn word(at: usize) -> u32 {
    u32::from_le_bytes([DATA[at], DATA[at + 1], DATA[at + 2], DATA[at + 3]])
}

pub const ACTIONS: Actions = {
    assert!(word(0) == u32::from_le_bytes(*b"FGLA") && half(4) == 3 && half(6) == STATES as u16);
    assert!(word(PARAMS) == u32::from_le_bytes(*b"GLP1"));
    let mut actions = Actions::new(0)
        .with(SPRINT).with(BRAKE).with(BACK_HOP).with(LEFT_HOP).with(RIGHT_HOP).with(LONG_BACK_HOP)
        .with(SHORT_CHAMBER_LEVEL).with(SHORT_CHAMBER_RAISED)
        .with(STRONG_GUARD).with(STRONG_GUARD_RELEASE)
        .with(STRONG_GUARD_IMPACT).with(STRONG_GUARD_RESUME)
        .with(STRONG_GUARD_WALK).with(STRONG_GUARD_REAR);
    let mut state = 0;
    while state < STATES {
        if word(16 + 24 * state as usize) != 0 || native_motion(state, 0).is_some() {
            actions = actions.with(state);
        }
        state += 1;
    }
    state = AIMED_WYVERN_FIRST;
    while state <= AIMED_WYVERN_LAST {
        actions = actions.with(state);
        state += 1;
    }
    actions
};

pub fn high_wyvern(state: u8) -> bool {
    matches!(state, 60 | 61 | AIMED_WYVERN_FIRST..=AIMED_WYVERN_LAST)
}

pub fn wyvern_discharge(state: u8, aim: i8) -> u8 {
    // FZ 824F05D0 blends 1452 into 1451; state 38 starts at the other end.
    let weight = match state {
        37 => aim.unsigned_abs() / 5,
        38 => 20 - aim.unsigned_abs() / 5,
        _ => return 59,
    };
    match weight {
        0 => 60,
        20 => 61,
        _ => AIMED_WYVERN_FIRST + weight - 1,
    }
}

pub fn wyvern_clips(state: u8, clip: u16, short: bool) -> (u16, u16) {
    let source = match (short, clip) {
        (true, 1408 | 1440) => 1468,
        (true, 1463) => 1469,
        (true, 1452) => 1472,
        (true, 1451) => 1471,
        _ => clip,
    };
    let motion = if (AIMED_WYVERN_FIRST..=AIMED_WYVERN_LAST).contains(&state) {
        let first = if short { 1238 } else { 1219 };
        first + u16::from(state - AIMED_WYVERN_FIRST)
    } else {
        source
    };
    (motion, source)
}

pub fn wyvern_pose(state: u8, aim: i8) -> (u16, u16) {
    let clip = match state {
        37 => 1217,
        38 => 1218,
        _ if aim < 0 => 1216,
        _ => 1215,
    };
    (clip, 4 * u16::from(aim.unsigned_abs() / 5))
}

static BRANCH_RULES: BranchRules = BranchRules {
    // Local player command priority in Vita 81205A28.
    order: &[1, 0, 10, 9, 2, 4, 8, 3, 5, 7, 6, 12, 11],
    combo_override: Some((3..=5, 6..=8)),
    art_commands: 1,
};

fn records(state: u8, field: usize, stride: usize) -> &'static [u8] {
    if state >= STATES {
        return &[];
    }
    let row = 16 + 24 * usize::from(state) + 8 * field;
    let offset = word(row + 4) as usize;
    &DATA[offset..offset + stride * word(row) as usize]
}

pub fn cursor(state: u8) -> Cursor {
    Cursor::new(
        state,
        records(state, 1, 40),
        records(state, 2, 12),
        &BRANCH_RULES,
    )
}

// FZ native steps are outside the w09 action array. The first two columns
// of 824F05AC are the neutral Wyvern Fire poses, and 824F05D0 holds discharge.
const fn native_motion(state: u8, index: u8) -> Option<(u16, u16, u16)> {
    match (state, index) {
        (3, 0) => Some((1407, 4, 3)),
        (3, 1) => Some((1418, 0, 5)),
        (37, 0) => Some((1442, 4, 3)),
        (37, 1) => Some((1444, 0, 5)),
        (38, 0) => Some((1441, 4, 3)),
        (38, 1) => Some((1443, 0, 5)),
        (59, 0) => Some((1408, 0, 3)),
        (60, 0) => Some((1452, 0, 3)),
        (61, 0) => Some((1451, 0, 3)),
        (AIMED_WYVERN_FIRST..=AIMED_WYVERN_LAST, 0) => Some((1452, 0, 3)),
        // 824F04BC and 824F04D0, loading and short discharge.
        (47, 0) => Some((1437, 4, 3)),
        (47, 1) => Some((1438, 0, 5)),
        (49, 0) => Some((1460, 4, 3)),
        (49, 1) => Some((1461, 0, 5)),
        (48, 0) => Some((1440, 0, 3)),
        (50, 0) => Some((1463, 0, 3)),
        (SPRINT, 0) => Some((1030, 2, 5)),
        // Vita 817E67EC starts the w09 brake with blend parameter 2.
        (BRAKE, 0) => Some((1031, 2, 3)),
        // FZ 2:95–99 and weapon 9's row at 825904FC.
        (STRONG_GUARD | STRONG_GUARD_RESUME, 0) => Some((1447, 4, 5)),
        (STRONG_GUARD_RELEASE, 0) => Some((1448, 0, 5)),
        (STRONG_GUARD_IMPACT, 0) => Some((1449, 0, 5)),
        (STRONG_GUARD_WALK, 0) => Some((1450, 0, 5)), // FZ 0:185.
        (STRONG_GUARD_REAR, 0) => Some((1099, 0, 5)), // FZ 2:6, common clip 204.
        (BACK_HOP | LONG_BACK_HOP, 0) => Some((1016, 4, 3)),
        (LEFT_HOP, 0) => Some((1014, 4, 3)),
        (RIGHT_HOP, 0) => Some((1015, 4, 3)),
        _ => None,
    }
}

pub fn step(state: u8, index: u8) -> Option<Step> {
    if let Some((clip, blend, op)) = native_motion(state, index) {
        Some(Step {
            op,
            clip,
            start: if state == STRONG_GUARD_RESUME { 90 } else { 0 },
            blend,
            until: 0,
            loops: 1,
        })
    } else {
        Step::read(records(state, 0, 12), index)
    }
}

pub struct Strike {
    pub start: u16,
    pub duration: u16,
    pub power: u16,
    pub source_hitstop: u8,
}

// 81DBE87E creates a second SDT contact while w09's ignition flag is set.
pub fn ignition_strike(id: u16) -> Option<(Strike, u16)> {
    let id = match id {
        63..=67 => id + 61,
        70 => 129,
        150 => 171,
        151 => 172,
        169 => 173,
        209 => 210,
        254 => 269,
        _ => return None,
    };
    let at = word(12) as usize + 40 * usize::from(id);
    Some((strike(id)?, half(at + 24)))
}

pub fn strike(id: u16) -> Option<Strike> {
    if u32::from(id) >= word(8) {
        return None;
    }
    let at = word(12) as usize + 40 * usize::from(id);
    Some(Strike {
        start: half(at),
        duration: half(at + 2),
        power: half(at + 4),
        source_hitstop: DATA[at + 29],
    })
}

// FZ 81206314 selects opposite branch rows with and without Recoil Reduction.
pub fn eligible(condition: u16, heat_blade: bool, reduced_recoil: bool) -> bool {
    match condition {
        0 | 1 | 4 | 6 => true,
        2 => !reduced_recoil,
        3 => reduced_recoil,
        7 => heat_blade,
        _ => false,
    }
}

// FZ 812063F8 resolves transition IDs 82..107 before playing an action.
pub fn destination(
    id: u16,
    loaded: bool,
    can_reload: bool,
    heat_blade: bool,
    shell_type: u32,
    cooled: bool,
    ignition_ready: bool,
) -> u8 {
    match id {
        85 => 0,
        86 => 4,
        87 => {
            if can_reload {
                27
            } else {
                4
            }
        }
        91..=99 if !loaded => EMPTY,
        91..=99 => {
            const NORMAL: [u8; 9] = [1, 24, 53, 12, 25, 54, 13, 26, 55];
            const CHARGED: [u8; 9] = [34, 34, 56, 35, 35, 57, 36, 36, 58];
            let table = if heat_blade { CHARGED } else { NORMAL };
            table[usize::from(id - 91)]
        }
        100 if !loaded => 32,
        100 => {
            (if heat_blade {
                [31, 44, 45]
            } else {
                [30, 42, 43]
            })[shell_type as usize]
        }
        101..=103 if !cooled => 19,
        101..=103 => [3, 37, 38][usize::from(id - 101)],
        104 | 105 if !loaded => EMPTY,
        104 => 47,
        105 => 49,
        106 if ignition_ready && !heat_blade => HEAT_BLADE,
        106 => 80,
        107 if loaded => {
            if heat_blade {
                81
            } else {
                72
            }
        }
        107 => 71,
        _ => id as u8,
    }
}
