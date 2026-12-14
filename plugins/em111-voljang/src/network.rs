//! Multiplayer replication codec for Voljang rage buildup, cooldowns, and action seeds.
use crate::{ActionId, MonsterContext, State, with_state};
use mhgu_sdk::{
    monster::network::{self, Codec, Words},
    weapon::style::sound::random_u32,
};

pub(super) static CODEC: Codec = Codec {
    pack,
    unpack,
    snapshot: Some(receive),
};

#[derive(Default)]
pub(super) struct Replica {
    serial: u32,
    received: Option<(u8, u32)>,
    elapsed: f32,
    last_rage: u16,
    last_meta: u32,
    pending: Option<(ActionId, u32)>,
    seed: Option<u32>,
    remote_stage: Option<(ActionId, u8)>,
}

fn action_bits(action: ActionId) -> u32 {
    u32::from(action.group) | (u32::from(action.slot) << 8)
}

fn state_flags(s: &State) -> u32 {
    u32::from(s.rage_pending)
        | (u32::from(s.vanished) << 1)
        | (u32::from(s.rage_visual_unlocked) << 2)
        | (u32::from(s.motion.stage & 7) << 3)
}

fn snapshot(s: &mut State, action: ActionId) -> Words {
    s.replica.serial = s.replica.serial.wrapping_add(1);
    let cd_rush = (s.cd_rush.max(0.0).min(u16::MAX as f32)) as u16;
    let cd_meteor = (s.cd_meteor.max(0.0).min(u16::MAX as f32)) as u16;
    let flags = state_flags(s);
    [
        s.replica.serial,
        u32::from(s.rage_damage) | (flags << 16),
        u32::from(cd_rush) | (u32::from(cd_meteor) << 16),
        action_bits(action),
    ]
}

extern "C" fn pack(ctx: &MonsterContext<'_>, action: ActionId, out: &mut Words) {
    let seed = unsafe { random_u32() };
    with_state(ctx, |s| {
        *out = snapshot(s, action);
        out[3] = seed;
        s.replica.pending = Some((action, seed));
    });
}

extern "C" fn unpack(ctx: &MonsterContext<'_>, action: ActionId, words: &Words) {
    with_state(ctx, |s| {
        s.replica.pending = Some((action, words[3]));
    });
    apply(ctx, words, false);
}

extern "C" fn receive(ctx: &MonsterContext<'_>, words: &Words) {
    apply(ctx, words, true);
}

fn apply(ctx: &MonsterContext<'_>, words: &Words, has_action: bool) {
    let Some(controller) = ctx.network_controller() else {
        return;
    };
    let [serial, word1, word2, word3] = *words;
    let rage_damage = (word1 & 0xFFFF) as u16;
    let flags = word1 >> 16;
    if rage_damage > crate::port::RAGE_THRESHOLD {
        return;
    }
    let stage = ((flags >> 3) & 7) as u8;
    let remote_action = has_action.then(|| ActionId::new((word3 & 0xFF) as u8, ((word3 >> 8) & 0xFF) as u8));
    with_state(ctx, |s| {
        if let Some((from, last)) = s.replica.received
            && from == controller
            && serial.wrapping_sub(last) as i32 <= 0
        {
            return;
        }
        s.replica.received = Some((controller, serial));
        s.replica.serial = serial;
        s.rage_damage = rage_damage;
        s.rage_pending = flags & 1 != 0;
        s.vanished = flags & 2 != 0;
        s.rage_visual_unlocked = flags & 4 != 0;
        s.cd_rush = f32::from((word2 & 0xFFFF) as u16);
        s.cd_meteor = f32::from((word2 >> 16) as u16);
        if let Some(act) = remote_action {
            s.replica.remote_stage = Some((act, stage));
        }
    });
}

pub(crate) fn remote_stage(ctx: &MonsterContext<'_>, action: ActionId) -> Option<u8> {
    with_state(ctx, |s| {
        s.replica
            .remote_stage
            .filter(|&(act, _)| act == action)
            .map(|(_, stage)| stage)
    })
}

pub(super) fn begin(s: &mut State, action: ActionId) {
    s.replica.remote_stage = None;
    s.replica.seed = s
        .replica
        .pending
        .take()
        .filter(|(id, _)| *id == action)
        .map(|(_, seed)| seed);
    if let Some(seed) = s.replica.seed {
        let low = (seed & 0xFFFF) as u16;
        s.sound_seed = if low == 0 { 1 } else { low };
    }
}

pub(super) fn publish(ctx: &MonsterContext<'_>, frames: f32) {
    if !ctx.locally_owned() || ctx.network_controller().is_none() || ctx.health().0 == 0 {
        return;
    }
    let action = ctx.current_action();
    let update = with_state(ctx, |s| {
        s.replica.received = None;
        s.replica.remote_stage = None;
        s.replica.elapsed += frames;
        let meta = (state_flags(s) << 16) | action_bits(action);
        if s.replica.last_rage == s.rage_damage
            && s.replica.last_meta == meta
            && s.replica.elapsed < 60.0
        {
            return None;
        }
        s.replica.elapsed = 0.0;
        s.replica.last_rage = s.rage_damage;
        s.replica.last_meta = meta;
        Some(snapshot(s, action))
    });
    if let Some(words) = update {
        network::send(ctx, &words);
    }
}

#[allow(dead_code)]
pub(crate) fn roll(ctx: &MonsterContext<'_>, index: u32) -> u32 {
    let Some(seed) = with_state(ctx, |s| s.replica.seed) else {
        return unsafe { random_u32() };
    };
    let mut x = seed.wrapping_add(0x9e37_79b9u32.wrapping_mul(index + 1));
    x = (x ^ (x >> 16)).wrapping_mul(0x85eb_ca6b);
    x = (x ^ (x >> 13)).wrapping_mul(0xc2b2_ae35);
    x ^ (x >> 16)
}
