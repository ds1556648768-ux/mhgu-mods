//! Shared dual-entity encounter state between Dalamadur body (`em090_00`) and tail (`em091_00`).
//!
//! Mirrors MH4U `sEnemy` manager fields (`M+804..822`), stance machine (`S+457`),
//! shared HP pool & lethal permission (`773174` / `8A1FD0`), rage accumulation (`ETD+0x200`),
//! cross-entity action synchronization (`P+0` / `0xFF5CD8`), and sequenced CommonLarge network
//! replication (`mhgu::MonsterReplication`) across both entities including controller handoff.
use crate::{body, heat, hyperbeam, meteors, mining, port, surfaces, tail};
use mhgu_sdk::{
    monster::{
        ActionDecision, ActionId, TransitionMode,
        context::MonsterContext,
        network::{self, CheckedCodec, Words},
    },
    sound::Bank,
    stage,
    sync::Shared,
};

pub const ARENA_AREA: u8 = 1;
pub const RAGE_THRESHOLD: f32 = 450.0;
pub const RAGE_DURATION_FRAMES: f32 = 4200.0;
pub const RAGE_ATTACK_MUL: f32 = 1.3;
pub const RAGE_HP_MULTIPLIERS: [f32; 10] = [1.0, 3.0, 3.0, 2.0, 2.0, 3.5, 3.5, 5.0, 3.0, 5.0];
const NET_SNAPSHOT_INTERVAL: f32 = 30.0;

pub static SOUND_BODY: Bank = Bank::new(port::SOUND_BODY);
pub static SOUND_TAIL: Bank = Bank::new(port::SOUND_TAIL);

/// Directed stance transition target (`2:0..5`).
#[derive(Clone, Copy, PartialEq)]
pub struct StanceTransition {
    pub from: u8,
    pub to: u8,
    pub body_clips: &'static [u16],
    pub tail_clips: &'static [u16],
    pub meteor_mode: u8,
    pub meteor_duration: f32,
}

pub const STANCE_TRANSITIONS: [StanceTransition; 6] = [
    StanceTransition {
        from: 0,
        to: 1,
        body_clips: &[2, 3, 61],
        tail_clips: &[102, 103, 161],
        meteor_mode: 4,
        meteor_duration: 1680.0,
    },
    StanceTransition {
        from: 1,
        to: 2,
        body_clips: &[22, 62],
        tail_clips: &[122, 162],
        meteor_mode: 5,
        meteor_duration: 1440.0,
    },
    StanceTransition {
        from: 2,
        to: 0,
        body_clips: &[42, 63],
        tail_clips: &[142, 163],
        meteor_mode: 6,
        meteor_duration: 2580.0,
    },
    StanceTransition {
        from: 0,
        to: 2,
        body_clips: &[2, 3, 64],
        tail_clips: &[102, 103, 164],
        meteor_mode: 7,
        meteor_duration: 2460.0,
    },
    StanceTransition {
        from: 1,
        to: 0,
        body_clips: &[22, 65],
        tail_clips: &[122, 165],
        meteor_mode: 5,
        meteor_duration: 1380.0,
    },
    StanceTransition {
        from: 2,
        to: 1,
        body_clips: &[42, 66],
        tail_clips: &[142, 166],
        meteor_mode: 9,
        meteor_duration: 1560.0,
    },
];

/// Multi-segment lunge & hyperbeam poses (MH4U `0x770954`, `0x770EC0`, `0x7759E8`).
#[derive(Clone, Copy)]
pub struct ComboPose {
    pub position: [f32; 3],
    pub yaw: u16,
    pub is_beam: bool,
}

pub const COMBO_POSES: [ComboPose; 5] = [
    ComboPose { position: [8921.0, -14539.0, 1773.0], yaw: 49014, is_beam: false },
    ComboPose { position: [-1474.0, -14250.0, 11693.0], yaw: 31175, is_beam: false },
    ComboPose { position: [-9810.0, -14100.0, 4360.0], yaw: 18933, is_beam: false },
    ComboPose { position: [5224.0, -17332.0, -3455.0], yaw: 60111, is_beam: true },
    ComboPose { position: [-3321.0, -17949.0, 10261.0], yaw: 32258, is_beam: true },
];

/// Exact MH4U `7:80..85` combo sequences (sub-attack indices into `COMBO_POSES`).
pub const COMBO_SEQUENCES: [&[u8]; 6] = [
    &[2, 3, 4],       // 7:80
    &[2, 3, 0],       // 7:81
    &[1, 3, 0],       // 7:82
    &[2, 1, 2],       // 7:83
    &[2, 3, 4, 2],    // 7:84
    &[2, 4, 3, 2],    // 7:85
];

/// Exact MH4U `0x771E60` & `0x8A1604` source-stance mapping for lunges & single hyperbeams:
/// `65..=69` -> stance `2`, `70..=74` -> stance `0`, `75..=79` -> stance `1`.
pub const fn lunge_beam_src_stance(slot: u8) -> u8 {
    match slot {
        65..=69 => 2,
        70..=74 => 0,
        _ => 1,
    }
}

// A controller can leave and return while other controllers continue sending.
// Keep its receive watermark for the entire encounter, including while it is absent.
#[derive(Clone, Copy)]
struct TailStream {
    epoch: u32,
    seq: u16,
    applied: u32,
}

impl TailStream {
    const EMPTY: Self = Self { epoch: 0, seq: 0, applied: 0 };
}

#[derive(Clone, Copy)]
pub struct Encounter {
    pub body_actor: u32,
    pub tail_actor: u32,
    pub area: u8,
    pub hp_initialized: bool,
    pub max_hp: u32,
    pub shared_hp: u32,
    pub pending_body_dmg: u32,
    pub pending_tail_dmg: u32,
    /// Per-ownership-stream cumulative tail damage replicated to body controller.
    pub local_tail_dmg_total: u32,
    tail_streams: [TailStream; 16],
    last_tail_sender: Option<u8>,
    pub tail_was_local: bool,
    pub last_local_tail_controller: Option<u8>,
    pub tail_handoff_gen: u32,
    pub body_net_seq: u16,
    pub has_body_net_seq: bool,
    pub last_body_net_seq: u16,
    pub tail_net_seq: u16,
    pub min_hp_ratio: f32,
    pub stance: u8,
    pub stance_timer: f32,
    pub body_action: ActionId,
    pub body_action_timer: f32,
    pub tail_action: ActionId,
    pub body_clip: u16,
    pub body_sample: f32,
    pub tail_clip: u16,
    pub tail_sample: f32,
    /// `P+0` body-ready sync flag polled by tail `1:50..52` and EMC `6F(1)`.
    pub body_sync_ready: bool,
    pub body_sync_timeout: f32,
    pub body_sync_target: Option<ActionId>,
    pub sync_seq: u8,
    pub tail_sync_ack: bool,
    pub tail_ack_seq: u8,
    pub enraged: bool,
    pub rage_buildup: f32,
    pub rage_timer: f32,
    pub part_counts: [u8; 8],
    pub tail_severed: bool,
    pub death_triggered: bool,
    pub target_pos: [f32; 3],
    pub has_target: bool,
    pub body_net_dirty: bool,
    pub tail_net_dirty: bool,
    pub body_net_timer: f32,
    pub tail_net_timer: f32,
}

impl Encounter {
    pub const fn empty() -> Self {
        Self {
            body_actor: 0,
            tail_actor: 0,
            area: ARENA_AREA,
            hp_initialized: false,
            max_hp: 0,
            shared_hp: 0,
            pending_body_dmg: 0,
            pending_tail_dmg: 0,
            local_tail_dmg_total: 0,
            tail_streams: [TailStream::EMPTY; 16],
            last_tail_sender: None,
            tail_was_local: false,
            last_local_tail_controller: None,
            tail_handoff_gen: 0,
            body_net_seq: 0,
            has_body_net_seq: false,
            last_body_net_seq: 0,
            tail_net_seq: 0,
            min_hp_ratio: 0.0,
            stance: 0,
            stance_timer: 0.0,
            body_action: ActionId::new(0, 0),
            body_action_timer: 0.0,
            tail_action: ActionId::new(0, 0),
            body_clip: 0,
            body_sample: 0.0,
            tail_clip: 0,
            tail_sample: 0.0,
            body_sync_ready: false,
            body_sync_timeout: 0.0,
            body_sync_target: None,
            sync_seq: 0,
            tail_sync_ack: false,
            tail_ack_seq: 0,
            enraged: false,
            rage_buildup: 0.0,
            rage_timer: 0.0,
            part_counts: [0; 8],
            tail_severed: false,
            death_triggered: false,
            target_pos: [0.0; 3],
            has_target: false,
            body_net_dirty: false,
            tail_net_dirty: false,
            body_net_timer: 0.0,
            tail_net_timer: 0.0,
        }
    }

    /// Bind a newly created front body (`0x6FB14` — runs before GU initializes HP in `0xB8C54`).
    /// Preserves an already-created companion tail from the same quest when tail spawned first.
    pub fn on_body_created(&mut self, actor: u32, area: u8) {
        let keep_tail = self.body_actor == 0
            && !self.death_triggered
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
            && !self.death_triggered
            && self.body_actor != 0
            && self.body_actor != actor;
        if !keep_body {
            *self = Self::empty();
        }
        self.tail_actor = actor;
        self.tail_action = ActionId::new(0, 0);
        self.tail_was_local = false;
        self.last_local_tail_controller = None;
        self.local_tail_dmg_total = 0;
        if self.area == 0 || !keep_body {
            self.area = if area != 0 { area } else { ARENA_AREA };
        }
    }

    /// Track local ownership transitions on the tail so controller handoff begins a fresh
    /// damage replication stream instead of dropping the new controller's opening hits.
    pub fn note_tail_ownership(&mut self, is_local: bool, controller: Option<u8>) {
        let ctrl_changed = is_local
            && controller.is_some()
            && self.last_local_tail_controller.is_some()
            && self.last_local_tail_controller != controller;
        if controller.is_some() && controller != self.last_tail_sender {
            // Observing a handoff closes the old tenure even if all packets
            // from the intervening controller are lost.
            self.last_tail_sender = None;
        }
        if (is_local && !self.tail_was_local) || ctrl_changed {
            self.tail_was_local = true;
            self.last_local_tail_controller = controller;
            self.local_tail_dmg_total = 0;
            self.tail_net_seq = 0;
            let previous = self.tail_streams[usize::from(controller.unwrap_or(0) & 15)].epoch;
            self.tail_handoff_gen = self.tail_handoff_gen.max(previous) + 1;
            self.tail_net_dirty = true;
        } else if is_local {
            if controller.is_some() {
                self.last_local_tail_controller = controller;
            }
        } else if self.tail_was_local {
            self.tail_was_local = false;
        }
    }

    /// Latch the shared HP pool once GU (`0xB8C54`) has populated non-zero `(hp, max_hp)`.
    pub fn try_init_hp(&mut self, hp: u32, max_hp: u32) -> bool {
        if !self.hp_initialized && max_hp > 0 && hp > 0 {
            self.max_hp = max_hp;
            self.shared_hp = hp.min(max_hp);
            self.hp_initialized = true;
            self.body_net_dirty = true;
            true
        } else {
            false
        }
    }

    pub fn is_dead(&self) -> bool {
        self.death_triggered || (self.hp_initialized && self.shared_hp == 0)
    }

    pub fn hp_ratio(&self) -> f32 {
        if !self.hp_initialized || self.max_hp == 0 {
            1.0
        } else {
            self.shared_hp as f32 / self.max_hp as f32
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
        let area = if self.area != 0 { self.area } else { ARENA_AREA };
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

    /// Exact MH4U `0x773174` lethal gate: Dalamadur can ONLY die in stance 2 after all 3 stage breaks.
    pub fn lethal_permitted(&self) -> bool {
        self.stance == 2 && self.stage_progress() == 3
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
        if self.stance != clamped {
            self.stance = clamped;
            self.stance_timer = 0.0;
            self.body_net_dirty = true;
        }
    }

    pub fn stance_timer_exceeded(&self) -> bool {
        let limit = if self.stance == 0 { 2700.0 } else { 5400.0 };
        self.stance_timer >= limit
    }

    /// Apply damage from either body or tail into the shared HP pool, respecting
    /// phase HP floors (`min_hp_ratio`) and the stance-2 / stage-3 lethal gate.
    pub fn apply_shared_damage(&mut self, amount: i32) -> u32 {
        if amount <= 0 || !self.hp_initialized || self.max_hp == 0 {
            return self.shared_hp;
        }
        let dmg = amount as u32;
        let floor_by_ratio = if self.min_hp_ratio > 0.0 {
            ((self.max_hp as f32) * self.min_hp_ratio) as u32
        } else {
            0
        };
        let min_hp = if self.lethal_permitted() {
            floor_by_ratio
        } else {
            floor_by_ratio.max(1)
        };
        let next = self.shared_hp.saturating_sub(dmg).max(min_hp);
        if next != self.shared_hp {
            self.shared_hp = next;
            self.body_net_dirty = true;
        }

        // Accumulate rage from both body and tail hits (MH4U M+820 + ETD+0x200).
        if !self.enraged && next > 0 {
            let lost_decile = (10u64.saturating_sub(
                10 * u64::from(next.min(self.max_hp)) / u64::from(self.max_hp.max(1)),
            )) as usize;
            let mul = RAGE_HP_MULTIPLIERS[lost_decile.min(9)];
            self.rage_buildup += (amount as f32) * mul;
            if self.rage_buildup >= RAGE_THRESHOLD {
                self.enraged = true;
                self.rage_buildup = 0.0;
                self.rage_timer = RAGE_DURATION_FRAMES;
                self.body_net_dirty = true;
            }
        }

        if next == 0 && self.lethal_permitted() {
            self.death_triggered = true;
            self.body_net_dirty = true;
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
        if self.body_sync_ready {
            self.body_sync_timeout = (self.body_sync_timeout - dt).max(0.0);
        }
        if body_is_local && self.enraged {
            if self.rage_timer <= 0.0 {
                // Handoff while already enraged: start a safe remaining window instead of instant drop.
                self.rage_timer = RAGE_DURATION_FRAMES * 0.5;
            }
            self.rage_timer -= dt;
            if self.rage_timer <= 0.0 {
                self.enraged = false;
                self.rage_timer = 0.0;
                self.body_net_dirty = true;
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

    fn next_body_seq(&mut self) -> u16 {
        let mut next = self.body_net_seq.wrapping_add(1);
        if next == 0 {
            next = 1;
        }
        self.body_net_seq = next;
        self.has_body_net_seq = true;
        self.last_body_net_seq = next;
        next
    }

    fn next_tail_seq(&mut self) -> u16 {
        let mut next = self.tail_net_seq.wrapping_add(1);
        if next == 0 {
            next = 1;
        }
        self.tail_net_seq = next;
        next
    }

    fn pack_body_words_sequenced(&mut self) -> Words {
        let seq = self.next_body_seq();
        let mut word2 = u32::from(self.stance & 3);
        if self.enraged {
            word2 |= 1 << 2;
        }
        if self.body_sync_ready {
            word2 |= 1 << 3;
        }
        if self.tail_severed {
            word2 |= 1 << 4;
        }
        if self.death_triggered {
            word2 |= 1 << 5;
        }
        if self.hp_initialized {
            word2 |= 1 << 6;
        }
        if let Some(target) = self.body_sync_target {
            word2 |= 1 << 7;
            word2 |= u32::from(target.group & 0x0F) << 8;
            word2 |= u32::from(target.slot & 0x7F) << 12;
        }
        word2 |= u32::from(self.sync_seq & 0x1F) << 19;
        word2 |= u32::from(seq & 0xFF) << 24;

        let mut word3 = u32::from(seq >> 8) << 24;
        for (i, &c) in self.part_counts.iter().enumerate() {
            word3 |= u32::from(c.min(7)) << (3 * i);
        }
        [self.shared_hp, self.max_hp, word2, word3]
    }

    fn apply_body_words(&mut self, words: &Words) -> bool {
        let word2 = words[2];
        let word3 = words[3];
        let seq = ((word2 >> 24) as u16) | (((word3 >> 24) as u16) << 8);
        if seq == 0 {
            return false;
        }
        if self.has_body_net_seq {
            let delta = seq.wrapping_sub(self.last_body_net_seq) as i16;
            if delta <= 0 {
                return false;
            }
        }
        self.has_body_net_seq = true;
        self.last_body_net_seq = seq;
        self.body_net_seq = seq;

        if (word2 & (1 << 6)) != 0 && words[1] > 0 {
            self.hp_initialized = true;
            self.max_hp = words[1];
            self.shared_hp = words[0].min(words[1]);
        }
        self.stance = ((word2 & 3) as u8).min(2);
        self.enraged = (word2 & (1 << 2)) != 0;
        self.body_sync_ready = (word2 & (1 << 3)) != 0;
        if (word2 & (1 << 4)) != 0 {
            self.tail_severed = true;
        }
        if (word2 & (1 << 5)) != 0 {
            self.death_triggered = true;
        }
        self.body_sync_target = if (word2 & (1 << 7)) != 0 {
            Some(ActionId::new(
                ((word2 >> 8) & 0x0F) as u8,
                ((word2 >> 12) & 0x7F) as u8,
            ))
        } else {
            None
        };
        let sync_seq = ((word2 >> 19) & 0x1F) as u8;
        if sync_seq != self.sync_seq {
            self.sync_seq = sync_seq;
            self.tail_sync_ack = false;
        }
        for i in 0..8 {
            let c = ((word3 >> (3 * i)) & 0x7) as u8;
            if c > self.part_counts[i] {
                self.part_counts[i] = c;
            }
        }
        true
    }

    fn pack_tail_words_sequenced(&mut self, controller: u8) -> Words {
        let seq = self.next_tail_seq();
        // Preserve the controller nibble and low epoch bits. Use the two spare
        // high bytes for a 20-bit ownership epoch instead of recycling after 15.
        let epoch = self.tail_handoff_gen;
        let mut word1 = u32::from(self.tail_action.group) | (u32::from(self.tail_action.slot) << 8);
        if self.tail_sync_ack {
            word1 |= 1 << 16;
        }
        if self.tail_severed {
            word1 |= 1 << 17;
        }
        word1 |= u32::from(self.tail_ack_seq & 0x1F) << 24;
        let word2 = u32::from(self.part_counts[5])
            | (u32::from(self.part_counts[6]) << 8)
            | (u32::from(self.part_counts[7]) << 16)
            | ((epoch >> 12) << 24);
        let word3 = u32::from(seq) | (u32::from(controller & 15) << 16) | (epoch << 20);
        [self.local_tail_dmg_total, word1, word2, word3]
    }

    fn apply_tail_words(
        &mut self,
        words: &Words,
        expected_controller: Option<u8>,
        body_is_local: bool,
    ) -> bool {
        let seq = words[3] as u16;
        let sender = ((words[3] >> 16) & 15) as u8;
        let epoch = (words[3] >> 20) | ((words[2] >> 24) << 12);
        if seq == 0 || epoch == 0 || expected_controller != Some(sender) {
            return false;
        }
        let stream = &mut self.tail_streams[usize::from(sender)];
        if epoch < stream.epoch {
            return false;
        }
        if epoch == stream.epoch {
            // On a return to this sender, even a delayed previously unseen
            // sequence from its old tenure must not open the new stream.
            if self.last_tail_sender != Some(sender) || seq.wrapping_sub(stream.seq) as i16 <= 0 {
                return false;
            }
        } else {
            stream.epoch = epoch;
            stream.applied = 0;
        }
        self.last_tail_sender = Some(sender);
        stream.seq = seq;
        let delta = words[0].saturating_sub(stream.applied);
        stream.applied = stream.applied.max(words[0]);
        if delta > 0 && body_is_local && self.hp_initialized {
            self.apply_shared_damage(delta.min(i32::MAX as u32) as i32);
        }
        let word1 = words[1];
        self.tail_action = ActionId::new((word1 & 0xFF) as u8, ((word1 >> 8) & 0xFF) as u8);
        let ack_seq = ((word1 >> 24) & 0x1F) as u8;
        if (word1 & (1 << 16)) != 0 && ack_seq == (self.sync_seq & 0x1F) {
            self.tail_sync_ack = true;
            self.tail_ack_seq = ack_seq;
        }
        if (word1 & (1 << 17)) != 0 {
            self.tail_severed = true;
        }
        let word2 = words[2];
        for (idx, shift) in [(5usize, 0u32), (6, 8), (7, 16)] {
            let c = ((word2 >> shift) & 0xFF) as u8;
            if c > self.part_counts[idx] {
                self.part_counts[idx] = c;
                self.body_net_dirty = true;
            }
        }
        true
    }
}

pub static ENCOUNTER: Shared<Encounter> = Shared::new(Encounter::empty());

/// Game-thread destroy observer subscribed to `mhgu::MonsterDestroyV1` (`0xC9D98`).
/// Releases every dynamic collision surface, mining node, meteor node, and encounter handle
/// on quest exit, abandon, cart, or despawn.
pub extern "C" fn on_actor_destroyed(actor: u32) {
    let (was_body, was_tail, both_gone) = ENCOUNTER.with(|e| {
        let is_body = e.body_actor != 0 && e.body_actor == actor;
        let is_tail = e.tail_actor != 0 && e.tail_actor == actor;
        if is_body {
            e.body_actor = 0;
            e.body_sync_ready = false;
            e.body_sync_target = None;
        }
        if is_tail {
            e.tail_actor = 0;
            e.tail_action = ActionId::new(0, 0);
            e.tail_sync_ack = false;
            e.tail_was_local = false;
        }
        let gone = (is_body || is_tail) && e.body_actor == 0 && e.tail_actor == 0;
        if gone {
            *e = Encounter::empty();
        }
        (is_body, is_tail, gone)
    });
    if was_body {
        let rear = ENCOUNTER.with(|e| e.tail_actor);
        if rear != 0 && let Some(mut child) = unsafe { MonsterContext::from_raw(rear) } {
            child.release_joint_parent(actor);
        }
        hyperbeam::reset_state();
        meteors::teardown_without_actor();
        mining::teardown();
        surfaces::teardown_body();
        body::reset_state();
        heat::reset();
    }
    if was_tail {
        surfaces::teardown_tail();
        tail::reset_state();
    }
    if both_gone {
        heat::reset();
    }
}

fn body_is_locally_owned() -> bool {
    let body_actor = ENCOUNTER.with(|e| e.body_actor);
    body_actor != 0
        && unsafe { MonsterContext::from_raw(body_actor) }.is_some_and(|ctx| ctx.locally_owned())
}

/// 76154 has not committed the transition yet. Only gate lethal actions
/// here. Damage settlement and HP mirroring run independently of requests.
pub unsafe extern "C" fn on_action_request(
    _ctx: &mut MonsterContext<'_>,
    requested: ActionId,
    _mode: TransitionMode,
) -> ActionDecision {
    if requested.group == 11 && !ENCOUNTER.with(|e| e.lethal_permitted()) {
        ActionDecision::Block
    } else {
        ActionDecision::Native
    }
}

/// Shared `DamageQueuedFn` bound to both `em090_00` and `em091_00`.
pub extern "C" fn on_damage_queued(ctx: &MonsterContext<'_>, _part: u8, amount: i32) {
    if amount <= 0 {
        return;
    }
    let is_body = ctx.kind() == port::SPECIES_BODY;
    let body_local = is_body || body_is_locally_owned();
    let tail_ctrl = if is_body { None } else { ctx.network_controller() };
    let (hp, max) = ctx.health();
    let buffered_hp = ENCOUNTER.with(|e| {
        if !is_body {
            e.note_tail_ownership(ctx.locally_owned(), tail_ctrl);
        }
        e.try_init_hp(hp, max);
        if !e.hp_initialized {
            return None;
        }
        if body_local {
            let next_hp = e.apply_shared_damage(amount);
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
            e.local_tail_dmg_total = e.local_tail_dmg_total.saturating_add(amount as u32);
            e.pending_tail_dmg = e.pending_tail_dmg.saturating_add(amount as u32);
            e.tail_net_dirty = true;
            let hold_hp = if e.death_triggered {
                0
            } else {
                e.shared_hp.max(1)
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
    if ENCOUNTER.with(|e| e.enraged) {
        ctx.attack_rate() * (RAGE_ATTACK_MUL - 1.0)
    } else {
        0.0
    }
}

/// Sync live HP initialization, part counts, rage byte, and cross-entity HP mirror.
pub fn sync_actor_parts_and_hp(ctx: &mut MonsterContext<'_>, is_body: bool) {
    let (cur_hp, cur_max) = ctx.health();
    let is_local = ctx.locally_owned();
    let tail_ctrl = if is_body { None } else { ctx.network_controller() };
    let (hp_ready, shared_hp, enraged, part_snapshot) = ENCOUNTER.with(|e| {
        if !is_body {
            e.note_tail_ownership(is_local, tail_ctrl);
        }
        e.try_init_hp(cur_hp, cur_max);
        if is_body && is_local && e.hp_initialized && e.shared_hp == 0 && !e.lethal_permitted() {
            e.shared_hp = 1;
            e.body_net_dirty = true;
        }
        if is_body {
            e.pending_body_dmg = 0;
            for p in 0..5usize {
                let c = ctx.part_break_state(p as u8);
                if c > e.part_counts[p] {
                    e.part_counts[p] = c;
                    e.body_net_dirty = true;
                }
            }
        } else {
            e.pending_tail_dmg = 0;
            for p in 5..8usize {
                let c = ctx.part_break_state(p as u8);
                if c > e.part_counts[p] {
                    e.part_counts[p] = c;
                    e.tail_net_dirty = true;
                    e.body_net_dirty = true;
                }
            }
            if ctx.tail_detached() && !e.tail_severed {
                e.tail_severed = true;
                e.tail_net_dirty = true;
                e.body_net_dirty = true;
            }
        }
        (e.hp_initialized, e.shared_hp, e.enraged, e.part_counts)
    });

    // Never overwrite HP before BOTH the shared pool AND this actor's own max_hp are initialized!
    if is_local {
        if hp_ready && cur_max > 0 && cur_hp != shared_hp {
            ctx.set_health(shared_hp);
        }
        if ctx.is_native_enraged() != enraged {
            ctx.set_native_enraged(enraged);
        }
        for (p, &count) in part_snapshot.iter().enumerate() {
            if ctx.part_break_state(p as u8) < count {
                ctx.set_part_break_state(p as u8, count);
            }
        }
    }
}

/// CommonLarge replication codec for Dalamadur front body (`em090_00`).
pub static BODY_CODEC: CheckedCodec = CheckedCodec {
    pack: pack_body_action,
    unpack: unpack_body_action,
    snapshot: Some(receive_body_snapshot),
};

/// CommonLarge replication codec for Dalamadur rear/tail (`em091_00`).
pub static TAIL_CODEC: CheckedCodec = CheckedCodec {
    pack: pack_tail_action,
    unpack: unpack_tail_action,
    snapshot: Some(receive_tail_snapshot),
};

extern "C" fn pack_body_action(_ctx: &MonsterContext<'_>, _action: ActionId, words: &mut Words) {
    *words = ENCOUNTER.with(|e| e.pack_body_words_sequenced());
}

extern "C" fn unpack_body_action(_ctx: &MonsterContext<'_>, action: ActionId, words: &Words) -> bool {
    let accepted = ENCOUNTER.with(|e| {
        if !e.apply_body_words(words) {
            return false;
        }
        e.body_action = action;
        true
    });
    if accepted {
        body::on_remote_action_change(action);
    }
    accepted
}

extern "C" fn receive_body_snapshot(_ctx: &MonsterContext<'_>, words: &Words) {
    ENCOUNTER.with(|e| e.apply_body_words(words));
}

extern "C" fn pack_tail_action(ctx: &MonsterContext<'_>, _action: ActionId, words: &mut Words) {
    let ctrl_opt = ctx.network_controller();
    let ctrl = ctrl_opt.unwrap_or(0);
    *words = ENCOUNTER.with(|e| {
        e.note_tail_ownership(ctx.locally_owned(), ctrl_opt);
        e.pack_tail_words_sequenced(ctrl)
    });
}

extern "C" fn unpack_tail_action(ctx: &MonsterContext<'_>, action: ActionId, words: &Words) -> bool {
    let body_local = body_is_locally_owned();
    let expected_ctrl = ctx.network_controller();
    let accepted = ENCOUNTER.with(|e| {
        if !e.apply_tail_words(words, expected_ctrl, body_local) {
            return false;
        }
        // GU packs the requested action before the local tail's next tick.
        e.tail_action = action;
        true
    });
    if accepted {
        tail::on_remote_action_change(action);
    }
    accepted
}

extern "C" fn receive_tail_snapshot(ctx: &MonsterContext<'_>, words: &Words) {
    let body_local = body_is_locally_owned();
    let expected_ctrl = ctx.network_controller();
    ENCOUNTER.with(|e| e.apply_tail_words(words, expected_ctrl, body_local));
}

/// Publish body encounter snapshots immediately on state changes or periodically on multiplayer.
pub fn flush_body_network(ctx: &MonsterContext<'_>, dt: f32) {
    if !ctx.locally_owned() {
        return;
    }
    let words = ENCOUNTER.with(|e| {
        if !e.hp_initialized {
            return None;
        }
        e.body_net_timer += dt;
        if e.body_net_dirty || e.body_net_timer >= NET_SNAPSHOT_INTERVAL {
            e.body_net_dirty = false;
            e.body_net_timer = 0.0;
            Some(e.pack_body_words_sequenced())
        } else {
            None
        }
    });
    if let Some(words) = words {
        let _ = network::send(ctx, &words);
    }
}

/// Publish tail state/damage/ack snapshots immediately on state changes or periodically.
pub fn flush_tail_network(ctx: &MonsterContext<'_>, dt: f32) {
    if !ctx.locally_owned() {
        return;
    }
    let ctrl_opt = ctx.network_controller();
    let ctrl = ctrl_opt.unwrap_or(0);
    let words = ENCOUNTER.with(|e| {
        e.note_tail_ownership(true, ctrl_opt);
        e.tail_net_timer += dt;
        if e.tail_net_dirty || e.tail_net_timer >= NET_SNAPSHOT_INTERVAL {
            e.tail_net_dirty = false;
            e.tail_net_timer = 0.0;
            Some(e.pack_tail_words_sequenced(ctrl))
        } else {
            None
        }
    });
    if let Some(words) = words {
        let _ = network::send(ctx, &words);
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

/// Transform a local direction vector by the upper-left 3x3 of a column-major matrix.
pub fn transform_dir(m: &[f32; 16], dir: [f32; 3]) -> [f32; 3] {
    [
        m[0] * dir[0] + m[4] * dir[1] + m[8] * dir[2],
        m[1] * dir[0] + m[5] * dir[1] + m[9] * dir[2],
        m[2] * dir[0] + m[6] * dir[1] + m[10] * dir[2],
    ]
}

pub fn dist_sq(a: [f32; 3], b: [f32; 3]) -> f32 {
    let dx = a[0] - b[0];
    let dy = a[1] - b[1];
    let dz = a[2] - b[2];
    dx * dx + dy * dy + dz * dz
}

/// Trigger one of Speartip Crag's 3 destructibles (`id = 1..=3`) using native `sStage` state only.
pub fn trigger_stage_break(area: u8, id: u8) -> bool {
    if !(1..=3).contains(&id) {
        return false;
    }
    let target_area = if area != 0 { area } else { ARENA_AREA };
    if stage::koware_is_broken(target_area, id) || stage::koware_is_triggered(target_area, id) {
        return true;
    }
    stage::trigger_koware(target_area, id)
}
