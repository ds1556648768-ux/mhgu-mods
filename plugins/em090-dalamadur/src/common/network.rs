//! The body owns shared HP and the stance. The tail can have a different
//! controller, so its damage, acknowledgement and sequence travel separately.
use super::{
    body,
    encounter::{Encounter, SYNC_WAIT, body_is_locally_owned},
    tail,
};
use crate::shah::overheat;
use mhgu_sdk::monster::{
    ActionId,
    context::MonsterContext,
    network::{self, CheckedCodec, Words},
};

const NET_SNAPSHOT_INTERVAL: f32 = 30.0;
// Four native words. Preserve both sequence bytes and the full 20-bit
// controller epoch. Large custom HP pools fall back to full-width HP.
const HP_BITS: u32 = 19;
const HP_MASK: u32 = (1 << HP_BITS) - 1;
const BODY_EXT: u32 = 1 << 23;
const TAIL_EXT: u32 = 1 << 31;

#[derive(Clone, Copy)]
pub(crate) struct Synced {
    pub hp_initialized: bool,
    pub shared_hp: u32,
    pub max_hp: u32,
    pub stance: u8,
    pub heat: overheat::Heat,
    pub enraged: bool,
    pub death_triggered: bool,
    // P+0 is polled by tail 1:50..52 and EMC 6F(1).
    pub body_sync_ready: bool,
    pub body_sync_target: Option<ActionId>,
    pub sync_seq: u8,
    pub tail_severed: bool,

    // The tail acknowledges a body command and reports cumulative damage.
    pub tail_action: ActionId,
    pub tail_sync_ack: bool,
    pub tail_ack_seq: u8,
    pub local_tail_dmg_total: u32,
    pub local_tail_rage: u16,
    pub local_tail_mount: u16,
}

impl Synced {
    pub const EMPTY: Self = Self {
        hp_initialized: false,
        shared_hp: 0,
        max_hp: 0,
        stance: 0,
        heat: overheat::Heat::EMPTY,
        enraged: false,
        death_triggered: false,
        body_sync_ready: false,
        body_sync_target: None,
        sync_seq: 0,
        tail_severed: false,
        tail_action: ActionId::new(0, 0),
        tail_sync_ack: false,
        tail_ack_seq: 0,
        local_tail_dmg_total: 0,
        local_tail_rage: 0,
        local_tail_mount: 0,
    };
}

// A controller can leave and return while other controllers continue sending.
// Keep its receive watermark for the entire encounter, including while it is absent.
#[derive(Clone, Copy)]
struct TailStream {
    epoch: u32,
    seq: u16,
    applied: u32,
    rage: u16,
    mount: u16,
}

impl TailStream {
    const EMPTY: Self = Self {
        epoch: 0,
        seq: 0,
        applied: 0,
        rage: 0,
        mount: 0,
    };
}

#[derive(Clone, Copy)]
pub(crate) struct Stream {
    body_seq: u16,
    pub body_dirty: bool,
    body_timer: f32,
    tail_seq: u16,
    pub tail_dirty: bool,
    tail_timer: f32,
    tail_streams: [TailStream; 16],
    last_tail_sender: Option<u8>,
    tail_was_local: bool,
    last_local_tail_controller: Option<u8>,
    tail_handoff_gen: u32,
}

impl Stream {
    pub const EMPTY: Self = Self {
        body_seq: 0,
        body_dirty: false,
        body_timer: 0.0,
        tail_seq: 0,
        tail_dirty: false,
        tail_timer: 0.0,
        tail_streams: [TailStream::EMPTY; 16],
        last_tail_sender: None,
        tail_was_local: false,
        last_local_tail_controller: None,
        tail_handoff_gen: 0,
    };
}

// Both packet formats reserve sequence zero for an uninitialized stream.
fn next_seq(seq: &mut u16) -> u16 {
    *seq = seq.wrapping_add(1).max(1);
    *seq
}

impl Encounter {
    pub(super) fn reset_tail_sender(&mut self) {
        self.stream.tail_was_local = false;
        self.stream.last_local_tail_controller = None;
        self.synced.local_tail_dmg_total = 0;
        self.synced.local_tail_rage = 0;
        self.synced.local_tail_mount = 0;
        self.reactions.sent[1] = 0;
    }

    /// Track local ownership transitions on the tail so controller handoff begins a fresh
    /// damage replication stream instead of dropping the new controller's opening hits.
    pub fn note_tail_ownership(&mut self, is_local: bool, controller: Option<u8>) {
        let ctrl_changed = is_local
            && controller.is_some()
            && self.stream.last_local_tail_controller.is_some()
            && self.stream.last_local_tail_controller != controller;
        if controller.is_some() && controller != self.stream.last_tail_sender {
            // Observing a handoff closes the old tenure even if all packets
            // from the intervening controller are lost.
            self.stream.last_tail_sender = None;
        }
        if (is_local && !self.stream.tail_was_local) || ctrl_changed {
            self.stream.tail_was_local = true;
            self.stream.last_local_tail_controller = controller;
            self.synced.local_tail_dmg_total = 0;
            self.synced.local_tail_rage = 0;
            self.synced.local_tail_mount = 0;
            self.reactions.sent[1] = 0;
            self.stream.tail_seq = 0;
            let previous =
                self.stream.tail_streams[usize::from(controller.unwrap_or(0) & 15)].epoch;
            self.stream.tail_handoff_gen = self.stream.tail_handoff_gen.max(previous) + 1;
            self.stream.tail_dirty = true;
        } else if is_local {
            if controller.is_some() {
                self.stream.last_local_tail_controller = controller;
            }
        } else if self.stream.tail_was_local {
            self.stream.tail_was_local = false;
        }
    }

    fn pack_body_words_sequenced(&mut self, shah: bool) -> Words {
        let seq = next_seq(&mut self.stream.body_seq);
        let mut word2 = u32::from(self.synced.stance & 3);
        if self.synced.enraged {
            word2 |= 1 << 2;
        }
        if self.synced.body_sync_ready {
            word2 |= 1 << 3;
        }
        if self.synced.tail_severed {
            word2 |= 1 << 4;
        }
        if self.synced.death_triggered {
            word2 |= 1 << 5;
        }
        if self.synced.hp_initialized {
            word2 |= 1 << 6;
        }
        if let Some(target) = self.synced.body_sync_target {
            word2 |= 1 << 7;
            word2 |= u32::from(target.group & 0x0F) << 8;
            word2 |= u32::from(target.slot & 0x7F) << 12;
        }
        word2 |= u32::from(self.synced.sync_seq & 0x1F) << 19;
        word2 |= u32::from(seq & 0xFF) << 24;

        // GU sends each actor's part progress. Retain the sequence bytes in place.
        let mut word3 = u32::from(seq >> 8) << 24;
        if shah {
            word3 |= self.synced.heat.pack();
        }
        let mut hp = self.synced.shared_hp;
        let mut max = self.synced.max_hp;
        if self.synced.max_hp <= HP_MASK {
            word3 |= BODY_EXT;
            let rage = if self.synced.enraged {
                (self.rage_timer as u32).max(1)
            } else {
                u32::from(self.rage_buildup)
            };
            hp |= rage << HP_BITS;
            // The two 19-bit HP fields leave thirteen bits each. Preserve
            // the 9-bit gauge and split the 9-bit reaction across words 1/3.
            let event = u32::from(self.reactions.sent[0]);
            max |= u32::from(self.reactions.meter.min(511)) << HP_BITS | (event & 15) << 28;
            word3 |= (event >> 4) << 18;
        }
        [hp, max, word2, word3]
    }

    fn apply_body_words(&mut self, words: &Words, shah: bool) -> bool {
        let word2 = words[2];
        let word3 = words[3];
        let seq = ((word2 >> 24) as u16) | (((word3 >> 24) as u16) << 8);
        if seq == 0
            || (self.stream.body_seq != 0 && seq.wrapping_sub(self.stream.body_seq) as i16 <= 0)
        {
            return false;
        }
        self.stream.body_seq = seq;
        if shah {
            self.synced.heat = overheat::Heat::unpack(word3);
        }

        let extended = word3 & BODY_EXT != 0;
        let enraged = word2 & 4 != 0;
        let rage = if extended { words[0] >> HP_BITS } else { 0 };
        self.rage_buildup = if enraged {
            0
        } else {
            (rage as u16).min(super::encounter::RAGE_THRESHOLD - 1)
        };
        self.rage_timer = if enraged {
            (rage as f32).min(super::encounter::RAGE_DURATION_FRAMES)
        } else {
            0.
        };
        let max = if extended {
            words[1] & HP_MASK
        } else {
            words[1]
        };
        if extended {
            self.reactions.meter = ((words[1] >> HP_BITS) & 511) as u16;
            self.reactions.restore_meter = true;
            let event = ((words[1] >> 28) | ((word3 >> 18) & 31) << 4) as u16;
            let local = self.tail_actor != 0
                && unsafe { MonsterContext::from_raw(self.tail_actor) }
                    .is_some_and(|ctx| ctx.locally_owned());
            self.reactions.receive(0, event, local);
            self.reactions.sent[0] = event;
        }
        if (word2 & (1 << 6)) != 0 && max > 0 {
            self.synced.hp_initialized = true;
            self.synced.max_hp = max;
            self.synced.shared_hp = (if extended {
                words[0] & HP_MASK
            } else {
                words[0]
            })
            .min(max);
        }
        self.set_stance((word2 & 3) as u8);
        self.synced.enraged = (word2 & (1 << 2)) != 0;
        self.synced.body_sync_ready = (word2 & (1 << 3)) != 0;
        if (word2 & (1 << 4)) != 0 {
            self.synced.tail_severed = true;
        }
        if (word2 & (1 << 5)) != 0 {
            self.synced.death_triggered = true;
        }
        self.synced.body_sync_target = if (word2 & (1 << 7)) != 0 {
            Some(ActionId::new(
                ((word2 >> 8) & 0x0F) as u8,
                ((word2 >> 12) & 0x7F) as u8,
            ))
        } else {
            None
        };
        let sync_seq = ((word2 >> 19) & 0x1F) as u8;
        if sync_seq != self.synced.sync_seq {
            self.synced.sync_seq = sync_seq;
            self.synced.tail_sync_ack = false;
            self.body_sync_timeout = SYNC_WAIT;
        }
        true
    }

    fn pack_tail_words_sequenced(&mut self, controller: u8) -> Words {
        let seq = next_seq(&mut self.stream.tail_seq);
        // Preserve the controller nibble and low epoch bits. Use the two spare
        // high bytes for a 20-bit ownership epoch instead of recycling after 15.
        let epoch = self.stream.tail_handoff_gen;
        let mut word1 = u32::from(self.synced.tail_action.group)
            | (u32::from(self.synced.tail_action.slot) << 8);
        if self.synced.tail_sync_ack {
            word1 |= 1 << 16;
        }
        if self.synced.tail_severed {
            word1 |= 1 << 17;
        }
        word1 |= u32::from(self.synced.tail_ack_seq & 0x1F) << 24;
        // GU uses groups 0..=14 here. Preserve the slot, ack, controller,
        // sequence and epoch while carrying two wrapping dose counters.
        let event = u32::from(self.reactions.sent[1]);
        let mount = u32::from(self.synced.local_tail_mount & 0x7ff);
        word1 = (word1 & !0xf0)
            | TAIL_EXT
            | ((event & 63) << 18)
            | ((event & 0xc0) << 23)
            | ((event & 0x100) >> 1)
            | ((mount >> 8) << 4);
        let word2 =
            ((epoch >> 12) << 24) | u32::from(self.synced.local_tail_rage) | ((mount & 255) << 16);
        let word3 = u32::from(seq) | (u32::from(controller & 15) << 16) | (epoch << 20);
        [self.synced.local_tail_dmg_total, word1, word2, word3]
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
        let stream = &mut self.stream.tail_streams[usize::from(sender)];
        if epoch < stream.epoch {
            return false;
        }
        if epoch == stream.epoch {
            // On a return to this sender, even a delayed previously unseen
            // sequence from its old tenure must not open the new stream.
            if self.stream.last_tail_sender != Some(sender)
                || seq.wrapping_sub(stream.seq) as i16 <= 0
            {
                return false;
            }
        } else {
            stream.epoch = epoch;
            stream.applied = 0;
            stream.rage = 0;
            stream.mount = 0;
            self.reactions.reset_tail_stream();
        }
        self.stream.last_tail_sender = Some(sender);
        stream.seq = seq;
        let delta = words[0].saturating_sub(stream.applied);
        stream.applied = stream.applied.max(words[0]);
        let gain = (words[2] as u16).wrapping_sub(stream.rage);
        stream.rage = words[2] as u16;
        if delta > 0 && body_is_local && self.synced.hp_initialized {
            self.apply_shared_damage(delta, true, (words[1] & TAIL_EXT != 0).then_some(gain));
        }
        let word1 = words[1];
        let extended = word1 & TAIL_EXT != 0;
        if extended {
            let event =
                (((word1 >> 18) & 63) | ((word1 >> 23) & 0xc0) | ((word1 << 1) & 0x100)) as u16;
            let mount = (((words[2] >> 16) & 255) | ((word1 & 0x70) << 4)) as u16;
            let stream = &mut self.stream.tail_streams[usize::from(sender)];
            let dose = mount.wrapping_sub(stream.mount) & 0x7ff;
            stream.mount = mount;
            if body_is_local {
                self.reactions.mount_queue = self.reactions.mount_queue.saturating_add(dose);
            }
            self.reactions.receive(1, event, body_is_local);
        }
        self.synced.tail_action = ActionId::new(
            (word1 & if extended { 15 } else { 255 }) as u8,
            ((word1 >> 8) & 0xFF) as u8,
        );
        let ack_seq = ((word1 >> 24) & 0x1F) as u8;
        if (word1 & (1 << 16)) != 0 && ack_seq == (self.synced.sync_seq & 0x1F) {
            self.synced.tail_sync_ack = true;
            self.synced.tail_ack_seq = ack_seq;
        }
        if (word1 & (1 << 17)) != 0 {
            self.synced.tail_severed = true;
        }
        true
    }
}

/// CommonLarge replication codec for Dalamadur front body (`em096_00`).
pub static BODY_CODEC: CheckedCodec = CheckedCodec {
    pack: pack_body_action,
    unpack: unpack_body_action,
    snapshot: Some(receive_body_snapshot),
};

/// CommonLarge replication codec for Dalamadur rear/tail (`em097_00`).
pub static TAIL_CODEC: CheckedCodec = CheckedCodec {
    pack: pack_tail_action,
    unpack: unpack_tail_action,
    snapshot: Some(receive_tail_snapshot),
};

extern "C" fn pack_body_action(ctx: &MonsterContext<'_>, _action: ActionId, words: &mut Words) {
    let pair = crate::pair(ctx);
    *words = pair
        .encounter
        .with(|e| e.pack_body_words_sequenced(pair.is_shah()));
}

extern "C" fn unpack_body_action(
    ctx: &MonsterContext<'_>,
    action: ActionId,
    words: &Words,
) -> bool {
    let pair = crate::pair(ctx);
    let accepted = pair.encounter.with(|e| {
        if !e.apply_body_words(words, pair.is_shah()) {
            return false;
        }
        e.body_action = action;
        true
    });
    if accepted {
        body::on_remote_action_change(pair, action);
    }
    accepted
}

extern "C" fn receive_body_snapshot(ctx: &MonsterContext<'_>, words: &Words) {
    let pair = crate::pair(ctx);
    pair.encounter
        .with(|e| e.apply_body_words(words, pair.is_shah()));
}

extern "C" fn pack_tail_action(ctx: &MonsterContext<'_>, _action: ActionId, words: &mut Words) {
    let pair = crate::pair(ctx);
    let ctrl_opt = ctx.network_controller();
    let ctrl = ctrl_opt.unwrap_or(0);
    *words = pair.encounter.with(|e| {
        e.note_tail_ownership(true, ctrl_opt);
        e.pack_tail_words_sequenced(ctrl)
    });
}

extern "C" fn unpack_tail_action(
    ctx: &MonsterContext<'_>,
    action: ActionId,
    words: &Words,
) -> bool {
    let pair = crate::pair(ctx);
    let body_local = body_is_locally_owned(pair);
    let expected_ctrl = ctx.network_controller();
    let accepted = pair.encounter.with(|e| {
        if !e.apply_tail_words(words, expected_ctrl, body_local) {
            return false;
        }
        // GU packs the requested action before the local tail's next tick.
        e.synced.tail_action = action;
        true
    });
    if accepted {
        tail::on_remote_action_change(pair, action);
    }
    accepted
}

extern "C" fn receive_tail_snapshot(ctx: &MonsterContext<'_>, words: &Words) {
    let pair = crate::pair(ctx);
    let body_local = body_is_locally_owned(pair);
    let expected_ctrl = ctx.network_controller();
    pair.encounter
        .with(|e| e.apply_tail_words(words, expected_ctrl, body_local));
}

/// Publish body encounter snapshots immediately on state changes or periodically on multiplayer.
pub fn publish_body(ctx: &MonsterContext<'_>, dt: f32) {
    let pair = crate::pair(ctx);
    if !ctx.locally_owned() {
        return;
    }
    let words = pair.encounter.with(|e| {
        if !e.synced.hp_initialized {
            return None;
        }
        e.stream.body_timer += dt;
        if e.stream.body_dirty || e.stream.body_timer >= NET_SNAPSHOT_INTERVAL {
            e.stream.body_dirty = false;
            e.stream.body_timer = 0.0;
            Some(e.pack_body_words_sequenced(pair.is_shah()))
        } else {
            None
        }
    });
    if let Some(words) = words {
        let _ = network::send(ctx, &words);
    }
}

/// Publish tail state/damage/ack snapshots immediately on state changes or periodically.
pub fn publish_tail(ctx: &MonsterContext<'_>, dt: f32) {
    let pair = crate::pair(ctx);
    if !ctx.locally_owned() {
        return;
    }
    let ctrl_opt = ctx.network_controller();
    let ctrl = ctrl_opt.unwrap_or(0);
    let words = pair.encounter.with(|e| {
        e.note_tail_ownership(true, ctrl_opt);
        e.stream.tail_timer += dt;
        if e.stream.tail_dirty || e.stream.tail_timer >= NET_SNAPSHOT_INTERVAL {
            e.stream.tail_dirty = false;
            e.stream.tail_timer = 0.0;
            Some(e.pack_tail_words_sequenced(ctrl))
        } else {
            None
        }
    });
    if let Some(words) = words {
        let _ = network::send(ctx, &words);
    }
}
