//! Shared dual-entity encounter state between Dalamadur body (`em096_00`) and tail (`em097_00`).
//!
//! Mirrors MH4U `sEnemy` manager fields (`M+804..822`), stance machine (`S+457`),
//! shared HP pool & lethal permission (`773174` / `8A1FD0`), rage accumulation (`ETD+0x200`),
//! and cross-entity action synchronization (`P+0` / `0xFF5CD8`). The network module
//! owns both CommonLarge codecs and their controller handoff state.
use super::{body, heat, hyperbeam, meteors, mining, network, surfaces, tail};
use mhgu_sdk::{
    monster::{ActionDecision, ActionId, TransitionMode, context::MonsterContext},
    stage,
};

pub const ARENA_AREA: u8 = 1;
pub const RAGE_THRESHOLD: u16 = 450;
pub const RAGE_DURATION_FRAMES: f32 = 4200.0;
pub const RAGE_ATTACK_MUL: f32 = 1.3;
pub const RAGE_HP_MULTIPLIERS: [f32; 10] = [1.0, 3.0, 3.0, 2.0, 2.0, 3.5, 3.5, 5.0, 3.0, 5.0];
pub const SYNC_WAIT: f32 = 1800.0;

/// Directed stance transition target (`2:0..5`).
#[derive(Clone, Copy, PartialEq)]
pub struct StanceTransition {
    pub from: u8,
    pub to: u8,
    pub clips: [u16; 3],
    pub meteor_mode: u8,
    pub meteor_duration: f32,
}

pub const STANCE_TRANSITIONS: [StanceTransition; 6] = [
    StanceTransition {
        from: 0,
        to: 1,
        clips: [2, 3, 61],
        meteor_mode: 4,
        meteor_duration: 1680.0,
    },
    StanceTransition {
        from: 1,
        to: 2,
        clips: [22, 62, 0],
        meteor_mode: 5,
        meteor_duration: 1440.0,
    },
    StanceTransition {
        from: 2,
        to: 0,
        clips: [42, 63, 0],
        meteor_mode: 6,
        meteor_duration: 2580.0,
    },
    StanceTransition {
        from: 0,
        to: 2,
        clips: [2, 3, 64],
        meteor_mode: 7,
        meteor_duration: 2460.0,
    },
    StanceTransition {
        from: 1,
        to: 0,
        clips: [22, 65, 0],
        meteor_mode: 5,
        meteor_duration: 1380.0,
    },
    StanceTransition {
        from: 2,
        to: 1,
        clips: [42, 66, 0],
        meteor_mode: 9,
        meteor_duration: 1560.0,
    },
];

#[derive(Clone, Copy)]
pub struct Encounter {
    pub synced: network::Synced,
    pub stream: network::Stream,
    pub(super) reactions: super::reaction::Reactions,
    pub body_actor: u32,
    pub tail_actor: u32,
    pub area: u8,
    pub pending_body_dmg: u32,
    pub pending_tail_dmg: u32,
    action_hp_floor: u32,
    pub stance_timer: f32,
    pub body_action: ActionId,
    pub body_action_timer: f32,
    pub body_sync_timeout: f32,
    pub rage_buildup: u16,
    pub rage_timer: f32,
    pub target_pos: [f32; 3],
    pub has_target: bool,
}

impl Encounter {
    pub const fn empty() -> Self {
        Self {
            synced: network::Synced::EMPTY,
            stream: network::Stream::EMPTY,
            reactions: super::reaction::Reactions::EMPTY,
            body_actor: 0,
            tail_actor: 0,
            area: ARENA_AREA,
            pending_body_dmg: 0,
            pending_tail_dmg: 0,
            action_hp_floor: 0,
            stance_timer: 0.0,
            body_action: ActionId::new(0, 0),
            body_action_timer: 0.0,
            body_sync_timeout: 0.0,
            rage_buildup: 0,
            rage_timer: 0.0,
            target_pos: [0.0; 3],
            has_target: false,
        }
    }

    /// Bind a newly created front body (`0x6FB14` — runs before GU initializes HP in `0xB8C54`).
    /// Preserves an already-created companion tail from the same quest when tail spawned first.
    pub fn on_body_created(&mut self, actor: u32, area: u8) {
        let keep_tail = self.body_actor == 0
            && !self.synced.death_triggered
            && self.tail_actor != 0
            && self.tail_actor != actor;
        if !keep_tail {
            *self = Self::empty();
        }
        self.body_actor = actor;
        self.area = if area != 0 { area } else { ARENA_AREA };
    }

    /// Bind a newly created companion tail (`0x6FB14` — runs before GU initializes HP in `0xB8C54`).
    /// Preserves an already-created body from the same quest when body spawned first.
    pub fn on_tail_created(&mut self, actor: u32, area: u8) {
        let keep_body = self.tail_actor == 0
            && !self.synced.death_triggered
            && self.body_actor != 0
            && self.body_actor != actor;
        if !keep_body {
            *self = Self::empty();
        }
        self.tail_actor = actor;
        self.synced.tail_action = ActionId::new(0, 0);
        self.reset_tail_sender();
        if self.area == 0 || !keep_body {
            self.area = if area != 0 { area } else { ARENA_AREA };
        }
    }

    /// Latch the shared HP pool once GU (`0xB8C54`) has populated non-zero `(hp, max_hp)`.
    pub fn try_init_hp(&mut self, hp: u32, max_hp: u32) -> bool {
        if !self.synced.hp_initialized && max_hp > 0 && hp > 0 {
            self.synced.max_hp = max_hp;
            self.synced.shared_hp = hp.min(max_hp);
            self.synced.hp_initialized = true;
            self.stream.body_dirty = true;
            true
        } else {
            false
        }
    }

    pub fn is_dead(&self) -> bool {
        self.synced.death_triggered || (self.synced.hp_initialized && self.synced.shared_hp == 0)
    }

    pub fn hp_ratio(&self) -> f32 {
        if !self.synced.hp_initialized || self.synced.max_hp == 0 {
            1.0
        } else {
            self.synced.shared_hp as f32 / self.synced.max_hp as f32
        }
    }

    /// Exact MH4U HP-bucket quantization (`774888` selector 2 / `8A2864` selector 3).
    pub fn hp_bucket(&self) -> i32 {
        let r = self.hp_ratio();
        if r < 0.17 {
            6
        } else if r < 0.44 {
            5
        } else if r < 0.56 {
            4
        } else if r < 0.62 {
            3
        } else if r < 0.84 {
            2
        } else if r < 0.90 {
            1
        } else {
            0
        }
    }

    /// Exact MH4U `0x7731A4`: query Speartip Crag destructibles `k03/k02/k01` (`id = 3, 2, 1`)
    /// directly from GU's native `sStage` broken state.
    pub fn stage_progress(&self) -> i32 {
        let area = if self.area != 0 {
            self.area
        } else {
            ARENA_AREA
        };
        if stage::koware_is_broken(area, 3) {
            3
        } else if stage::koware_is_broken(area, 2) {
            2
        } else if stage::koware_is_broken(area, 1) {
            1
        } else {
            0
        }
    }

    // 954778 asks the struck actor (773174 / 8A1FD0). Only a committed
    // shared death reaction (948B9C case 1) may bypass the other half's veto.
    pub fn lethal_permitted(&self, tail: bool) -> bool {
        self.synced.stance == 2 && (tail || self.stage_progress() == 3)
    }

    /// Exact MH4U `0x775370`: tail sync permission (`EMC 6F(5)`).
    pub fn tail_sync_permitted(&self) -> bool {
        if self.body_action.group == 7 {
            let blocked = matches!(
                self.body_action.slot,
                0 | 1 | 20 | 21 | 22 | 40 | 41 | 42 | 86 | 87 | 88
            );
            if blocked && self.body_action_timer < 120.0 {
                return false;
            }
        }
        true
    }

    pub fn set_stance(&mut self, new_stance: u8) {
        let clamped = new_stance.min(2);
        if self.synced.stance != clamped {
            self.synced.stance = clamped;
            self.stance_timer = 0.0;
            self.stream.body_dirty = true;
        }
    }

    pub fn stance_timer_exceeded(&self) -> bool {
        let limit = if self.synced.stance == 0 {
            2700.0
        } else {
            5400.0
        };
        self.stance_timer >= limit
    }

    /// 773F34 -> 774658 writes S+1016 on both halves. Only selected
    /// actions entered *below* 17% hold the current HP ratio. Crossing the
    /// threshold during the action must still allow EMC bucket 6.
    pub fn begin_body_action(&mut self, action: ActionId) {
        self.body_action = action;
        self.body_action_timer = 0.;
        let protected = match (action.group, action.slot) {
            (1, 0 | 3 | 6 | 9 | 53 | 63 | 71 | 74..=78 | 84) | (2, 3) | (7, 70..=74) => true,
            (10, _) => self.synced.stance == 0,
            _ => false,
        };
        let ratio = self.hp_ratio();
        self.action_hp_floor = if protected && ratio < 0.17 {
            // 920104 passes the truncated product to 687254.
            (self.synced.max_hp as f32 * ratio) as u32
        } else {
            0
        };
    }

    // 773F34 runs after action acceptance. A break and its animation
    // alone do not imply that the rage meter is cleared.
    pub fn clear_rage_on_entry(&mut self, action: ActionId, part: u8) {
        if action.group != 10 {
            return;
        }
        let clear = match action.slot {
            20 | 148 => true,
            180 => self.synced.stance == 0,
            7 => part == 5 || (part == 0 && self.synced.stance == 0),
            _ => false,
        };
        if clear {
            self.synced.enraged = false;
            self.rage_buildup = 0;
            self.rage_timer = 0.;
            self.stream.body_dirty = true;
        }
    }

    // 933B30 computes the index in single precision *after* the hit and
    // truncates each addition before clamping it to the ETD threshold.
    fn rage_delta(&self, hp: u32, damage: u32, tail: bool) -> u16 {
        if self.synced.enraged || hp == 0 || self.synced.max_hp == 0 {
            return 0;
        }
        let index = ((1. - hp as f32 / self.synced.max_hp as f32) * 10.) as usize;
        let mul = RAGE_HP_MULTIPLIERS[index.min(9)];
        let scale = |amount: u32| ((amount as f32 * mul + 0.0001) as u16).min(RAGE_THRESHOLD);
        let gain = scale(damage);
        // 920104: 83/111 transfer the *processed* increment through
        // 68E08C/68E26C, then 24/110 call 933B30 on that increment.
        if tail { scale(u32::from(gain)) } else { gain }
    }

    fn next_hp(&self, damage: u32, tail: bool) -> u32 {
        let floor = self
            .action_hp_floor
            .max(u32::from(!self.lethal_permitted(tail)));
        let hp = self.synced.shared_hp;
        hp.saturating_sub(damage).max(floor.min(hp))
    }

    /// Remote tail packets carry the sum of the individually truncated gains.
    pub fn apply_shared_damage(
        &mut self,
        damage: u32,
        tail: bool,
        transferred: Option<u16>,
    ) -> u32 {
        if damage == 0 || !self.synced.hp_initialized || self.synced.max_hp == 0 || self.is_dead() {
            return self.synced.shared_hp;
        }
        let next = self.next_hp(damage, tail);
        self.synced.shared_hp = next;
        self.stream.body_dirty = true;
        if next == 0 {
            self.synced.death_triggered = true;
        } else if !self.synced.enraged {
            let delta = transferred.unwrap_or_else(|| self.rage_delta(next, damage, tail));
            self.rage_buildup = self.rage_buildup.saturating_add(delta);
            if self.rage_buildup >= RAGE_THRESHOLD {
                self.synced.enraged = true;
                self.rage_buildup = 0;
                self.rage_timer = RAGE_DURATION_FRAMES;
            }
        }
        next
    }

    /// Advance body timers. Only the body's authoritative controller expires `enraged` so remote
    /// peers never prematurely clear a replicated enraged state on the tick after receiving it.
    pub fn tick_timers(&mut self, dt: f32, body_is_local: bool) {
        if !dt.is_finite() || dt <= 0.0 {
            return;
        }
        self.stance_timer += dt;
        self.body_action_timer += dt;
        if self.synced.body_sync_ready {
            self.body_sync_timeout = (self.body_sync_timeout - dt).max(0.0);
        }
        if body_is_local && self.synced.enraged {
            if self.rage_timer <= 0.0 {
                // Only a legacy snapshot can lack a clock.
                self.rage_timer = RAGE_DURATION_FRAMES;
            }
            self.rage_timer -= dt;
            if self.rage_timer <= 0.0 {
                self.synced.enraged = false;
                self.rage_timer = 0.0;
                self.stream.body_dirty = true;
            }
        }
    }

    /// Map body's sync action (`1:50..92`) into its target real action (MH4U `0x76E374`).
    pub fn body_sync_target_for(slot: u8) -> Option<ActionId> {
        match slot {
            50..=55 => Some(ActionId::new(2, slot - 50)),
            60..=62 => Some(ActionId::new(7, slot)),
            63..=65 => Some(ActionId::new(1, slot - 54)), // 1:9..11
            66..=70 => Some(ActionId::new(7, slot - 1)),  // 7:65..69
            71..=73 => Some(ActionId::new(1, slot - 65)), // 1:6..8
            74..=83 => Some(ActionId::new(7, slot - 4)),  // 7:70..79
            84..=86 => Some(ActionId::new(1, slot - 81)), // 1:3..5
            87..=92 => Some(ActionId::new(7, slot - 7)),  // 7:80..85
            _ => None,
        }
    }

    /// Map body's synced action into tail's mirrored action (MH4U `0xFF5CD8`).
    pub fn tail_mirror_for(body_action: ActionId) -> Option<ActionId> {
        match (body_action.group, body_action.slot) {
            (2, 0..=5) => Some(body_action),
            (7, 60..=62) | (7, 65..=85) => Some(body_action),
            (1, 3..=5) => Some(body_action),
            (1, 6..=8) => Some(ActionId::new(1, body_action.slot - 3)),
            (1, 9..=11) => Some(ActionId::new(1, body_action.slot - 6)),
            _ => None,
        }
    }

    pub fn mirror_target(&self) -> Option<ActionId> {
        self.synced.body_sync_target.and_then(Self::tail_mirror_for)
    }

    pub fn mirror_confirmed(&self) -> bool {
        self.tail_actor != 0
            && self.synced.tail_sync_ack
            && self.synced.tail_ack_seq == self.synced.sync_seq
            && self.mirror_target() == Some(self.synced.tail_action)
    }
}

/// Game-thread destroy observer registered via `MonsterDefinition::on_destroy` (`0xC9D98`).
/// Releases every dynamic collision surface, mining node, meteor node, and encounter handle
/// on quest exit, abandon, cart, or despawn.
pub(crate) fn on_actor_destroyed(pair: &super::Pair, actor: u32) {
    let (was_body, was_tail, both_gone) = pair.encounter.with(|e| {
        let is_body = e.body_actor != 0 && e.body_actor == actor;
        let is_tail = e.tail_actor != 0 && e.tail_actor == actor;
        if is_body {
            e.body_actor = 0;
            e.synced.body_sync_ready = false;
            e.synced.body_sync_target = None;
        }
        if is_tail {
            e.tail_actor = 0;
            e.synced.tail_action = ActionId::new(0, 0);
            e.synced.tail_sync_ack = false;
            e.note_tail_ownership(false, None);
        }
        if is_body || is_tail {
            e.reactions = super::reaction::Reactions::EMPTY;
        }
        let gone = (is_body || is_tail) && e.body_actor == 0 && e.tail_actor == 0;
        if gone {
            *e = Encounter::empty();
        }
        (is_body, is_tail, gone)
    });
    if was_body {
        let rear = pair.encounter.with(|e| e.tail_actor);
        if rear != 0
            && let Some(mut child) = unsafe { MonsterContext::from_raw(rear) }
        {
            child.release_joint_parent(actor);
        }
        hyperbeam::reset_state(pair);
        meteors::teardown_without_actor(pair);
        mining::teardown(pair);
        surfaces::teardown_body(pair);
        body::reset_state(pair);
        heat::reset(pair);
    }
    if was_tail {
        surfaces::teardown_tail(pair);
        tail::reset_state(pair);
    }
    if both_gone {
        heat::reset(pair);
    }
}

pub(super) fn body_is_locally_owned(pair: &super::Pair) -> bool {
    let body_actor = pair.encounter.with(|e| e.body_actor);
    body_actor != 0
        && unsafe { MonsterContext::from_raw(body_actor) }.is_some_and(|ctx| ctx.locally_owned())
}

/// 76154 has not committed the transition yet. Only gate lethal actions
/// here. Damage settlement and HP mirroring run independently of requests.
pub unsafe extern "C" fn on_action_request(
    ctx: &mut MonsterContext<'_>,
    requested: ActionId,
    _mode: TransitionMode,
) -> ActionDecision {
    let pair = crate::pair(ctx);
    if requested.group == 11
        && !pair.encounter.with(|e| {
            e.synced.death_triggered || e.lethal_permitted(ctx.kind() != pair.assets.body)
        })
    {
        ActionDecision::Block
    } else {
        ActionDecision::Native
    }
}

/// Shared `DamageQueuedFn` bound to both `em096_00` and `em097_00`.
pub extern "C" fn on_damage_queued(ctx: &MonsterContext<'_>, _part: u8, amount: i32) {
    let pair = crate::pair(ctx);
    if amount <= 0 {
        return;
    }
    let is_body = ctx.kind() == pair.assets.body;
    let body_local = is_body || body_is_locally_owned(pair);
    let tail_ctrl = if is_body {
        None
    } else {
        ctx.network_controller()
    };
    let (hp, max) = ctx.health();
    let buffered_hp = pair.encounter.with(|e| {
        if !is_body {
            e.note_tail_ownership(true, tail_ctrl);
        }
        e.try_init_hp(hp, max);
        if !e.synced.hp_initialized {
            return None;
        }
        if body_local {
            let next_hp = e.apply_shared_damage(amount as u32, !is_body, None);
            let pending = if is_body {
                e.pending_body_dmg = e.pending_body_dmg.saturating_add(amount as u32);
                e.pending_body_dmg
            } else {
                e.pending_tail_dmg = e.pending_tail_dmg.saturating_add(amount as u32);
                e.pending_tail_dmg
            };
            // Pre-buffer the struck actor's HP so GU's end-of-frame damage drain lands on
            // `next_hp` without transiently hitting 0 HP when lethal_permitted() is false.
            Some(next_hp.saturating_add(pending))
        } else {
            // Split ownership: local peer owns tail while a remote peer owns body.
            // Replicate cumulative tail damage for this ownership stream to the body controller.
            let next = e.next_hp(e.pending_tail_dmg.saturating_add(amount as u32), true);
            e.synced.local_tail_rage =
                e.synced
                    .local_tail_rage
                    .wrapping_add(e.rage_delta(next, amount as u32, true));
            e.synced.local_tail_dmg_total =
                e.synced.local_tail_dmg_total.saturating_add(amount as u32);
            e.pending_tail_dmg = e.pending_tail_dmg.saturating_add(amount as u32);
            e.stream.tail_dirty = true;
            let hold_hp = if e.synced.death_triggered {
                0
            } else {
                e.synced.shared_hp.max(1)
            };
            Some(hold_hp.saturating_add(e.pending_tail_dmg))
        }
    });
    if let Some(target_hp) = buffered_hp
        && max > 0
        && let Some(mut mutable) = unsafe { MonsterContext::from_raw(ctx.actor_address()) }
    {
        mutable.set_health(target_hp);
    }
}

/// Attack rate bonus when enraged (`1.3x`, matching MH4U `ETD+0x200`).
pub extern "C" fn attack_rate_bonus(ctx: &MonsterContext<'_>) -> f32 {
    let pair = crate::pair(ctx);
    if pair.encounter.with(|e| e.synced.enraged) {
        ctx.attack_rate() * (RAGE_ATTACK_MUL - 1.0)
    } else {
        0.0
    }
}

/// Mirror shared HP and rage. Each actor owns its GU part and reward tables.
pub fn sync_actor_hp_and_rage(ctx: &mut MonsterContext<'_>, is_body: bool) {
    let pair = crate::pair(ctx);
    let (cur_hp, cur_max) = ctx.health();
    let is_local = ctx.locally_owned();
    let tail_ctrl = if is_body {
        None
    } else {
        ctx.network_controller()
    };
    let (hp_ready, shared_hp, enraged) = pair.encounter.with(|e| {
        if !is_body {
            e.note_tail_ownership(is_local, tail_ctrl);
        }
        e.try_init_hp(cur_hp, cur_max);
        if is_body
            && is_local
            && e.synced.hp_initialized
            && e.synced.shared_hp == 0
            && !e.synced.death_triggered
            && !e.lethal_permitted(false)
        {
            e.synced.shared_hp = 1;
            e.stream.body_dirty = true;
        }
        if is_body {
            e.pending_body_dmg = 0;
        } else {
            e.pending_tail_dmg = 0;
            if ctx.tail_detached() && !e.synced.tail_severed {
                e.synced.tail_severed = true;
                e.stream.tail_dirty = true;
                e.stream.body_dirty = true;
            }
        }
        (
            e.synced.hp_initialized,
            e.synced.shared_hp,
            e.synced.enraged,
        )
    });

    // Never overwrite HP before BOTH the shared pool AND this actor's own max_hp are initialized!
    if is_local {
        if hp_ready && cur_max > 0 && cur_hp != shared_hp {
            ctx.set_health(shared_hp);
        }
        if ctx.is_native_enraged() != enraged {
            ctx.set_native_enraged(enraged);
        }
    }
}

/// Transform a local point by a 4x4 column-major bone matrix.
pub fn transform_point(m: &[f32; 16], local: [f32; 3]) -> [f32; 3] {
    [
        m[12] + m[0] * local[0] + m[4] * local[1] + m[8] * local[2],
        m[13] + m[1] * local[0] + m[5] * local[1] + m[9] * local[2],
        m[14] + m[2] * local[0] + m[6] * local[1] + m[10] * local[2],
    ]
}

pub fn dist_sq(a: [f32; 3], b: [f32; 3]) -> f32 {
    let dx = a[0] - b[0];
    let dy = a[1] - b[1];
    let dz = a[2] - b[2];
    dx * dx + dy * dy + dz * dz
}

/// Only the controller of the acting body or tail can change the shared stage.
pub fn trigger_stage_break(ctx: &MonsterContext<'_>, id: u8) {
    if !ctx.locally_owned() || !(1..=3).contains(&id) {
        return;
    }
    let area = ctx.character().area();
    let target_area = if area != 0 { area } else { ARENA_AREA };
    if !stage::koware_is_broken(target_area, id) && !stage::koware_is_triggered(target_area, id) {
        stage::trigger_koware(target_area, id);
    }
}
