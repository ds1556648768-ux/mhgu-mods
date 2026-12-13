//! MHXR Accel Axe (we15 / 爆速斧) combat state machine for MHGU Switch 1.4 / Recomp.
//! Author / Credit: knivesphere (Bilibili / B站ID: knivesphere)
//!
use crate::{
    fx::{self, Route as Fx},
    gauge, media, motion,
};
use core::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, Ordering};
use mhgu_sdk::{
    sync::Shared,
    weapon::style::{
        Input, PASS,
        action::{self, Actions, MotionFrame},
        guard::InPlaceGuard,
        hunter,
        input::{self, Buttons, PadButton},
        movement,
        remote::{self, PeerStates, Roster},
    },
};
use mhxr_sdk::input::{STICK_DEADZONE, StickFlick};

// Action IDs (0..=29)
pub const ACT_COMBO_1: u8 = 0; // 纵斩踏步斩 (1401)
pub const ACT_COMBO_2: u8 = 1; // 横扫斩 (1402)
pub const ACT_COMBO_3: u8 = 2; // 爆速重斩 (1403)
pub const ACT_DRAW_SLASH: u8 = 3; // 拔刀纵斩 (1440 -> 1401@20)
pub const ACT_BURST_COMBO: u8 = 4; // 爆破连斩 A1 (1404)
pub const ACT_RISING_SLASH: u8 = 5; // 上捞喷射斩 A2 (1405)
pub const ACT_JET_DASH_START: u8 = 6; // 普通喷射起步 (1025)
pub const ACT_JET_DASH_LOOP: u8 = 7; // 喷射冲刺循环 (1026)
pub const ACT_JET_DASH_BRAKE: u8 = 8; // 喷射刹停 (1027)
pub const ACT_DASH_SLASH: u8 = 9; // 喷射突进斩 (1406)
pub const ACT_HYPER_DASH_SLASH: u8 = 10; // 炮击连续回旋斩 (1414)
pub const ACT_BURST_CHARGE: u8 = 11; // 自由态或突进斩后 X+A 蓄力 (1415 -> 1419)
pub const ACT_FULL_BURST: u8 = 12; // 满蓄大爆破解放斩 (1420)
pub const ACT_BACK_AVOID: u8 = 13; // 喷射后空翻回避反击 (1421, 支持左摇杆定向)
pub const ACT_JET_JUMP: u8 = 14; // 喷射腾空起跳 (1021 -> 1022 -> 1023)
pub const ACT_DASH_FALL: u8 = 15; // 空中跳跃纵斩 (1407 -> 落地 1401@40 -> X接X2)
pub const ACT_BURST_FALL_LOOP: u8 = 16; // 空中炮击下落回旋斩 (1409 hover -> 1410 dive)
pub const ACT_BURST_FALL_LAND: u8 = 17; // 爆破俯冲砸地终结 (1411)
pub const ACT_FULL_ACCEL: u8 = 18; // Full Accel 爆发 (1422, Select 键)
pub const ACT_SPINNING_BURST: u8 = 19; // 霸玉大回旋爆破斩 (1452)
pub const ACT_COMBO_2_FROM_DASH: u8 = 20; // 突进斩派生横扫 (1443 -> 1402@24)
pub const ACT_DRAW_BURST: u8 = 21; // 拔刀爆破连斩 (1441 -> 1404@22)
pub const ACT_DRAW_JET_DASH: u8 = 22; // 拔刀喷射突进 (1442 -> 1025@8)
pub const ACT_BURST_CHARGE_COMBO: u8 = 23; // 喷气上捞后长按 X+A 加速蓄力 (1418 -> 1419)
// Leave slot 24 unused to keep the remaining network action IDs stable.
pub const ACT_DASH_PIVOT: u8 = 25; // 普通冲刺重复点按R连续变向 (1412, 4燃料, 平滑转向最多90°)
pub const ACT_AIR_DASH_SLASH: u8 = 26; // 空中冲刺斩 (1451, 左摇杆+R+X)
pub const ACT_GROUND_DASH_SLASH: u8 = 27; // 地面冲刺斩 (1453, 左摇杆+R+X)

pub const ACT_COMBO_2_FROM_BURST: u8 = 28; // 爆破连斩转身横扫 (1454 -> 1402@24)

pub const ACT_LATE_SLAM: u8 = 29; // 横扫后段接爆速重斩 (1455)

pub const ACTIONS: Actions = Actions::new(24)
    .with(ACT_DASH_PIVOT)
    .with(ACT_AIR_DASH_SLASH)
    .with(ACT_GROUND_DASH_SLASH)
    .with(ACT_COMBO_2_FROM_BURST)
    .with(ACT_LATE_SLAM);

fn axe_action(current: (u16, u16)) -> Option<u8> {
    action::custom_id(current.0, current.1).filter(|&id| ACTIONS.contains(id))
}

fn jet_run(id: u8) -> bool {
    matches!(
        id,
        ACT_JET_DASH_START | ACT_DRAW_JET_DASH | ACT_JET_DASH_LOOP | ACT_DASH_PIVOT
    )
}

pub unsafe extern "C" fn run_commands(
    actor: u32,
    table: u32,
) -> *const action::command::CommandSet {
    if axe_action(unsafe { action::current(actor) }).is_some_and(jet_run) {
        movement::climb_commands(table)
    } else {
        core::ptr::null()
    }
}

fn crossing((group, slot): (u16, u16)) -> bool {
    (group == 1 && movement::CLIMBS.contains(&slot)) || (group == 4 && matches!(slot, 3 | 14 | 23))
}

unsafe fn ledge_airborne(actor: u32, current: (u16, u16)) -> bool {
    matches!(current, (4, 14 | 23)) && unsafe { *((actor + 9477) as *const u8) == 2 }
}

/// Unified wg15 weapon hatch & central 3-rod retraction gimmick slots
const HATCH_CLOSED: u8 = 0; // Flaps closed, lever upright, 3 center rods retracted -24cm inside
const HATCH_OPENING: u8 = 1; // 11f opening transition (flaps + lever + 3 rods extending)
const HATCH_CLOSING: u8 = 2; // 11f closing transition (flaps + lever + 3 rods retracting)
const HATCH_STATIC_OPEN: u8 = 7; // 1f static fully open (zero flapping)

/// Preceding input buffer (22f for 60Hz pad).
#[derive(Clone, Copy, PartialEq, Eq)]
enum BufferedInput {
    None,
    X,
    A,
    XA,
    Roll,
    BackAvoid,
    JetDash,
    JetJump,
    Dash(DashAttack),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DashAttack {
    Slash,
    Spin,
}

const BUFFER_TTL: f32 = 22.0;
// Stop chaining before the axe turns back toward idle in 1401 and 1402.
const X1_CHAIN_END: f32 = 72.0;
const X2_CHAIN_END: f32 = 88.0;
const X1_BLEND_START: f32 = 62.0;
const X2_BLEND_START: f32 = 74.0;
const RESTART_BUFFER: f32 = 10.0;
/// Max press-to-release duration for a clean `R` tap inside `ACT_JET_DASH_LOOP`.
const R_DASH_TAP_MAX_FRAMES: f32 = 28.0;
/// Hold duration for the A-chain speed bonus and the uppercut's X+A charge.
const CHAIN_HOLD_FRAMES: f32 = 12.0;
const XA_NEUTRAL_HOLD_FRAMES: f32 = 8.0;

// ---------------------------------------------------------------------------
// Raw Physical Pad Snapshot (sticky `held` + OR-accumulated `pressed` edges)
// ---------------------------------------------------------------------------

// Wait up to one 30 Hz poll for the other face button. Store only the
// unfinished pair, never the entire pad or an already paid action.
#[derive(Clone, Copy)]
struct PendingPair {
    scope: (u16, u16),
    keys: u16,
    remaining: f32,
}

fn ground_commands(id: u8, phase: u8) -> bool {
    match id {
        ACT_BURST_CHARGE | ACT_BURST_CHARGE_COMBO | ACT_BURST_FALL_LOOP => false,
        ACT_JET_JUMP => phase == 2,
        ACT_DASH_FALL | ACT_AIR_DASH_SLASH => phase == 1,
        _ => true,
    }
}

#[derive(Clone, Copy, Default)]
struct RawPad {
    actor: u32,
    held: u16,
    pressed: u16,
    valid: bool,
    polled: bool,
    suppressed: bool,
}

impl RawPad {
    const RXA: u16 = PadButton::R as u16 | PadButton::X as u16 | PadButton::A as u16;

    fn record(&mut self, actor: u32, pad: &Buttons) {
        if !self.valid || self.actor != actor {
            self.pressed = 0;
        }
        self.actor = actor;
        self.held = pad.held;
        self.pressed |= pad.pressed;
        self.valid = true;
        self.polled = true;
        self.suppressed = false;
    }

    fn spin_pressed(&self) -> bool {
        !self.held(PadButton::Zl)
            && self.pressed & Self::RXA != 0
            && (self.held | self.pressed) & Self::RXA == Self::RXA
    }

    fn resolve_pair(&mut self, current: (u16, u16), drawn: bool, raw_dt: f32, b: &mut BattleState) {
        use PadButton::*;
        let pending = b.pending_pair.take();
        let free = is_free_drawn(current);
        if !drawn
            || self.suppressed
            || self.held(Zl)
            || self.pressed(B)
            || !axe_action(current).map_or(free || current == (1, 6), |id| {
                ground_commands(id, b.sub_phase)
            })
        {
            return;
        }

        // Standing and walking are the same input context. A roll or a
        // different attack must never inherit a delayed R+X or R+A.
        let scope = if free { (1, 0) } else { current };
        if self.spin_pressed() {
            return;
        }
        if let Some(mut pair) = pending.filter(|p| p.scope == scope) {
            // GU can dispatch more than once for a single pad sample.
            if self.polled {
                pair.remaining -= raw_dt;
            }
            let completed = self.pressed & (Self::RXA ^ pair.keys) != 0;
            if completed || pair.remaining <= 0.0 || self.held & pair.keys != pair.keys {
                self.pressed |= pair.keys;
            } else {
                b.pending_pair = Some(pair);
            }
            return;
        }
        let keys = (self.held | self.pressed) & Self::RXA;
        if self.pressed & keys != 0 && keys & R as u16 != 0 && keys != R as u16 {
            b.pending_pair = Some(PendingPair {
                scope,
                keys,
                remaining: 2.0,
            });
            self.pressed &= !Self::RXA;
            b.buf_cmd = BufferedInput::None;
            b.buf_ttl = 0.0;
            b.roll_buf = BufferedInput::None;
        }
    }

    fn dash_slash_pressed(&self) -> bool {
        use PadButton::*;
        !self.held(Zl)
            && (((self.held(R) || self.pressed(R)) && self.pressed(X))
                || (self.held(X) && self.pressed(R)))
    }

    fn held(&self, btn: PadButton) -> bool {
        self.held & (btn as u16) != 0
    }
    fn pressed(&self, btn: PadButton) -> bool {
        self.pressed & (btn as u16) != 0
    }
}

static RAW_PAD: Shared<RawPad> = Shared::new(RawPad {
    actor: 0,
    held: 0,
    pressed: 0,
    valid: false,
    polled: false,
    suppressed: false,
});

/// True when GU's item bar, supply box / menu UI, cutscene, or forced interaction owns the buttons.
unsafe fn gameplay_input_suppressed(actor: u32) -> bool {
    unsafe {
        !input::commands_enabled(actor)
            || action::forced(actor)
            || input::item_selector_active(actor)
    }
}

fn is_free_drawn(current: (u16, u16)) -> bool {
    movement::ground_idle(current)
        || matches!(
            current,
            (1, 0 | 4 | 5 | 46 | 47 | 48) | (2, 0..=3 | 5 | 16 | 30) | (32, 0 | 1 | 6 | 9)
        )
}

/// Low-level GU input filter (Tonfa / Magnet Spike pattern).
/// Captures ALL raw physical buttons (including `R` and `ZR`/`R2`), keeps `held` sticky so
/// double-`dispatch` ticks NEVER fall back to masked `Pad::sample`, and masks weapon-owned chords
/// from GU's native ground dispatcher. Free movement keeps native roll and sheathe.
pub unsafe extern "C" fn input_filter(actor: u32, pad: &mut Buttons) {
    const X: u16 = PadButton::X as u16;
    const A: u16 = PadButton::A as u16;
    const B: u16 = PadButton::B as u16;
    const Y: u16 = PadButton::Y as u16;
    const R: u16 = PadButton::R as u16;
    const ZL: u16 = PadButton::Zl as u16;
    const ZR: u16 = PadButton::Zr as u16;

    let current = unsafe { action::current(actor) };
    let drawn = unsafe { action::weapon_drawn(actor) };
    let custom = axe_action(current);
    let item_sel = unsafe { input::item_selector_owns_buttons(actor, pad) };
    let forced = unsafe { action::forced(actor) };
    let raw = unsafe { Buttons::native(actor) };
    let raw_live = raw.held | raw.pressed | raw.released;

    // Ignore secondary empty pad passes when actor has live raw input (matches Tonfa `controls.rs`).
    if (pad.held | pad.pressed | pad.released) == 0 && raw_live != 0 {
        return;
    }

    let free = is_free_drawn(current);
    let in_roll = drawn && current == (1, 6);
    let in_ukemi = current.0 == 64;

    // During blown-away Ukemi (`group == 64`), GU sets `forced` while falling/sliding —
    // ALWAYS record raw buttons unless item selector owns the pad, and never mask native recovery!
    if in_ukemi {
        if !item_sel {
            RAW_PAD.with(|p| p.record(actor, pad));
        }
        return;
    }

    if item_sel || forced || (!drawn && custom.is_none()) {
        RAW_PAD.with(|p| {
            p.actor = actor;
            p.valid = false;
            p.held = 0;
            p.pressed = 0;
            p.suppressed = item_sel || forced;
        });
        return;
    }

    let ledge = drawn && unsafe { ledge_airborne(actor, current) };
    if !free && custom.is_none() && !in_roll && !ledge {
        RAW_PAD.with(|p| {
            p.actor = actor;
            p.valid = false;
            p.held = 0;
            p.pressed = 0;
            p.suppressed = false;
        });
        return;
    }

    // Save raw buttons BEFORE masking anything from GU!
    // OR-accumulate `pressed` so 60Hz double-polls before 30Hz `dispatch` NEVER drop an edge!
    RAW_PAD.with(|p| p.record(actor, pad));

    // Always hide `R` while drawn in free/custom/roll state so GU never triggers native sprint/guard.
    // While `ZL` (`L2`) is held/pressed (MHGU Type-3 `ZL + Y/X/A` Hunter Arts scheme), NEVER hide
    // face buttons (`X/A/B/Y`) from GU so GU's Hunter Art resolver receives `ZL + Y/X/A` cleanly!
    // While `R` is held or pressed (without `ZL`), hide `B`, `A`, `X`, `Y` to prevent native actions, including sheathing on the unused R+Y chord.
    // During Burst Charge, ALSO hide `ZR` (`R2`) so GU doesn't eat `R2` into camera/hunter-art!
    let r_active = (pad.held | pad.pressed) & R != 0;
    let zl_active = (pad.held | pad.pressed) & ZL != 0;
    let in_charge = matches!(custom, Some(ACT_BURST_CHARGE | ACT_BURST_CHARGE_COMBO));
    let mut hide = R;
    if !zl_active {
        // The loop selects moving sheathe itself. Never queue GU's ordinary
        // sheathe behind it or while the hunter is braking.
        if matches!(custom, Some(ACT_JET_DASH_LOOP | ACT_JET_DASH_BRAKE)) {
            hide |= Y;
        }
        if r_active {
            hide |= B | A | X | Y;
        } else if (free || ledge) && (pad.held | pad.pressed) & (X | A) != 0 {
            hide |= X | A;
        }
    }
    if in_charge {
        hide |= ZR;
    }
    pad.held &= !hide;
    pad.pressed &= !hide;
    pad.previous_pressed &= !hide;
    pad.released &= !hide;
}

/// Sample physical pad buttons (keeps sticky `held` alive across double `dispatch` calls; only clears `pressed`!).
/// Respects GU item-selector, supply-box/menu UI suppression, and forced interaction locks so we NEVER hijack
/// non-combat buttons (item bar, supply box, vine climbing, gathering, carving, menus).
unsafe fn sample_raw_pad(actor: u32) -> RawPad {
    if unsafe { gameplay_input_suppressed(actor) } {
        return RawPad {
            actor,
            suppressed: true,
            ..RawPad::default()
        };
    }
    let from_filter = RAW_PAD.with(|p| {
        if p.actor == actor && p.suppressed {
            return Some(RawPad {
                actor,
                suppressed: true,
                ..RawPad::default()
            });
        }
        if p.valid && p.actor == actor {
            let snap = *p;
            p.polled = false;
            p.pressed = 0; // Consume edge ONLY; keep `valid` & `held` sticky until next filter pass!
            Some(snap)
        } else {
            None
        }
    });
    if let Some(snap) = from_filter {
        return snap;
    }
    // When `input_filter` did not run (e.g. sheathed state), read GU's FILTERED gameplay buttons (`5108`/`5112`)
    // instead of raw unfiltered `Pad::sample` (`5116`/`5124`) so UI overlays (supply box, menus, item bar) stay clean!
    let Buttons { held, pressed, .. } = unsafe { Buttons::filtered(actor) };
    RawPad {
        actor,
        held,
        pressed,
        valid: true,
        polled: true,
        suppressed: false,
    }
}

// ---------------------------------------------------------------------------
// GU Blown-Away Touchdown Ukemi Recovery (`group == 64`, excluding butt-sit!)
// Triggers `Left Stick + R + A` -> Back Avoid at 0.5–0.6s after touchdown (24..48f window + pre-input)!
// ---------------------------------------------------------------------------

#[derive(Clone, Copy)]
struct UkemiRecovery {
    active_slot: u16,
    was_airborne: bool,
    touched_down: bool,
    ground_timer: f32,
    queued: bool,
}

const INIT_UKEMI: UkemiRecovery = UkemiRecovery {
    active_slot: u16::MAX,
    was_airborne: false,
    touched_down: false,
    ground_timer: 0.0,
    queued: false,
};

impl UkemiRecovery {
    fn reset(&mut self) {
        *self = INIT_UKEMI;
    }

    unsafe fn sample(
        &mut self,
        actor: u32,
        (group, slot): (u16, u16),
        raw_dt: f32,
        ra_pressed: bool,
    ) -> bool {
        // Strictly ignore non-knockback, standing flinch (0, 1), and butt-sit / 屁股着地 (2, 3)!
        if group != 64 || matches!(slot, 0 | 1 | 2 | 3) {
            self.reset();
            return false;
        }
        // Never allow recovery when hunter HP <= 0 (carting)!
        if !unsafe { hunter::is_alive(actor) } {
            self.reset();
            return false;
        }
        if self.active_slot != slot {
            self.active_slot = slot;
            self.was_airborne = false;
            self.touched_down = false;
            self.ground_timer = 0.0;
            self.queued = false;
        }
        let phase = unsafe { action::phase(actor) };
        let height = unsafe { movement::height_above_floor(actor) };

        if phase == 1 || height > 12.0 {
            self.was_airborne = true;
            if phase == 1 && height > 18.0 {
                self.touched_down = false;
                self.ground_timer = 0.0;
            }
        }

        // Detect touchdown after being launched/blown away (`phase >= 2` or landed back near floor)
        let on_ground = (self.was_airborne || phase >= 2) && (phase >= 2 || height <= 4.0);
        if on_ground {
            if !self.touched_down {
                self.touched_down = true;
                self.ground_timer = 0.0;
            } else {
                self.ground_timer += raw_dt;
            }
            if ra_pressed && self.ground_timer <= 48.0 {
                self.queued = true;
            }
            // 0.5–0.6s (`30..36f`) touchdown ukemi node (generous `28..=48f` with pre-input)!
            if self.queued && (28.0..=48.0).contains(&self.ground_timer) {
                self.reset();
                return true;
            }
        } else if ra_pressed && self.was_airborne && height < 120.0 {
            // Allow buffering `R+A` just before hitting the ground!
            self.queued = true;
        }
        false
    }
}

// ---------------------------------------------------------------------------
// Strong armor uses GU's in-place guard eligibility and damage settlement.
// ---------------------------------------------------------------------------

unsafe extern "C" fn armor_damage<const DIVISOR: i32>(
    _actor: u32,
    _angle: u16,
    _power: u32,
    damage: i32,
) -> i32 {
    if damage <= 0 {
        return 0;
    }
    (damage.saturating_add(DIVISOR / 2) / DIVISOR).max(1)
}

static HALF_DAMAGE: InPlaceGuard = InPlaceGuard {
    half_angle: 0x8000,
    settle: armor_damage::<2>,
};
static FIFTH_DAMAGE: InPlaceGuard = InPlaceGuard {
    half_angle: 0x8000,
    settle: armor_damage::<5>,
};

pub unsafe extern "C" fn in_place_guard(actor: u32) -> *const InPlaceGuard {
    // GU owns the scene-time evade clock. Do not turn an evaded hit into chip damage.
    if unsafe { movement::evade_invulnerability_remaining(actor) } > 0.0 {
        return core::ptr::null();
    }
    let frame = unsafe { MotionFrame::sample(actor).frame };
    let rule = match axe_action(unsafe { action::current(actor) }) {
        Some(ACT_HYPER_DASH_SLASH) if (18.0..88.0).contains(&frame) => &HALF_DAMAGE,
        Some(ACT_BURST_FALL_LAND) if (0.0..20.0).contains(&frame) => &HALF_DAMAGE,
        Some(ACT_FULL_BURST) if (0.0..165.0).contains(&frame) => &FIFTH_DAMAGE,
        Some(ACT_SPINNING_BURST) if (0.0..145.0).contains(&frame) => &FIFTH_DAMAGE,
        _ => return core::ptr::null(),
    };
    core::ptr::from_ref(rule)
}

// ---------------------------------------------------------------------------
// Multiplayer Remote Peer Playback & Position State
// (Fixes `hunter::equipped_weapon == Some(18)` bug that wiped PEERS every frame,
//  binds peer banks safely, replays overwritten motion layers, & drives full peer VFX/SFX!)
// ---------------------------------------------------------------------------

struct PeerState {
    dash_age: f32,
    active_id: u8,
    sub_phase: u8,
    packed: Option<u16>,
    banks_bound: bool,
    hatch_slot: u8,
    full_accel: bool,
    combo3_left_hand: bool,
    air_dash_landed: bool,
}

impl PeerState {
    fn new() -> Self {
        Self {
            dash_age: 0.,
            active_id: u8::MAX,
            sub_phase: 0,
            packed: None,
            banks_bound: false,
            hatch_slot: HATCH_CLOSED,
            full_accel: false,
            combo3_left_hand: false,
            air_dash_landed: false,
        }
    }
}

static PEERS: PeerStates<PeerState> = PeerStates::new();

// Lock-free atomic snapshots so GU's synchronous multiplayer callbacks (`pack_action` ->
// `encode_action_state` / `encode_position_state`, `part_motion` -> `hatch_slot`, `socket` ->
// `combo3_from_left_hand`, `gauge::is_full_accel` -> `peer_is_full_accel`) NEVER re-enter
// `LOCAL` or `PEERS` spinlocks and can NEVER deadlock!
static SNAP_LOCAL_ACTOR: AtomicU32 = AtomicU32::new(0);
static SNAP_LOCAL_HATCH: AtomicU8 = AtomicU8::new(HATCH_CLOSED);
static SNAP_LOCAL_AIR_DASH_LANDED: AtomicBool = AtomicBool::new(false);

static SNAP_PEER_ACTOR: [AtomicU32; remote::PLAYER_COUNT] =
    [const { AtomicU32::new(0) }; remote::PLAYER_COUNT];
static SNAP_PEER_ACTIVE_ID: [AtomicU8; remote::PLAYER_COUNT] =
    [const { AtomicU8::new(u8::MAX) }; remote::PLAYER_COUNT];
static SNAP_PEER_HATCH: [AtomicU8; remote::PLAYER_COUNT] =
    [const { AtomicU8::new(HATCH_CLOSED) }; remote::PLAYER_COUNT];
static SNAP_PEER_FULL_ACCEL: [AtomicBool; remote::PLAYER_COUNT] =
    [const { AtomicBool::new(false) }; remote::PLAYER_COUNT];
static SNAP_PEER_COMBO3_LEFT: [AtomicBool; remote::PLAYER_COUNT] =
    [const { AtomicBool::new(false) }; remote::PLAYER_COUNT];

#[inline]
fn sync_local_snap(b: &BattleState) {
    SNAP_LOCAL_ACTOR.store(b.actor, Ordering::Relaxed);
    SNAP_LOCAL_HATCH.store(b.hatch_slot, Ordering::Relaxed);
    SNAP_LOCAL_AIR_DASH_LANDED.store(
        b.active_id == ACT_AIR_DASH_SLASH && b.sub_phase == 1,
        Ordering::Relaxed,
    );
}

#[inline]
fn sync_peer_snap(index: usize, actor: u32, p: Option<&PeerState>) {
    if index >= remote::PLAYER_COUNT {
        return;
    }
    if actor == 0 {
        SNAP_PEER_ACTOR[index].store(0, Ordering::Relaxed);
        SNAP_PEER_ACTIVE_ID[index].store(u8::MAX, Ordering::Relaxed);
        SNAP_PEER_HATCH[index].store(HATCH_CLOSED, Ordering::Relaxed);
        SNAP_PEER_FULL_ACCEL[index].store(false, Ordering::Relaxed);
        SNAP_PEER_COMBO3_LEFT[index].store(false, Ordering::Relaxed);
    } else if let Some(p) = p {
        SNAP_PEER_ACTOR[index].store(actor, Ordering::Relaxed);
        SNAP_PEER_ACTIVE_ID[index].store(p.active_id, Ordering::Relaxed);
        SNAP_PEER_HATCH[index].store(p.hatch_slot, Ordering::Relaxed);
        SNAP_PEER_FULL_ACCEL[index].store(p.full_accel, Ordering::Relaxed);
        SNAP_PEER_COMBO3_LEFT[index].store(p.combo3_left_hand, Ordering::Relaxed);
    }
}

pub static PLAYBACK: remote::Playback = remote::Playback {
    tick: peer_tick,
    observe: Some(peer_observe),
    action_state: Some(&remote::ActionState {
        encode: encode_action_state,
        decode: decode_action_state,
    }),
};

pub static POSITION: remote::PositionState = remote::PositionState {
    encode: encode_position_state,
    decode: decode_position_state,
};

// Keep decoding the left-hand start sent by older peers. Local heavy
// slashes now enter exclusively through the normal X chain.
unsafe extern "C" fn encode_action_state(_: u32) -> u8 {
    0
}

unsafe extern "C" fn decode_action_state(actor: u32, bits: u8) {
    let Some(index) = (unsafe { Roster::current() }).and_then(|r| r.peer_index(actor)) else {
        return;
    };
    PEERS.update(index, actor, |slot, _| {
        let p = slot.get_or_insert_with(PeerState::new);
        if bits != u8::MAX {
            p.combo3_left_hand = (bits & 1) != 0;
        }
        sync_peer_snap(index, actor, Some(p));
    });
}

unsafe extern "C" fn encode_position_state(actor: u32) -> remote::PositionSample {
    let fa = u8::from(gauge::is_full_accel(actor));
    let is_local = {
        let la = SNAP_LOCAL_ACTOR.load(Ordering::Relaxed);
        la != 0 && la == actor
    };
    let hatch_open = u8::from(is_local && SNAP_LOCAL_HATCH.load(Ordering::Relaxed) != HATCH_CLOSED);
    let action_bits = u8::from(is_local && SNAP_LOCAL_AIR_DASH_LANDED.load(Ordering::Relaxed)) << 1;
    remote::PositionSample {
        action: action_bits,
        weapon: (fa << 1) | hatch_open,
    }
}

unsafe extern "C" fn decode_position_state(actor: u32, sample: remote::PositionSample) {
    let Some(index) = (unsafe { Roster::current() }).and_then(|r| r.peer_index(actor)) else {
        return;
    };
    PEERS.update(index, actor, |slot, _| {
        let p = slot.get_or_insert_with(PeerState::new);
        if sample.weapon <= 3 {
            p.full_accel = (sample.weapon & 2) != 0;
            if (sample.weapon & 1) != 0 && p.hatch_slot == HATCH_CLOSED {
                p.hatch_slot = HATCH_STATIC_OPEN;
            } else if (sample.weapon & 1) == 0 && p.active_id == u8::MAX {
                p.hatch_slot = HATCH_CLOSED;
            }
        }
        if sample.action <= 7 {
            p.combo3_left_hand = (sample.action & 1) != 0;
            p.air_dash_landed = (sample.action & 2) != 0;
        }
        sync_peer_snap(index, actor, Some(p));
    });
}

unsafe extern "C" fn peer_observe(local: u32) {
    let roster = unsafe { Roster::current() };
    let area = unsafe { hunter::area(local) };
    for index in 0..remote::PLAYER_COUNT {
        let actor = roster
            .as_ref()
            .and_then(|r| r.peer(index))
            .filter(|&a| {
                remote::is_position_event_peer(crate::STYLE_ID, a)
                    && unsafe { hunter::is_quest(a) && hunter::area(a) == area }
            })
            .unwrap_or(0);
        let mut need_bind = false;
        let mut need_stop_fx = false;
        let is_custom = actor != 0 && { axe_action(unsafe { action::current(actor) }).is_some() };
        PEERS.update(index, actor, |slot, _| {
            if actor == 0 {
                if slot.is_some() {
                    need_stop_fx = true;
                }
                sync_peer_snap(index, 0, None);
                return;
            }
            let p = slot.get_or_insert_with(PeerState::new);
            if !p.banks_bound {
                p.banks_bound = true;
                need_bind = true;
            }
            if !is_custom {
                if p.active_id != u8::MAX {
                    need_stop_fx = true;
                }
                p.active_id = u8::MAX;
                p.sub_phase = 0;
                p.packed = None;
                p.hatch_slot = HATCH_CLOSED;
            }
            sync_peer_snap(index, actor, Some(p));
        });
        // Call GU bank binding & peer loop VFX cleanup strictly OUTSIDE the `PEERS` lock!
        if need_stop_fx {
            unsafe { fx::stop_peer_loops(index) };
        }
        if need_bind && actor != 0 {
            unsafe { motion::bind_peer_banks(actor) };
        }
    }
}

/// The converted effect and the follow-up animation share one entry frame.
fn attack_followup(id: u8, full_accel: bool) -> Option<(u16, Fx)> {
    match id {
        ACT_DRAW_SLASH => Some((1401, Fx::DrawSlash)),
        ACT_COMBO_2_FROM_DASH | ACT_COMBO_2_FROM_BURST => Some((1402, Fx::DashCombo2)),
        ACT_DRAW_BURST if full_accel => Some((1404, Fx::DrawBurstFullAccel)),
        ACT_DRAW_BURST => Some((1404, Fx::DrawBurstNormal)),
        _ => None,
    }
}

fn combo3_fx(left_hand: bool) -> Fx {
    if left_hand {
        Fx::LateSlashX3
    } else {
        Fx::SlashX3
    }
}

unsafe extern "C" fn peer_tick(actor: u32, state: u8) {
    if !ACTIONS.contains(state) {
        return;
    }
    let Some(index) = (unsafe { Roster::current() }).and_then(|r| r.peer_index(actor)) else {
        return;
    };
    if !unsafe { hunter::local().is_some_and(|h| hunter::area(h) == hunter::area(actor)) } {
        return;
    }

    enum PeerAction {
        None,
        Level,
        Start {
            combo3_left: bool,
            full_accel: bool,
        },
        Replay {
            combo3_left: bool,
        },
        AdvancePhase {
            clip: u16,
            start: f32,
            blend: f32,
            emit_fx: Option<Fx>,
        },
    }

    let waiting = unsafe { action::waiting_to_start(actor) };
    let cur_packed = unsafe { action::packed_motion(actor) };
    let mf = unsafe { MotionFrame::sample(actor) };
    let mut need_bind = false;
    let mut todo = PeerAction::None;
    let elapsed = unsafe { movement::scene_frames(actor) }.clamp(0., 4.);
    let mut run_rate = None;
    let mut peer_wake = None;

    PEERS.update(index, actor, |slot, _| {
        let p = slot.get_or_insert_with(PeerState::new);
        if !p.banks_bound {
            p.banks_bound = true;
            need_bind = true;
        }
        let starting = waiting || p.active_id != state;
        if state == ACT_JET_DASH_LOOP {
            let old = DashSpeed::at(p.dash_age).wake_mask();
            p.dash_age = if starting {
                0.
            } else {
                (p.dash_age + elapsed).min(DASH_COAST_END)
            };
            let wanted = DashSpeed::at(p.dash_age).wake_mask();
            if !starting && wanted != old {
                peer_wake = Some((old, wanted));
            }
            let frame = if starting { 0. } else { mf.frame };
            run_rate = Some(dash_rate(p.dash_age, frame) * if p.full_accel { 1.10 } else { 1. });
            if !starting {
                if p.packed != Some(cur_packed) {
                    todo = PeerAction::AdvancePhase {
                        clip: 1026,
                        start: p.dash_age.min(115.),
                        blend: 8.,
                        emit_fx: None,
                    };
                }
                return;
            }
        }
        if starting {
            p.active_id = state;
            p.sub_phase = 0;
            p.air_dash_landed = false;
            p.packed = None;
            p.hatch_slot = initial_hatch_slot(state);
            sync_peer_snap(index, actor, Some(p));
            todo = PeerAction::Start {
                combo3_left: p.combo3_left_hand,
                full_accel: p.full_accel,
            };
            return;
        }
        if let Some(expected) = p.packed {
            if cur_packed != expected {
                if p.sub_phase == 0 {
                    todo = PeerAction::Replay {
                        combo3_left: p.combo3_left_hand,
                    };
                }
                return;
            }
        }
        if state == ACT_AIR_DASH_SLASH && p.air_dash_landed && p.sub_phase != 1 {
            p.sub_phase = 1;
            p.hatch_slot = HATCH_CLOSING;
            todo = PeerAction::AdvancePhase {
                clip: 1023,
                start: 0.0,
                blend: 6.0,
                emit_fx: None,
            };
            sync_peer_snap(index, actor, Some(p));
            return;
        }
        if returning_upright(state, p.sub_phase, mf) {
            todo = PeerAction::Level;
        }
        if p.sub_phase == 0 && mf.complete() {
            if let Some((clip, route)) = attack_followup(state, p.full_accel) {
                p.sub_phase = 1;
                todo = PeerAction::AdvancePhase {
                    clip,
                    start: route.start_frame(),
                    blend: 0.0,
                    emit_fx: Some(route),
                };
                sync_peer_snap(index, actor, Some(p));
                return;
            }
            match state {
                ACT_AIR_DASH_SLASH => {
                    p.sub_phase = 2;
                    todo = PeerAction::AdvancePhase {
                        clip: 1022,
                        start: 60.0,
                        blend: 4.0,
                        emit_fx: None,
                    };
                }
                ACT_DRAW_JET_DASH => {
                    p.sub_phase = 1;
                    todo = PeerAction::AdvancePhase {
                        clip: 1025,
                        start: 8.0,
                        blend: 0.0,
                        emit_fx: None,
                    };
                }
                ACT_BURST_CHARGE | ACT_BURST_CHARGE_COMBO => {
                    p.sub_phase = 1;
                    p.hatch_slot = HATCH_STATIC_OPEN;
                    todo = PeerAction::AdvancePhase {
                        clip: 1419,
                        start: 0.0,
                        blend: 2.0,
                        emit_fx: None,
                    };
                }
                ACT_JET_JUMP => {
                    p.sub_phase = 1;
                    p.hatch_slot = HATCH_STATIC_OPEN;
                    todo = PeerAction::AdvancePhase {
                        clip: 1022,
                        start: 0.0,
                        blend: 4.0,
                        emit_fx: None,
                    };
                }
                ACT_BURST_FALL_LOOP => {
                    p.sub_phase = 1;
                    todo = PeerAction::AdvancePhase {
                        clip: 1410,
                        start: 0.0,
                        blend: 2.0,
                        emit_fx: Some(Fx::AirBurstDive),
                    };
                }
                _ => {}
            }
            sync_peer_snap(index, actor, Some(p));
        }
    });

    // All GU engine calls happen strictly OUTSIDE the `PEERS` lock!
    if need_bind {
        unsafe { motion::bind_peer_banks(actor) };
    }
    if let Some((old, wanted)) = peer_wake {
        unsafe { fx::wake(actor, index + 1, old, wanted) };
    }
    let new_packed = match todo {
        PeerAction::None => None,
        PeerAction::Level => {
            unsafe { movement::keep_upright(actor) };
            None
        }
        PeerAction::Start {
            combo3_left,
            full_accel,
        } => {
            // Stop any previous looping/sustained VFX (e.g., AirBurstDive / JetDashLoop) on this peer!
            unsafe { fx::stop_peer_loops(index) };
            if matches!(state, ACT_DRAW_SLASH | ACT_DRAW_BURST | ACT_DRAW_JET_DASH) {
                unsafe { action::set_weapon_drawn(actor, true) };
            }
            unsafe { start_movement(actor, state) };
            let (clip, start, blend) = initial_clip_start_blend(state, combo3_left, 0.);
            let packed = unsafe { motion::play(actor, clip, start, blend) };
            match state {
                ACT_COMBO_1 => unsafe { fx::start_peer_loop(actor, Fx::SlashX1, index) },
                ACT_COMBO_2 => unsafe { fx::emit(actor, Fx::SlashX2) },
                ACT_COMBO_3 => unsafe { fx::emit(actor, combo3_fx(combo3_left)) },
                ACT_LATE_SLAM => unsafe { fx::emit(actor, Fx::SlashX3) },
                ACT_BURST_COMBO => unsafe {
                    fx::start_peer_loop(
                        actor,
                        if full_accel {
                            Fx::BurstA1FullAccel
                        } else {
                            Fx::BurstA1Normal
                        },
                        index,
                    )
                },
                ACT_RISING_SLASH => unsafe { fx::emit(actor, Fx::RisingA2) },
                ACT_JET_DASH_START => unsafe { fx::emit(actor, Fx::JetDashStart) },
                ACT_DRAW_JET_DASH => unsafe { fx::emit(actor, Fx::DrawJetDash) },
                ACT_JET_DASH_LOOP => unsafe {
                    fx::wake(actor, index + 1, 0, DashSpeed::High.wake_mask());
                },
                ACT_DASH_PIVOT => unsafe { fx::emit(actor, Fx::DashPivot) },
                ACT_DASH_SLASH => unsafe { fx::emit(actor, Fx::DashSlash) },
                ACT_HYPER_DASH_SLASH => unsafe {
                    fx::start_peer_loop(actor, Fx::HyperDashSlash, index)
                },
                ACT_BACK_AVOID => unsafe { fx::emit(actor, Fx::BackAvoid) },
                ACT_JET_JUMP => unsafe { fx::emit(actor, Fx::JetJump) },
                ACT_DASH_FALL => unsafe { fx::emit(actor, Fx::AirSlashX) },
                ACT_AIR_DASH_SLASH | ACT_GROUND_DASH_SLASH => unsafe {
                    fx::emit(actor, Fx::AirDashSlash)
                },
                ACT_BURST_FALL_LOOP => unsafe { fx::emit(actor, Fx::AirBurstHover) },
                ACT_BURST_FALL_LAND => unsafe { fx::emit(actor, Fx::AirBurstLand) },
                ACT_FULL_ACCEL => unsafe { fx::emit(actor, Fx::FullAccel) },
                ACT_SPINNING_BURST => unsafe {
                    fx::start_peer_loop(actor, Fx::SpinningBurst, index)
                },
                ACT_FULL_BURST => unsafe {
                    fx::start_peer_loop(
                        actor,
                        if full_accel {
                            Fx::FullBurstFullAccel
                        } else {
                            Fx::FullBurstNormal
                        },
                        index,
                    )
                },
                _ => {}
            }
            packed
        }
        PeerAction::Replay { combo3_left } => {
            let (clip, start, _) = initial_clip_start_blend(state, combo3_left, 0.);
            unsafe { motion::play(actor, clip, start, 0.0) }
        }
        PeerAction::AdvancePhase {
            clip,
            start,
            blend,
            emit_fx,
        } => {
            if state == ACT_AIR_DASH_SLASH && clip == 1023 {
                unsafe { action::start_weapon_state(actor) };
            }
            let packed = unsafe { motion::play(actor, clip, start, blend) };
            if let Some(route) = emit_fx.filter(|_| packed.is_some()) {
                if matches!(
                    route,
                    Fx::AirBurstDive | Fx::JetDashLoop | Fx::BurnerNormal | Fx::BurnerFullAccel
                ) {
                    unsafe { fx::start_peer_loop(actor, route, index) };
                } else {
                    unsafe { fx::emit(actor, route) };
                }
            }
            packed
        }
    };
    if let Some(rate) = run_rate {
        unsafe { action::set_running_layer_rate(actor, rate, 0.05) };
    }
    if let Some(packed) = new_packed {
        PEERS.update(index, actor, |slot, _| {
            if let Some(p) = slot {
                p.packed = Some(packed);
            }
        });
    }
}

pub fn peer_is_full_accel(actor: u32) -> bool {
    if actor == 0 {
        return false;
    }
    for index in 0..remote::PLAYER_COUNT {
        if SNAP_PEER_ACTOR[index].load(Ordering::Relaxed) == actor {
            return SNAP_PEER_FULL_ACCEL[index].load(Ordering::Relaxed);
        }
    }
    false
}

#[derive(Clone, Copy)]
struct BattleState {
    actor: u32,
    active_id: u8,
    sub_phase: u8,
    phase_timer: f32,
    hit_mask: u32,
    se_mask: u8,
    wake_active: u8,
    loop_fx_timer: f32,
    air_vel_y: f32,
    /// Raw 60Hz timer after Jet Jump liftoff (`< 30.0` = 0.5s air action lockout) + pre-input queue.
    air_lockout_timer: f32,
    air_queued_cmd: u8,
    hatch_slot: u8,
    second_dash: bool,
    resume_dash: bool,
    dash_stick_idle_frames: f32,
    /// Double-tap left-stick detector (0.5s window).
    flick: StickFlick,
    /// Blown-away recovery (`受身`) detector.
    ukemi: UkemiRecovery,
    /// Pre-input buffered during drawn Roll `(1, 6)`.
    roll_buf: BufferedInput,
    pending_pair: Option<PendingPair>,
    /// R tap detector during the jet dash loop.
    r_released_since_entry: bool,
    r_tap_armed: bool,
    r_dash_tap_timer: f32,
    /// Separate the A-chain speed bonus from the X+A charge inputs.
    a_hold_frames: f32,
    xa_hold_frames: f32,
    /// Motion rate and charge conversion.
    action_speed_mult: f32,
    next_action_speed: f32,
    charge_zr_hold_frames: f32,
    charge_hatch_opened: bool,
    charge_stage: u8,
    charge_full_ready: bool,
    charge_loop_timer: f32,
    charge_convert_spinning: bool,
    /// Ground cancels use half the normal 1414 travel.
    hyper_half_dist: bool,
    spin_turn: SpinTurn,
    next_spin_entry: SpinEntry,
    prev_pos: [f32; 3],
    mv_mult: f32,
    next_mv_mult: f32,
    current_rate: f32,
    /// Gradual pre-swing turn state (X3 45°/0.5s, A2 90°/0.35s) & Roll 360° override.
    free_360_turn: bool,
    next_free_360_turn: bool,
    gradual_turn_remaining: i32,
    gradual_turn_step: f32,
    gradual_turn_accum: f32,
    dash_age: f32,
    dash_frame: f32,
    dash_turn_remainder: f32,
    pivot_progress: i32,
    entered_from_neutral: bool,
    next_from_neutral: bool,
    entered_as_draw_lunge: bool,
    next_draw_lunge: bool,
    next_blend: f32,
    buf_cmd: BufferedInput,
    buf_ttl: f32,
}

const INIT: BattleState = BattleState {
    actor: 0,
    active_id: u8::MAX,
    sub_phase: 0,
    phase_timer: 0.0,
    hit_mask: 0,
    se_mask: 0,
    wake_active: 0,
    loop_fx_timer: 0.0,
    air_vel_y: 0.0,
    air_lockout_timer: 0.0,
    air_queued_cmd: 0,
    hatch_slot: HATCH_CLOSED,
    second_dash: false,
    resume_dash: false,
    dash_stick_idle_frames: 0.0,
    flick: StickFlick::EMPTY,
    ukemi: INIT_UKEMI,
    roll_buf: BufferedInput::None,
    pending_pair: None,
    r_released_since_entry: false,
    r_tap_armed: false,
    r_dash_tap_timer: 0.0,
    a_hold_frames: 0.0,
    xa_hold_frames: 0.0,
    action_speed_mult: 1.0,
    next_action_speed: 1.0,
    charge_zr_hold_frames: 0.0,
    charge_hatch_opened: false,
    charge_stage: 0,
    charge_full_ready: false,
    charge_loop_timer: 0.0,
    charge_convert_spinning: false,
    hyper_half_dist: false,
    spin_turn: SpinTurn::IDLE,
    next_spin_entry: SpinEntry::Neutral,
    prev_pos: [0.0; 3],
    mv_mult: 1.0,
    next_mv_mult: 1.0,
    current_rate: 1.0,
    free_360_turn: false,
    next_free_360_turn: false,
    gradual_turn_remaining: 0,
    gradual_turn_step: 0.0,
    gradual_turn_accum: 0.0,
    dash_age: 0.0,
    dash_frame: 0.0,
    dash_turn_remainder: 0.0,
    pivot_progress: 0,
    entered_from_neutral: false,
    next_from_neutral: false,
    entered_as_draw_lunge: false,
    next_draw_lunge: false,
    next_blend: 0.0,
    buf_cmd: BufferedInput::None,
    buf_ttl: 0.0,
};

static LOCAL: Shared<BattleState> = Shared::new(INIT);

pub fn begin_hunt(actor: u32) {
    media::clear_contacts();
    unsafe { fx::stop_all_loops() };
    LOCAL.with(|b| {
        *b = BattleState { actor, ..INIT };
        sync_local_snap(b);
    });
    for index in 0..remote::PLAYER_COUNT {
        PEERS.update(index, 0, |_, _| {});
        sync_peer_snap(index, 0, None);
    }
}

pub fn hatch_slot(actor: u32) -> u8 {
    if actor == 0 {
        return HATCH_CLOSED;
    }
    let local_actor = SNAP_LOCAL_ACTOR.load(Ordering::Relaxed);
    if local_actor != 0 && local_actor == actor {
        return SNAP_LOCAL_HATCH.load(Ordering::Relaxed);
    }
    for index in 0..remote::PLAYER_COUNT {
        if SNAP_PEER_ACTOR[index].load(Ordering::Relaxed) == actor {
            return SNAP_PEER_HATCH[index].load(Ordering::Relaxed);
        }
    }
    HATCH_CLOSED
}

pub fn combo3_from_left_hand(actor: u32) -> bool {
    if actor == 0 {
        return false;
    }
    for index in 0..remote::PLAYER_COUNT {
        if SNAP_PEER_ACTOR[index].load(Ordering::Relaxed) == actor {
            return SNAP_PEER_ACTIVE_ID[index].load(Ordering::Relaxed) == ACT_COMBO_3
                && SNAP_PEER_COMBO3_LEFT[index].load(Ordering::Relaxed);
        }
    }
    false
}

/// Exact MHXR `_WE15_ATTACK_TBL` initial `(clip, start_frame, blend_60hz)` for each action.
fn initial_clip_start_blend(id: u8, combo3_left_hand: bool, dash_frame: f32) -> (u16, f32, f32) {
    match id {
        ACT_COMBO_1 => (1401, 0.0, 8.0),
        ACT_COMBO_2 => (1402, 0.0, 4.0),
        ACT_LATE_SLAM => (1455, 0.0, 6.0),
        ACT_COMBO_3 => (
            1403,
            combo3_fx(combo3_left_hand).start_frame(),
            if combo3_left_hand { 10.0 } else { 4.0 },
        ),
        ACT_DRAW_SLASH => (1440, 0.0, 4.0),
        ACT_BURST_COMBO => (1404, 0.0, 8.0),
        ACT_RISING_SLASH => (1405, 0.0, 4.0),
        ACT_JET_DASH_START => (1025, 0.0, 6.0),
        ACT_DASH_PIVOT => (1412, 0.0, 4.0),
        ACT_JET_DASH_LOOP => (1026, dash_frame, 2.0),
        ACT_JET_DASH_BRAKE => (1027, 0.0, 4.0),
        ACT_DASH_SLASH => (1406, 0.0, 4.0),
        ACT_HYPER_DASH_SLASH => (1414, 0.0, 4.0),
        ACT_BURST_CHARGE => (1415, 0.0, 8.0),
        ACT_BURST_CHARGE_COMBO => (1418, 0.0, 6.0),
        ACT_FULL_BURST => (1420, 0.0, 2.0),
        ACT_BACK_AVOID => (1421, 0.0, 4.0),
        ACT_JET_JUMP => (1021, 0.0, 6.0),
        ACT_DASH_FALL => (1407, 0.0, 4.0),
        ACT_AIR_DASH_SLASH => (1451, 0.0, 4.0),
        ACT_GROUND_DASH_SLASH => (1453, 0.0, 4.0),
        ACT_BURST_FALL_LOOP => (1409, 0.0, 4.0),
        ACT_BURST_FALL_LAND => (1411, 0.0, 2.0),
        ACT_FULL_ACCEL => (1422, 0.0, 4.0),
        ACT_SPINNING_BURST => (1452, 0.0, 6.0),
        ACT_COMBO_2_FROM_DASH => (1443, 0.0, 4.0),
        ACT_COMBO_2_FROM_BURST => (1454, 0.0, 6.0),
        ACT_DRAW_BURST => (1441, 0.0, 4.0),
        ACT_DRAW_JET_DASH => (1442, 0.0, 4.0),
        _ => (1001, 0.0, 6.0),
    }
}

/// Initial wg15 hatch & 3-rod slot for each action.
/// - X3 (`ACT_COMBO_3`), ALL Jet Dash actions, AND Burst Charge startup (`1415`/`1418` BEFORE crouch frame!)
///   start FULLY CLOSED!
fn initial_hatch_slot(id: u8) -> u8 {
    match id {
        ACT_JET_JUMP => HATCH_OPENING,
        ACT_FULL_BURST
        | ACT_BURST_COMBO
        | ACT_DRAW_BURST
        | ACT_RISING_SLASH
        | ACT_DASH_SLASH
        | ACT_HYPER_DASH_SLASH
        | ACT_BACK_AVOID
        | ACT_DASH_FALL
        | ACT_AIR_DASH_SLASH
        | ACT_GROUND_DASH_SLASH
        | ACT_BURST_FALL_LOOP
        | ACT_BURST_FALL_LAND
        | ACT_FULL_ACCEL
        | ACT_SPINNING_BURST => HATCH_STATIC_OPEN,
        _ => HATCH_CLOSED,
    }
}

/// Transition wg15 axe hatch state and play DISTINCT MHXR SFX for
/// OPEN (common cue 5, bright 1.08x pitch) vs CLOSE (common cue 20, deeper 0.76x mechanical lock)!
unsafe fn set_hatch(actor: u32, new_slot: u8, b: &mut BattleState) {
    let prev = b.hatch_slot;
    b.hatch_slot = new_slot;
    SNAP_LOCAL_HATCH.store(new_slot, Ordering::Relaxed);
    let was_open = matches!(prev, HATCH_OPENING | HATCH_STATIC_OPEN);
    let now_opening = matches!(new_slot, HATCH_OPENING | HATCH_STATIC_OPEN);
    let now_closing = new_slot == HATCH_CLOSING || (was_open && new_slot == HATCH_CLOSED);
    if !was_open && now_opening {
        unsafe { media::play_common_se(actor, 5) };
    } else if was_open && now_closing {
        unsafe { media::play_common_se(actor, 20) };
    }
}

// Keep GU's terrain alignment through the attack. Allow up to 60 motion
// frames for GU to ease pitch and roll out before drawn idle takes over.
fn returning_upright(id: u8, phase: u8, mf: MotionFrame) -> bool {
    match id {
        ACT_GROUND_DASH_SLASH => mf.frame >= 40.0,
        ACT_AIR_DASH_SLASH => phase == 1, // 1023, after floor contact
        ACT_JET_JUMP => phase == 2,
        ACT_DASH_FALL => phase == 1 && mf.frame >= 54.0,
        ACT_COMBO_1
        | ACT_COMBO_2
        | ACT_COMBO_3
        | ACT_LATE_SLAM
        | ACT_DRAW_SLASH
        | ACT_BURST_COMBO
        | ACT_RISING_SLASH
        | ACT_DASH_SLASH
        | ACT_HYPER_DASH_SLASH
        | ACT_FULL_BURST
        | ACT_BACK_AVOID
        | ACT_BURST_FALL_LAND
        | ACT_FULL_ACCEL
        | ACT_SPINNING_BURST
        | ACT_COMBO_2_FROM_DASH
        | ACT_COMBO_2_FROM_BURST
        | ACT_DRAW_BURST => mf.end > 0.0 && mf.frame >= 48.0 && mf.end - mf.frame <= 60.0,
        _ => false,
    }
}

unsafe fn start_movement(actor: u32, id: u8) {
    if matches!(id, ACT_DASH_FALL | ACT_AIR_DASH_SLASH | ACT_BURST_FALL_LOOP) {
        unsafe { action::start_airborne_weapon_state(actor) };
        return;
    }
    unsafe { action::start_weapon_state(actor) };
    if matches!(
        id,
        ACT_JET_DASH_START
            | ACT_DRAW_JET_DASH
            | ACT_JET_DASH_LOOP
            | ACT_DASH_PIVOT
            | ACT_JET_DASH_BRAKE
    ) {
        unsafe { movement::keep_upright(actor) };
    }
}

/// Exact V5 per-hit `(fuel_recovery, accel_recovery)` profile for every action.
fn hit_profile_for(id: u8) -> (f32, f32) {
    match id {
        ACT_COMBO_1 | ACT_DRAW_SLASH => (25.0, 0.0),
        ACT_COMBO_2 | ACT_COMBO_2_FROM_DASH | ACT_COMBO_2_FROM_BURST => (15.0, 0.0),
        ACT_COMBO_3 | ACT_LATE_SLAM => (40.0, 0.0),
        ACT_BURST_COMBO | ACT_DRAW_BURST => (5.0 / 3.0, 10.0 / 3.0), // 3 hits -> total (+5, +10)
        ACT_RISING_SLASH => (5.0, 5.0),                              // 2 hits -> total (+10, +10)
        ACT_DASH_SLASH => (30.0, 0.0),
        ACT_HYPER_DASH_SLASH => (5.0 / 6.0, 5.0), // 6 hits -> total (+5, +30)
        ACT_FULL_BURST => (10.0 / 3.0, 10.0),     // 3 hits -> total (+10, +30)
        ACT_SPINNING_BURST => (10.0 / 15.0, 2.0), // 15 hits -> total (+10, +30)
        ACT_DASH_FALL => (45.0, 0.0),
        ACT_BURST_FALL_LOOP | ACT_BURST_FALL_LAND => (10.0 / 6.0, 5.0), // 6 hits -> total (+10, +30)
        ACT_AIR_DASH_SLASH | ACT_GROUND_DASH_SLASH => (1.0, 2.5),       // 2 hits -> total (+2, +5)
        _ => (0.0, 0.0),
    }
}

/// Damp forward ground root-motion displacement by `(1.0 - keep_scale)` using GU's collision-safe integrator.
unsafe fn damp_ground_forward_travel(actor: u32, keep_scale: f32, prev_pos: &mut [f32; 3]) {
    let pos = unsafe { movement::position(actor) };
    let dx = pos[0] - prev_pos[0];
    let dz = pos[2] - prev_pos[2];
    let dist_sq = dx * dx + dz * dz;
    if dist_sq > 0.0004 && dist_sq < 6400.0 {
        let yaw_rad =
            (f32::from(unsafe { movement::yaw(actor) }) / 65536.0) * core::f32::consts::TAU;
        let sin = libm::sinf(yaw_rad);
        let cos = libm::cosf(yaw_rad);
        let fwd = dx * sin + dz * cos;
        if fwd.abs() > 0.01 {
            unsafe { movement::displace_forward(actor, -fwd * (1.0 - keep_scale)) };
        }
    }
    *prev_pos = unsafe { movement::position(actor) };
}

/// Detect Switch Select (`-`) / MHGU Special Attack button without conflicting with Start menu.
unsafe fn select_pressed(actor: u32, input: &Input) -> bool {
    if input.command(8) {
        return true;
    }
    unsafe { Buttons::native(actor).pressed & input::special_attack_mask() != 0 }
}

/// Instant 1-frame turn toward left stick, clamped to `±max_turn_units` (updates BOTH `+4076` and `+5280`).
unsafe fn snap_turn_clamped(actor: u32, max_turn_units: i32) {
    let Some(rel) = (unsafe { movement::attack_turn_yaw(actor) }) else {
        return;
    };
    let delta = -(rel as i16 as i32);
    let step = delta.clamp(-max_turn_units, max_turn_units);
    let next = unsafe { movement::yaw(actor) }.wrapping_add(step as u16);
    unsafe { movement::set_facing(actor, next) };
}

// Age advances only in the dash loop. Climbing and landing preserve the remaining boost.
const DASH_HOLD: f32 = 24.0;
const DASH_COAST_END: f32 = 120.0;
const DASH_HIGH_END: f32 = 48.0;
const DASH_NORMAL_END: f32 = 84.0;

fn dash_rate(age: f32, frame: f32) -> f32 {
    // Keep the two attack tiers intact. Ease off more sharply once the
    // boost is spent, matching the incoming slope and levelling out at 55%.
    let speed = if age <= DASH_NORMAL_END {
        1.15 - (age - DASH_HOLD).max(0.) / 240.
    } else {
        let t = ((age - DASH_NORMAL_END) / (DASH_COAST_END - DASH_NORMAL_END)).min(1.);
        0.90 - t * (0.15 + t * (0.75 - 0.55 * t))
    };
    // Match 1026's continuous stride ramp, including Full Accel playback.
    let t = ((frame - 20.) / 72.).clamp(0., 1.);
    let stride = 1.10 - 0.30 * t * t * (3. - 2. * t);
    let coast = ((frame - 70.) / 38.).clamp(0., 1.);
    let stride = stride - 0.20 * coast * coast * (3. - 2. * coast);
    0.85 * speed / stride
}

// Compare the exact elapsed times for 105% and 90%, before Full Accel.
#[derive(Clone, Copy, PartialEq, Eq)]
enum DashSpeed {
    High,
    Normal,
    Low,
}

impl DashSpeed {
    fn at(age: f32) -> Self {
        if age <= DASH_HIGH_END {
            Self::High
        } else if age <= DASH_NORMAL_END {
            Self::Normal
        } else {
            Self::Low
        }
    }

    fn multiplier(self) -> f32 {
        match self {
            Self::High => 1.10,
            Self::Normal => 1.05,
            Self::Low => 1.0,
        }
    }

    fn wake_mask(self) -> u8 {
        match self {
            Self::High => 0b111,
            Self::Normal => 0b011,
            Self::Low => 0b001,
        }
    }
}

// Preserve the steering ramp independently of the final coast speed.
fn dash_turn_rate(age: f32) -> f32 {
    90.0 + (age - DASH_HOLD).clamp(0., 36.) * (30. / 36.)
        + (age - 60.).clamp(0., DASH_COAST_END - 60.) * 0.5
}

unsafe fn try_reboost(actor: u32, pad: &RawPad, elapsed: f32, b: &mut BattleState) -> bool {
    use PadButton::*;
    let held = pad.held(R);
    let pressed = pad.pressed(R);
    if [X, A, B, Y, Zl]
        .iter()
        .any(|&key| pad.held(key) || pad.pressed(key))
        || pad.suppressed
    {
        b.r_tap_armed = false;
        return false;
    }
    if !held && !pressed {
        b.r_released_since_entry = true;
    }
    if !b.r_released_since_entry {
        return false;
    }
    if pressed {
        b.r_tap_armed = true;
        b.r_dash_tap_timer = 0.0;
    }
    if !b.r_tap_armed {
        return false;
    }
    if held {
        b.r_dash_tap_timer += elapsed;
        return false;
    }
    b.r_tap_armed = false;
    b.r_dash_tap_timer <= R_DASH_TAP_MAX_FRAMES
        && gauge::spend_mobility_fuel(4.0)
        && unsafe { enter_next(actor, ACT_DASH_PIVOT, 4.0, b) }
}

unsafe fn steer_dash(actor: u32, strength: i16, elapsed: f32, b: &mut BattleState) {
    if strength < STICK_DEADZONE || elapsed <= 0.0 {
        return;
    }
    let Some(rel) = (unsafe { movement::live_relative_stick_yaw(actor) }) else {
        return;
    };
    let delta = -(rel as i16 as i32);
    if delta.abs() <= 0x10000 * 5 / 360 {
        return;
    }
    // Sample the midpoint and retain fractional yaw at all update rates.
    let age = if b.active_id == ACT_JET_DASH_LOOP {
        b.dash_age + elapsed * 0.5
    } else {
        0.0
    };
    let units = b.dash_turn_remainder + elapsed * dash_turn_rate(age) * (65536.0 / 21600.0);
    let limit = units as i32;
    b.dash_turn_remainder = units - limit as f32;
    unsafe { movement::turn(actor, delta.clamp(-limit, limit) as u16) };
}

/// Spread the pivot over 20 motion frames. Unused travel expires each frame
/// so changing the stick late cannot cause a catch-up snap.
unsafe fn steer_pivot(actor: u32, strength: i16, frame: f32, b: &mut BattleState) {
    let t = (frame / 20.0).clamp(0.0, 1.0);
    let progress = (0x4000 as f32 * t * t * (3.0 - 2.0 * t)) as i32;
    let limit = progress - b.pivot_progress;
    if limit > 0 {
        b.pivot_progress = progress;
        if strength >= STICK_DEADZONE
            && let Some(rel) = unsafe { movement::live_relative_stick_yaw(actor) }
        {
            let delta = -(rel as i16 as i32);
            unsafe { movement::turn(actor, delta.clamp(-limit, limit) as u16) };
        }
    }
}

unsafe fn steer_towards_stick(actor: u32, max_turn_units: i32) {
    unsafe { snap_turn_clamped(actor, max_turn_units) };
}

/// GU scene frames. Only the evade clock scales with Evasion. Keep the
/// original push protection independent of the attack's animation speed.
unsafe fn grant_entry_protection(actor: u32, id: u8) {
    let (base, push) = match id {
        ACT_DASH_PIVOT => (18.0, 25.0),
        ACT_BACK_AVOID => (28.0, 37.0),
        ACT_JET_JUMP => (18.0, 18.0),
        ACT_GROUND_DASH_SLASH | ACT_AIR_DASH_SLASH => (18.0, 22.0),
        ACT_BURST_FALL_LOOP => (18.0, 0.0),
        ACT_HYPER_DASH_SLASH => (18.0, 72.0),
        ACT_FULL_ACCEL => return unsafe { movement::grant_evade_invulnerability(actor, 30.0) },
        ACT_SPINNING_BURST => return unsafe { movement::grant_body_push_ignore(actor, 145.0) },
        _ => return,
    };
    let bonus = match unsafe { hunter::evasion_level(actor) } {
        2.. => 20.0,
        1 => 10.0,
        _ => 0.0,
    };
    unsafe {
        movement::grant_evade_invulnerability(actor, base + bonus);
        if push > 0.0 {
            movement::grant_body_push_ignore(actor, push);
        }
    }
}

/// Scale a base motion value by `mult` (rounded, min 1).
fn scale_mv(base_mv: u16, mult: f32) -> u16 {
    ((f32::from(base_mv) * mult) + 0.5).max(1.0) as u16
}

/// Whether `id` sustains Super Armor continuously throughout the action (exact MHXR `super_armor_set(2)`).
fn sustains_super_armor(id: u8) -> bool {
    matches!(
        id,
        ACT_RISING_SLASH
            | ACT_JET_DASH_START
            | ACT_DRAW_JET_DASH
            | ACT_JET_DASH_LOOP
            | ACT_DASH_PIVOT
            | ACT_HYPER_DASH_SLASH
            | ACT_BURST_CHARGE
            | ACT_BURST_CHARGE_COMBO
            | ACT_FULL_BURST
            | ACT_DASH_FALL
            | ACT_AIR_DASH_SLASH
            | ACT_GROUND_DASH_SLASH
            | ACT_BURST_FALL_LOOP
            | ACT_BURST_FALL_LAND
            | ACT_FULL_ACCEL
            | ACT_SPINNING_BURST
    )
}

/// Select normal vs Full Accel extended hit shape (exact MHXR `we15_setAtk` `0x8d & 0x10` rule!).
fn shape_for_accel(actor: u32, normal: usize, accel: usize) -> usize {
    if gauge::is_full_accel(actor) {
        accel
    } else {
        normal
    }
}

/// One stick sample per spin. Use the motion playhead so hitstop and
/// duplicate dispatches cannot spend a second turn on the same frame.
#[derive(Clone, Copy)]
struct SpinTurn {
    start: f32,
    delta: i32,
    applied: i32,
}

impl SpinTurn {
    const IDLE: Self = Self {
        start: 0.,
        delta: 0,
        applied: 0,
    };

    fn sample(rel: Option<u16>, start: f32, limit: i32) -> Self {
        let rel = rel.unwrap_or(0);
        let delta = -(rel as i16 as i32);
        Self {
            start,
            delta: delta.clamp(-limit, limit),
            applied: 0,
        }
    }

    unsafe fn advance(&mut self, actor: u32, frame: f32) {
        let t = ((frame - self.start) / 6.).clamp(0., 1.);
        let total = (self.delta as f32 * (t * t * (3. - 2. * t))) as i32;
        if total != self.applied {
            unsafe { movement::turn(actor, (total - self.applied) as u16) };
            self.applied = total;
        }
    }

    unsafe fn update(&mut self, actor: u32, frame: f32) {
        unsafe { self.advance(actor, frame) };
        for at in [18., 38.] {
            if self.start < at && frame >= at {
                *self = Self::sample(
                    unsafe { movement::live_relative_stick_yaw(actor) },
                    at,
                    0x0aab,
                );
                unsafe { self.advance(actor, frame) };
            }
        }
    }
}

/// Schedule a smooth pre-swing gradual turn toward left stick over `duration_frames`,
/// clamped to `±max_turn_units` (or 360° when `max_turn_units >= 0x8000`).
unsafe fn begin_gradual_turn(
    actor: u32,
    max_turn_units: i32,
    duration_frames: f32,
    b: &mut BattleState,
) {
    b.gradual_turn_remaining = 0;
    b.gradual_turn_step = 0.0;
    b.gradual_turn_accum = 0.0;
    let Some(rel) = (unsafe { movement::attack_turn_yaw(actor) }) else {
        return;
    };
    let delta = -(rel as i16 as i32);
    let total = delta.clamp(-max_turn_units, max_turn_units);
    if total == 0 || duration_frames <= 1.0 {
        let next = unsafe { movement::yaw(actor) }.wrapping_add(total as u16);
        unsafe { movement::set_facing(actor, next) };
        return;
    }
    b.gradual_turn_remaining = total;
    b.gradual_turn_step = (total as f32) / duration_frames;
    b.gradual_turn_accum = 0.0;
}

/// Advance any active pre-swing gradual turn (X3 `45° / 0.5s`, A2 `90° / 0.35s`) smoothly!
unsafe fn tick_gradual_turn(actor: u32, raw_dt: f32, b: &mut BattleState) {
    if b.gradual_turn_remaining == 0 || raw_dt <= 0.0 {
        return;
    }
    b.gradual_turn_accum += b.gradual_turn_step * raw_dt;
    let whole = b.gradual_turn_accum as i32;
    if whole == 0 {
        return;
    }
    b.gradual_turn_accum -= whole as f32;
    let step = if b.gradual_turn_remaining > 0 {
        whole.min(b.gradual_turn_remaining)
    } else {
        whole.max(b.gradual_turn_remaining)
    };
    b.gradual_turn_remaining -= step;
    let next = unsafe { movement::yaw(actor) }.wrapping_add(step as u16);
    unsafe { movement::set_facing(actor, next) };
}

/// Enforce the hunter's base animation speed (`actor + 5296`) AND live motion layer play rate (`actor + 1292`
/// whenever not frozen in hitstop!), keeping `b.current_rate` synchronized so `0.80x`/`1.20x`/`1.25x`/`1.42x`/`2.0x`
/// ALL visibly and physically apply from frame 0!
unsafe fn apply_motion_rate(actor: u32, rate: f32, b: &mut BattleState) {
    b.current_rate = rate;
    unsafe {
        action::set_motion_rate(actor, rate);
        action::set_running_layer_rate(actor, rate, 0.05);
    }
}

// Allow a longer transition as the axe starts to turn back during recovery.
fn chain_blend(frame: f32, start: f32) -> f32 {
    4.0 + (frame - start).clamp(0.0, 8.0) * 0.5
}

/// Enter a custom action with an optional custom blend.
unsafe fn enter_next(actor: u32, id: u8, blend_override: f32, b: &mut BattleState) -> bool {
    b.next_blend = blend_override;
    b.buf_cmd = BufferedInput::None;
    b.buf_ttl = 0.0;
    // Publish upcoming action flags lock-free BEFORE `action::enter` triggers GU's synchronous
    // multiplayer `pack_action` serializer!
    SNAP_LOCAL_ACTOR.store(
        if b.actor != 0 { b.actor } else { actor },
        Ordering::Relaxed,
    );
    SNAP_LOCAL_AIR_DASH_LANDED.store(false, Ordering::Relaxed);
    SNAP_LOCAL_HATCH.store(initial_hatch_slot(id), Ordering::Relaxed);
    let entered = unsafe { action::enter(actor, id) };
    // Lock the accepted branch, not the buffered input or each individual hit.
    if entered
        && jet_run(b.active_id)
        && matches!(
            id,
            ACT_DASH_SLASH | ACT_GROUND_DASH_SLASH | ACT_HYPER_DASH_SLASH
        )
    {
        b.next_mv_mult = DashSpeed::at(b.dash_age).multiplier();
    }
    entered
}

// Jet jumps and GU ledge drops share the same attacks and fuel rules.
unsafe fn enter_air_attack(actor: u32, id: u8, b: &mut BattleState) -> bool {
    let cost = match id {
        ACT_DASH_FALL => 0.0,
        ACT_BURST_FALL_LOOP => 30.0,
        ACT_AIR_DASH_SLASH => 10.0,
        _ => return false,
    };
    gauge::spend_attack_fuel(cost) && unsafe { enter_next(actor, id, 4.0, b) }
}

/// A ground cancel uses the same window for both dash attacks. Neutral
/// and active jet dashes enter the full-distance spin separately.
unsafe fn chain_dash(actor: u32, attack: DashAttack, b: &mut BattleState) -> bool {
    match attack {
        DashAttack::Slash if b.active_id != ACT_GROUND_DASH_SLASH => {
            gauge::spend_attack_fuel(10.0)
                && unsafe { enter_next(actor, ACT_GROUND_DASH_SLASH, 6.0, b) }
        }
        DashAttack::Spin if b.active_id != ACT_HYPER_DASH_SLASH => unsafe {
            let entry = if action::current(actor) == (1, 6) {
                SpinEntry::Roll
            } else {
                SpinEntry::Chain
            };
            enter_spin(actor, entry, b)
        },
        _ => false,
    }
}

#[derive(Clone, Copy)]
enum SpinEntry {
    Neutral,
    Dash,
    Roll,
    Chain,
    ChargeCancel,
}

impl SpinEntry {
    unsafe fn spin_opening(self, actor: u32) -> SpinTurn {
        let limit = match self {
            Self::Neutral => 0x8000, // shortest path to any heading
            Self::Dash => 0x2aab,    // 60 degrees
            Self::Roll => 0x4000,    // 90 degrees
            Self::Chain | Self::ChargeCancel => {
                return SpinTurn::sample(unsafe { movement::attack_turn_yaw(actor) }, 0., 0x2000);
            }
        };
        SpinTurn::sample(
            unsafe { movement::live_relative_stick_yaw(actor) },
            0.,
            limit,
        )
    }
}

unsafe fn enter_spin(actor: u32, entry: SpinEntry, b: &mut BattleState) -> bool {
    // Both charges already spent 30 fuel on entry.
    if !matches!(entry, SpinEntry::ChargeCancel) && !gauge::spend_attack_fuel(20.0) {
        return false;
    }
    b.next_spin_entry = entry;
    let blend = if matches!(entry, SpinEntry::Neutral | SpinEntry::Dash) {
        4.0
    } else {
        6.0
    };
    unsafe { enter_next(actor, ACT_HYPER_DASH_SLASH, blend, b) }
}

fn charge_rate(id: u8) -> f32 {
    if id == ACT_BURST_CHARGE_COMBO {
        1.20
    } else {
        0.80
    }
}

/// Release the private action only after GU accepts the roll or moving sheathe.
unsafe fn leave_for_ground_action(actor: u32, b: &mut BattleState) {
    unsafe {
        fx::stop_loops();
        set_hatch(actor, HATCH_CLOSED, b);
    }
    b.active_id = u8::MAX;
    b.roll_buf = BufferedInput::None;
    b.buf_cmd = BufferedInput::None;
    b.buf_ttl = 0.0;
    b.r_tap_armed = false;
}

/// Enter GU native directional drawn roll (`1011`/`1012`/`1013`) if player has evade stamina.
unsafe fn try_roll_cancel(actor: u32, b: &mut BattleState) -> bool {
    if !unsafe { movement::has_evade_stamina(actor, 25.0) } {
        return false;
    }
    let rel_yaw = unsafe { movement::attack_turn_yaw(actor) }.unwrap_or(0);
    if unsafe { motion::ROLL.enter(actor, rel_yaw) } {
        unsafe { leave_for_ground_action(actor, b) };
        return true;
    }
    false
}

/// Count one uninterrupted press. Releasing a modifier must not start a new hold.
fn update_hold_timers(pad: &RawPad, raw_dt: f32, b: &mut BattleState) {
    use PadButton::*;
    let unmodified = !pad.held(Zl) && !pad.held(R);
    let held_for = |previous: f32, held: bool, pressed: bool| {
        if !unmodified || !held {
            0.0
        } else if pressed {
            raw_dt
        } else if previous > 0.0 {
            (previous + raw_dt).min(120.0)
        } else {
            0.0
        }
    };
    b.a_hold_frames = held_for(b.a_hold_frames, pad.held(A) && !pad.held(X), pad.pressed(A));
    b.xa_hold_frames = held_for(
        b.xa_hold_frames,
        pad.held(X) && pad.held(A),
        pad.pressed(X) || pad.pressed(A),
    );
}

/// Capture new button edges & double-tap stick flicks into our preceding input buffer.
/// - Global Swap: `R + A` = `Buf::BackAvoid`, `R + B` = `Buf::JetJump`!
/// - `Select` (Full Accel) is NEVER buffered inside attacks (cannot cancel recovery!).
fn latch_input(pad: &RawPad, dt: f32, stick_double_tapped: bool, b: &mut BattleState) {
    use BufferedInput as Buf;
    use PadButton::*;

    // Only a fresh edge can fill the buffer. A new hold may begin more than
    // 22 frames before its window, but enter_next consumes it exactly once.
    b.buf_ttl = (b.buf_ttl - dt).max(0.0);
    if b.buf_ttl == 0.0 {
        let still_held = match (b.active_id, b.buf_cmd) {
            (ACT_BURST_COMBO | ACT_DRAW_BURST, Buf::A) => b.a_hold_frames > 0.0,
            (ACT_DASH_SLASH | ACT_RISING_SLASH, Buf::XA) => b.xa_hold_frames > 0.0,
            _ => false,
        };
        if !still_held {
            b.buf_cmd = Buf::None;
        }
    }

    // While `ZL` (`L2`) is held (Hunter Art chord `ZL + Y/X/A`), never buffer face-button attacks!
    if pad.held(Zl) {
        return;
    }

    let r = pad.held(R);
    let r_p = pad.pressed(R);
    let r_any = r || r_p;
    let x = pad.pressed(X);
    let a = pad.pressed(A);
    let b_btn = pad.pressed(B);
    let xa = (pad.held(X) && a) || (pad.held(A) && x);

    let next = if pad.spin_pressed() && ground_commands(b.active_id, b.sub_phase) {
        Some(Buf::Dash(DashAttack::Spin))
    } else if (r_any && a) || (pad.held(A) && r_p) {
        Some(Buf::BackAvoid)
    } else if (r_any && b_btn) || (pad.held(B) && r_p) {
        Some(Buf::JetJump)
    } else if pad.dash_slash_pressed() {
        Some(Buf::Dash(DashAttack::Slash))
    } else if stick_double_tapped {
        Some(Buf::JetDash)
    } else if xa && !r_any {
        Some(Buf::XA)
    } else if a && !r_any {
        Some(Buf::A)
    } else if x && !r_any {
        Some(Buf::X)
    } else if b_btn && !r_any {
        Some(Buf::Roll)
    } else {
        None
    };

    if let Some(cmd) = next {
        b.buf_cmd = cmd;
        b.buf_ttl = BUFFER_TTL;
    }
}

/// Initialize a newly entered custom action on its first start tick.
unsafe fn start_custom(actor: u32, id: u8, pad: &RawPad, b: &mut BattleState) {
    let blend_override = b.next_blend;
    let action_speed = b.next_action_speed;
    let mv_mult = b.next_mv_mult;
    let from_neutral = b.next_from_neutral;
    let draw_lunge = b.next_draw_lunge;
    let free_360 = b.next_free_360_turn;
    let spin_entry = b.next_spin_entry;

    b.next_blend = 0.0;
    b.next_action_speed = 1.0;
    b.next_mv_mult = 1.0;
    b.next_from_neutral = false;
    b.next_draw_lunge = false;
    b.next_free_360_turn = false;
    b.next_spin_entry = SpinEntry::Neutral;

    b.second_dash = b.actor == actor
        && b.active_id == id
        && matches!(id, ACT_GROUND_DASH_SLASH | ACT_AIR_DASH_SLASH);
    b.resume_dash = false;
    b.actor = actor;
    b.active_id = id;
    b.buf_cmd = BufferedInput::None;
    b.buf_ttl = 0.0;
    b.entered_from_neutral = from_neutral;
    b.entered_as_draw_lunge = id == ACT_DASH_SLASH && draw_lunge;
    b.free_360_turn = free_360;
    b.hyper_half_dist =
        id == ACT_HYPER_DASH_SLASH && matches!(spin_entry, SpinEntry::Chain | SpinEntry::Roll);
    b.prev_pos = unsafe { movement::position(actor) };
    b.gradual_turn_remaining = 0;
    b.gradual_turn_step = 0.0;
    b.gradual_turn_accum = 0.0;
    if id != ACT_JET_DASH_LOOP {
        b.dash_age = 0.0;
        b.dash_frame = 0.0;
    }
    b.dash_turn_remainder = 0.0;
    b.pivot_progress = 0;
    b.sub_phase = 0;
    b.phase_timer = 0.0;
    b.hit_mask = 0;
    b.se_mask = 0;
    b.wake_active = 0;
    b.loop_fx_timer = 0.0;
    unsafe { fx::stop_loops() };
    b.dash_stick_idle_frames = 0.0;
    b.r_released_since_entry = !pad.held(PadButton::R);
    b.r_tap_armed = false;
    b.r_dash_tap_timer = 0.0;
    b.air_lockout_timer = 0.0;
    b.air_queued_cmd = 0;
    b.roll_buf = BufferedInput::None;
    b.charge_zr_hold_frames = 0.0;
    b.charge_hatch_opened = false;
    b.charge_stage = 0;
    b.charge_full_ready = false;
    b.charge_loop_timer = 0.0;
    b.charge_convert_spinning = false;
    unsafe { set_hatch(actor, initial_hatch_slot(id), b) };
    b.action_speed_mult = action_speed;
    b.mv_mult = mv_mult;
    let (hit_fuel, hit_accel) = hit_profile_for(id);
    gauge::set_hit_profile(hit_fuel, hit_accel);
    gauge::set_charge_primed_spin(false);
    sync_local_snap(b);

    if matches!(id, ACT_DRAW_SLASH | ACT_DRAW_BURST | ACT_DRAW_JET_DASH) || b.entered_as_draw_lunge
    {
        unsafe { action::set_weapon_drawn(actor, true) };
    }

    unsafe { start_movement(actor, id) };
    if jet_run(id) {
        unsafe { movement::bind_drawn_ground(actor) };
    }
    b.air_vel_y = 0.0;

    match id {
        ACT_BURST_CHARGE
        | ACT_BURST_CHARGE_COMBO
        | ACT_JET_DASH_LOOP
        | ACT_JET_DASH_BRAKE
        | ACT_DASH_PIVOT => {}
        ACT_DASH_SLASH if !b.entered_as_draw_lunge => unsafe {
            begin_gradual_turn(actor, 0x2aab, 6.0, b);
        },
        ACT_BACK_AVOID => unsafe { snap_turn_clamped(actor, 0x8000) },
        ACT_DASH_SLASH
        | ACT_JET_DASH_START
        | ACT_DRAW_JET_DASH
        | ACT_AIR_DASH_SLASH
        | ACT_GROUND_DASH_SLASH => {
            if let Some(rel) = unsafe { movement::live_relative_stick_yaw(actor) } {
                unsafe { movement::turn(actor, rel.wrapping_neg()) };
            }
        }
        ACT_FULL_BURST | ACT_SPINNING_BURST => {
            unsafe { snap_turn_clamped(actor, 0x2AAB) };
        }
        ACT_HYPER_DASH_SLASH => b.spin_turn = unsafe { spin_entry.spin_opening(actor) },
        ACT_COMBO_2_FROM_BURST => {} // Keep the planted pivot in the authored facing.
        ACT_COMBO_2 | ACT_COMBO_2_FROM_DASH => {
            if b.free_360_turn {
                // Roll -> X2 has 360° range WITH smooth 0.2s (`12f`) pre-swing turn cushion!
                unsafe { begin_gradual_turn(actor, 0x8000, 12.0, b) };
            } else {
                // Max 45° (`0x2000`) for any action chaining into X2!
                unsafe { snap_turn_clamped(actor, 0x2000) };
            }
        }
        ACT_COMBO_3 | ACT_LATE_SLAM => {
            // Max 45° (`0x2000`) smoothly transitioning over ~0.25s (`15f`) before swing!
            unsafe { begin_gradual_turn(actor, 0x2000, 15.0, b) };
        }
        ACT_RISING_SLASH => {
            // Max 90° (`0x4000`, or 360° from Roll!) smoothly transitioning over ~0.35s (`21f`)!
            let limit = if b.free_360_turn { 0x8000 } else { 0x4000 };
            unsafe { begin_gradual_turn(actor, limit, 21.0, b) };
        }
        ACT_COMBO_1 | ACT_DRAW_SLASH => {
            unsafe { snap_turn_clamped(actor, 0x1800) };
        }
        _ => {
            unsafe { snap_turn_clamped(actor, 0x1800) };
        }
    }

    // Set the rate before and after starting the clip.
    let base_rate = match id {
        ACT_JET_DASH_LOOP => dash_rate(b.dash_age, b.dash_frame),
        ACT_BURST_FALL_LOOP => 1.45,
        ACT_BURST_CHARGE | ACT_BURST_CHARGE_COMBO => charge_rate(id),
        ACT_RISING_SLASH => b.action_speed_mult,
        _ => 1.0,
    };
    let final_rate = base_rate * gauge::speed_rate();
    unsafe { apply_motion_rate(actor, final_rate, b) };

    let (clip, start_frame, default_blend) = initial_clip_start_blend(id, false, b.dash_frame);
    let blend = if blend_override > 0.0 {
        blend_override
    } else {
        default_blend
    };
    if unsafe { motion::play(actor, clip, start_frame, blend) }.is_none() {
        unsafe { action::abort_weapon_motion(actor) };
        return;
    }
    unsafe { apply_motion_rate(actor, final_rate, b) };
    match id {
        ACT_COMBO_1
        | ACT_COMBO_2
        | ACT_COMBO_2_FROM_DASH
        | ACT_COMBO_2_FROM_BURST
        | ACT_DRAW_SLASH
        | ACT_BURST_COMBO
        | ACT_DRAW_BURST
        | ACT_DASH_SLASH => unsafe {
            hunter::grant_super_armor(actor, 70.0);
        },
        ACT_COMBO_3 | ACT_LATE_SLAM => unsafe {
            hunter::grant_super_armor(actor, 95.0);
        },
        ACT_JET_JUMP => unsafe {
            hunter::grant_super_armor(actor, 32.0);
        },
        _ if sustains_super_armor(id) => unsafe {
            hunter::grant_super_armor(actor, 16.0);
        },
        _ => {}
    }

    let full_accel = gauge::is_full_accel(actor);
    unsafe { grant_entry_protection(actor, id) };
    match id {
        ACT_COMBO_1 => unsafe {
            fx::emit_opener(actor, Fx::SlashX1, from_neutral);
        },
        ACT_COMBO_2 => unsafe {
            fx::emit(actor, Fx::SlashX2);
        },
        ACT_COMBO_3 | ACT_LATE_SLAM => unsafe {
            fx::emit(actor, Fx::SlashX3);
        },
        ACT_BURST_COMBO => unsafe {
            fx::emit_opener(
                actor,
                if full_accel {
                    Fx::BurstA1FullAccel
                } else {
                    Fx::BurstA1Normal
                },
                from_neutral,
            );
        },
        ACT_RISING_SLASH => unsafe {
            fx::emit(actor, Fx::RisingA2);
        },
        ACT_JET_DASH_START => unsafe {
            media::play_common_se(actor, 0);
            fx::emit(actor, Fx::JetDashStart);
        },
        ACT_DRAW_JET_DASH => unsafe {
            media::play_common_se(actor, 0);
            fx::emit(actor, Fx::DrawJetDash);
        },
        ACT_DASH_PIVOT => unsafe {
            media::play_common_se(actor, 0);
            fx::emit(actor, Fx::DashPivot);
        },
        ACT_JET_DASH_LOOP => unsafe {
            b.wake_active = fx::wake(actor, 0, 0, DashSpeed::at(b.dash_age).wake_mask());
        },
        ACT_DASH_SLASH => unsafe {
            fx::emit(actor, Fx::DashSlash);
        },
        ACT_BURST_CHARGE | ACT_BURST_CHARGE_COMBO => {
            // ZERO jet sound & ZERO hatch/flame VFX at f0!
        }
        ACT_FULL_BURST => unsafe {
            // Normal = Red/Orange (Route 21 mask=2), Full Accel = Blue (Route 22 mask=1)!
            let route = if full_accel {
                Fx::FullBurstFullAccel
            } else {
                Fx::FullBurstNormal
            };
            fx::emit(actor, Fx::ChargeReleaseFlash);
            let _ = fx::start_loop(actor, route, 0);
        },
        ACT_FULL_ACCEL => unsafe {
            media::play_common_se(actor, 17);
            fx::emit(actor, Fx::FullAccel);
        },
        ACT_SPINNING_BURST => unsafe {
            media::play_common_se(actor, 19);
            fx::emit(actor, Fx::ChargeReleaseFlash);
            let _ = fx::start_loop(actor, Fx::SpinningBurst, 0);
        },
        ACT_HYPER_DASH_SLASH => unsafe {
            media::play_common_se(actor, 1);
            let _ = fx::start_loop(actor, Fx::HyperDashSlash, 0);
        },
        ACT_BACK_AVOID => unsafe {
            media::play_common_se(actor, 1);
            fx::emit(actor, Fx::BackAvoid);
        },
        ACT_JET_JUMP => unsafe {
            fx::emit(actor, Fx::JetJump);
        },
        ACT_DASH_FALL => unsafe {
            fx::emit(actor, Fx::AirSlashX);
        },
        ACT_AIR_DASH_SLASH | ACT_GROUND_DASH_SLASH => unsafe {
            media::play_common_se(actor, 0);
            fx::emit(actor, Fx::AirDashSlash);
        },
        ACT_BURST_FALL_LOOP => unsafe {
            media::play_common_se(actor, 2);
            let _ = fx::start_loop(actor, Fx::AirBurstHover, 1);
        },
        ACT_BURST_FALL_LAND => unsafe {
            fx::emit(actor, Fx::AirBurstLand);
        },
        _ => {}
    }
}

/// Try to enter a custom action from neutral/drawn idle or sheathed state.
unsafe fn try_neutral_entry(
    actor: u32,
    input: &Input,
    pad: &RawPad,
    drawn: bool,
    stick_double_tapped: bool,
    b: &mut BattleState,
) -> bool {
    use PadButton::*;
    // Always prioritize MHGU native Hunter Arts (including `L2/ZL + Y/X/A` Type-3 scheme) over attacks!
    if unsafe { action::activate_hunter_art(actor) } {
        return true;
    }
    if pad.held(Zl) {
        return false;
    }
    let sel = unsafe { select_pressed(actor, input) };
    let x = pad.pressed(X);
    let a = pad.pressed(A);
    let b_btn = pad.pressed(B);
    let r = pad.held(R);
    let r_p = pad.pressed(R);
    let r_any = r || r_p;
    let xa_pressed = (pad.held(X) && a) || (pad.held(A) && x);
    let xa_held = pad.held(X) && pad.held(A) && !r_any;

    if !drawn {
        // CRITICAL: STRICTLY NEVER intercept plain sheathed `A` or `R + A` (without `X`)!
        if pad.spin_pressed() {
            return gauge::spend_mobility_fuel(4.0)
                && unsafe { action::enter_draw_attack(actor, ACT_DRAW_JET_DASH) };
        }
        if !r_any && xa_pressed && gauge::spend_attack_fuel(10.0) {
            return unsafe { action::enter_draw_attack(actor, ACT_DRAW_BURST) };
        }
        if !pad.held(A) && !a && ((r_any && x) || (pad.held(X) && r_p)) {
            b.next_draw_lunge = true;
            return unsafe { action::enter_draw_attack(actor, ACT_DASH_SLASH) };
        }
        if x && !r_any && !pad.held(A) {
            if input.stick_strength < STICK_DEADZONE
                && matches!(unsafe { action::current(actor) }, (1, 0 | 46))
            {
                // GU owns the equip event and the handoff to drawn idle.
                return unsafe { action::transition_to(actor, 1, 1) };
            }
            return unsafe { action::enter_draw_attack(actor, ACT_DRAW_SLASH) };
        }
        return false;
    }

    if r_any {
        unsafe { input::reserve_dash_shoulder(actor) };
    }

    // 1. Select (`-`) -> Full Accel Activation (ONLY from neutral/free state!)
    if sel && gauge::activate_full_accel() {
        return unsafe { action::enter(actor, ACT_FULL_ACCEL) };
    }
    if pad.spin_pressed() {
        return unsafe { enter_spin(actor, SpinEntry::Neutral, b) };
    }
    // 2. Left Stick + R + A -> Directional Back Avoid (4 Fuel, 0 in Full Accel)!
    if ((r_any && a) || (pad.held(A) && r_p)) && gauge::spend_mobility_fuel(4.0) {
        return unsafe { action::enter(actor, ACT_BACK_AVOID) };
    }
    // 3. Left Stick + R + B -> Jet Jump (4 Fuel, 0 in Full Accel)!
    if ((r_any && b_btn) || (pad.held(B) && r_p)) && gauge::spend_mobility_fuel(4.0) {
        return unsafe { action::enter(actor, ACT_JET_JUMP) };
    }
    // 4. Ground `R + X` -> Ground Dash Slash (10 Fuel, 360° stick, 0.75x Air Dash travel)!
    if pad.dash_slash_pressed() && gauge::spend_attack_fuel(10.0) {
        return unsafe { action::enter(actor, ACT_GROUND_DASH_SLASH) };
    }
    // 5. Full Accel active + tap X + A -> direct Spinning Burst (`1452`, 1.0x MV)!
    if xa_pressed && !r_any && gauge::consume_full_accel_for_spinning_burst() {
        b.next_mv_mult = 1.0;
        return unsafe { enter_next(actor, ACT_SPINNING_BURST, 6.0, b) };
    }
    // 6. Neutral Hold X + A -> Burst Charge (30 Fuel, `0.80x` speed, `1.0x` MV)!
    if xa_held && b.xa_hold_frames >= XA_NEUTRAL_HOLD_FRAMES && gauge::spend_attack_fuel(30.0) {
        return unsafe { enter_next(actor, ACT_BURST_CHARGE, 4.0, b) };
    }
    // 7. Double-tap Left Stick within 0.5s (4 Fuel startup, 0 in Full Accel)!
    if stick_double_tapped && gauge::spend_mobility_fuel(4.0) {
        return unsafe { action::enter(actor, ACT_JET_DASH_START) };
    }
    // 8. A (without R or X chord) -> Burst Combo A1 (10 Fuel; cannot execute if Fuel < 10!)
    if a && !r_any && !pad.held(X) {
        if gauge::spend_attack_fuel(10.0) {
            b.next_from_neutral = true;
            return unsafe { action::enter(actor, ACT_BURST_COMBO) };
        }
        return false;
    }
    // 9. X (without R or A chord) -> Standard Combo 1 (`1401`, 0 Fuel)
    if x && !r_any && !pad.held(A) {
        b.next_from_neutral = true;
        return unsafe { action::enter(actor, ACT_COMBO_1) };
    }
    false
}

/// Process active custom action frame: hitboxes, SFX, hatch state, movement, cancels, recovery.
/// Note: Pure left-stick movement NEVER cancels any attack's recovery!
unsafe fn tick_custom(
    actor: u32,
    id: u8,
    input: &Input,
    pad: &RawPad,
    dt: f32,
    raw_dt: f32,
    stick_double_tapped: bool,
    b: &mut BattleState,
) {
    use BufferedInput as Buf;
    use PadButton::*;

    let starting = unsafe { action::waiting_to_start(actor) };
    if starting {
        unsafe { start_custom(actor, id, pad, b) };
    }
    if !starting && jet_run(id) && unsafe { movement::step_off_ledge(actor, 0) } {
        unsafe { leave_for_ground_action(actor, b) };
        b.resume_dash = true;
        return;
    }
    // A fresh R cancels either charge even on its first tick or on release.
    if matches!(id, ACT_BURST_CHARGE | ACT_BURST_CHARGE_COMBO)
        && pad.pressed(R)
        && !pad.held(Zl)
        && !pad.pressed(Zl)
        && unsafe { enter_spin(actor, SpinEntry::ChargeCancel, b) }
    {
        gauge::set_charge_primed_spin(false);
        unsafe { fx::stop_loops() };
        return;
    }
    if starting {
        // The previous command has been spent, but a new press can arrive
        // on the very first tick of the next move.
        if !pad.pressed(X) && !pad.pressed(A) {
            b.xa_hold_frames = 0.0;
        } else if matches!(
            id,
            ACT_BURST_COMBO | ACT_DRAW_BURST | ACT_RISING_SLASH | ACT_DASH_SLASH
        ) || (pad.spin_pressed() && id != ACT_JET_DASH_LOOP)
        {
            latch_input(pad, 0.0, false, b);
        }
        // A fresh Y on the first poll of the loop has no later buffered edge.
        if id != ACT_JET_DASH_LOOP || !pad.pressed(Y) {
            return;
        }
    }

    if pad.held(R) {
        unsafe { input::reserve_dash_shoulder(actor) };
    }

    let coasting = id == ACT_JET_DASH_LOOP && b.dash_age >= DASH_COAST_END && raw_dt > 0.;
    if id == ACT_JET_DASH_LOOP {
        unsafe { steer_dash(actor, input.stick_strength, raw_dt, b) };
        let previous = DashSpeed::at(b.dash_age);
        b.dash_age = (b.dash_age + raw_dt).min(DASH_COAST_END);
        let next = DashSpeed::at(b.dash_age);
        if previous != next {
            b.wake_active = unsafe { fx::wake(actor, 0, b.wake_active, next.wake_mask()) };
            b.loop_fx_timer = 0.;
        }
        b.dash_frame = unsafe { MotionFrame::sample(actor).frame }.clamp(0., 138.);
        b.current_rate = dash_rate(b.dash_age, b.dash_frame) * gauge::speed_rate();
    }
    // Re-assert desired motion rate every tick (both +5296 and hitstop-safe +1292) & advance gradual turn!
    unsafe {
        apply_motion_rate(actor, b.current_rate, b);
        tick_gradual_turn(actor, raw_dt, b);
    }
    // Sustain Super Armor (`actor + 10288`) for actions that refresh `super_armor_set(2)` in MHXR!
    if sustains_super_armor(id) {
        unsafe { hunter::grant_super_armor(actor, 8.0) };
    }

    b.phase_timer += dt;
    let mf = unsafe { MotionFrame::sample(actor) };
    let frame = mf.frame;
    if returning_upright(id, b.sub_phase, mf) {
        unsafe { movement::keep_upright(actor) };
    }
    let bonus = gauge::attack_bonus_pct();
    let mv_mult = b.mv_mult;
    let l_std = shape_for_accel(actor, media::SHAPE_MELEE_1, media::SHAPE_MELEE_4);
    let r_std = shape_for_accel(actor, media::SHAPE_MELEE_2, media::SHAPE_MELEE_5);
    let l_heavy = shape_for_accel(actor, media::SHAPE_MELEE_3, media::SHAPE_MELEE_6);
    let l_spin = shape_for_accel(actor, media::SHAPE_MELEE_7, media::SHAPE_MELEE_8);
    let l_fin = shape_for_accel(actor, media::SHAPE_MELEE_3, media::SHAPE_MELEE_9);

    // Transition hatch OPENING (11f) -> STATIC_OPEN (slot 7) (outside Burst Charge which manages its own crouch hatch!)
    if !matches!(id, ACT_BURST_CHARGE | ACT_BURST_CHARGE_COMBO)
        && b.hatch_slot == HATCH_OPENING
        && b.phase_timer >= 11.0
    {
        b.hatch_slot = HATCH_STATIC_OPEN;
    }

    // Only run generic latch_input outside ACT_JET_DASH_LOOP (which has dedicated R tap & stick-release logic)
    if id != ACT_JET_DASH_LOOP {
        latch_input(pad, dt, stick_double_tapped, b);
    }

    let mut once_hit = |bit: u8,
                        at_frame: f32,
                        shape: usize,
                        base_mv: u16,
                        dur: f32,
                        stun: u8,
                        hitstop: u8,
                        blast: bool| {
        let mask = 1u32 << bit;
        if (b.hit_mask & mask) == 0 && frame >= at_frame {
            b.hit_mask |= mask;
            let mv = scale_mv(base_mv, mv_mult);
            unsafe {
                media::submit_strike(actor, shape, mv, bonus, 0.0, dur, stun, hitstop, blast);
            }
        }
    };
    let mut once_se = |bit: u8, at_frame: f32, common: bool, cue: u8| {
        if (b.se_mask & (1 << bit)) == 0 && frame >= at_frame {
            b.se_mask |= 1 << bit;
            if common {
                unsafe { media::play_common_se(actor, cue) };
            } else {
                unsafe { media::play_weapon_se(actor, cue) };
            }
        }
    };
    let full_accel = gauge::is_full_accel(actor);

    let cmd = b.buf_cmd;
    let x_still_holding = pad.held(X) && !pad.held(A) && !pad.held(R);
    let a_still_holding = pad.held(A) && !pad.held(X) && !pad.held(R);
    let a_hold_ready = a_still_holding && b.a_hold_frames >= CHAIN_HOLD_FRAMES;
    let try_art = |min_frame: f32| -> bool {
        if frame >= min_frame && unsafe { action::activate_hunter_art(actor) } {
            unsafe { fx::stop_loops() };
            return true;
        }
        false
    };

    if b.sub_phase == 0
        && mf.complete()
        && let Some((clip, route)) = attack_followup(id, full_accel)
    {
        b.sub_phase = 1;
        b.hit_mask = 0;
        b.se_mask = 0;
        if unsafe { motion::play(actor, clip, route.start_frame(), 0.0) }.is_some() {
            unsafe { fx::emit(actor, route) };
        } else {
            unsafe { action::finish_weapon_state_with_blend(actor, 8) };
        }
        return;
    }

    match id {
        ACT_COMBO_1 => {
            if b.entered_from_neutral && frame < 12.0 && pad.held(X) && pad.held(A) && !pad.held(R)
            {
                if gauge::consume_full_accel_for_spinning_burst() {
                    b.next_mv_mult = 1.0;
                    unsafe { enter_next(actor, ACT_SPINNING_BURST, 4.0, b) };
                    return;
                }
                if b.xa_hold_frames >= XA_NEUTRAL_HOLD_FRAMES && gauge::spend_attack_fuel(30.0) {
                    unsafe { enter_next(actor, ACT_BURST_CHARGE, 4.0, b) };
                    return;
                }
            }
            // Aligned to 1401 arm peak f30; MV 26 * 0.7 = 18!
            once_se(0, 24.0, false, 0);
            once_hit(0, 26.0, l_std, 18, 12.0, 0, 2, false);
            if frame >= 48.0 {
                if try_art(48.0) {
                    return;
                }
                match cmd {
                    Buf::BackAvoid if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_BACK_AVOID, 6.0, b) };
                        return;
                    }
                    Buf::JetJump if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_JET_JUMP, 6.0, b) };
                        return;
                    }
                    Buf::Dash(attack) if unsafe { chain_dash(actor, attack, b) } => return,
                    Buf::XA if gauge::consume_full_accel_for_spinning_burst() => {
                        b.next_mv_mult = 1.0;
                        unsafe { enter_next(actor, ACT_SPINNING_BURST, 6.0, b) };
                        return;
                    }
                    Buf::X if frame < X1_CHAIN_END && !x_still_holding => {
                        let blend = chain_blend(frame, X1_BLEND_START);
                        unsafe { enter_next(actor, ACT_COMBO_2, blend, b) };
                        return;
                    }
                    Buf::JetDash if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_JET_DASH_START, 6.0, b) };
                        return;
                    }
                    Buf::Roll if unsafe { try_roll_cancel(actor, b) } => return,
                    _ => {}
                }
            }
        }
        ACT_COMBO_2 | ACT_COMBO_2_FROM_DASH | ACT_COMBO_2_FROM_BURST => {
            if id != ACT_COMBO_2 && b.sub_phase == 0 {
                return;
            }
            // Aligned to 1402 arm peak f40; MV 30 * 0.7 = 21!
            once_se(0, 32.0, false, 1);
            once_hit(0, 35.0, l_std, 21, 13.0, 0, 3, false);
            // Only Full Accel affects recovery speed. It may expire mid-swing.
            if frame >= 56.0 {
                let rec_rate = gauge::speed_rate();
                if (b.current_rate - rec_rate).abs() > 0.01 {
                    unsafe { apply_motion_rate(actor, rec_rate, b) };
                }
            }
            // V5 Items 11, 12, 16, 18:
            // - Earliest `Stick + R + A` Back Avoid moved 0.4s earlier (`f >= 50.0`, pre-input)!
            // - `R+B` Jet Jump cancels X2 recovery cleanly (`f >= 50.0`)!
            // - `R+X` -> Ground Dash Slash at `f >= 58.0`!
            if frame >= 50.0 && frame < 99.0 {
                match cmd {
                    Buf::BackAvoid if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_BACK_AVOID, 6.0, b) };
                        return;
                    }
                    Buf::JetJump if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_JET_JUMP, 6.0, b) };
                        return;
                    }
                    Buf::Dash(attack)
                        if frame >= 58.0 && unsafe { chain_dash(actor, attack, b) } =>
                    {
                        return;
                    }
                    Buf::X if (58.0..X2_CHAIN_END).contains(&frame) && !x_still_holding => {
                        let blend = chain_blend(frame, X2_BLEND_START);
                        // The right hand is already behind the hip in the late sweep.
                        let slam = if frame >= X2_BLEND_START {
                            ACT_LATE_SLAM
                        } else {
                            ACT_COMBO_3
                        };
                        unsafe { enter_next(actor, slam, blend, b) };
                        return;
                    }
                    Buf::JetDash if frame >= 64.0 && gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_JET_DASH_START, 6.0, b) };
                        return;
                    }
                    Buf::Roll if frame >= 64.0 && unsafe { try_roll_cancel(actor, b) } => return,
                    _ => {}
                }
            } else if frame >= 99.0 {
                if try_art(99.0) {
                    return;
                }
                match cmd {
                    Buf::BackAvoid if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_BACK_AVOID, 6.0, b) };
                        return;
                    }
                    Buf::JetJump if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_JET_JUMP, 6.0, b) };
                        return;
                    }
                    Buf::Dash(attack) if unsafe { chain_dash(actor, attack, b) } => return,
                    Buf::JetDash if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_JET_DASH_START, 6.0, b) };
                        return;
                    }
                    Buf::Roll if unsafe { try_roll_cancel(actor, b) } => return,
                    _ => {}
                }
            }
        }
        ACT_COMBO_3 | ACT_LATE_SLAM => {
            // Aligned to 1403 arm peak f77; MV 68 * 0.7 = 48!
            once_se(0, 68.0, false, 2);
            once_se(1, 74.0, true, 3);
            once_hit(0, 72.0, l_heavy, 48, 16.0, 15, 5, false);
            if frame >= 88.0 {
                if try_art(88.0) {
                    return;
                }
                match cmd {
                    Buf::BackAvoid if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_BACK_AVOID, 6.0, b) };
                        return;
                    }
                    Buf::JetJump if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_JET_JUMP, 6.0, b) };
                        return;
                    }
                    Buf::Dash(attack) if unsafe { chain_dash(actor, attack, b) } => return,
                    // ANY X3 + `A` -> A2 (`ACT_RISING_SLASH`, 20 Fuel)!
                    Buf::A if gauge::spend_attack_fuel(20.0) => {
                        b.next_action_speed = 1.0;
                        unsafe { enter_next(actor, ACT_RISING_SLASH, 8.0, b) };
                        return;
                    }
                    Buf::JetDash if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_JET_DASH_START, 6.0, b) };
                        return;
                    }
                    Buf::Roll if unsafe { try_roll_cancel(actor, b) } => return,
                    _ => {}
                }
            }
        }
        ACT_DRAW_SLASH => {
            if b.sub_phase == 0 {
                if frame < 10.0 && pad.held(X) && pad.held(A) {
                    if pad.held(R) && gauge::spend_mobility_fuel(4.0) {
                        unsafe { enter_next(actor, ACT_DRAW_JET_DASH, 4.0, b) };
                        return;
                    }
                    if !pad.held(R) && gauge::spend_attack_fuel(10.0) {
                        unsafe { enter_next(actor, ACT_DRAW_BURST, 4.0, b) };
                        return;
                    }
                }
                return;
            }
            // MV 28 * 0.7 = 20!
            once_se(0, 24.0, false, 0);
            once_hit(0, 26.0, l_std, 20, 12.0, 0, 2, false);
            if frame >= 48.0 {
                if try_art(48.0) {
                    return;
                }
                match cmd {
                    Buf::BackAvoid if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_BACK_AVOID, 6.0, b) };
                        return;
                    }
                    Buf::JetJump if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_JET_JUMP, 6.0, b) };
                        return;
                    }
                    Buf::Dash(attack) if unsafe { chain_dash(actor, attack, b) } => return,
                    Buf::XA if gauge::consume_full_accel_for_spinning_burst() => {
                        b.next_mv_mult = 1.0;
                        unsafe { enter_next(actor, ACT_SPINNING_BURST, 6.0, b) };
                        return;
                    }
                    Buf::X if frame < X1_CHAIN_END && !x_still_holding => {
                        let blend = chain_blend(frame, X1_BLEND_START);
                        unsafe { enter_next(actor, ACT_COMBO_2, blend, b) };
                        return;
                    }
                    Buf::JetDash if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_JET_DASH_START, 6.0, b) };
                        return;
                    }
                    Buf::Roll if unsafe { try_roll_cancel(actor, b) } => return,
                    _ => {}
                }
            }
        }
        ACT_BURST_COMBO | ACT_DRAW_BURST => {
            if id == ACT_DRAW_BURST && b.sub_phase == 0 {
                return;
            }
            if id == ACT_BURST_COMBO
                && b.entered_from_neutral
                && frame < 12.0
                && pad.held(X)
                && pad.held(A)
                && !pad.held(R)
            {
                if gauge::consume_full_accel_for_spinning_burst() {
                    b.next_mv_mult = 1.0;
                    unsafe { enter_next(actor, ACT_SPINNING_BURST, 4.0, b) };
                    return;
                }
                // Note: 10 Fuel was already spent on A1; require 20 more for total 30 Fuel!
                if b.xa_hold_frames >= XA_NEUTRAL_HOLD_FRAMES && gauge::spend_attack_fuel(20.0) {
                    unsafe { enter_next(actor, ACT_BURST_CHARGE, 4.0, b) };
                    return;
                }
            }
            // MHXR we15_atk003 checks frame 26, including the draw entry at frame 22.
            once_se(0, 20.0, false, 3);
            once_se(1, 34.0, false, 1);
            once_se(2, 50.0, true, 6);
            once_hit(0, 26.0, media::SHAPE_SHOT, 21, 10.0, 15, 3, true);
            once_hit(1, 34.0, l_std, 27, 14.0, 10, 4, false);
            once_hit(2, 50.0, l_heavy, 25, 14.0, 15, 4, false);
            if a_hold_ready {
                let target_rate = 1.2 * gauge::speed_rate();
                if (b.current_rate - target_rate).abs() > 0.01 {
                    unsafe { apply_motion_rate(actor, target_rate, b) };
                }
            }
            if frame >= 60.0 {
                if try_art(60.0) {
                    return;
                }
                let soft_blend = if frame >= 88.0 { 8.0 } else { 4.0 };
                match cmd {
                    Buf::BackAvoid if frame >= 148.0 && gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_BACK_AVOID, 6.0, b) };
                        return;
                    }
                    // R+B Jet Jump cancels A1 recovery cleanly (`f >= 60.0`)!
                    Buf::JetJump if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_JET_JUMP, 6.0, b) };
                        return;
                    }
                    Buf::Dash(attack) if unsafe { chain_dash(actor, attack, b) } => return,
                    Buf::XA if gauge::consume_full_accel_for_spinning_burst() => {
                        b.next_mv_mult = 1.0;
                        unsafe { enter_next(actor, ACT_SPINNING_BURST, 6.0, b) };
                        return;
                    }
                    // 1454 starts in the wide stance around 1404 frame 80.
                    Buf::X if (70.0..92.0).contains(&frame) && !x_still_holding => {
                        unsafe { enter_next(actor, ACT_COMBO_2_FROM_BURST, 6.0, b) };
                        return;
                    }
                    // A second press can be buffered. Holding the opener only changes its speed.
                    Buf::A if gauge::spend_attack_fuel(20.0) => {
                        b.next_action_speed = if a_hold_ready { 1.2 } else { 1.0 };
                        unsafe { enter_next(actor, ACT_RISING_SLASH, soft_blend, b) };
                        return;
                    }
                    Buf::JetDash if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_JET_DASH_START, 6.0, b) };
                        return;
                    }
                    Buf::Roll if unsafe { try_roll_cancel(actor, b) } => return,
                    _ => {}
                }
            }
        }
        ACT_RISING_SLASH => {
            // A2 (`1405`, 177f):
            // Hold X+A for accelerated charge (1418).
            // Aligned to 1405 peaks f14 / f29; MVs (34, 24)*0.7 = (24, 17)!
            once_se(0, 14.0, false, 1);
            once_se(1, 26.0, true, 6);
            once_hit(0, 16.0, r_std, 24, 14.0, 8, 3, false);
            once_hit(1, 28.0, media::SHAPE_RISING_SHOT, 17, 10.0, 10, 3, true);
            if frame >= 64.0 {
                if try_art(64.0) {
                    return;
                }
                match cmd {
                    Buf::XA
                        if b.xa_hold_frames >= CHAIN_HOLD_FRAMES
                            && gauge::spend_attack_fuel(30.0) =>
                    {
                        unsafe { enter_next(actor, ACT_BURST_CHARGE_COMBO, 6.0, b) };
                        return;
                    }
                    Buf::BackAvoid if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_BACK_AVOID, 6.0, b) };
                        return;
                    }
                    Buf::JetJump if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_JET_JUMP, 6.0, b) };
                        return;
                    }
                    Buf::Dash(attack) if unsafe { chain_dash(actor, attack, b) } => return,
                    Buf::A
                        if frame >= 146.0 && !a_still_holding && gauge::spend_attack_fuel(10.0) =>
                    {
                        unsafe { enter_next(actor, ACT_BURST_COMBO, 8.0, b) };
                        return;
                    }
                    Buf::JetDash if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_JET_DASH_START, 6.0, b) };
                        return;
                    }
                    Buf::Roll if unsafe { try_roll_cancel(actor, b) } => return,
                    _ => {}
                }
            }
        }
        ACT_JET_DASH_START | ACT_DRAW_JET_DASH => {
            if id == ACT_DRAW_JET_DASH && b.sub_phase == 0 {
                if mf.complete() {
                    b.sub_phase = 1;
                    if unsafe { motion::play(actor, 1025, 8.0, 0.0) }.is_none() {
                        unsafe { action::finish_weapon_state_with_blend(actor, 8) };
                        return;
                    }
                    unsafe {
                        apply_motion_rate(actor, gauge::speed_rate(), b);
                    }
                }
                return;
            }
            unsafe { steer_dash(actor, input.stick_strength, raw_dt, b) };
            if frame >= 20.0 {
                if try_art(20.0) {
                    return;
                }
                match cmd {
                    Buf::BackAvoid if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_BACK_AVOID, 4.0, b) };
                        return;
                    }
                    Buf::JetJump if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_JET_JUMP, 4.0, b) };
                        return;
                    }
                    Buf::A | Buf::Dash(DashAttack::Spin)
                        if unsafe { enter_spin(actor, SpinEntry::Dash, b) } =>
                    {
                        return;
                    }
                    Buf::X => {
                        unsafe { enter_next(actor, ACT_DASH_SLASH, 4.0, b) };
                        return;
                    }
                    Buf::Roll if unsafe { try_roll_cancel(actor, b) } => return,
                    _ => {}
                }
            }
            if mf.complete() {
                if input.stick_strength >= STICK_DEADZONE {
                    unsafe { enter_next(actor, ACT_JET_DASH_LOOP, 2.0, b) };
                } else {
                    unsafe { enter_next(actor, ACT_JET_DASH_BRAKE, 4.0, b) };
                }
                return;
            }
        }
        ACT_DASH_PIVOT => {
            b.hatch_slot = HATCH_CLOSED;
            unsafe { steer_pivot(actor, input.stick_strength, frame, b) };

            if frame >= 24.0 {
                if try_art(24.0) {
                    return;
                }
                match cmd {
                    Buf::BackAvoid if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_BACK_AVOID, 4.0, b) };
                        return;
                    }
                    Buf::JetJump if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_JET_JUMP, 4.0, b) };
                        return;
                    }
                    Buf::A | Buf::Dash(DashAttack::Spin)
                        if unsafe { enter_spin(actor, SpinEntry::Dash, b) } =>
                    {
                        return;
                    }
                    Buf::X => {
                        unsafe { enter_next(actor, ACT_DASH_SLASH, 4.0, b) };
                        return;
                    }
                    Buf::Roll if unsafe { try_roll_cancel(actor, b) } => return,
                    _ => {}
                }
                if frame >= 44.0 && unsafe { try_reboost(actor, pad, raw_dt, b) } {
                    return;
                }
            }
            if mf.complete() {
                if input.stick_strength >= STICK_DEADZONE {
                    unsafe { enter_next(actor, ACT_JET_DASH_LOOP, 2.0, b) };
                } else {
                    unsafe { enter_next(actor, ACT_JET_DASH_BRAKE, 4.0, b) };
                }
                return;
            }
        }
        ACT_JET_DASH_LOOP => {
            // No continuous fuel cost or passive recovery during the loop.
            b.hatch_slot = HATCH_CLOSED;
            let wanted = DashSpeed::at(b.dash_age).wake_mask();
            if b.wake_active != wanted {
                b.loop_fx_timer += raw_dt;
                if b.loop_fx_timer >= 6.0 {
                    b.loop_fx_timer = 0.0;
                    b.wake_active = unsafe { fx::wake(actor, 0, b.wake_active, wanted) };
                }
            }
            let zl = pad.held(Zl);
            let r = pad.held(R);
            let r_p = pad.pressed(R);
            let r_any = r || r_p;
            let a_p = !zl && pad.pressed(A);
            let b_p = !zl && pad.pressed(B);
            let x_p = !zl && pad.pressed(X);
            let y_p = !zl && !pad.pressed(Zl) && pad.pressed(Y);
            let xa = !zl && ((pad.held(X) && a_p) || (pad.held(A) && x_p));

            if unsafe { action::activate_hunter_art(actor) } {
                unsafe { fx::stop_loops() };
                b.r_tap_armed = false;
                return;
            }
            if pad.spin_pressed() {
                b.r_tap_armed = false;
                unsafe { enter_spin(actor, SpinEntry::Dash, b) };
                return;
            }
            if ((r_any && a_p) || (pad.held(A) && r_p)) && gauge::spend_mobility_fuel(4.0) {
                b.r_tap_armed = false;
                unsafe { enter_next(actor, ACT_BACK_AVOID, 4.0, b) };
                return;
            }
            if ((r_any && b_p) || (pad.held(B) && r_p)) && gauge::spend_mobility_fuel(4.0) {
                b.r_tap_armed = false;
                unsafe { enter_next(actor, ACT_JET_JUMP, 4.0, b) };
                return;
            }
            if pad.dash_slash_pressed() && gauge::spend_attack_fuel(10.0) {
                b.r_tap_armed = false;
                unsafe { enter_next(actor, ACT_GROUND_DASH_SLASH, 4.0, b) };
                return;
            }
            if b_p && !r_any && unsafe { try_roll_cancel(actor, b) } {
                return;
            }

            if unsafe { try_reboost(actor, pad, raw_dt, b) } {
                return;
            }

            if !r_any {
                if xa && gauge::consume_full_accel_for_spinning_burst() {
                    unsafe { enter_next(actor, ACT_SPINNING_BURST, 4.0, b) };
                    return;
                }
                if !xa && a_p && unsafe { enter_spin(actor, SpinEntry::Dash, b) } {
                    return;
                }
                if !xa && x_p {
                    unsafe { enter_next(actor, ACT_DASH_SLASH, 4.0, b) };
                    return;
                }
                // GU 1:3 owns the drawn flag and requests moving sheathe 5009 (XR 1009).
                if y_p && unsafe { action::transition_to(actor, 1, 3) } {
                    unsafe { leave_for_ground_action(actor, b) };
                    return;
                }
            }

            if input.stick_strength < STICK_DEADZONE {
                b.dash_stick_idle_frames += raw_dt;
                if b.dash_stick_idle_frames >= 6.0 {
                    unsafe { enter_next(actor, ACT_JET_DASH_BRAKE, 4.0, b) };
                    return;
                }
            } else {
                b.dash_stick_idle_frames = 0.0;
                // A successful tap or attack above takes priority over running cost.
                if coasting {
                    unsafe { movement::drain_running_stamina(actor) };
                    if !unsafe { movement::has_stamina(actor) } {
                        unsafe { enter_next(actor, ACT_JET_DASH_BRAKE, 4.0, b) };
                        return;
                    }
                }
            }
            return;
        }
        ACT_JET_DASH_BRAKE => {
            if b.phase_timer >= 12.0 {
                unsafe { set_hatch(actor, HATCH_CLOSED, b) };
            }
            if frame >= 24.0 {
                if try_art(24.0) {
                    return;
                }
                match cmd {
                    Buf::X => {
                        unsafe { enter_next(actor, ACT_COMBO_1, 6.0, b) };
                        return;
                    }
                    Buf::A if gauge::spend_attack_fuel(10.0) => {
                        unsafe { enter_next(actor, ACT_BURST_COMBO, 6.0, b) };
                        return;
                    }
                    Buf::Dash(attack) if unsafe { chain_dash(actor, attack, b) } => return,
                    Buf::JetJump if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_JET_JUMP, 6.0, b) };
                        return;
                    }
                    Buf::BackAvoid if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_BACK_AVOID, 6.0, b) };
                        return;
                    }
                    Buf::JetDash if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_JET_DASH_START, 6.0, b) };
                        return;
                    }
                    Buf::Roll if unsafe { try_roll_cancel(actor, b) } => return,
                    _ => {}
                }
            }
        }
        ACT_DASH_SLASH => {
            if b.entered_as_draw_lunge
                && frame < 10.0
                && pad.held(R)
                && pad.held(X)
                && pad.held(A)
                && gauge::spend_mobility_fuel(4.0)
            {
                b.entered_as_draw_lunge = false;
                unsafe { enter_next(actor, ACT_DRAW_JET_DASH, 4.0, b) };
                return;
            }
            once_se(0, 26.0, false, 2);
            once_se(1, 32.0, true, 3);
            once_hit(0, 30.0, l_std, 25, 16.0, 0, 3, false);
            if frame >= 54.0 {
                b.hatch_slot = HATCH_CLOSED;
            } else if frame >= 42.0 {
                unsafe { set_hatch(actor, HATCH_CLOSING, b) };
            }
            if frame >= 54.0 {
                if try_art(54.0) {
                    return;
                }
                let soft_blend = if frame >= 76.0 { 8.0 } else { 4.0 };
                match cmd {
                    Buf::BackAvoid if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_BACK_AVOID, 6.0, b) };
                        return;
                    }
                    Buf::JetJump if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_JET_JUMP, 6.0, b) };
                        return;
                    }
                    Buf::Dash(attack) if unsafe { chain_dash(actor, attack, b) } => return,
                    // XR we15_atk005_1_tbl: the grip lines up with 1415 at 58–72.
                    // A held chord can outlast BUFFER_TTL. Ignore released taps.
                    Buf::XA
                        if (58.0..=72.0).contains(&frame)
                            && b.xa_hold_frames > 0.0
                            && gauge::spend_attack_fuel(30.0) =>
                    {
                        unsafe { enter_next(actor, ACT_BURST_CHARGE, 6.0, b) };
                        return;
                    }
                    Buf::A if gauge::spend_attack_fuel(10.0) => {
                        unsafe { enter_next(actor, ACT_BURST_COMBO, 8.0, b) };
                        return;
                    }
                    Buf::X if !x_still_holding => {
                        if frame <= 98.0 {
                            unsafe { enter_next(actor, ACT_COMBO_2_FROM_DASH, soft_blend, b) };
                        } else {
                            unsafe { enter_next(actor, ACT_COMBO_1, 8.0, b) };
                        }
                        return;
                    }
                    Buf::JetDash if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_JET_DASH_START, 6.0, b) };
                        return;
                    }
                    Buf::Roll if unsafe { try_roll_cancel(actor, b) } => return,
                    _ => {}
                }
            }
        }
        ACT_HYPER_DASH_SLASH => {
            if mf.blend <= 0.0 {
                unsafe { b.spin_turn.update(actor, frame) };
            }
            if b.hyper_half_dist && frame <= 105.0 {
                unsafe { damp_ground_forward_travel(actor, 0.50, &mut b.prev_pos) };
            } else {
                b.prev_pos = unsafe { movement::position(actor) };
            }
            once_se(0, 16.0, true, 1);
            once_se(1, 36.0, false, 2);
            once_se(2, 50.0, true, 6);
            once_se(3, 86.0, true, 7);
            // V5 0.7x aligned 6-hit cadence (1414, 130f, L-hand Joint 8, NEVER >2 concurrent slots!)
            once_hit(0, 18.0, l_std, 17, 10.0, 0, 2, false);
            once_hit(1, 18.0, media::SHAPE_HEAVY_SHOT, 14, 8.0, 8, 2, true);
            once_hit(2, 38.0, l_std, 20, 10.0, 0, 2, false);
            once_hit(3, 50.0, media::SHAPE_HEAVY_SHOT, 17, 8.0, 10, 2, true);
            once_hit(4, 68.0, l_std, 22, 10.0, 0, 2, false);
            once_hit(5, 88.0, l_fin, 34, 14.0, 18, 4, false);
            if frame < 95.0 {
                b.hatch_slot = HATCH_STATIC_OPEN;
            } else if frame < 107.0 {
                unsafe { set_hatch(actor, HATCH_CLOSING, b) };
            } else {
                b.hatch_slot = HATCH_CLOSED;
            }

            if frame >= 104.0 {
                if try_art(104.0) {
                    return;
                }
                match cmd {
                    Buf::BackAvoid if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_BACK_AVOID, 6.0, b) };
                        return;
                    }
                    Buf::JetJump if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_JET_JUMP, 6.0, b) };
                        return;
                    }
                    Buf::Dash(attack) if unsafe { chain_dash(actor, attack, b) } => return,
                    Buf::XA if gauge::consume_full_accel_for_spinning_burst() => {
                        b.next_mv_mult = 1.0;
                        unsafe { enter_next(actor, ACT_SPINNING_BURST, 6.0, b) };
                        return;
                    }
                    Buf::A if gauge::spend_attack_fuel(20.0) => {
                        b.next_action_speed = 1.0;
                        unsafe { enter_next(actor, ACT_RISING_SLASH, 8.0, b) };
                        return;
                    }
                    Buf::X => {
                        unsafe { enter_next(actor, ACT_COMBO_2, 8.0, b) };
                        return;
                    }
                    Buf::JetDash if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_JET_DASH_START, 6.0, b) };
                        return;
                    }
                    Buf::Roll if unsafe { try_roll_cancel(actor, b) } => return,
                    _ => {}
                }
            }
        }
        ACT_BURST_CHARGE | ACT_BURST_CHARGE_COMBO => {
            // V5 Items 1, 2, 17, 26, 27:
            // - ZERO turning during charge; Roll (`B` without `R`) interrupts anytime!
            // - Hatch opens ONLY at crouch (`1415 @ f52`, `1418 @ f30`) with distinct open SFX (cue 5),
            //   floor ring ONLY (`acaxe_001` G04), and 3 crisp orange nozzle flames (`acaxe_000` mask=1)!
            // - Stage flashes play in tracked loop slot `2` (ZERO persistent pink sphere ever!).
            // - ANY Burst Charge when Full Accel is ready/active can hold ZR >= 0.5s (`30f`)
            //   to convert full-charge release into Spinning Burst (normal 1.35x, uppercut 1.0x).
            if (cmd == Buf::Roll || (pad.pressed(B) && !pad.held(R)))
                && unsafe { try_roll_cancel(actor, b) }
            {
                gauge::set_charge_primed_spin(false);
                return;
            }

            let fa_eligible = gauge::can_activate_full_accel() || gauge::is_full_accel(actor);
            if fa_eligible && !b.charge_convert_spinning {
                if pad.held(Zr) {
                    b.charge_zr_hold_frames = (b.charge_zr_hold_frames + raw_dt).min(60.0);
                    if b.charge_zr_hold_frames >= 30.0 {
                        b.charge_convert_spinning = true;
                    }
                } else {
                    b.charge_zr_hold_frames = 0.0;
                }
                if b.charge_convert_spinning {
                    gauge::set_charge_primed_spin(true);
                    unsafe {
                        media::play_common_se(actor, 17);
                        let _ = fx::start_loop(actor, Fx::ChargeFullFlash, 2);
                        if b.charge_hatch_opened {
                            let _ = fx::start_loop(actor, Fx::BurnerFullAccel, 1);
                        }
                    }
                }
            }

            let crouch_frame = if id == ACT_BURST_CHARGE_COMBO {
                30.0
            } else {
                52.0
            };

            if b.sub_phase == 0 {
                if !b.charge_hatch_opened && frame >= crouch_frame {
                    b.charge_hatch_opened = true;
                    b.charge_stage = 1;
                    unsafe {
                        set_hatch(actor, HATCH_OPENING, b);
                        media::play_common_se(actor, 8);
                        let _ = fx::start_loop(actor, Fx::ChargeStageFlash, 2);
                        let _ = fx::start_loop(
                            actor,
                            if full_accel {
                                Fx::ChargeFullAccel
                            } else {
                                Fx::ChargeNormal
                            },
                            0,
                        );
                        let flame = if b.charge_convert_spinning || full_accel {
                            Fx::BurnerFullAccel
                        } else {
                            Fx::BurnerNormal
                        };
                        let _ = fx::start_loop(actor, flame, 1);
                    }
                }
                if b.charge_hatch_opened
                    && b.hatch_slot == HATCH_OPENING
                    && frame >= crouch_frame + 11.0
                {
                    b.hatch_slot = HATCH_STATIC_OPEN;
                }
                if mf.complete() {
                    b.sub_phase = 1;
                    b.phase_timer = 0.0;
                    b.charge_loop_timer = 0.0;
                    if !b.charge_hatch_opened {
                        b.charge_hatch_opened = true;
                        b.charge_stage = 1;
                        unsafe {
                            set_hatch(actor, HATCH_STATIC_OPEN, b);
                            media::play_common_se(actor, 8);
                            let _ = fx::start_loop(actor, Fx::ChargeStageFlash, 2);
                            let _ = fx::start_loop(
                                actor,
                                if full_accel {
                                    Fx::ChargeFullAccel
                                } else {
                                    Fx::ChargeNormal
                                },
                                0,
                            );
                            let flame = if b.charge_convert_spinning || full_accel {
                                Fx::BurnerFullAccel
                            } else {
                                Fx::BurnerNormal
                            };
                            let _ = fx::start_loop(actor, flame, 1);
                        }
                    } else {
                        b.hatch_slot = HATCH_STATIC_OPEN;
                    }
                    let rate = charge_rate(id) * gauge::speed_rate();
                    unsafe { apply_motion_rate(actor, rate, b) };
                    if unsafe { motion::play(actor, 1419, 0.0, 2.0) }.is_none() {
                        unsafe { enter_next(actor, ACT_FULL_BURST, 2.0, b) };
                        return;
                    }
                    unsafe { apply_motion_rate(actor, rate, b) };
                }
                return;
            }

            b.hatch_slot = HATCH_STATIC_OPEN;
            b.charge_loop_timer += raw_dt * b.current_rate;
            const MAX_CHARGE_LOOP: f32 = 60.0;

            if b.charge_stage < 2 && b.charge_loop_timer >= MAX_CHARGE_LOOP * 0.5 {
                b.charge_stage = 2;
                unsafe {
                    media::play_common_se(actor, 9);
                    let _ = fx::start_loop(actor, Fx::ChargeStageFlash, 2);
                    let _ = fx::start_loop(actor, Fx::BurnerFullAccel, 1);
                }
            }
            if !b.charge_full_ready && b.charge_loop_timer >= MAX_CHARGE_LOOP {
                b.charge_full_ready = true;
                b.charge_stage = 3;
                unsafe {
                    media::play_common_se(actor, 10);
                    media::play_common_se(actor, 11);
                    let _ = fx::start_loop(actor, Fx::ChargeFullFlash, 2);
                    let _ = fx::start_loop(actor, Fx::BurnerFullAccel, 1);
                }
            }

            if !pad.held(X) && !pad.held(A) && b.charge_loop_timer >= 14.0 {
                gauge::set_charge_primed_spin(false);
                if b.charge_convert_spinning && b.charge_full_ready {
                    if !gauge::is_full_accel(actor) {
                        let _ = gauge::activate_full_accel();
                    }
                    b.next_mv_mult = if id == ACT_BURST_CHARGE { 1.35 } else { 1.0 };
                    unsafe { enter_next(actor, ACT_SPINNING_BURST, 4.0, b) };
                } else {
                    unsafe { enter_next(actor, ACT_FULL_BURST, 2.0, b) };
                }
                return;
            }
            return;
        }
        ACT_FULL_BURST => {
            // Aligned strictly to measured `1420` LMT impact peaks!
            // - f17: rising slash -> Hit 0 @ f18, SFX @ f16
            // - f62: flip launch -> SFX @ f58
            // - f104: massive overhead cleave (209.8°/2f, pelvY drops 261 -> 70.8!) -> Hit 1 @ f98, Crescent Hit 2 @ f104!
            // MVs (36, 72, 95) * 0.7 = (25, 50, 67)!
            once_se(0, 16.0, false, 4);
            once_se(1, 58.0, true, 14);
            once_se(2, 98.0, true, 13);
            once_se(3, 104.0, true, 12);
            once_hit(0, 18.0, l_std, 25, 14.0, 10, 3, false);
            once_hit(1, 98.0, l_fin, 50, 16.0, 25, 6, false);
            once_hit(2, 104.0, media::SHAPE_CRESCENT, 67, 18.0, 35, 7, true);
            if frame < 130.0 {
                b.hatch_slot = HATCH_STATIC_OPEN;
            } else if frame < 142.0 {
                unsafe { set_hatch(actor, HATCH_CLOSING, b) };
            } else {
                b.hatch_slot = HATCH_CLOSED;
            }
            if frame >= 152.0 && cmd == Buf::Roll && unsafe { try_roll_cancel(actor, b) } {
                return;
            }
            if frame >= 172.0 {
                if try_art(172.0) {
                    return;
                }
                match cmd {
                    Buf::BackAvoid if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_BACK_AVOID, 6.0, b) };
                        return;
                    }
                    Buf::JetJump if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_JET_JUMP, 6.0, b) };
                        return;
                    }
                    Buf::Dash(attack) if unsafe { chain_dash(actor, attack, b) } => return,
                    Buf::JetDash if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_JET_DASH_START, 6.0, b) };
                        return;
                    }
                    Buf::Roll if unsafe { try_roll_cancel(actor, b) } => return,
                    _ => {}
                }
            }
        }
        ACT_BACK_AVOID => {
            if frame >= 24.0 {
                unsafe { hunter::grant_super_armor(actor, 8.0) };
            }
            // Aligned to 1421 peak f15; MVs (32, 26)*0.7 = (22, 18)!
            once_se(0, 12.0, false, 3);
            once_se(1, 15.0, true, 6);
            once_hit(0, 14.0, l_std, 22, 12.0, 10, 3, false);
            once_hit(1, 16.0, media::SHAPE_HEAVY_SHOT, 18, 12.0, 10, 3, true);
            if frame >= 76.0 {
                if try_art(76.0) {
                    return;
                }
                match cmd {
                    Buf::JetDash if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_JET_DASH_START, 6.0, b) };
                        return;
                    }
                    Buf::JetJump if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_JET_JUMP, 6.0, b) };
                        return;
                    }
                    Buf::Dash(attack) if unsafe { chain_dash(actor, attack, b) } => return,
                    Buf::X => {
                        unsafe { enter_next(actor, ACT_DASH_SLASH, 6.0, b) };
                        return;
                    }
                    Buf::A if gauge::spend_attack_fuel(10.0) => {
                        unsafe { enter_next(actor, ACT_BURST_COMBO, 8.0, b) };
                        return;
                    }
                    Buf::Roll if unsafe { try_roll_cancel(actor, b) } => return,
                    _ => {}
                }
            }
        }
        ACT_JET_JUMP => {
            match b.sub_phase {
                0 => {
                    once_se(0, 12.0, true, 2); // `acaxe_com_bomjamp`
                    if mf.complete() {
                        b.sub_phase = 1;
                        b.phase_timer = 0.0;
                        b.air_lockout_timer = 0.0;
                        b.air_queued_cmd = 0;
                        b.buf_cmd = Buf::None;
                        b.buf_ttl = 0.0;
                        b.hatch_slot = HATCH_STATIC_OPEN;
                        b.air_vel_y = if full_accel { 32.833 } else { 31.305 };
                        unsafe {
                            action::start_airborne_weapon_state(actor);
                            media::play_common_se(actor, 6);
                        }
                        if unsafe { motion::play(actor, 1022, 0.0, 4.0) }.is_none() {
                            unsafe { action::finish_weapon_state_with_blend(actor, 8) };
                        }
                    }
                    return;
                }
                1 => {
                    b.hatch_slot = HATCH_STATIC_OPEN;
                    b.air_lockout_timer += raw_dt;
                    unsafe { steer_towards_stick(actor, 0x0034) };
                    let gravity = if b.air_vel_y > 0.0 { -0.95 } else { -0.58 };
                    let step = unsafe {
                        movement::advance_airborne(
                            actor,
                            [0.0, b.air_vel_y, 0.0],
                            [0.0, gravity, 0.0],
                            [10.5 * dt, 0.0],
                            (b.phase_timer > 18.0 && b.air_vel_y < 0.0).then_some(22.0),
                        )
                    };
                    b.air_vel_y = if step.velocity[1] < 0.0 {
                        step.velocity[1].max(-11.0)
                    } else {
                        step.velocity[1]
                    };

                    if pad.dash_slash_pressed() || cmd == Buf::Dash(DashAttack::Slash) {
                        b.air_queued_cmd = 3; // Air Dash Slash (`Stick + R + X`, 10 Fuel)
                        b.buf_cmd = Buf::None;
                        b.buf_ttl = 0.0;
                    } else if matches!(cmd, Buf::A | Buf::BackAvoid) || pad.pressed(A) {
                        b.air_queued_cmd = 2; // Air A (`A` / `R+A`, 30 Fuel)
                        b.buf_cmd = Buf::None;
                        b.buf_ttl = 0.0;
                    } else if cmd == Buf::X || (pad.pressed(X) && !pad.held(R)) {
                        b.air_queued_cmd = 1; // Air X (`X`, 0 Fuel)
                        b.buf_cmd = Buf::None;
                        b.buf_ttl = 0.0;
                    }

                    if b.air_lockout_timer >= 30.0 && b.air_queued_cmd != 0 {
                        let queued = b.air_queued_cmd;
                        b.air_queued_cmd = 0;
                        let attack = match queued {
                            3 => ACT_AIR_DASH_SLASH,
                            2 => ACT_BURST_FALL_LOOP,
                            _ => ACT_DASH_FALL,
                        };
                        if unsafe { enter_air_attack(actor, attack, b) } {
                            return;
                        }
                    }

                    if step.landed || b.phase_timer >= 130.0 {
                        b.sub_phase = 2;
                        b.phase_timer = 0.0;
                        b.air_vel_y = 0.0;
                        b.air_queued_cmd = 0;
                        unsafe {
                            set_hatch(actor, HATCH_CLOSING, b);
                            action::start_weapon_state(actor);
                        }
                        if unsafe { motion::play(actor, 1023, 0.0, 4.0) }.is_none() {
                            unsafe { action::finish_weapon_state_with_blend(actor, 8) };
                        }
                    }
                    return;
                }
                _ => {
                    if b.phase_timer >= 12.0 {
                        b.hatch_slot = HATCH_CLOSED;
                    }
                    if frame >= 20.0 {
                        match cmd {
                            Buf::X => {
                                unsafe { enter_next(actor, ACT_COMBO_1, 6.0, b) };
                                return;
                            }
                            Buf::A if gauge::spend_attack_fuel(10.0) => {
                                unsafe { enter_next(actor, ACT_BURST_COMBO, 6.0, b) };
                                return;
                            }
                            Buf::Dash(attack) if unsafe { chain_dash(actor, attack, b) } => return,
                            Buf::BackAvoid if gauge::spend_mobility_fuel(4.0) => {
                                unsafe { enter_next(actor, ACT_BACK_AVOID, 6.0, b) };
                                return;
                            }
                            Buf::JetJump if gauge::spend_mobility_fuel(4.0) => {
                                unsafe { enter_next(actor, ACT_JET_JUMP, 6.0, b) };
                                return;
                            }
                            Buf::JetDash if gauge::spend_mobility_fuel(4.0) => {
                                unsafe { enter_next(actor, ACT_JET_DASH_START, 6.0, b) };
                                return;
                            }
                            Buf::Roll if unsafe { try_roll_cancel(actor, b) } => return,
                            _ => {}
                        }
                    }
                }
            }
        }
        ACT_DASH_FALL => {
            if b.sub_phase == 0 {
                unsafe { steer_towards_stick(actor, 0x0034) };
                // Aligned to 1407 peak f21; MV 42 * 0.7 = 29!
                once_se(0, 16.0, false, 2);
                once_hit(0, 18.0, l_std, 29, 16.0, 12, 4, false);
                let step = unsafe {
                    movement::advance_airborne(
                        actor,
                        [0.0, b.air_vel_y, 0.0],
                        [0.0, -0.73, 0.0],
                        [7.5 * dt, 0.0],
                        Some(22.0),
                    )
                };
                b.air_vel_y = step.velocity[1];
                if step.landed || b.phase_timer >= 120.0 {
                    b.sub_phase = 1;
                    b.phase_timer = 0.0;
                    b.air_vel_y = 0.0;
                    unsafe {
                        set_hatch(actor, HATCH_CLOSING, b);
                        action::start_weapon_state(actor);
                    }
                    if unsafe { motion::play(actor, 1401, 40.0, 6.0) }.is_none() {
                        unsafe { action::finish_weapon_state_with_blend(actor, 8) };
                    }
                }
                return;
            }
            if b.phase_timer >= 12.0 {
                b.hatch_slot = HATCH_CLOSED;
            }
            once_hit(0, 40.0, l_std, 29, 14.0, 12, 4, false);
            if frame >= 48.0 {
                if try_art(48.0) {
                    return;
                }
                let soft_blend = if frame >= 74.0 { 8.0 } else { 4.0 };
                match cmd {
                    Buf::BackAvoid if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_BACK_AVOID, 6.0, b) };
                        return;
                    }
                    Buf::JetJump if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_JET_JUMP, 6.0, b) };
                        return;
                    }
                    Buf::Dash(attack) if unsafe { chain_dash(actor, attack, b) } => return,
                    Buf::XA if gauge::consume_full_accel_for_spinning_burst() => {
                        b.next_mv_mult = 1.0;
                        unsafe { enter_next(actor, ACT_SPINNING_BURST, 6.0, b) };
                        return;
                    }
                    Buf::A if gauge::spend_attack_fuel(10.0) => {
                        unsafe { enter_next(actor, ACT_BURST_COMBO, 8.0, b) };
                        return;
                    }
                    Buf::X if !x_still_holding => {
                        unsafe { enter_next(actor, ACT_COMBO_2, soft_blend, b) };
                        return;
                    }
                    Buf::JetDash if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_JET_DASH_START, 6.0, b) };
                        return;
                    }
                    Buf::Roll if unsafe { try_roll_cancel(actor, b) } => return,
                    _ => {}
                }
            }
        }
        ACT_AIR_DASH_SLASH => {
            // Finish the spin while starting the descent, then use the
            // airborne loop's settled pose until GU detects actual contact.
            if b.sub_phase == 0 || b.sub_phase == 2 {
                b.hatch_slot = HATCH_STATIC_OPEN;
                if b.sub_phase == 0 {
                    // Aligned to 1451 peak f23; MVs (38, 26)*0.7 = (27, 18)!
                    once_se(0, 14.0, false, 2);
                    once_se(1, 20.0, true, 6);
                    once_hit(0, 18.0, l_std, 27, 16.0, 10, 3, false);
                    once_hit(1, 24.0, media::SHAPE_SHOT, 18, 12.0, 12, 3, true);
                }
                let fwd_speed = if b.sub_phase == 0 && frame < 46.0 {
                    9.0 * dt
                } else {
                    4.78 * dt
                };
                let descending = b.sub_phase == 2 || frame >= 68.0 || mf.complete();
                let (vel_y, grav_y, land_probe) = if descending {
                    (b.air_vel_y, -0.58, Some(0.0))
                } else {
                    (0.0, 0.0, None)
                };
                let step = unsafe {
                    movement::advance_airborne(
                        actor,
                        [0.0, vel_y, 0.0],
                        [0.0, grav_y, 0.0],
                        [fwd_speed, 0.0],
                        land_probe,
                    )
                };
                b.air_vel_y = step.velocity[1].max(-10.5);
                if step.landed {
                    // An airborne repeat must not become a ground attack on touchdown.
                    if b.buf_cmd == Buf::Dash(DashAttack::Slash) {
                        b.buf_cmd = Buf::None;
                        b.buf_ttl = 0.;
                    }
                    b.sub_phase = 1;
                    b.phase_timer = 0.0;
                    b.air_vel_y = 0.0;
                    b.air_queued_cmd = 0;
                    unsafe {
                        set_hatch(actor, HATCH_CLOSING, b);
                        action::start_weapon_state(actor);
                        if motion::play(actor, 1023, 0.0, 6.0).is_none() {
                            action::finish_weapon_state_with_blend(actor, 8);
                        } else {
                            apply_motion_rate(actor, gauge::speed_rate(), b);
                        }
                    }
                    return;
                }

                if matches!(cmd, Buf::A | Buf::BackAvoid) || pad.pressed(A) {
                    b.air_queued_cmd = 2;
                    b.buf_cmd = Buf::None;
                    b.buf_ttl = 0.0;
                }
                let can_air_a = b.sub_phase == 2 || frame >= 38.0;
                let can_repeat = b.sub_phase == 2 || b.phase_timer >= 54.0;
                if can_repeat
                    && !b.second_dash
                    && (pad.dash_slash_pressed() || cmd == Buf::Dash(DashAttack::Slash))
                    && unsafe { enter_air_attack(actor, ACT_AIR_DASH_SLASH, b) }
                {
                    return;
                }
                if can_air_a
                    && b.air_queued_cmd == 2
                    && unsafe { enter_air_attack(actor, ACT_BURST_FALL_LOOP, b) }
                {
                    b.air_queued_cmd = 0;
                    return;
                }
                if b.phase_timer >= 145.0 {
                    // A ledge drop must go to GU's falling state, never a midair landing.
                    unsafe { action::abort_weapon_motion(actor) };
                } else if b.sub_phase == 0 && mf.complete() {
                    b.sub_phase = 2;
                    if unsafe { motion::play(actor, 1022, 60.0, 4.0) }.is_none() {
                        unsafe { action::abort_weapon_motion(actor) };
                    }
                }
                return;
            }
            if b.phase_timer >= 12.0 {
                b.hatch_slot = HATCH_CLOSED;
            }
            if b.phase_timer >= 10.0 {
                if try_art(0.0) {
                    return;
                }
                match cmd {
                    Buf::BackAvoid if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_BACK_AVOID, 6.0, b) };
                        return;
                    }
                    Buf::JetJump if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_JET_JUMP, 6.0, b) };
                        return;
                    }
                    Buf::Dash(attack) if unsafe { chain_dash(actor, attack, b) } => return,
                    Buf::XA if gauge::consume_full_accel_for_spinning_burst() => {
                        b.next_mv_mult = 1.0;
                        unsafe { enter_next(actor, ACT_SPINNING_BURST, 6.0, b) };
                        return;
                    }
                    Buf::A if gauge::spend_attack_fuel(10.0) => {
                        unsafe { enter_next(actor, ACT_BURST_COMBO, 8.0, b) };
                        return;
                    }
                    // After Air Dash Slash lands, `X` chains into X2 (`ACT_COMBO_2`)!
                    Buf::X => {
                        unsafe { enter_next(actor, ACT_COMBO_2, 6.0, b) };
                        return;
                    }
                    Buf::JetDash if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_JET_DASH_START, 6.0, b) };
                        return;
                    }
                    Buf::Roll if unsafe { try_roll_cancel(actor, b) } => return,
                    _ => {}
                }
            }
        }
        ACT_GROUND_DASH_SLASH => {
            // 1453 owns the full ground stride and planted recovery.
            once_se(0, 14.0, false, 2);
            once_se(1, 20.0, true, 6);
            once_hit(0, 18.0, l_std, 27, 16.0, 10, 3, false);
            once_hit(1, 24.0, media::SHAPE_SHOT, 18, 12.0, 12, 3, true);
            if frame < 52.0 {
                b.hatch_slot = HATCH_STATIC_OPEN;
            } else if frame < 64.0 {
                unsafe { set_hatch(actor, HATCH_CLOSING, b) };
            } else {
                b.hatch_slot = HATCH_CLOSED;
            }
            if frame >= 38.0 {
                if try_art(38.0) {
                    return;
                }
                match cmd {
                    Buf::BackAvoid if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_BACK_AVOID, 6.0, b) };
                        return;
                    }
                    Buf::JetJump if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_JET_JUMP, 6.0, b) };
                        return;
                    }
                    Buf::Dash(DashAttack::Slash)
                        if frame >= 48.0 && !b.second_dash && gauge::spend_attack_fuel(10.0) =>
                    {
                        unsafe { enter_next(actor, ACT_GROUND_DASH_SLASH, 6.0, b) };
                        return;
                    }
                    Buf::Dash(attack) if unsafe { chain_dash(actor, attack, b) } => return,
                    Buf::X => {
                        unsafe { enter_next(actor, ACT_COMBO_2, 6.0, b) };
                        return;
                    }
                    Buf::A if gauge::spend_attack_fuel(20.0) => {
                        b.next_action_speed = 1.0;
                        unsafe { enter_next(actor, ACT_RISING_SLASH, 6.0, b) };
                        return;
                    }
                    Buf::JetDash if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_JET_DASH_START, 6.0, b) };
                        return;
                    }
                    Buf::Roll if unsafe { try_roll_cancel(actor, b) } => return,
                    _ => {}
                }
            }
        }
        ACT_BURST_FALL_LOOP => {
            // Hover startup `1409` @ `1.45x` (~0.12s faster while maintaining zero-gravity hover!),
            // then smooth `1410` corkscrew dive @ `1.0x` -> `1411` slam!
            b.hatch_slot = HATCH_STATIC_OPEN;
            if b.sub_phase == 0 {
                unsafe { steer_towards_stick(actor, 0x0280) };
                // MV 18 * 0.7 = 13!
                once_hit(0, 14.0, media::SHAPE_HEAVY_SHOT, 13, 8.0, 8, 1, true);
                if (b.se_mask & 1) == 0 && frame >= 12.0 {
                    b.se_mask |= 1;
                    unsafe { media::play_common_se(actor, 6) };
                }
                let _ = unsafe {
                    movement::advance_airborne(
                        actor,
                        [0.0, 0.0, 0.0],
                        [0.0, 0.0, 0.0],
                        [0.0, 0.0],
                        None,
                    )
                };
                if mf.complete() {
                    b.sub_phase = 1;
                    b.phase_timer = 0.0;
                    b.hit_mask = 0;
                    b.air_vel_y = -22.0;
                    let rate = gauge::speed_rate();
                    unsafe {
                        media::play_common_se(actor, 1);
                        let _ = fx::start_loop(actor, Fx::AirBurstDive, 0);
                        apply_motion_rate(actor, rate, b);
                    }
                    if unsafe { motion::play(actor, 1410, 0.0, 2.0) }.is_some() {
                        unsafe { apply_motion_rate(actor, rate, b) };
                    }
                }
                return;
            }
            unsafe { steer_towards_stick(actor, 0x0100) };
            // Up to 3 dive hits (MV 24 * 0.7 = 17 each) so hover(1) + dive(3) + land(2) = 6 hits total!
            let dive_tick = ((b.phase_timer / 12.0) as u8).min(2);
            let dive_mask = 1u32 << dive_tick;
            if (b.hit_mask & dive_mask) == 0 {
                b.hit_mask |= dive_mask;
                let mv = scale_mv(17, mv_mult);
                unsafe {
                    media::submit_strike(
                        actor,
                        media::SHAPE_DIVE,
                        mv,
                        bonus,
                        0.0,
                        11.0,
                        10,
                        2,
                        true,
                    );
                }
            }
            let step = unsafe {
                movement::advance_airborne(
                    actor,
                    [0.0, b.air_vel_y, 0.0],
                    [0.0, -1.0, 0.0],
                    [11.5 * dt, 0.0],
                    Some(28.0),
                )
            };
            b.air_vel_y = step.velocity[1];
            if step.landed || b.phase_timer >= 90.0 {
                unsafe { enter_next(actor, ACT_BURST_FALL_LAND, 2.0, b) };
                return;
            }
            return;
        }
        ACT_BURST_FALL_LAND => {
            // Aligned to 1411 slam peaks f3..f13; MVs (54, 72)*0.7 = (38, 50)!
            once_se(0, 3.0, true, 7);
            once_hit(0, 4.0, l_fin, 38, 14.0, 20, 5, false);
            once_hit(1, 6.0, media::SHAPE_SLAM, 50, 14.0, 30, 6, true);
            if frame < 45.0 {
                b.hatch_slot = HATCH_STATIC_OPEN;
            } else if frame < 57.0 {
                unsafe { set_hatch(actor, HATCH_CLOSING, b) };
            } else {
                b.hatch_slot = HATCH_CLOSED;
            }
            // Air A Land -> `A` (A2) moved earlier by ~0.27s (`f >= 58.0`)!
            if frame >= 58.0 {
                if try_art(58.0) {
                    return;
                }
                if cmd == Buf::A && gauge::spend_attack_fuel(20.0) {
                    b.next_action_speed = 1.0;
                    unsafe { enter_next(actor, ACT_RISING_SLASH, 8.0, b) };
                    return;
                }
            }
            if frame >= 74.0 {
                match cmd {
                    Buf::BackAvoid if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_BACK_AVOID, 6.0, b) };
                        return;
                    }
                    Buf::JetJump if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_JET_JUMP, 6.0, b) };
                        return;
                    }
                    Buf::Dash(attack) if unsafe { chain_dash(actor, attack, b) } => return,
                    Buf::X => {
                        unsafe { enter_next(actor, ACT_COMBO_2, 8.0, b) };
                        return;
                    }
                    Buf::JetDash if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_JET_DASH_START, 6.0, b) };
                        return;
                    }
                    Buf::Roll if unsafe { try_roll_cancel(actor, b) } => return,
                    _ => {}
                }
            }
        }
        ACT_FULL_ACCEL => {
            // MV 24 * 0.7 = 17!
            once_se(0, 20.0, true, 16);
            once_hit(0, 24.0, media::SHAPE_BURST, 17, 12.0, 15, 2, true);
            if frame >= 64.0 {
                match cmd {
                    Buf::X => {
                        unsafe { enter_next(actor, ACT_COMBO_1, 8.0, b) };
                        return;
                    }
                    Buf::JetJump if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_JET_JUMP, 6.0, b) };
                        return;
                    }
                    Buf::Dash(attack) if unsafe { chain_dash(actor, attack, b) } => return,
                    Buf::JetDash if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_JET_DASH_START, 6.0, b) };
                        return;
                    }
                    Buf::Roll if unsafe { try_roll_cancel(actor, b) } => return,
                    _ => {}
                }
            }
        }
        ACT_SPINNING_BURST => {
            // Aligned to 1452 peaks f23 / f61..125 / f145 slam; MVs * 0.7 = (17, 12x8, 36, 60)!
            once_se(0, 20.0, false, 4);
            once_se(1, 61.0, true, 18);
            once_se(2, 97.0, true, 18);
            once_se(3, 142.0, true, 16);
            once_hit(0, 22.0, l_std, 17, 8.0, 10, 3, false);
            const SPIN_FRAMES: [f32; 12] = [
                61.0, 66.0, 72.0, 78.0, 85.0, 91.0, 97.0, 105.0, 111.0, 114.0, 120.0, 125.0,
            ];
            for (i, &sf) in SPIN_FRAMES.iter().enumerate() {
                once_hit((i + 1) as u8, sf, l_spin, 8, 5.5, 4, 1, false);
            }
            once_hit(13, 140.0, l_fin, 36, 15.0, 25, 5, false);
            once_hit(14, 143.0, media::SHAPE_CRESCENT, 60, 18.0, 40, 8, true);
            if frame >= 158.0 && frame < 170.0 {
                unsafe { set_hatch(actor, HATCH_CLOSING, b) };
            } else if frame >= 170.0 {
                b.hatch_slot = HATCH_CLOSED;
            }
            if frame >= 200.0 {
                if try_art(200.0) {
                    return;
                }
                match cmd {
                    Buf::BackAvoid if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_BACK_AVOID, 6.0, b) };
                        return;
                    }
                    Buf::JetJump if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_JET_JUMP, 6.0, b) };
                        return;
                    }
                    Buf::Dash(attack) if unsafe { chain_dash(actor, attack, b) } => return,
                    // Post-Spinning-Burst `X` -> X2, `A` -> A2 (20 Fuel)!
                    Buf::X => {
                        unsafe { enter_next(actor, ACT_COMBO_2, 8.0, b) };
                        return;
                    }
                    Buf::A if gauge::spend_attack_fuel(20.0) => {
                        b.next_action_speed = 1.0;
                        unsafe { enter_next(actor, ACT_RISING_SLASH, 8.0, b) };
                        return;
                    }
                    Buf::JetDash if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_JET_DASH_START, 6.0, b) };
                        return;
                    }
                    Buf::Roll if unsafe { try_roll_cancel(actor, b) } => return,
                    _ => {}
                }
            }
        }
        _ => {}
    }

    if mf.complete() {
        // Only a recent tap may start a new chain after recovery.
        if b.buf_ttl >= BUFFER_TTL - RESTART_BUFFER {
            let opener = match (id, cmd) {
                (
                    ACT_COMBO_1
                    | ACT_DRAW_SLASH
                    | ACT_COMBO_2
                    | ACT_COMBO_2_FROM_DASH
                    | ACT_COMBO_2_FROM_BURST
                    | ACT_BURST_COMBO
                    | ACT_DRAW_BURST
                    | ACT_FULL_BURST,
                    Buf::X,
                ) if !pad.held(X) => Some(ACT_COMBO_1),
                (ACT_FULL_BURST, Buf::A) if !pad.held(A) && gauge::spend_attack_fuel(10.0) => {
                    Some(ACT_BURST_COMBO)
                }
                _ => None,
            };
            if let Some(next) = opener
                && unsafe { enter_next(actor, next, 8.0, b) }
            {
                return;
            }
        }
        unsafe {
            fx::stop_loops();
            set_hatch(actor, HATCH_CLOSED, b);
        }
        b.active_id = u8::MAX;
        b.buf_cmd = Buf::None;
        b.buf_ttl = 0.0;
        b.xa_hold_frames = 0.0;
        sync_local_snap(b);
        unsafe { action::finish_weapon_state_with_blend(actor, 8) };
    }
}

/// A controller takeover cancels the action but preserves both gauges.
pub unsafe extern "C" fn suspend(actor: u32) {
    media::clear_contacts();
    motion::ROLL.clear_for(actor);
    RAW_PAD.with(|pad| {
        if pad.actor == actor {
            *pad = RawPad::default();
        }
    });
    LOCAL.try_with(|state| {
        if state.actor == actor {
            *state = INIT;
            sync_local_snap(state);
        }
    });
    unsafe { fx::stop_loops() };
    gauge::set_hit_profile(0., 0.);
    gauge::set_charge_primed_spin(false);
}

pub unsafe extern "C" fn exit(actor: u32, _: mhgu_sdk::weapon::controller::ExitReason) {
    // The actor may already have retired. Use its address only as a key.
    unsafe { suspend(actor) };
    gauge::reset(0);
}

pub unsafe extern "C" fn update(actor: u32, input_ref: &Input) -> u32 {
    let raw_dt = unsafe { movement::scene_frames(actor) }.clamp(0.0, 4.0);
    let dt = unsafe { movement::motion_frames(actor) }.clamp(0.0, 4.0);
    let current = unsafe { action::current(actor) };
    let drawn = unsafe { action::weapon_drawn(actor) };
    let custom = axe_action(current);
    let mut pad = unsafe { sample_raw_pad(actor) };

    if current != (1, 6) {
        motion::ROLL.clear_for(actor);
    }

    // Only the jet dash loop pauses passive fuel recovery.
    let pause_fuel_regen = matches!(custom, Some(ACT_JET_DASH_LOOP));
    gauge::tick(actor, raw_dt, pause_fuel_regen);

    let stick_double_tapped = LOCAL.with(|b| {
        if b.actor == 0 || b.actor == actor {
            pad.resolve_pair(current, drawn, raw_dt, b);
            update_hold_timers(&pad, raw_dt, b);
            b.flick.update(input_ref, raw_dt)
        } else {
            false
        }
    });

    if let Some(id) = custom {
        LOCAL.with(|b| unsafe {
            tick_custom(
                actor,
                id,
                input_ref,
                &pad,
                dt,
                raw_dt,
                stick_double_tapped,
                b,
            );
            sync_local_snap(b);
        });
        return 0;
    }

    // GU can complete a climb without dispatching the weapon during the climb.
    let ground = movement::ground_idle(current);
    let resume = LOCAL.with(|b| {
        if b.actor != actor {
            return false;
        }
        let from_run = jet_run(b.active_id);
        let on_terrain = crossing(current);
        let pending = b.resume_dash
            || (from_run
                && (on_terrain || (ground && crossing(unsafe { action::previous(actor) }))));
        b.resume_dash = drawn && pending && on_terrain;
        if on_terrain && b.active_id != u8::MAX {
            unsafe { leave_for_ground_action(actor, b) };
            sync_local_snap(b);
        }
        drawn && pending && ground && input_ref.stick_strength >= STICK_DEADZONE
    });
    if drawn && unsafe { ledge_airborne(actor, current) } {
        if !pad.suppressed && !pad.held(PadButton::Zl) && !pad.pressed(PadButton::Zl) {
            let attack = if pad.dash_slash_pressed() {
                Some(ACT_AIR_DASH_SLASH)
            } else if pad.pressed(PadButton::A) {
                Some(ACT_BURST_FALL_LOOP)
            } else if pad.pressed(PadButton::X) {
                Some(ACT_DASH_FALL)
            } else {
                None
            };
            if let Some(id) = attack
                && LOCAL.with(|b| unsafe { enter_air_attack(actor, id, b) })
            {
                return 0;
            }
        }
        return PASS;
    }

    // Only consider recovery once GU has released its forced-action lock.
    if current.0 == 64 {
        let raw = unsafe { Buttons::native(actor) };
        let raw_held = raw.held | pad.held;
        let raw_pressed = raw.pressed | pad.pressed;
        let r_m = PadButton::R as u16;
        let a_m = PadButton::A as u16;
        let zl_m = PadButton::Zl as u16;
        let ra_pressed = !pad.suppressed
            && (raw_held & zl_m) == 0
            && ((((raw_held | raw_pressed) & r_m) != 0 && (raw_pressed & a_m) != 0)
                || ((raw_held & a_m) != 0 && (raw_pressed & r_m) != 0)
                || ((raw_held & r_m) != 0 && (raw_held & a_m) != 0));
        let ukemi_trigger = LOCAL.with(|b| {
            if b.actor == 0 || b.actor == actor {
                b.actor = actor;
                unsafe { b.ukemi.sample(actor, current, raw_dt, ra_pressed) }
            } else {
                false
            }
        });
        if ukemi_trigger && gauge::spend_mobility_fuel(4.0) {
            unsafe { action::set_weapon_drawn(actor, true) };
            let ok = LOCAL.with(|b| unsafe { enter_next(actor, ACT_BACK_AVOID, 4.0, b) });
            if ok {
                return 0;
            }
        }
        return PASS;
    } else {
        LOCAL.with(|b| {
            if b.actor == actor {
                b.ukemi.reset();
            }
        });
    }

    // Drawn Roll (`(1, 6)`) recovery cancels with full pre-input during roll!
    // - `Stick + R + A` (Back Avoid) & `Stick + R + B` (Jet Jump): faster cancel (`r_frame >= 22.0`).
    // - Double-tap the stick with or without R to dash from frame 26.
    // - `R + X` (Ground Dash Slash), `X` -> X2 (`360°` WITH 0.2s turn cushion!), `A` -> A2 (`360°`, 20 Fuel): `r_frame >= 28.0`!
    if drawn && current == (1, 6) && !pad.suppressed {
        let entered_from_roll = LOCAL.with(|b| {
            use BufferedInput as Buf;
            use PadButton::*;
            b.actor = actor;
            if b.active_id != u8::MAX {
                unsafe { fx::stop_loops() };
                b.active_id = u8::MAX;
            }
            if !pad.held(Zl) {
                let r_any = pad.held(R) || pad.pressed(R);
                if pad.spin_pressed() {
                    b.roll_buf = Buf::Dash(DashAttack::Spin);
                } else if (r_any && pad.pressed(A)) || (pad.held(A) && pad.pressed(R)) {
                    b.roll_buf = Buf::BackAvoid;
                } else if (r_any && pad.pressed(B)) || (pad.held(B) && pad.pressed(R)) {
                    b.roll_buf = Buf::JetJump;
                } else if pad.dash_slash_pressed() {
                    b.roll_buf = Buf::Dash(DashAttack::Slash);
                } else if stick_double_tapped {
                    b.roll_buf = Buf::JetDash;
                } else if !r_any && pad.pressed(A) {
                    b.roll_buf = Buf::A;
                } else if !r_any && pad.pressed(X) {
                    b.roll_buf = Buf::X;
                }
            }
            let r_frame = unsafe { MotionFrame::sample(actor).frame };
            let choice = b.roll_buf;
            if r_frame >= 22.0 {
                match choice {
                    Buf::BackAvoid if gauge::spend_mobility_fuel(4.0) => {
                        b.roll_buf = Buf::None;
                        return unsafe { enter_next(actor, ACT_BACK_AVOID, 4.0, b) };
                    }
                    Buf::JetJump if gauge::spend_mobility_fuel(4.0) => {
                        b.roll_buf = Buf::None;
                        return unsafe { enter_next(actor, ACT_JET_JUMP, 4.0, b) };
                    }
                    _ => {}
                }
            }
            if r_frame >= 26.0 && choice == Buf::JetDash && gauge::spend_mobility_fuel(4.0) {
                b.roll_buf = Buf::None;
                return unsafe { enter_next(actor, ACT_JET_DASH_START, 4.0, b) };
            }
            if r_frame >= 28.0 {
                match choice {
                    Buf::Dash(attack) if unsafe { chain_dash(actor, attack, b) } => {
                        b.roll_buf = Buf::None;
                        return true;
                    }
                    Buf::X => {
                        b.roll_buf = Buf::None;
                        b.next_free_360_turn = true;
                        return unsafe { enter_next(actor, ACT_COMBO_2, 6.0, b) };
                    }
                    Buf::A if gauge::spend_attack_fuel(20.0) => {
                        b.roll_buf = Buf::None;
                        b.next_free_360_turn = true;
                        b.next_action_speed = 1.0;
                        return unsafe { enter_next(actor, ACT_RISING_SLASH, 6.0, b) };
                    }
                    _ => {}
                }
            }
            false
        });
        if entered_from_roll {
            return 0;
        }
        return PASS;
    }

    let free = (drawn && is_free_drawn(current))
        || (!drawn && (movement::ground_idle(current) || movement::sheathed_movement(current)));
    let entered = LOCAL.with(|b| {
        if b.actor == actor {
            if b.active_id != u8::MAX {
                unsafe { fx::stop_loops() };
            }
            b.hatch_slot = HATCH_CLOSED;
            b.active_id = u8::MAX;
            b.roll_buf = BufferedInput::None;
            b.buf_cmd = BufferedInput::None;
            b.buf_ttl = 0.0;
        } else {
            b.actor = actor;
        }
        sync_local_snap(b);
        if free && !pad.suppressed {
            if resume && !pad.held(PadButton::Zl) && pad.pressed == 0 {
                unsafe { enter_next(actor, ACT_JET_DASH_LOOP, 2.0, b) }
            } else {
                unsafe { try_neutral_entry(actor, input_ref, &pad, drawn, stick_double_tapped, b) }
            }
        } else {
            false
        }
    });
    gauge::set_charge_primed_spin(false);

    if entered {
        return 0;
    }

    PASS
}
