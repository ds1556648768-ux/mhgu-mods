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

// Action IDs (0..=27)
pub const ACT_COMBO_1: u8 = 0; // 纵斩踏步斩 (1401)
pub const ACT_COMBO_2: u8 = 1; // 横扫斩 (1402)
pub const ACT_COMBO_3: u8 = 2; // 爆速重斩 (1403)
pub const ACT_DRAW_SLASH: u8 = 3; // 拔刀纵斩 (1440 -> 1401@20)
pub const ACT_BURST_COMBO: u8 = 4; // 爆破连斩 A1 (1404)
pub const ACT_RISING_SLASH: u8 = 5; // 上捞喷射斩 A2 (1405)
pub const ACT_JET_DASH_START: u8 = 6; // 普通喷射起步 (1025)
pub const ACT_JET_DASH_LOOP: u8 = 7; // 喷射冲刺循环 (1026: 普通 0.85x / 蓄力 1.02x = 1.2x)
pub const ACT_JET_DASH_BRAKE: u8 = 8; // 喷射刹停 (1027)
pub const ACT_DASH_SLASH: u8 = 9; // 喷射突进斩 (1406)
pub const ACT_HYPER_DASH_SLASH: u8 = 10; // 炮击连续回旋斩 (1414)
pub const ACT_BURST_CHARGE: u8 = 11; // 常规/X连段/突进斩派生蓄力 (1415 -> 1419)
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
pub const ACT_BURST_CHARGE_COMBO: u8 = 23; // A2/X2 衔接蓄力 (1418 -> 1419)
pub const ACT_CHARGED_DASH_START: u8 = 24; // 蓄力喷射起步 (1028 -> 蓄力冲刺)
pub const ACT_DASH_PIVOT: u8 = 25; // 普通冲刺重复点按R连续变向 (1412, 0燃料, 两段30°+60°)
pub const ACT_AIR_DASH_SLASH: u8 = 26; // 空中冲刺斩 (1451, 左摇杆+R+X/Y)
pub const ACT_GROUND_DASH_SLASH: u8 = 27; // 地面冲刺斩 (1451, 左摇杆+R+X/Y, 0.75x空中位移)

pub const ACTIONS: Actions = Actions::new(28);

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
    JetDashNormal,
    JetDashCharged,
    JetJump,
    AirDashSlash,
}

const BUFFER_TTL: f32 = 22.0;
/// Max press-to-release duration for a clean `R` tap inside `ACT_JET_DASH_LOOP`.
const R_DASH_TAP_MAX_FRAMES: f32 = 28.0;
/// Hold thresholds for X-hold -> Charge (1.2x), A-hold -> A1/A2/Charge (1.2x), Neutral X+A -> Charge (0.80x).
const X_HOLD_CHARGE_FRAMES: f32 = 12.0;
const A_HOLD_CHAIN_FRAMES: f32 = 12.0;
const XA_NEUTRAL_HOLD_FRAMES: f32 = 8.0;

// ---------------------------------------------------------------------------
// Raw Physical Pad Snapshot (sticky `held` + OR-accumulated `pressed` edges)
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Default)]
struct RawPad {
    actor: u32,
    held: u16,
    pressed: u16,
    valid: bool,
    suppressed: bool,
}

impl RawPad {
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
/// from GU's native ground dispatcher while letting plain `B` (roll) and `Y` (sheathe) pass!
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
    let custom = action::custom_id(current.0, current.1);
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
            RAW_PAD.with(|p| {
                if p.valid && p.actor == actor {
                    p.held = pad.held;
                    p.pressed |= pad.pressed;
                    p.suppressed = false;
                } else {
                    p.actor = actor;
                    p.held = pad.held;
                    p.pressed = pad.pressed;
                    p.valid = true;
                    p.suppressed = false;
                }
            });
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

    if !free && custom.is_none() && !in_roll {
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
    RAW_PAD.with(|p| {
        if p.valid && p.actor == actor {
            p.held = pad.held;
            p.pressed |= pad.pressed;
            p.suppressed = false;
        } else {
            p.actor = actor;
            p.held = pad.held;
            p.pressed = pad.pressed;
            p.valid = true;
            p.suppressed = false;
        }
    });

    // Always hide `R` while drawn in free/custom/roll state so GU never triggers native sprint/guard.
    // While `ZL` (`L2`) is held/pressed (MHGU Type-3 `ZL + Y/X/A` Hunter Arts scheme), NEVER hide
    // face buttons (`X/A/B/Y`) from GU so GU's Hunter Art resolver receives `ZL + Y/X/A` cleanly!
    // While `R` is held or pressed (without `ZL`), hide `B`, `A`, `X`, `Y` so GU never steals `R+A/B/X/Y`!
    // During Burst Charge, ALSO hide `ZR` (`R2`) so GU doesn't eat `R2` into camera/hunter-art!
    let r_active = (pad.held | pad.pressed) & R != 0;
    let zl_active = (pad.held | pad.pressed) & ZL != 0;
    let in_charge = matches!(custom, Some(ACT_BURST_CHARGE | ACT_BURST_CHARGE_COMBO));
    let mut hide = R;
    if !zl_active {
        if r_active {
            hide |= B | A | X | Y;
        } else if free && (pad.held | pad.pressed) & (X | A) != 0 {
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
            held: 0,
            pressed: 0,
            valid: false,
            suppressed: true,
        };
    }
    let from_filter = RAW_PAD.with(|p| {
        if p.actor == actor && p.suppressed {
            return Some(RawPad {
                actor,
                held: 0,
                pressed: 0,
                valid: false,
                suppressed: true,
            });
        }
        if p.valid && p.actor == actor {
            let snap = *p;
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
// Full Burst (`ACT_FULL_BURST`) 0.2x Damage Reduction In-Place Super Armor
// ---------------------------------------------------------------------------

unsafe extern "C" fn full_burst_armor_settle(
    _actor: u32,
    _angle: u16,
    _power: u32,
    incoming_damage: i32,
) -> i32 {
    if incoming_damage <= 0 {
        return 0;
    }
    (((incoming_damage as f32) * 0.2) + 0.5).max(1.0) as i32
}

static FULL_BURST_ARMOR: InPlaceGuard = InPlaceGuard {
    half_angle: 0x8000,
    settle: full_burst_armor_settle,
};

pub unsafe extern "C" fn in_place_guard(actor: u32) -> *const InPlaceGuard {
    let cur = unsafe { action::current(actor) };
    if cur == (action::GROUP, action::slot(ACT_FULL_BURST))
        && unsafe { MotionFrame::sample(actor).frame } < 165.0
    {
        core::ptr::from_ref(&FULL_BURST_ARMOR)
    } else {
        core::ptr::null()
    }
}

// ---------------------------------------------------------------------------
// Multiplayer Remote Peer Playback & Position State
// (Fixes `hunter::equipped_weapon == Some(18)` bug that wiped PEERS every frame,
//  binds peer banks safely, replays overwritten motion layers, & drives full peer VFX/SFX!)
// ---------------------------------------------------------------------------

struct PeerState {
    active_id: u8,
    sub_phase: u8,
    packed: Option<u16>,
    banks_bound: bool,
    hatch_slot: u8,
    full_accel: bool,
    combo3_left_hand: bool,
}

impl PeerState {
    fn new() -> Self {
        Self {
            active_id: u8::MAX,
            sub_phase: 0,
            packed: None,
            banks_bound: false,
            hatch_slot: HATCH_CLOSED,
            full_accel: false,
            combo3_left_hand: false,
        }
    }
}

static PEERS: PeerStates<PeerState> = PeerStates::new();

// Lock-free atomic snapshots so GU's synchronous multiplayer callbacks (`pack_action` ->
// `encode_action_state` / `encode_position_state`, `part_motion` -> `hatch_slot`, `socket` ->
// `combo3_from_left_hand`, `gauge::is_full_accel` -> `peer_is_full_accel`) NEVER re-enter
// `LOCAL` or `PEERS` spinlocks and can NEVER deadlock!
static SNAP_LOCAL_ACTOR: AtomicU32 = AtomicU32::new(0);
static SNAP_LOCAL_ACTIVE_ID: AtomicU8 = AtomicU8::new(u8::MAX);
static SNAP_LOCAL_HATCH: AtomicU8 = AtomicU8::new(HATCH_CLOSED);
static SNAP_LOCAL_COMBO3_LEFT: AtomicBool = AtomicBool::new(false);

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
    SNAP_LOCAL_ACTIVE_ID.store(b.active_id, Ordering::Relaxed);
    SNAP_LOCAL_HATCH.store(b.hatch_slot, Ordering::Relaxed);
    SNAP_LOCAL_COMBO3_LEFT.store(b.combo3_left_hand, Ordering::Relaxed);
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

unsafe extern "C" fn encode_action_state(actor: u32) -> u8 {
    let local_actor = SNAP_LOCAL_ACTOR.load(Ordering::Relaxed);
    if local_actor != 0
        && local_actor == actor
        && SNAP_LOCAL_ACTIVE_ID.load(Ordering::Relaxed) == ACT_COMBO_3
        && SNAP_LOCAL_COMBO3_LEFT.load(Ordering::Relaxed)
    {
        1
    } else {
        0
    }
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
    let action_bits = u8::from(is_local && SNAP_LOCAL_COMBO3_LEFT.load(Ordering::Relaxed));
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
        let is_custom = actor != 0 && {
            let (group, id) = unsafe { action::current(actor) };
            action::custom(group, id)
        };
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

unsafe extern "C" fn peer_tick(actor: u32, state: u8) {
    let Some(index) = (unsafe { Roster::current() }).and_then(|r| r.peer_index(actor)) else {
        return;
    };
    if !unsafe { hunter::local().is_some_and(|h| hunter::area(h) == hunter::area(actor)) } {
        return;
    }

    enum PeerAction {
        None,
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

    PEERS.update(index, actor, |slot, _| {
        let p = slot.get_or_insert_with(PeerState::new);
        if !p.banks_bound {
            p.banks_bound = true;
            need_bind = true;
        }
        let starting = waiting || p.active_id != state;
        if starting {
            p.active_id = state;
            p.sub_phase = 0;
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
        if p.sub_phase == 0 && mf.complete() {
            match state {
                ACT_DRAW_SLASH => {
                    p.sub_phase = 1;
                    todo = PeerAction::AdvancePhase {
                        clip: 1401,
                        start: 20.0,
                        blend: 0.0,
                        emit_fx: Some(Fx::SlashX1),
                    };
                }
                ACT_DRAW_BURST => {
                    p.sub_phase = 1;
                    todo = PeerAction::AdvancePhase {
                        clip: 1404,
                        start: 22.0,
                        blend: 0.0,
                        emit_fx: Some(if p.full_accel {
                            Fx::BurstA1FullAccel
                        } else {
                            Fx::BurstA1Normal
                        }),
                    };
                }
                ACT_DRAW_JET_DASH => {
                    p.sub_phase = 1;
                    todo = PeerAction::AdvancePhase {
                        clip: 1025,
                        start: 8.0,
                        blend: 0.0,
                        emit_fx: Some(Fx::DrawJetDash),
                    };
                }
                ACT_COMBO_2_FROM_DASH => {
                    p.sub_phase = 1;
                    todo = PeerAction::AdvancePhase {
                        clip: 1402,
                        start: 24.0,
                        blend: 0.0,
                        emit_fx: Some(Fx::SlashX2),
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
    let new_packed = match todo {
        PeerAction::None => None,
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
            let (clip, start, blend) = initial_clip_start_blend(state, combo3_left);
            let packed = unsafe { motion::play(actor, clip, start, blend) };
            match state {
                ACT_COMBO_1 => unsafe { fx::emit(actor, Fx::SlashX1) },
                ACT_COMBO_2 => unsafe { fx::emit(actor, Fx::SlashX2) },
                ACT_COMBO_3 => unsafe { fx::emit(actor, Fx::SlashX3) },
                ACT_BURST_COMBO => unsafe {
                    fx::emit(
                        actor,
                        if full_accel {
                            Fx::BurstA1FullAccel
                        } else {
                            Fx::BurstA1Normal
                        },
                    )
                },
                ACT_RISING_SLASH => unsafe { fx::emit(actor, Fx::RisingA2) },
                ACT_JET_DASH_START => unsafe { fx::emit(actor, Fx::JetDashStart) },
                ACT_JET_DASH_LOOP => unsafe { fx::start_peer_loop(actor, Fx::JetDashLoop, index) },
                ACT_CHARGED_DASH_START => unsafe { fx::emit(actor, Fx::ChargedDashStart) },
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
            let (clip, start, _) = initial_clip_start_blend(state, combo3_left);
            unsafe { motion::play(actor, clip, start, 0.0) }
        }
        PeerAction::AdvancePhase {
            clip,
            start,
            blend,
            emit_fx,
        } => {
            let packed = unsafe { motion::play(actor, clip, start, blend) };
            if let Some(route) = emit_fx {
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
    fx_mask: u8,
    loop_fx_timer: f32,
    loop_fx_tracked: bool,
    air_vel_y: f32,
    /// Raw 60Hz timer after Jet Jump liftoff (`< 30.0` = 0.5s air action lockout) + pre-input queue.
    air_lockout_timer: f32,
    air_queued_cmd: u8,
    hatch_slot: u8,
    dash_ticks: f32,
    dash_stick_idle_frames: f32,
    /// Double-tap left-stick detector (0.5s window).
    flick: StickFlick,
    /// Blown-away recovery (`受身`) detector.
    ukemi: UkemiRecovery,
    /// Pre-input buffered during drawn Roll `(1, 6)`.
    roll_buf: BufferedInput,
    /// `R` tap detector inside `ACT_JET_DASH_LOOP` & `ACT_CHARGED_DASH_START`.
    r_released_since_entry: bool,
    r_tap_armed: bool,
    r_dash_tap_timer: f32,
    r_consumed: bool,
    /// Hold timers for `X` (1.2x Charge), `A` (1.2x A1/A2/Charge), and neutral `X+A` (0.80x Charge).
    x_hold_frames: f32,
    a_hold_frames: f32,
    xa_hold_frames: f32,
    /// Dash, motion-rate, MV multiplier, and charge conversion flags.
    charged_dash: bool,
    auto_charge_from_charged_dash: bool,
    action_speed_mult: f32,
    next_action_speed: f32,
    charge_speed_mult: f32,
    next_charge_speed: f32,
    charge_mv_mult: f32,
    next_charge_mv_mult: f32,
    charge_auto_release: bool,
    next_charge_auto_release: bool,
    charge_from_neutral_xa: bool,
    next_charge_from_neutral_xa: bool,
    charge_r_hold_frames: f32,
    charge_hatch_opened: bool,
    charge_stage: u8,
    charge_full_ready: bool,
    charge_loop_timer: f32,
    charge_convert_spinning: bool,
    /// Half-distance Hyper Dash (from X2/X3/A2) & Ground Dash root-motion damping.
    hyper_half_dist: bool,
    next_hyper_half_dist: bool,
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
    /// 2-phase Continuous Pivot (`1412`) tracking (Phase 1 <= 30° gradual, Phase 2 <= 60° snap).
    pivot_phase1_turned: i32,
    pivot_phase2_done: bool,
    /// Hand-continuity flag when entering X3 (`1403`) from A2 or late X2 recovery (`start=26`, Left Hand).
    combo3_left_hand: bool,
    next_combo3_left_hand: bool,
    entered_from_neutral: bool,
    next_from_neutral: bool,
    entered_as_draw_lunge: bool,
    next_draw_lunge: bool,
    a2_x3_queued: bool,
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
    fx_mask: 0,
    loop_fx_timer: 0.0,
    loop_fx_tracked: false,
    air_vel_y: 0.0,
    air_lockout_timer: 0.0,
    air_queued_cmd: 0,
    hatch_slot: HATCH_CLOSED,
    dash_ticks: 0.0,
    dash_stick_idle_frames: 0.0,
    flick: StickFlick::EMPTY,
    ukemi: INIT_UKEMI,
    roll_buf: BufferedInput::None,
    r_released_since_entry: false,
    r_tap_armed: false,
    r_dash_tap_timer: 0.0,
    r_consumed: false,
    x_hold_frames: 0.0,
    a_hold_frames: 0.0,
    xa_hold_frames: 0.0,
    charged_dash: false,
    auto_charge_from_charged_dash: false,
    action_speed_mult: 1.0,
    next_action_speed: 1.0,
    charge_speed_mult: 1.0,
    next_charge_speed: 1.0,
    charge_mv_mult: 1.0,
    next_charge_mv_mult: 1.0,
    charge_auto_release: false,
    next_charge_auto_release: false,
    charge_from_neutral_xa: false,
    next_charge_from_neutral_xa: false,
    charge_r_hold_frames: 0.0,
    charge_hatch_opened: false,
    charge_stage: 0,
    charge_full_ready: false,
    charge_loop_timer: 0.0,
    charge_convert_spinning: false,
    hyper_half_dist: false,
    next_hyper_half_dist: false,
    prev_pos: [0.0; 3],
    mv_mult: 1.0,
    next_mv_mult: 1.0,
    current_rate: 1.0,
    free_360_turn: false,
    next_free_360_turn: false,
    gradual_turn_remaining: 0,
    gradual_turn_step: 0.0,
    gradual_turn_accum: 0.0,
    pivot_phase1_turned: 0,
    pivot_phase2_done: false,
    combo3_left_hand: false,
    next_combo3_left_hand: false,
    entered_from_neutral: false,
    next_from_neutral: false,
    entered_as_draw_lunge: false,
    next_draw_lunge: false,
    a2_x3_queued: false,
    next_blend: 0.0,
    buf_cmd: BufferedInput::None,
    buf_ttl: 0.0,
};

static LOCAL: Shared<BattleState> = Shared::new(INIT);

pub fn begin_hunt(actor: u32) {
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
    let local_actor = SNAP_LOCAL_ACTOR.load(Ordering::Relaxed);
    if local_actor != 0 && local_actor == actor {
        return SNAP_LOCAL_ACTIVE_ID.load(Ordering::Relaxed) == ACT_COMBO_3
            && SNAP_LOCAL_COMBO3_LEFT.load(Ordering::Relaxed);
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
fn initial_clip_start_blend(id: u8, combo3_left_hand: bool) -> (u16, f32, f32) {
    match id {
        ACT_COMBO_1 => (1401, 0.0, 8.0),
        ACT_COMBO_2 => (1402, 0.0, 4.0),
        ACT_COMBO_3 => {
            if combo3_left_hand {
                (1403, 26.0, 10.0) // From A2 (f88+) or late X2 (f99+): blends smoothly into L-hand swing!
            } else {
                (1403, 0.0, 4.0) // From X2 (f58..99): starts at f0 in Right Hand (joint 12)!
            }
        }
        ACT_DRAW_SLASH => (1440, 0.0, 4.0),
        ACT_BURST_COMBO => (1404, 0.0, 8.0),
        ACT_RISING_SLASH => (1405, 0.0, 4.0),
        ACT_JET_DASH_START => (1025, 0.0, 6.0),
        ACT_CHARGED_DASH_START => (1028, 0.0, 6.0),
        ACT_DASH_PIVOT => (1412, 0.0, 4.0),
        ACT_JET_DASH_LOOP => (1026, 0.0, 2.0),
        ACT_JET_DASH_BRAKE => (1027, 0.0, 4.0),
        ACT_DASH_SLASH => (1406, 0.0, 4.0),
        ACT_HYPER_DASH_SLASH => (1414, 0.0, 4.0),
        ACT_BURST_CHARGE => (1415, 0.0, 8.0),
        ACT_BURST_CHARGE_COMBO => (1418, 0.0, 6.0),
        ACT_FULL_BURST => (1420, 0.0, 2.0),
        ACT_BACK_AVOID => (1421, 0.0, 4.0),
        ACT_JET_JUMP => (1021, 0.0, 6.0),
        ACT_DASH_FALL => (1407, 0.0, 4.0),
        ACT_AIR_DASH_SLASH | ACT_GROUND_DASH_SLASH => (1451, 0.0, 4.0),
        ACT_BURST_FALL_LOOP => (1409, 0.0, 4.0),
        ACT_BURST_FALL_LAND => (1411, 0.0, 2.0),
        ACT_FULL_ACCEL => (1422, 0.0, 4.0),
        ACT_SPINNING_BURST => (1452, 0.0, 6.0),
        ACT_COMBO_2_FROM_DASH => (1443, 0.0, 4.0),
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

unsafe fn start_movement(actor: u32, id: u8) {
    if matches!(id, ACT_DASH_FALL | ACT_AIR_DASH_SLASH | ACT_BURST_FALL_LOOP) {
        unsafe { action::start_airborne_weapon_state(actor) };
        return;
    }
    unsafe { action::start_weapon_state(actor) };
    if matches!(
        id,
        ACT_JET_DASH_START | ACT_DRAW_JET_DASH | ACT_CHARGED_DASH_START
            | ACT_JET_DASH_LOOP | ACT_DASH_PIVOT | ACT_JET_DASH_BRAKE
    ) {
        unsafe { movement::keep_upright(actor) };
    }
}

/// Exact V5 per-hit `(fuel_recovery, accel_recovery)` profile for every action.
fn hit_profile_for(id: u8) -> (f32, f32) {
    match id {
        ACT_COMBO_1 | ACT_DRAW_SLASH => (25.0, 0.0),
        ACT_COMBO_2 | ACT_COMBO_2_FROM_DASH => (15.0, 0.0),
        ACT_COMBO_3 => (40.0, 0.0),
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

/// Compute the TRUE left-stick world heading via GU's `attack_turn_yaw` (respects BOTH Control Type 1 & Type 2!).
unsafe fn world_stick_yaw(actor: u32) -> Option<u16> {
    let rel = unsafe { movement::attack_turn_yaw(actor) }?;
    Some(unsafe { movement::yaw(actor) }.wrapping_sub(rel))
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

/// Gentle per-tick steering toward left stick (aircraft-carrier turn for Jet Jump & Jet Dash).
unsafe fn steer_towards_stick(actor: u32, max_turn_units: i32) {
    unsafe { snap_turn_clamped(actor, max_turn_units) };
}

// The imported normal evade windows use +6/+10. Jet Jump has its own +5/+10.
unsafe fn evade_bonus_frames(actor: u32) -> f32 {
    match unsafe { hunter::evasion_level(actor) } {
        2.. => 10.,
        1 => 6.,
        _ => 0.,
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
            | ACT_CHARGED_DASH_START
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
    SNAP_LOCAL_ACTIVE_ID.store(id, Ordering::Relaxed);
    SNAP_LOCAL_HATCH.store(initial_hatch_slot(id), Ordering::Relaxed);
    SNAP_LOCAL_COMBO3_LEFT.store(
        id == ACT_COMBO_3 && b.next_combo3_left_hand,
        Ordering::Relaxed,
    );
    unsafe { action::enter(actor, id) }
}

/// Enter Burst Charge (`1415` or `1418`) with explicit charge speed (`0.80x` / `1.20x` / `1.50x`),
/// attack MV multiplier (`1.0x` standard / `1.15x` Charged Dash), auto-release flag, and neutral `X+A` flag.
#[allow(clippy::too_many_arguments)]
unsafe fn enter_charge(
    actor: u32,
    use_combo_1418: bool,
    speed_mult: f32,
    mv_mult: f32,
    auto_release: bool,
    from_neutral_xa: bool,
    blend: f32,
    b: &mut BattleState,
) -> bool {
    b.next_charge_speed = speed_mult;
    b.next_charge_mv_mult = mv_mult;
    b.next_charge_auto_release = auto_release;
    b.next_charge_from_neutral_xa = from_neutral_xa;
    let target = if use_combo_1418 {
        ACT_BURST_CHARGE_COMBO
    } else {
        ACT_BURST_CHARGE
    };
    unsafe { enter_next(actor, target, blend, b) }
}

/// Enter GU native directional drawn roll (`1011`/`1012`/`1013`) if player has evade stamina.
unsafe fn try_roll_cancel(actor: u32, b: &mut BattleState) -> bool {
    if !unsafe { movement::has_evade_stamina(actor, 25.0) } {
        return false;
    }
    let rel_yaw = unsafe { movement::attack_turn_yaw(actor) }.unwrap_or(0);
    if unsafe { motion::ROLL.enter(actor, rel_yaw) } {
        unsafe {
            fx::stop_loops();
            set_hatch(actor, HATCH_CLOSED, b);
        }
        b.active_id = u8::MAX;
        b.charged_dash = false;
        b.auto_charge_from_charged_dash = false;
        b.roll_buf = BufferedInput::None;
        b.buf_cmd = BufferedInput::None;
        b.buf_ttl = 0.0;
        return true;
    }
    false
}

/// Update continuous hold timers for `X`, `A`, and neutral `X+A` using raw 60Hz elapsed time.
fn update_hold_timers(pad: &RawPad, raw_dt: f32, b: &mut BattleState) {
    use PadButton::*;
    if pad.held(Zl) {
        b.x_hold_frames = 0.0;
        b.a_hold_frames = 0.0;
        b.xa_hold_frames = 0.0;
        return;
    }
    if pad.held(X) && !pad.held(A) {
        b.x_hold_frames = (b.x_hold_frames + raw_dt).min(120.0);
    } else {
        b.x_hold_frames = 0.0;
    }
    if pad.held(A) && !pad.held(X) {
        b.a_hold_frames = (b.a_hold_frames + raw_dt).min(120.0);
    } else {
        b.a_hold_frames = 0.0;
    }
    if pad.held(X) && pad.held(A) && !pad.held(R) {
        b.xa_hold_frames = (b.xa_hold_frames + raw_dt).min(120.0);
    } else {
        b.xa_hold_frames = 0.0;
    }
}

/// Capture new button edges & double-tap stick flicks into our preceding input buffer.
/// - Global Swap: `R + A` = `Buf::BackAvoid`, `R + B` = `Buf::JetJump`!
/// - `Select` (Full Accel) is NEVER buffered inside attacks (cannot cancel recovery!).
fn latch_input(
    _actor: u32,
    _input: &Input,
    pad: &RawPad,
    dt: f32,
    stick_double_tapped: bool,
    b: &mut BattleState,
) {
    use BufferedInput as Buf;
    use PadButton::*;

    if b.buf_ttl > 0.0 {
        b.buf_ttl -= dt;
        if b.buf_ttl <= 0.0 {
            b.buf_cmd = Buf::None;
            b.buf_ttl = 0.0;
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
    let y = pad.pressed(Y);
    let a = pad.pressed(A);
    let b_btn = pad.pressed(B);
    let xa = (pad.held(X) && a) || (pad.held(A) && x);

    let next = if (r_any && a) || (pad.held(A) && r_p) {
        Some(Buf::BackAvoid)
    } else if (r_any && b_btn) || (pad.held(B) && r_p) {
        Some(Buf::JetJump)
    } else if (r_any && (x || y)) || ((pad.held(X) || pad.held(Y)) && r_p) {
        Some(Buf::AirDashSlash)
    } else if stick_double_tapped {
        if r_any {
            Some(Buf::JetDashCharged)
        } else {
            Some(Buf::JetDashNormal)
        }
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
    let charge_speed = b.next_charge_speed;
    let charge_mv = b.next_charge_mv_mult;
    let charge_auto = b.next_charge_auto_release;
    let charge_neutral = b.next_charge_from_neutral_xa;
    let mv_mult = b.next_mv_mult;
    let combo3_left = b.next_combo3_left_hand;
    let from_neutral = b.next_from_neutral;
    let draw_lunge = b.next_draw_lunge;
    let free_360 = b.next_free_360_turn;
    let hyper_half = b.next_hyper_half_dist;

    b.next_blend = 0.0;
    b.next_action_speed = 1.0;
    b.next_charge_speed = 1.0;
    b.next_charge_mv_mult = 1.0;
    b.next_charge_auto_release = false;
    b.next_charge_from_neutral_xa = false;
    b.next_mv_mult = 1.0;
    b.next_combo3_left_hand = false;
    b.next_from_neutral = false;
    b.next_draw_lunge = false;
    b.next_free_360_turn = false;
    b.next_hyper_half_dist = false;

    b.actor = actor;
    b.active_id = id;
    b.entered_from_neutral = from_neutral;
    b.entered_as_draw_lunge = id == ACT_DASH_SLASH && draw_lunge;
    b.free_360_turn = free_360;
    b.hyper_half_dist = id == ACT_HYPER_DASH_SLASH && hyper_half;
    b.prev_pos = unsafe { movement::position(actor) };
    b.gradual_turn_remaining = 0;
    b.gradual_turn_step = 0.0;
    b.gradual_turn_accum = 0.0;
    b.pivot_phase1_turned = 0;
    b.pivot_phase2_done = false;
    b.sub_phase = 0;
    b.phase_timer = 0.0;
    b.hit_mask = 0;
    b.se_mask = 0;
    b.fx_mask = 0;
    b.loop_fx_timer = 0.0;
    b.loop_fx_tracked = false;
    unsafe { fx::stop_loops() };
    b.dash_stick_idle_frames = 0.0;
    b.r_released_since_entry = !pad.held(PadButton::R);
    b.r_tap_armed = false;
    b.r_dash_tap_timer = 0.0;
    b.r_consumed = false;
    b.a2_x3_queued = false;
    b.air_lockout_timer = 0.0;
    b.air_queued_cmd = 0;
    b.roll_buf = BufferedInput::None;
    b.charge_r_hold_frames = 0.0;
    b.charge_hatch_opened = false;
    b.charge_stage = 0;
    b.charge_full_ready = false;
    b.charge_loop_timer = 0.0;
    b.charge_convert_spinning = false;
    unsafe { set_hatch(actor, initial_hatch_slot(id), b) };
    b.action_speed_mult = action_speed;
    b.mv_mult = mv_mult;
    b.charge_speed_mult = if matches!(id, ACT_BURST_CHARGE | ACT_BURST_CHARGE_COMBO) {
        charge_speed
    } else {
        1.0
    };
    b.charge_mv_mult = if matches!(id, ACT_BURST_CHARGE | ACT_BURST_CHARGE_COMBO) {
        charge_mv
    } else {
        1.0
    };
    b.charge_auto_release = if matches!(id, ACT_BURST_CHARGE | ACT_BURST_CHARGE_COMBO) {
        charge_auto
    } else {
        false
    };
    b.charge_from_neutral_xa = if matches!(id, ACT_BURST_CHARGE | ACT_BURST_CHARGE_COMBO) {
        charge_neutral
    } else {
        false
    };
    b.combo3_left_hand = id == ACT_COMBO_3 && combo3_left;

    match id {
        ACT_JET_DASH_START | ACT_DRAW_JET_DASH | ACT_DASH_PIVOT => {
            b.charged_dash = false;
            b.dash_ticks = 0.0;
        }
        ACT_CHARGED_DASH_START => {
            b.charged_dash = true;
            b.dash_ticks = 0.0;
        }
        ACT_JET_DASH_LOOP => {
            b.dash_ticks = 0.0;
        }
        ACT_DASH_SLASH => {
            // Preserve `auto_charge_from_charged_dash` when entered from Charged Dash tap-R
            b.charged_dash = false;
        }
        _ => {
            b.charged_dash = false;
            b.auto_charge_from_charged_dash = false;
        }
    }

    let (hit_fuel, hit_accel) = hit_profile_for(id);
    gauge::set_hit_profile(hit_fuel, hit_accel);
    gauge::set_charge_primed_spin(false);
    sync_local_snap(b);

    if matches!(id, ACT_DRAW_SLASH | ACT_DRAW_BURST | ACT_DRAW_JET_DASH) || b.entered_as_draw_lunge
    {
        unsafe { action::set_weapon_drawn(actor, true) };
    }

    unsafe { start_movement(actor, id) };
    b.air_vel_y = 0.0;

    // Startup facing rules:
    // - Burst Charge: ZERO turning! Post-charge release (`1420`/`1452`): ±60° (`0x2AAB`).
    // - Back Avoid (`1421`): Left stick directly sets hunter's FACING (`stick_world`)!
    // - `ACT_DASH_PIVOT` (`1412`): ZERO startup snap (2-phase turn inside `tick_custom`: 0..0.2s 30° smooth + 60° snap!).
    // - `ACT_GROUND_DASH_SLASH` / `ACT_AIR_DASH_SLASH` (`1451`): Full 360° Left Stick direction!
    // - X2 max `±45°` (`0x2000`), OR from Roll: `360°` WITH smooth `0.2s` (`12f`) turn cushion!
    // - X3 max `±45°` (`0x2000`) gradual over `0.2–0.3s` (`15f`) before swing!
    // - A2 max `±90°` (`0x4000`, or `360°` from Roll!) gradual over `0.35s` (`21f`) before swing!
    match id {
        ACT_BURST_CHARGE
        | ACT_BURST_CHARGE_COMBO
        | ACT_JET_DASH_LOOP
        | ACT_JET_DASH_BRAKE
        | ACT_DASH_PIVOT => {}
        ACT_DASH_SLASH if b.auto_charge_from_charged_dash => {}
        ACT_DASH_SLASH if b.entered_as_draw_lunge => {
            if let Some(stick_world) = unsafe { world_stick_yaw(actor) } {
                unsafe { movement::set_facing(actor, stick_world) };
            }
        }
        ACT_BACK_AVOID => {
            if let Some(stick_world) = unsafe { world_stick_yaw(actor) } {
                unsafe { movement::set_facing(actor, stick_world) };
            }
        }
        ACT_JET_DASH_START
        | ACT_CHARGED_DASH_START
        | ACT_DRAW_JET_DASH
        | ACT_AIR_DASH_SLASH
        | ACT_GROUND_DASH_SLASH => {
            if let Some(stick_world) = unsafe { world_stick_yaw(actor) } {
                unsafe { movement::set_facing(actor, stick_world) };
            }
        }
        ACT_FULL_BURST | ACT_SPINNING_BURST => {
            unsafe { snap_turn_clamped(actor, 0x2AAB) };
        }
        ACT_COMBO_2 | ACT_COMBO_2_FROM_DASH => {
            if b.free_360_turn {
                // Roll -> X2 has 360° range WITH smooth 0.2s (`12f`) pre-swing turn cushion!
                unsafe { begin_gradual_turn(actor, 0x8000, 12.0, b) };
            } else {
                // Max 45° (`0x2000`) for any action chaining into X2!
                unsafe { snap_turn_clamped(actor, 0x2000) };
            }
        }
        ACT_COMBO_3 => {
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

    // Compute motion speed rate BEFORE and AFTER `motion::play` so GU never runs a frame at 1.0x!
    // - `1026` (100% native 528cm stride) plays @ `0.85x` Normal (20.4 cm/f matches 1025 exit!) / `1.02x` Charged (`1.2x` faster!).
    // - Air A `1409` hover startup @ `1.45x` (~0.12s faster, right in 0.1–0.2s window!).
    // - A2 -> X3 plays @ `1.2x` (`b.action_speed_mult`).
    // - Charge (`0.80x` Neutral X+A / `1.20x` Hold X & Hold A / `1.50x` Charged Dash tap-R!).
    let base_rate = match id {
        ACT_JET_DASH_START | ACT_DRAW_JET_DASH => 1.0,
        ACT_CHARGED_DASH_START => 1.0,
        ACT_DASH_PIVOT => 1.0,
        ACT_JET_DASH_LOOP => {
            if b.charged_dash {
                1.02
            } else {
                0.85
            }
        }
        ACT_BURST_FALL_LOOP => 1.45,
        ACT_BURST_CHARGE | ACT_BURST_CHARGE_COMBO => b.charge_speed_mult,
        ACT_RISING_SLASH | ACT_COMBO_3 => b.action_speed_mult,
        _ => 1.0,
    };
    let final_rate = base_rate * gauge::speed_rate();
    unsafe { apply_motion_rate(actor, final_rate, b) };

    let (clip, start_frame, default_blend) = initial_clip_start_blend(id, b.combo3_left_hand);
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
        | ACT_DRAW_SLASH
        | ACT_BURST_COMBO
        | ACT_DRAW_BURST
        | ACT_DASH_SLASH => unsafe {
            hunter::grant_super_armor(actor, 70.0);
        },
        ACT_COMBO_3 => unsafe {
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
    let evade_bonus = unsafe { evade_bonus_frames(actor) };
    match id {
        ACT_COMBO_1 => unsafe {
            fx::emit(actor, Fx::SlashX1);
        },
        ACT_COMBO_2 => unsafe {
            fx::emit(actor, Fx::SlashX2);
        },
        ACT_COMBO_3 => {
            // When entered from A2/late X2 (`start = 26.0`), defer `Fx::SlashX3` to f56 in `tick_custom`
            // so the slash VFX aligns 1:1 with the `f77` heavy overhead slam even at 1.2x speed!
            if !b.combo3_left_hand {
                unsafe { fx::emit(actor, Fx::SlashX3) };
            }
        }
        ACT_BURST_COMBO => unsafe {
            fx::emit(
                actor,
                if full_accel {
                    Fx::BurstA1FullAccel
                } else {
                    Fx::BurstA1Normal
                },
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
        },
        ACT_DASH_PIVOT => unsafe {
            let iframes = 25.0 + evade_bonus;
            movement::grant_evade_invulnerability(actor, iframes);
            movement::grant_body_push_ignore(actor, iframes);
            media::play_common_se(actor, 0);
            fx::emit(actor, Fx::DashPivot);
        },
        ACT_CHARGED_DASH_START => unsafe {
            let iframes = 25.0 + evade_bonus;
            movement::grant_evade_invulnerability(actor, iframes);
            movement::grant_body_push_ignore(actor, iframes);
            media::play_common_se(actor, 2);
        },
        ACT_JET_DASH_LOOP => unsafe {
            b.loop_fx_tracked = fx::start_loop(actor, Fx::JetDashLoop, 0);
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
            movement::grant_evade_invulnerability(actor, 55.0);
            media::play_common_se(actor, 17);
            fx::emit(actor, Fx::FullAccel);
        },
        ACT_SPINNING_BURST => unsafe {
            movement::grant_evade_invulnerability(actor, 145.0);
            movement::grant_body_push_ignore(actor, 145.0);
            media::play_common_se(actor, 19);
            fx::emit(actor, Fx::ChargeReleaseFlash);
            let _ = fx::start_loop(actor, Fx::SpinningBurst, 0);
        },
        ACT_HYPER_DASH_SLASH => unsafe {
            let iframes = 50.0 + evade_bonus;
            movement::grant_evade_invulnerability(actor, iframes);
            movement::grant_body_push_ignore(actor, iframes);
            media::play_common_se(actor, 1);
            let _ = fx::start_loop(actor, Fx::HyperDashSlash, 0);
        },
        ACT_BACK_AVOID => unsafe {
            let iframes = 21.0 + evade_bonus;
            movement::grant_evade_invulnerability(actor, iframes);
            movement::grant_body_push_ignore(actor, iframes);
            media::play_common_se(actor, 1);
            fx::emit(actor, Fx::BackAvoid);
        },
        ACT_JET_JUMP => unsafe {
            // Exact 60Hz Jet Jump iframes: Base 18f, Evasion+1 23f, Evasion+2 28f!
            let jump_iframes = match hunter::evasion_level(actor) {
                0 => 18.0,
                1 => 23.0,
                _ => 28.0,
            };
            movement::grant_evade_invulnerability(actor, jump_iframes);
            movement::grant_body_push_ignore(actor, jump_iframes);
            fx::emit(actor, Fx::JetJump);
        },
        ACT_DASH_FALL => unsafe {
            fx::emit(actor, Fx::AirSlashX);
        },
        ACT_AIR_DASH_SLASH | ACT_GROUND_DASH_SLASH => unsafe {
            let iframes = 22.0 + evade_bonus;
            movement::grant_evade_invulnerability(actor, iframes);
            movement::grant_body_push_ignore(actor, iframes);
            media::play_common_se(actor, 0);
            fx::emit(actor, Fx::AirDashSlash);
        },
        ACT_BURST_FALL_LOOP => unsafe {
            let iframes = 30.0 + evade_bonus;
            movement::grant_evade_invulnerability(actor, iframes);
            media::play_common_se(actor, 2);
            let _ = fx::start_loop(actor, Fx::AirBurstHover, 1);
        },
        ACT_BURST_FALL_LAND => unsafe {
            let iframes = 30.0 + evade_bonus;
            movement::grant_evade_invulnerability(actor, iframes);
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
    let y = pad.pressed(Y);
    let a = pad.pressed(A);
    let b_btn = pad.pressed(B);
    let r = pad.held(R);
    let r_p = pad.pressed(R);
    let r_any = r || r_p;
    let xa_pressed = (pad.held(X) && a) || (pad.held(A) && x);
    let xa_held = pad.held(X) && pad.held(A) && !r_any;

    if !drawn {
        // CRITICAL: STRICTLY NEVER intercept plain sheathed `A` or `R + A` (without `X`)!
        let rxa_pressed = r_any && (xa_pressed || (r_p && pad.held(X) && pad.held(A)));
        if rxa_pressed && gauge::spend_mobility_fuel(4.0) {
            return unsafe { action::enter_draw_attack(actor, ACT_DRAW_JET_DASH) };
        }
        if !r_any && xa_pressed && gauge::spend_attack_fuel(10.0) {
            return unsafe { action::enter_draw_attack(actor, ACT_DRAW_BURST) };
        }
        if !pad.held(A) && !a && ((r_any && x) || (pad.held(X) && r_p)) {
            b.next_draw_lunge = true;
            b.auto_charge_from_charged_dash = false;
            return unsafe { action::enter_draw_attack(actor, ACT_DASH_SLASH) };
        }
        if x && !r_any && !pad.held(A) {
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
    // 2. Left Stick + R + A -> Directional Back Avoid (4 Fuel, 0 in Full Accel)!
    if ((r_any && a) || (pad.held(A) && r_p)) && gauge::spend_mobility_fuel(4.0) {
        return unsafe { action::enter(actor, ACT_BACK_AVOID) };
    }
    // 3. Left Stick + R + B -> Jet Jump (4 Fuel, 0 in Full Accel)!
    if ((r_any && b_btn) || (pad.held(B) && r_p)) && gauge::spend_mobility_fuel(4.0) {
        return unsafe { action::enter(actor, ACT_JET_JUMP) };
    }
    // 4. Ground `R + X` or `R + Y` -> Ground Dash Slash (10 Fuel, 360° stick, 0.75x Air Dash travel)!
    if ((r_any && (x || y)) || ((pad.held(X) || pad.held(Y)) && r_p))
        && gauge::spend_attack_fuel(10.0)
    {
        return unsafe { action::enter(actor, ACT_GROUND_DASH_SLASH) };
    }
    // 5. Full Accel active + tap X + A -> direct Spinning Burst (`1452`, 1.0x MV)!
    if xa_pressed && !r_any && gauge::consume_full_accel_for_spinning_burst() {
        b.next_mv_mult = 1.0;
        return unsafe { enter_next(actor, ACT_SPINNING_BURST, 6.0, b) };
    }
    // 6. Neutral Hold X + A -> Burst Charge (30 Fuel, `0.80x` speed, `1.0x` MV)!
    if xa_held && b.xa_hold_frames >= XA_NEUTRAL_HOLD_FRAMES && gauge::spend_attack_fuel(30.0) {
        return unsafe { enter_charge(actor, false, 0.80, 1.0, false, true, 4.0, b) };
    }
    // 7. Double-tap Left Stick within 0.5s (4 Fuel startup, 0 in Full Accel)!
    if stick_double_tapped && gauge::spend_mobility_fuel(4.0) {
        if r_any {
            return unsafe { action::enter(actor, ACT_CHARGED_DASH_START) };
        }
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

    if unsafe { action::waiting_to_start(actor) } {
        unsafe { start_custom(actor, id, pad, b) };
        return;
    }

    if pad.held(R) {
        unsafe { input::reserve_dash_shoulder(actor) };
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
        latch_input(actor, input, pad, dt, stick_double_tapped, b);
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
    let x_hold_ready = x_still_holding && b.x_hold_frames >= X_HOLD_CHARGE_FRAMES;
    let a_still_holding = pad.held(A) && !pad.held(X) && !pad.held(R);
    let a_hold_ready = a_still_holding && b.a_hold_frames >= A_HOLD_CHAIN_FRAMES;
    let try_art = |min_frame: f32| -> bool {
        if frame >= min_frame && unsafe { action::activate_hunter_art(actor) } {
            unsafe { fx::stop_loops() };
            return true;
        }
        false
    };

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
                    unsafe { enter_charge(actor, false, 0.80, 1.0, false, true, 4.0, b) };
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
                let soft_blend = if frame >= 74.0 { 8.0 } else { 4.0 };
                if x_hold_ready && gauge::spend_attack_fuel(30.0) {
                    unsafe { enter_charge(actor, false, 1.2, 1.0, false, false, 8.0, b) };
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
                    Buf::AirDashSlash if gauge::spend_attack_fuel(10.0) => {
                        unsafe { enter_next(actor, ACT_GROUND_DASH_SLASH, 6.0, b) };
                        return;
                    }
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
                    Buf::JetDashCharged if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_CHARGED_DASH_START, 6.0, b) };
                        return;
                    }
                    Buf::JetDashNormal if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_JET_DASH_START, 6.0, b) };
                        return;
                    }
                    Buf::Roll if unsafe { try_roll_cancel(actor, b) } => return,
                    _ => {}
                }
            }
        }
        ACT_COMBO_2 | ACT_COMBO_2_FROM_DASH => {
            if id == ACT_COMBO_2_FROM_DASH && b.sub_phase == 0 {
                if mf.complete() {
                    b.sub_phase = 1;
                    b.hit_mask = 0;
                    b.se_mask = 0;
                    b.fx_mask = 0;
                    unsafe { fx::emit(actor, Fx::SlashX2) };
                    if unsafe { motion::play(actor, 1402, 24.0, 0.0) }.is_none() {
                        unsafe { action::finish_weapon_state_with_blend(actor, 8) };
                    }
                }
                return;
            }
            // Aligned to 1402 arm peak f40; MV 30 * 0.7 = 21!
            once_se(0, 32.0, false, 1);
            once_hit(0, 35.0, l_std, 21, 13.0, 0, 3, false);
            // Accelerate X2 recovery animation by ~1.18x once active swing ends (`f >= 56.0`)!
            if frame >= 56.0 {
                let rec_rate = 1.18 * gauge::speed_rate();
                if (b.current_rate - rec_rate).abs() > 0.01 {
                    unsafe { apply_motion_rate(actor, rec_rate, b) };
                }
            }
            // V5 Items 11, 12, 16, 18:
            // - Earliest `Stick + R + A` Back Avoid moved 0.4s earlier (`f >= 50.0`, pre-input)!
            // - `R+B` Jet Jump cancels X2 recovery cleanly (`f >= 50.0`)!
            // - REMOVED `A -> A2` on X2! Added `X+A -> 0.5x Hyper Dash Slash` at `f >= 74.0` (0.2–0.3s later, pre-input)!
            // - `R+X`/`R+Y` -> Ground Dash Slash at `f >= 58.0`!
            if frame >= 50.0 && frame < 99.0 {
                let soft_blend = if frame >= 74.0 { 6.0 } else { 4.0 };
                match cmd {
                    Buf::BackAvoid if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_BACK_AVOID, 6.0, b) };
                        return;
                    }
                    Buf::JetJump if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_JET_JUMP, 6.0, b) };
                        return;
                    }
                    Buf::AirDashSlash if frame >= 58.0 && gauge::spend_attack_fuel(10.0) => {
                        unsafe { enter_next(actor, ACT_GROUND_DASH_SLASH, 6.0, b) };
                        return;
                    }
                    Buf::XA if frame >= 74.0 && gauge::spend_attack_fuel(20.0) => {
                        b.next_hyper_half_dist = true;
                        unsafe { enter_next(actor, ACT_HYPER_DASH_SLASH, 6.0, b) };
                        return;
                    }
                    Buf::X if frame >= 58.0 && !x_still_holding => {
                        b.next_combo3_left_hand = false;
                        unsafe { enter_next(actor, ACT_COMBO_3, soft_blend, b) };
                        return;
                    }
                    Buf::JetDashCharged if frame >= 64.0 && gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_CHARGED_DASH_START, 6.0, b) };
                        return;
                    }
                    Buf::JetDashNormal if frame >= 64.0 && gauge::spend_mobility_fuel(4.0) => {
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
                if frame >= 136.0 && x_hold_ready && gauge::spend_attack_fuel(30.0) {
                    unsafe { enter_charge(actor, true, 1.2, 1.0, false, false, 10.0, b) };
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
                    Buf::AirDashSlash if gauge::spend_attack_fuel(10.0) => {
                        unsafe { enter_next(actor, ACT_GROUND_DASH_SLASH, 6.0, b) };
                        return;
                    }
                    // X2 + `X+A` -> 0.5x Hyper Dash Slash (20 Fuel)!
                    Buf::XA if gauge::spend_attack_fuel(20.0) => {
                        b.next_hyper_half_dist = true;
                        unsafe { enter_next(actor, ACT_HYPER_DASH_SLASH, 6.0, b) };
                        return;
                    }
                    Buf::X if !x_still_holding => {
                        b.next_combo3_left_hand = true;
                        unsafe { enter_next(actor, ACT_COMBO_3, 10.0, b) };
                        return;
                    }
                    Buf::JetDashCharged if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_CHARGED_DASH_START, 6.0, b) };
                        return;
                    }
                    Buf::JetDashNormal if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_JET_DASH_START, 6.0, b) };
                        return;
                    }
                    Buf::Roll if unsafe { try_roll_cancel(actor, b) } => return,
                    _ => {}
                }
            }
        }
        ACT_COMBO_3 => {
            // Emit deferred X3 slash VFX at f56 when entered from A2/late X2 (`start=26`) so VFX aligns with f77!
            if b.combo3_left_hand && (b.fx_mask & 1) == 0 && frame >= 56.0 {
                b.fx_mask |= 1;
                unsafe { fx::emit(actor, Fx::SlashX3) };
            }
            // Aligned to 1403 arm peak f77; MV 68 * 0.7 = 48!
            once_se(0, 68.0, false, 2);
            once_se(1, 74.0, true, 3);
            once_hit(0, 72.0, l_heavy, 48, 16.0, 15, 5, false);
            if frame >= 88.0 {
                if try_art(88.0) {
                    return;
                }
                if x_hold_ready && gauge::spend_attack_fuel(30.0) {
                    unsafe { enter_charge(actor, false, 1.2, 1.0, false, false, 8.0, b) };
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
                    Buf::AirDashSlash if gauge::spend_attack_fuel(10.0) => {
                        unsafe { enter_next(actor, ACT_GROUND_DASH_SLASH, 6.0, b) };
                        return;
                    }
                    // X3 + `X+A` -> 0.5x Hyper Dash Slash (`f >= 96.0`, recovery only, pre-input allowed!)
                    Buf::XA if frame >= 96.0 && gauge::spend_attack_fuel(20.0) => {
                        b.next_hyper_half_dist = true;
                        unsafe { enter_next(actor, ACT_HYPER_DASH_SLASH, 6.0, b) };
                        return;
                    }
                    // ANY X3 + `A` -> A2 (`ACT_RISING_SLASH`, 20 Fuel)!
                    Buf::A if gauge::spend_attack_fuel(20.0) => {
                        b.next_action_speed = 1.0;
                        unsafe { enter_next(actor, ACT_RISING_SLASH, 8.0, b) };
                        return;
                    }
                    Buf::JetDashCharged if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_CHARGED_DASH_START, 6.0, b) };
                        return;
                    }
                    Buf::JetDashNormal if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_JET_DASH_START, 6.0, b) };
                        return;
                    }
                    Buf::X if !x_still_holding => {
                        unsafe { enter_next(actor, ACT_COMBO_1, 8.0, b) };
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
                if mf.complete() {
                    b.sub_phase = 1;
                    b.hit_mask = 0;
                    b.se_mask = 0;
                    b.fx_mask = 0;
                    unsafe { fx::emit(actor, Fx::SlashX1) };
                    if unsafe { motion::play(actor, 1401, 20.0, 0.0) }.is_none() {
                        unsafe { action::finish_weapon_state_with_blend(actor, 8) };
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
                let soft_blend = if frame >= 74.0 { 8.0 } else { 4.0 };
                if x_hold_ready && gauge::spend_attack_fuel(30.0) {
                    unsafe { enter_charge(actor, false, 1.2, 1.0, false, false, 8.0, b) };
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
                    Buf::AirDashSlash if gauge::spend_attack_fuel(10.0) => {
                        unsafe { enter_next(actor, ACT_GROUND_DASH_SLASH, 6.0, b) };
                        return;
                    }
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
                    Buf::JetDashCharged if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_CHARGED_DASH_START, 6.0, b) };
                        return;
                    }
                    Buf::JetDashNormal if gauge::spend_mobility_fuel(4.0) => {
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
                if mf.complete() {
                    b.sub_phase = 1;
                    b.hit_mask = 0;
                    b.se_mask = 0;
                    b.fx_mask = 0;
                    unsafe {
                        fx::emit(
                            actor,
                            if full_accel {
                                Fx::BurstA1FullAccel
                            } else {
                                Fx::BurstA1Normal
                            },
                        );
                    }
                    if unsafe { motion::play(actor, 1404, 22.0, 0.0) }.is_none() {
                        unsafe { action::finish_weapon_state_with_blend(actor, 8) };
                    }
                }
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
                    unsafe { enter_charge(actor, false, 0.80, 1.0, false, true, 4.0, b) };
                    return;
                }
            }
            // Aligned to 1404 peaks f22 / f37 / f53; MVs (30,38,36)*0.7 = (21,27,25)!
            once_se(0, 20.0, false, 3);
            once_se(1, 34.0, false, 1);
            once_se(2, 50.0, true, 6);
            once_hit(0, 22.0, media::SHAPE_BURST, 21, 10.0, 15, 3, true);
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
                // Hold A -> A2 (20 Fuel) @ 1.2x speed!
                if a_hold_ready && gauge::spend_attack_fuel(20.0) {
                    b.next_action_speed = 1.2;
                    unsafe { enter_next(actor, ACT_RISING_SLASH, soft_blend, b) };
                    return;
                }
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
                    Buf::AirDashSlash if gauge::spend_attack_fuel(10.0) => {
                        unsafe { enter_next(actor, ACT_GROUND_DASH_SLASH, 6.0, b) };
                        return;
                    }
                    Buf::XA if gauge::consume_full_accel_for_spinning_burst() => {
                        b.next_mv_mult = 1.0;
                        unsafe { enter_next(actor, ACT_SPINNING_BURST, 6.0, b) };
                        return;
                    }
                    // Press A anywhere in A1 recovery -> A2 (20 Fuel)!
                    Buf::A if !a_still_holding && gauge::spend_attack_fuel(20.0) => {
                        b.next_action_speed = 1.0;
                        unsafe { enter_next(actor, ACT_RISING_SLASH, soft_blend, b) };
                        return;
                    }
                    Buf::X if frame <= 120.0 && gauge::spend_attack_fuel(20.0) => {
                        b.next_action_speed = 1.0;
                        unsafe { enter_next(actor, ACT_RISING_SLASH, soft_blend, b) };
                        return;
                    }
                    Buf::X => {
                        unsafe { enter_next(actor, ACT_COMBO_1, 8.0, b) };
                        return;
                    }
                    Buf::JetDashCharged if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_CHARGED_DASH_START, 6.0, b) };
                        return;
                    }
                    Buf::JetDashNormal if gauge::spend_mobility_fuel(4.0) => {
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
            // - Pressing X queues X3 and enters `1403@26` (L-hand, blend=10) at `f >= 88.0` @ `1.2x` speed (0.4s earlier)!
            // - Pressing `X+A` chains into 0.5x Hyper Dash Slash (`ACT_HYPER_DASH_SLASH`, 20 Fuel) at `f >= 76.0` (0.2s later, pre-input)!
            // - Hold A -> Burst Charge (`1418`, 30 Fuel) @ `1.2x` speed!
            // Aligned to 1405 peaks f14 / f29; MVs (34, 24)*0.7 = (24, 17)!
            once_se(0, 14.0, false, 1);
            once_se(1, 26.0, true, 6);
            once_hit(0, 16.0, r_std, 24, 14.0, 8, 3, false);
            once_hit(1, 26.0, media::SHAPE_BURST, 17, 10.0, 10, 3, true);
            if frame >= 56.0 && cmd == Buf::X {
                b.a2_x3_queued = true;
                b.buf_cmd = Buf::None;
                b.buf_ttl = 0.0;
            }
            if frame >= 64.0 {
                if try_art(64.0) {
                    return;
                }
                if b.a2_x3_queued && frame >= 88.0 {
                    b.a2_x3_queued = false;
                    b.next_combo3_left_hand = true;
                    b.next_action_speed = 1.2;
                    unsafe { enter_next(actor, ACT_COMBO_3, 10.0, b) };
                    return;
                }
                if a_hold_ready && gauge::spend_attack_fuel(30.0) {
                    unsafe { enter_charge(actor, true, 1.2, 1.0, false, false, 6.0, b) };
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
                    Buf::AirDashSlash if gauge::spend_attack_fuel(10.0) => {
                        unsafe { enter_next(actor, ACT_GROUND_DASH_SLASH, 6.0, b) };
                        return;
                    }
                    // A2 + `X+A` -> 0.5x Hyper Dash Slash at `f >= 76.0` (0.2s later, 20 Fuel)!
                    Buf::XA if frame >= 76.0 && gauge::spend_attack_fuel(20.0) => {
                        b.next_hyper_half_dist = true;
                        unsafe { enter_next(actor, ACT_HYPER_DASH_SLASH, 6.0, b) };
                        return;
                    }
                    Buf::A
                        if frame >= 146.0 && !a_still_holding && gauge::spend_attack_fuel(10.0) =>
                    {
                        unsafe { enter_next(actor, ACT_BURST_COMBO, 8.0, b) };
                        return;
                    }
                    Buf::JetDashCharged if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_CHARGED_DASH_START, 6.0, b) };
                        return;
                    }
                    Buf::JetDashNormal if gauge::spend_mobility_fuel(4.0) => {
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
                        fx::emit(actor, Fx::DrawJetDash);
                    }
                }
                return;
            }
            unsafe { steer_towards_stick(actor, 0x00B0) };
            if frame >= 20.0 {
                if try_art(20.0) {
                    return;
                }
                match cmd {
                    Buf::BackAvoid if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_BACK_AVOID, 4.0, b) };
                        return;
                    }
                    Buf::JetJump | Buf::XA if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_JET_JUMP, 4.0, b) };
                        return;
                    }
                    Buf::A if gauge::spend_attack_fuel(20.0) => {
                        unsafe { enter_next(actor, ACT_HYPER_DASH_SLASH, 4.0, b) };
                        return;
                    }
                    Buf::X => {
                        b.auto_charge_from_charged_dash = false;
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
            // Normal Dash Continuous Pivot (`1412`, ZERO fuel cost!):
            // - Phase 1 (`f0..12`, `0..0.2s`): smooth gradual turn capped strictly at max total `30°` (`0x1555`).
            // - Phase 2 (at `f >= 12.0`, blast ignition): instant snap turn up to `60°` (`0x2AAB`) -> total max `90°`!
            // - Repeat tap `R` NEVER cancels an unfinished pivot; ONLY cancels Phase 2 recovery (`frame >= 44.0`)!
            b.hatch_slot = HATCH_CLOSED;
            if frame < 12.0 {
                if let Some(rel) = unsafe { movement::attack_turn_yaw(actor) } {
                    let delta = -(rel as i16 as i32);
                    let remaining_budget = 0x1555 - b.pivot_phase1_turned.abs();
                    if remaining_budget > 0 {
                        let step = delta
                            .clamp(-0x01D0, 0x01D0)
                            .clamp(-remaining_budget, remaining_budget);
                        if step != 0 {
                            b.pivot_phase1_turned += step;
                            let next = unsafe { movement::yaw(actor) }.wrapping_add(step as u16);
                            unsafe { movement::set_facing(actor, next) };
                        }
                    }
                }
            } else if !b.pivot_phase2_done {
                b.pivot_phase2_done = true;
                unsafe { snap_turn_clamped(actor, 0x2AAB) };
            }

            if frame >= 24.0 {
                if try_art(24.0) {
                    return;
                }
                match cmd {
                    Buf::BackAvoid if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_BACK_AVOID, 4.0, b) };
                        return;
                    }
                    Buf::JetJump | Buf::XA if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_JET_JUMP, 4.0, b) };
                        return;
                    }
                    Buf::A if gauge::spend_attack_fuel(20.0) => {
                        unsafe { enter_next(actor, ACT_HYPER_DASH_SLASH, 4.0, b) };
                        return;
                    }
                    Buf::X => {
                        b.auto_charge_from_charged_dash = false;
                        unsafe { enter_next(actor, ACT_DASH_SLASH, 4.0, b) };
                        return;
                    }
                    Buf::Roll if unsafe { try_roll_cancel(actor, b) } => return,
                    _ => {}
                }
                if frame >= 44.0 && pad.pressed(R) && !pad.held(A) && !pad.held(B) {
                    unsafe { enter_next(actor, ACT_DASH_PIVOT, 4.0, b) };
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
        ACT_CHARGED_DASH_START => {
            unsafe { steer_towards_stick(actor, 0x0078) };
            if (b.fx_mask & 1) == 0 && frame >= 30.0 {
                b.fx_mask |= 1;
                unsafe { fx::emit(actor, Fx::ChargedDashStart) };
            }
            once_se(0, 32.0, true, 6);
            if !pad.held(R) && !pad.pressed(R) {
                b.r_released_since_entry = true;
            }
            if frame >= 36.0
                && b.r_released_since_entry
                && pad.pressed(R)
                && !pad.held(A)
                && !pad.held(B)
            {
                b.auto_charge_from_charged_dash = true;
                b.next_mv_mult = 1.15;
                unsafe { enter_next(actor, ACT_DASH_SLASH, 4.0, b) };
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
                Buf::AirDashSlash if gauge::spend_attack_fuel(10.0) => {
                    b.next_mv_mult = 1.15;
                    unsafe { enter_next(actor, ACT_GROUND_DASH_SLASH, 4.0, b) };
                    return;
                }
                Buf::Roll if unsafe { try_roll_cancel(actor, b) } => return,
                _ => {}
            }
            if mf.complete() {
                b.charged_dash = true;
                if input.stick_strength >= STICK_DEADZONE {
                    unsafe { enter_next(actor, ACT_JET_DASH_LOOP, 2.0, b) };
                } else {
                    unsafe { enter_next(actor, ACT_JET_DASH_BRAKE, 4.0, b) };
                }
                return;
            }
        }
        ACT_JET_DASH_LOOP => {
            // V5 Items 6, 25, 27, 28:
            // - Native 1.0x `1026` stride played @ `0.85x` Normal / `1.02x` Charged (exact stride sync!).
            // - Normal Dash loop: 0 fuel/s (passive fuel regen paused); tap `R`: 0-fuel 2-phase Pivot (`1412`).
            // - Charged Dash loop: -2 fuel/s & +1 accel/s (never waived by Full Accel); attacks get `1.15x` MV;
            //   tap `R` -> Dash X -> auto `1.5x` speed Charge (R1/R2 tap/hold converts to `1.35x` Spinning Burst!).
            b.hatch_slot = HATCH_CLOSED;
            b.dash_ticks += raw_dt;
            if !b.loop_fx_tracked {
                b.loop_fx_timer += raw_dt;
                if b.loop_fx_timer >= 6.0 {
                    b.loop_fx_timer = 0.0;
                    unsafe {
                        b.loop_fx_tracked = fx::start_loop(actor, Fx::JetDashLoop, 0);
                    }
                }
            }
            let turn = if b.charged_dash { 0x0078 } else { 0x00B0 };
            unsafe { steer_towards_stick(actor, turn) };
            if b.charged_dash && !gauge::tick_charged_dash(raw_dt) {
                unsafe { enter_next(actor, ACT_JET_DASH_BRAKE, 4.0, b) };
                return;
            }

            let zl = pad.held(Zl);
            let r = pad.held(R);
            let r_p = pad.pressed(R);
            let r_any = r || r_p;
            let a_p = !zl && pad.pressed(A);
            let b_p = !zl && pad.pressed(B);
            let x_p = !zl && pad.pressed(X);
            let y_p = !zl && pad.pressed(Y);
            let xa = !zl && ((pad.held(X) && a_p) || (pad.held(A) && x_p));
            let dash_mv = if b.charged_dash { 1.15 } else { 1.0 };

            if unsafe { action::activate_hunter_art(actor) } {
                unsafe { fx::stop_loops() };
                b.r_tap_armed = false;
                return;
            }
            if ((r_any && a_p) || (pad.held(A) && r_p)) && gauge::spend_mobility_fuel(4.0) {
                b.r_tap_armed = false;
                b.r_consumed = true;
                unsafe { enter_next(actor, ACT_BACK_AVOID, 4.0, b) };
                return;
            }
            if ((r_any && b_p) || (pad.held(B) && r_p)) && gauge::spend_mobility_fuel(4.0) {
                b.r_tap_armed = false;
                b.r_consumed = true;
                unsafe { enter_next(actor, ACT_JET_JUMP, 4.0, b) };
                return;
            }
            if ((r_any && (x_p || y_p)) || ((pad.held(X) || pad.held(Y)) && r_p))
                && gauge::spend_attack_fuel(10.0)
            {
                b.r_tap_armed = false;
                b.r_consumed = true;
                b.next_mv_mult = dash_mv;
                unsafe { enter_next(actor, ACT_GROUND_DASH_SLASH, 4.0, b) };
                return;
            }
            if b_p && !r_any && unsafe { try_roll_cancel(actor, b) } {
                b.r_tap_armed = false;
                return;
            }

            if !r && !r_p {
                b.r_released_since_entry = true;
                b.r_consumed = false;
            }
            let mut fire_r_tap = false;
            if b.r_released_since_entry && !b.r_consumed {
                if r_p && !pad.held(A) && !pad.held(B) && !pad.held(X) && !pad.held(Y) {
                    if !r {
                        fire_r_tap = true;
                    } else {
                        b.r_tap_armed = true;
                        b.r_dash_tap_timer = 0.0;
                    }
                } else if b.r_tap_armed {
                    if !r {
                        if b.r_dash_tap_timer <= R_DASH_TAP_MAX_FRAMES {
                            fire_r_tap = true;
                        }
                        b.r_tap_armed = false;
                        b.r_dash_tap_timer = 0.0;
                    } else {
                        b.r_dash_tap_timer = (b.r_dash_tap_timer + raw_dt).min(60.0);
                        if b.charged_dash
                            && b.r_dash_tap_timer >= 6.0
                            && !pad.held(A)
                            && !pad.held(B)
                            && !pad.held(X)
                            && !pad.held(Y)
                        {
                            fire_r_tap = true;
                            b.r_tap_armed = false;
                            b.r_consumed = true;
                        }
                    }
                }
            }

            if fire_r_tap {
                if b.charged_dash {
                    b.auto_charge_from_charged_dash = true;
                    b.next_mv_mult = 1.15;
                    unsafe { enter_next(actor, ACT_DASH_SLASH, 4.0, b) };
                } else {
                    unsafe { enter_next(actor, ACT_DASH_PIVOT, 4.0, b) };
                }
                return;
            }

            if !r_any {
                if !b.charged_dash && xa && gauge::consume_full_accel_for_spinning_burst() {
                    b.next_mv_mult = dash_mv;
                    unsafe { enter_next(actor, ACT_SPINNING_BURST, 4.0, b) };
                    return;
                }
                if a_p && gauge::spend_attack_fuel(20.0) {
                    b.next_hyper_half_dist = false;
                    b.next_mv_mult = dash_mv;
                    unsafe { enter_next(actor, ACT_HYPER_DASH_SLASH, 4.0, b) };
                    return;
                }
                if x_p {
                    b.auto_charge_from_charged_dash = false;
                    b.next_mv_mult = dash_mv;
                    unsafe { enter_next(actor, ACT_DASH_SLASH, 4.0, b) };
                    return;
                }
                if y_p {
                    unsafe { enter_next(actor, ACT_JET_DASH_BRAKE, 4.0, b) };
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
                    Buf::AirDashSlash if gauge::spend_attack_fuel(10.0) => {
                        unsafe { enter_next(actor, ACT_GROUND_DASH_SLASH, 6.0, b) };
                        return;
                    }
                    Buf::JetJump if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_JET_JUMP, 6.0, b) };
                        return;
                    }
                    Buf::BackAvoid if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_BACK_AVOID, 6.0, b) };
                        return;
                    }
                    Buf::JetDashCharged if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_CHARGED_DASH_START, 6.0, b) };
                        return;
                    }
                    Buf::JetDashNormal if gauge::spend_mobility_fuel(4.0) => {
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
            if b.auto_charge_from_charged_dash && frame >= 54.0 {
                b.auto_charge_from_charged_dash = false;
                if gauge::spend_attack_fuel(30.0) {
                    unsafe { enter_charge(actor, false, 1.50, 1.15, true, false, 8.0, b) };
                    return;
                }
            }
            if frame >= 54.0 {
                if try_art(54.0) {
                    return;
                }
                let soft_blend = if frame >= 76.0 { 8.0 } else { 4.0 };
                if x_hold_ready && gauge::spend_attack_fuel(30.0) {
                    unsafe { enter_charge(actor, false, 1.2, 1.0, false, false, 6.0, b) };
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
                    Buf::AirDashSlash if gauge::spend_attack_fuel(10.0) => {
                        unsafe { enter_next(actor, ACT_GROUND_DASH_SLASH, 6.0, b) };
                        return;
                    }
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
                        if frame <= 98.0 {
                            unsafe { enter_next(actor, ACT_COMBO_2_FROM_DASH, soft_blend, b) };
                        } else {
                            unsafe { enter_next(actor, ACT_COMBO_1, 8.0, b) };
                        }
                        return;
                    }
                    Buf::JetDashCharged if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_CHARGED_DASH_START, 6.0, b) };
                        return;
                    }
                    Buf::JetDashNormal if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_JET_DASH_START, 6.0, b) };
                        return;
                    }
                    Buf::Roll if unsafe { try_roll_cancel(actor, b) } => return,
                    _ => {}
                }
            }
        }
        ACT_HYPER_DASH_SLASH => {
            if frame <= 68.0 {
                unsafe { steer_towards_stick(actor, 0x0100) };
            }
            if b.hyper_half_dist && frame <= 105.0 {
                unsafe { damp_ground_forward_travel(actor, 0.50, &mut b.prev_pos) };
            } else {
                b.prev_pos = unsafe { movement::position(actor) };
            }
            // Exact MHXR `we15_atk009` (`0x225fce0`): refresh iframes at f46 -> f0..72 + Evade bonus!
            if (b.fx_mask & 1) == 0 && frame >= 46.0 {
                b.fx_mask |= 1;
                unsafe {
                    let iframes = 26.0 + evade_bonus_frames(actor);
                    movement::grant_evade_invulnerability(actor, iframes);
                    movement::grant_body_push_ignore(actor, iframes);
                }
            }
            once_se(0, 16.0, true, 1);
            once_se(1, 36.0, false, 2);
            once_se(2, 56.0, true, 6);
            once_se(3, 86.0, true, 7);
            // V5 0.7x aligned 6-hit cadence (1414, 130f, L-hand Joint 8, NEVER >2 concurrent slots!)
            once_hit(0, 18.0, l_std, 17, 10.0, 0, 2, false);
            once_hit(1, 22.0, media::SHAPE_BURST, 14, 8.0, 8, 2, true);
            once_hit(2, 38.0, l_std, 20, 10.0, 0, 2, false);
            once_hit(3, 56.0, media::SHAPE_BURST, 17, 8.0, 10, 2, true);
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
                    Buf::AirDashSlash if gauge::spend_attack_fuel(10.0) => {
                        unsafe { enter_next(actor, ACT_GROUND_DASH_SLASH, 6.0, b) };
                        return;
                    }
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
                    Buf::JetDashCharged if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_CHARGED_DASH_START, 6.0, b) };
                        return;
                    }
                    Buf::JetDashNormal if gauge::spend_mobility_fuel(4.0) => {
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
            // - ANY Burst Charge when Full Accel is ready/active can hold R1/R2 >= 0.5s (`30f`)
            //   to convert full-charge release into Spinning Burst (Neutral `X+A` -> `1.35x` MV!).
            // - Charged Dash auto-charge (`charge_auto_release`) accepts TAP OR HOLD of R1/R2
            //   to convert into `1.35x` MV Spinning Burst + activate Full Accel!
            if (cmd == Buf::Roll || (pad.pressed(B) && !pad.held(R)))
                && unsafe { try_roll_cancel(actor, b) }
            {
                gauge::set_charge_primed_spin(false);
                return;
            }

            let fa_eligible = gauge::can_activate_full_accel() || gauge::is_full_accel(actor);
            if fa_eligible && !b.charge_convert_spinning {
                let r12_held = pad.held(R) || pad.held(Zr);
                let r12_pressed = pad.pressed(R) || pad.pressed(Zr);
                if b.charge_auto_release && (r12_pressed || r12_held) {
                    b.charge_convert_spinning = true;
                } else if r12_held {
                    b.charge_r_hold_frames = (b.charge_r_hold_frames + raw_dt).min(60.0);
                    if b.charge_r_hold_frames >= 30.0 {
                        b.charge_convert_spinning = true;
                    }
                } else {
                    b.charge_r_hold_frames = 0.0;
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

            let c_mult = b.charge_speed_mult;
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
                        b.loop_fx_tracked = fx::start_loop(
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
                            b.loop_fx_tracked = fx::start_loop(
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
                    let rate = c_mult * gauge::speed_rate();
                    unsafe { apply_motion_rate(actor, rate, b) };
                    if unsafe { motion::play(actor, 1419, 0.0, 2.0) }.is_none() {
                        b.next_mv_mult = b.charge_mv_mult;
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

            let button_released = !pad.held(X) && !pad.held(A);
            let should_unleash = if b.charge_auto_release {
                b.charge_full_ready
                    || (b.charge_loop_timer >= 14.0 && (pad.pressed(X) || pad.pressed(A)))
            } else {
                (b.charge_full_ready && button_released)
                    || (b.charge_loop_timer >= 14.0 && button_released)
            };

            if should_unleash {
                gauge::set_charge_primed_spin(false);
                if b.charge_convert_spinning && b.charge_full_ready {
                    if !gauge::is_full_accel(actor) {
                        let _ = gauge::activate_full_accel();
                    }
                    b.next_mv_mult = if b.charge_from_neutral_xa || b.charge_auto_release {
                        1.35
                    } else {
                        b.charge_mv_mult
                    };
                    unsafe { enter_next(actor, ACT_SPINNING_BURST, 4.0, b) };
                } else {
                    b.next_mv_mult = b.charge_mv_mult;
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
            if (45.0..=112.0).contains(&frame) {
                unsafe { movement::grant_evade_invulnerability(actor, 6.0) };
            }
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
                    Buf::AirDashSlash if gauge::spend_attack_fuel(10.0) => {
                        unsafe { enter_next(actor, ACT_GROUND_DASH_SLASH, 6.0, b) };
                        return;
                    }
                    Buf::X => {
                        unsafe { enter_next(actor, ACT_COMBO_2, 8.0, b) };
                        return;
                    }
                    Buf::A if gauge::spend_attack_fuel(20.0) => {
                        b.next_action_speed = 1.0;
                        unsafe { enter_next(actor, ACT_RISING_SLASH, 8.0, b) };
                        return;
                    }
                    Buf::JetDashCharged if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_CHARGED_DASH_START, 6.0, b) };
                        return;
                    }
                    Buf::JetDashNormal if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_JET_DASH_START, 6.0, b) };
                        return;
                    }
                    Buf::Roll if unsafe { try_roll_cancel(actor, b) } => return,
                    _ => {}
                }
            }
        }
        ACT_BACK_AVOID => {
            if (b.fx_mask & 1) == 0 && frame >= 16.0 {
                b.fx_mask |= 1;
                unsafe {
                    let iframes = 21.0 + evade_bonus_frames(actor);
                    movement::grant_evade_invulnerability(actor, iframes);
                    movement::grant_body_push_ignore(actor, iframes);
                }
            }
            if frame >= 24.0 {
                unsafe { hunter::grant_super_armor(actor, 8.0) };
            }
            // Aligned to 1421 peak f15; MVs (32, 26)*0.7 = (22, 18)!
            once_se(0, 12.0, false, 3);
            once_se(1, 15.0, true, 6);
            once_hit(0, 14.0, l_std, 22, 12.0, 10, 3, false);
            once_hit(1, 14.0, media::SHAPE_BURST, 18, 12.0, 10, 3, true);
            if frame >= 76.0 {
                if try_art(76.0) {
                    return;
                }
                match cmd {
                    Buf::JetDashCharged if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_CHARGED_DASH_START, 6.0, b) };
                        return;
                    }
                    Buf::JetDashNormal if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_JET_DASH_START, 6.0, b) };
                        return;
                    }
                    Buf::JetJump if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_JET_JUMP, 6.0, b) };
                        return;
                    }
                    Buf::AirDashSlash if gauge::spend_attack_fuel(10.0) => {
                        unsafe { enter_next(actor, ACT_GROUND_DASH_SLASH, 6.0, b) };
                        return;
                    }
                    Buf::X => {
                        b.auto_charge_from_charged_dash = false;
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

                    // Accept BOTH `R + X` and `R + Y` for Air Dash Slash!
                    let rxy = (pad.held(R) && (pad.pressed(X) || pad.pressed(Y)))
                        || ((pad.held(X) || pad.held(Y)) && pad.pressed(R))
                        || cmd == Buf::AirDashSlash;
                    if rxy {
                        b.air_queued_cmd = 3; // Air Dash Slash (`Stick + R + X/Y`, 10 Fuel)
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
                        match queued {
                            3 if gauge::spend_attack_fuel(10.0) => {
                                unsafe { enter_next(actor, ACT_AIR_DASH_SLASH, 4.0, b) };
                                return;
                            }
                            2 if gauge::spend_attack_fuel(30.0) => {
                                unsafe { enter_next(actor, ACT_BURST_FALL_LOOP, 4.0, b) };
                                return;
                            }
                            1 => {
                                unsafe { enter_next(actor, ACT_DASH_FALL, 4.0, b) };
                                return;
                            }
                            _ => {}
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
                            Buf::AirDashSlash if gauge::spend_attack_fuel(10.0) => {
                                unsafe { enter_next(actor, ACT_GROUND_DASH_SLASH, 6.0, b) };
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
                            Buf::JetDashCharged if gauge::spend_mobility_fuel(4.0) => {
                                unsafe { enter_next(actor, ACT_CHARGED_DASH_START, 6.0, b) };
                                return;
                            }
                            Buf::JetDashNormal if gauge::spend_mobility_fuel(4.0) => {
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
                if x_hold_ready && gauge::spend_attack_fuel(30.0) {
                    unsafe { enter_charge(actor, false, 1.2, 1.0, false, false, 8.0, b) };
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
                    Buf::AirDashSlash if gauge::spend_attack_fuel(10.0) => {
                        unsafe { enter_next(actor, ACT_GROUND_DASH_SLASH, 6.0, b) };
                        return;
                    }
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
                    Buf::JetDashCharged if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_CHARGED_DASH_START, 6.0, b) };
                        return;
                    }
                    Buf::JetDashNormal if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_JET_DASH_START, 6.0, b) };
                        return;
                    }
                    Buf::Roll if unsafe { try_roll_cancel(actor, b) } => return,
                    _ => {}
                }
            }
        }
        ACT_AIR_DASH_SLASH => {
            // V5 Item 15:
            // - Triggered by BOTH `Stick + R + X` and `Stick + R + Y` (10 Fuel)!
            // - Horizontal travel reduced to `0.75x` of previous (`9.0` active / `4.78` glide), ZERO Y change in `sub_phase 0`!
            // - `R+A` / `A` -> Air A (30 Fuel) ONLY cancels recovery (`frame >= 38.0`, pre-input allowed).
            // - Recovery fall (`sub_phase == 2`): HOLDS `1451` recovery pose (instead of snapping to `1022`!) down to ground,
            //   and on landing enters `1401 @ 40.0` where `X` chains directly into `ACT_COMBO_2` (X2)!
            if b.sub_phase == 0 || b.sub_phase == 2 {
                b.hatch_slot = HATCH_STATIC_OPEN;
                if b.sub_phase == 0 {
                    // Aligned to 1451 peak f23; MVs (38, 26)*0.7 = (27, 18)!
                    once_se(0, 14.0, false, 2);
                    once_se(1, 20.0, true, 6);
                    once_hit(0, 18.0, l_std, 27, 16.0, 10, 3, false);
                    once_hit(1, 24.0, media::SHAPE_BURST, 18, 12.0, 12, 3, true);
                } else {
                    // Hold `1451` recovery pose cleanly while descending to ground!
                    unsafe { apply_motion_rate(actor, 0.02, b) };
                }
                let fwd_speed = if b.sub_phase == 0 && frame < 46.0 {
                    9.0 * dt
                } else {
                    4.78 * dt
                };
                let (vel_y, grav_y, land_probe) = if b.sub_phase == 0 {
                    (0.0, 0.0, None)
                } else {
                    (b.air_vel_y, -0.58, Some(22.0))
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
                b.air_vel_y = if b.sub_phase == 0 {
                    0.0
                } else if step.velocity[1] < 0.0 {
                    step.velocity[1].max(-10.5)
                } else {
                    step.velocity[1]
                };

                if matches!(cmd, Buf::A | Buf::BackAvoid) || pad.pressed(A) {
                    b.air_queued_cmd = 2;
                    b.buf_cmd = Buf::None;
                    b.buf_ttl = 0.0;
                }
                let can_air_a = b.sub_phase == 2 || frame >= 38.0;
                let can_repeat = b.sub_phase == 2 || b.phase_timer >= 54.0;
                if can_repeat {
                    let rxy = (pad.held(R) && (pad.pressed(X) || pad.pressed(Y)))
                        || ((pad.held(X) || pad.held(Y)) && pad.pressed(R))
                        || cmd == Buf::AirDashSlash;
                    if rxy && gauge::spend_attack_fuel(10.0) {
                        unsafe { enter_next(actor, ACT_AIR_DASH_SLASH, 4.0, b) };
                        return;
                    }
                }
                if can_air_a && b.air_queued_cmd == 2 && gauge::spend_attack_fuel(30.0) {
                    b.air_queued_cmd = 0;
                    unsafe { enter_next(actor, ACT_BURST_FALL_LOOP, 4.0, b) };
                    return;
                }
                if (b.sub_phase == 2 && step.landed) || b.phase_timer >= 145.0 {
                    b.sub_phase = 1;
                    b.phase_timer = 0.0;
                    b.air_vel_y = 0.0;
                    b.air_queued_cmd = 0;
                    let rate = gauge::speed_rate();
                    unsafe {
                        apply_motion_rate(actor, rate, b);
                        set_hatch(actor, HATCH_CLOSING, b);
                        action::start_weapon_state(actor);
                    }
                    // Land smoothly into `1401 @ 40.0` recovery pose so `X` chains cleanly into X2 (`ACT_COMBO_2`)!
                    if unsafe { motion::play(actor, 1401, 40.0, 6.0) }.is_none() {
                        unsafe { action::finish_weapon_state_with_blend(actor, 8) };
                    } else {
                        unsafe { apply_motion_rate(actor, rate, b) };
                    }
                    return;
                }
                if b.sub_phase == 0 && (mf.complete() || frame >= 68.0) {
                    b.sub_phase = 2;
                    b.air_vel_y = 0.0;
                    // Freeze on `1451` recovery pose (`f68`) while falling!
                    let _ = unsafe { motion::play(actor, 1451, 68.0, 0.0) };
                    unsafe { apply_motion_rate(actor, 0.02, b) };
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
                    Buf::AirDashSlash if gauge::spend_attack_fuel(10.0) => {
                        unsafe { enter_next(actor, ACT_GROUND_DASH_SLASH, 6.0, b) };
                        return;
                    }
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
                    Buf::JetDashCharged if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_CHARGED_DASH_START, 6.0, b) };
                        return;
                    }
                    Buf::JetDashNormal if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_JET_DASH_START, 6.0, b) };
                        return;
                    }
                    Buf::Roll if unsafe { try_roll_cancel(actor, b) } => return,
                    _ => {}
                }
            }
        }
        ACT_GROUND_DASH_SLASH => {
            // Ground Dash Slash (`1451`, `Left Stick + R + X` or `R + Y`, 10 Fuel)!
            // - Direction set by Left Stick (360°); travel distance strictly 0.75x of Air Dash Slash (~310cm vs 414cm -> 0.537 of 577cm LMT root)!
            // - Recovery (`f >= 38.0`): `X` -> X2 (`ACT_COMBO_2`), `A` -> A2 (`ACT_RISING_SLASH`, 20 Fuel), plus R+A/R+B/Dash/Roll!
            unsafe { damp_ground_forward_travel(actor, 0.537, &mut b.prev_pos) };
            once_se(0, 14.0, false, 2);
            once_se(1, 20.0, true, 6);
            once_hit(0, 18.0, l_std, 27, 16.0, 10, 3, false);
            once_hit(1, 24.0, media::SHAPE_BURST, 18, 12.0, 12, 3, true);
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
                    Buf::X => {
                        unsafe { enter_next(actor, ACT_COMBO_2, 6.0, b) };
                        return;
                    }
                    Buf::A if gauge::spend_attack_fuel(20.0) => {
                        b.next_action_speed = 1.0;
                        unsafe { enter_next(actor, ACT_RISING_SLASH, 6.0, b) };
                        return;
                    }
                    Buf::JetDashCharged if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_CHARGED_DASH_START, 6.0, b) };
                        return;
                    }
                    Buf::JetDashNormal if gauge::spend_mobility_fuel(4.0) => {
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
                once_hit(0, 6.0, media::SHAPE_BURST, 13, 8.0, 8, 1, true);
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
                        b.loop_fx_tracked = fx::start_loop(actor, Fx::AirBurstDive, 0);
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
                        media::SHAPE_BURST,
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
            once_hit(1, 10.0, media::SHAPE_BURST, 50, 14.0, 30, 6, true);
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
                    Buf::AirDashSlash if gauge::spend_attack_fuel(10.0) => {
                        unsafe { enter_next(actor, ACT_GROUND_DASH_SLASH, 6.0, b) };
                        return;
                    }
                    Buf::X => {
                        unsafe { enter_next(actor, ACT_COMBO_2, 8.0, b) };
                        return;
                    }
                    Buf::JetDashCharged if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_CHARGED_DASH_START, 6.0, b) };
                        return;
                    }
                    Buf::JetDashNormal if gauge::spend_mobility_fuel(4.0) => {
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
                    Buf::AirDashSlash if gauge::spend_attack_fuel(10.0) => {
                        unsafe { enter_next(actor, ACT_GROUND_DASH_SLASH, 6.0, b) };
                        return;
                    }
                    Buf::JetDashCharged if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_CHARGED_DASH_START, 6.0, b) };
                        return;
                    }
                    Buf::JetDashNormal if gauge::spend_mobility_fuel(4.0) => {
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
                    Buf::AirDashSlash if gauge::spend_attack_fuel(10.0) => {
                        unsafe { enter_next(actor, ACT_GROUND_DASH_SLASH, 6.0, b) };
                        return;
                    }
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
                    Buf::JetDashCharged if gauge::spend_mobility_fuel(4.0) => {
                        unsafe { enter_next(actor, ACT_CHARGED_DASH_START, 6.0, b) };
                        return;
                    }
                    Buf::JetDashNormal if gauge::spend_mobility_fuel(4.0) => {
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
        unsafe {
            fx::stop_loops();
            set_hatch(actor, HATCH_CLOSED, b);
        }
        b.active_id = u8::MAX;
        b.charged_dash = false;
        b.auto_charge_from_charged_dash = false;
        b.buf_cmd = Buf::None;
        b.buf_ttl = 0.0;
        sync_local_snap(b);
        unsafe { action::finish_weapon_state_with_blend(actor, 8) };
    }
}

/// A controller takeover cancels the action but preserves both gauges.
pub unsafe extern "C" fn suspend(actor: u32) {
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
    let custom = action::custom_id(current.0, current.1);
    let pad = unsafe { sample_raw_pad(actor) };

    if current != (1, 6) {
        motion::ROLL.clear_for(actor);
    }

    // V5 Energy Loop: Pause passive +2/s Fuel regen ONLY during Jet Dash / Charged Dash loop!
    let pause_fuel_regen = matches!(custom, Some(ACT_JET_DASH_LOOP));
    gauge::tick(actor, raw_dt, pause_fuel_regen);

    let stick_double_tapped = LOCAL.with(|b| {
        if b.actor == 0 || b.actor == actor {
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
    // - `Double-Tap Stick` / `R + Double-Tap Stick` (Normal / Charged Dash): pre-input during Roll (`r_frame >= 26.0`)!
    // - `R + X / R + Y` (Ground Dash Slash), `X` -> X2 (`360°` WITH 0.2s turn cushion!), `A` -> A2 (`360°`, 20 Fuel): `r_frame >= 28.0`!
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
                if (r_any && pad.pressed(A)) || (pad.held(A) && pad.pressed(R)) {
                    b.roll_buf = Buf::BackAvoid;
                } else if (r_any && pad.pressed(B)) || (pad.held(B) && pad.pressed(R)) {
                    b.roll_buf = Buf::JetJump;
                } else if (r_any && (pad.pressed(X) || pad.pressed(Y)))
                    || ((pad.held(X) || pad.held(Y)) && pad.pressed(R))
                {
                    b.roll_buf = Buf::AirDashSlash;
                } else if stick_double_tapped {
                    b.roll_buf = if r_any {
                        Buf::JetDashCharged
                    } else {
                        Buf::JetDashNormal
                    };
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
            if r_frame >= 26.0 {
                match choice {
                    Buf::JetDashCharged if gauge::spend_mobility_fuel(4.0) => {
                        b.roll_buf = Buf::None;
                        return unsafe { enter_next(actor, ACT_CHARGED_DASH_START, 4.0, b) };
                    }
                    Buf::JetDashNormal if gauge::spend_mobility_fuel(4.0) => {
                        b.roll_buf = Buf::None;
                        return unsafe { enter_next(actor, ACT_JET_DASH_START, 4.0, b) };
                    }
                    _ => {}
                }
            }
            if r_frame >= 28.0 {
                match choice {
                    Buf::AirDashSlash if gauge::spend_attack_fuel(10.0) => {
                        b.roll_buf = Buf::None;
                        return unsafe { enter_next(actor, ACT_GROUND_DASH_SLASH, 6.0, b) };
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
            b.charged_dash = false;
            b.auto_charge_from_charged_dash = false;
            b.roll_buf = BufferedInput::None;
            b.buf_cmd = BufferedInput::None;
            b.buf_ttl = 0.0;
        } else {
            b.actor = actor;
        }
        sync_local_snap(b);
        if free && !pad.suppressed {
            unsafe { try_neutral_entry(actor, input_ref, &pad, drawn, stick_double_tapped, b) }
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
