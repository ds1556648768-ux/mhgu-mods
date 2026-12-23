//! 炎角龙 (Varusaburosu). Independent CommonLarge actor, Diablos variant 11.
#![no_std]
extern crate alloc;

use crate::target::Target;
use alloc::collections::BTreeMap;
use mhfz_sdk::monster::register_port;
use mhfz_sdk::monster::target::{Targeting, Tracking};
use mhfz_sdk::sound::{MonsterAudio, play_monster_event};
use mhgu_sdk::monster::{self, MonsterDefinition, MonsterEntity, Replication};
use mhgu_sdk::{
    combat::collision::{hurt::MonsterSpawn, scene_frames},
    hunter::interaction,
    monster::{
        ActionId, TransitionMode,
        ailments::AilmentRules,
        behavior::BehaviorHooks,
        context::MonsterContext,
        species::{
            SpeciesDefinition, SpeciesIcon, SpeciesName,
            notes::{MonsterNote, NoteText, NoteUnlock},
        },
    },
    sound::Bank,
    sync::Shared,
};

mod actions;
mod ai;
mod cactus;
mod combat;
mod control;
mod flames;
mod network;
mod particle;
#[path = "../target/assets/bindings.rs"]
pub(crate) mod port;
mod selector;
mod target;
mod transport;

use actions::*;
const _: () = {
    assert!(port::DRAW_GROUP_COUNT <= 512);
    assert!(matches!(port::TAIL_CARVE_OFFSET, [0, 0, 0]));
};
const fn note_text(
    jpn: &'static core::ffi::CStr,
    eng: &'static core::ffi::CStr,
    ch_t: &'static core::ffi::CStr,
    ch_s: &'static core::ffi::CStr,
) -> NoteText {
    [
        Some(jpn),
        Some(eng),
        None,
        None,
        None,
        None,
        None,
        Some(ch_t),
        Some(ch_s),
    ]
}

static SPECIES: SpeciesDefinition = SpeciesDefinition {
    alerts_hunters: Some(true),
    on_create: Some(created),
    ..SpeciesDefinition::custom(
        port::SPECIES,
        port::RESOURCES,
        SpeciesName::Localized(note_text(
            c"ヴァルサブロス",
            c"Varusaburosu",
            c"炎角龍",
            c"炎角龙",
        )),
        SpeciesIcon::Texture {
            code: 10130,
            path: c"GUI\\frontier\\species\\em007_11",
        },
    )
};

// GU 162D9F0, Diablos and Bloodbath both use family 11.
static NOTE: MonsterNote = MonsterNote {
    description: note_text(
        c"炎角竜と呼ばれる飛竜。\r\n巨大な双角で地中を掘り進み、\r\n尾や角に炎をまとう。",
        c"A flying wyvern that burrows with its\r\ntwin horns. Flames envelop its horns\r\nand the tip of its tail.",
        c"人稱炎角龍的飛龍。\r\n用巨大的雙角掘地前進，\r\n角與尾端會燃起烈焰。",
        c"人称炎角龙的飞龙。\r\n用巨大的双角掘地前进，\r\n角与尾端会燃起烈焰。",
    ),
    tips: note_text(
        c"納刀して実の近くでＡで運搬。\r\nＡで転がす。長く持つと棘が刺さる。\r\n体力が３割以下なら尻尾を切れる。",
        c"Sheathe. Press A to carry the fruit.\r\nPress A to roll it. Thorns drain HP.\r\nSever the tail at 30% health or less.",
        c"收刀靠近果實，按Ａ抱起，再按Ａ滾出。\r\n久抱會被刺傷，阻止進食可使牠失溫。\r\n體力剩三成以下時可以斷尾。",
        c"收刀靠近果实，按Ａ抱起，再按Ａ滚出。\r\n久抱会被刺伤，阻止进食可使它失温。\r\n体力剩三成以下时可以断尾。",
    ),
    unlock: NoteUnlock::AfterHunt,
    family: Some(11),
    danger: 6,
    capturable: false,
};
static HOOKS: BehaviorHooks = BehaviorHooks {
    on_spawn: Some(spawned),
    on_action_tick: Some(tick),
    ..BehaviorHooks::EMPTY
};

// Capture, flash and traps are disabled. 811428B2 allows ground restraint
// independently (common +1, rank-7 ailment +60 and +76 bit 31).
static AILMENTS: AilmentRules = AilmentRules {
    allow_capture: false,
    on_reaction_enter: Some(control::enter),
    ..mhfz_sdk::monster::EMD_AILMENTS
};

use mhgu_sdk::monster::hit::CombatHooks;
extern "C" fn allow_cut(ctx: &MonsterContext<'_>, part: u8) -> bool {
    if part != port::TAIL_PART {
        return true;
    }
    // 81AC3C86 checks the current stance and cut inhibit byte (+2731)
    // before comparing whole HP. 81AC5164 also excludes reactions.
    let action = ctx.current_action();
    let (hp, max) = ctx.health();
    hp > 0
        && u64::from(hp) * 10 <= u64::from(max) * 3
        && !ctx.tail_detached()
        && !matches!(action.group, 10 | 11)
        && !matches!(action, ROAR | FEED | DIVE)
        && !matches!(action.slot, 205 | 210 | 213 | 214 | 226)
        && with_state(ctx, |s| {
            !s.motion.hidden && !(action == REKINDLE && s.motion.clip != 81)
        })
}
static COMBAT: CombatHooks = CombatHooks {
    shared_hit: false,
    allow_secondary: Some(allow_cut),
    break_flinch: None,
    allow_death: None,
    painted: None,
    before_ailments: None,
    reaction: None,
};
static DEFINITION: MonsterDefinition = MonsterDefinition {
    entities: &[MonsterEntity {
        ailments: Some(&AILMENTS),
        hooks: Some(&HOOKS),
        combat: Some(&COMBAT),
        directions: Some(&port::ATTACK_DIRECTIONS),
        note: Some(&NOTE),
        replication: Some(Replication::Checked(&network::CODEC)),
        on_damage_credit: Some(credit_damage),
        attack_rate_bonus: Some(attack_rate_bonus),
        ..MonsterEntity::new(&SPECIES)
    }],
    on_destroy: Some(destroyed),
};

pub(crate) static BASE: Bank = Bank::new(port::SOUND_BASE);

#[derive(Default)]
struct State {
    actor: u32,
    area: u8,
    spawn: Option<MonsterSpawn>,
    synced: network::Synced,
    stream: network::Stream,
    targeting: Tracking,
    motion: Motion,
    combat: combat::Combat,
    grip: Option<transport::Grip>,
    visuals: cactus::Visuals,
    audio: MonsterAudio,
    dead: bool,
    zones: Option<u8>,
}

impl State {
    fn rebind(&mut self, ctx: &MonsterContext<'_>) -> Self {
        let spawn = ctx.spawn();
        let (hp, max) = ctx.health();
        let mut fresh = State {
            actor: ctx.actor_address(),
            area: ctx.character().area(),
            spawn: Some(spawn),
            ..Default::default()
        };
        if !self.dead
            && hp > 0
            && hp < max
            && self
                .spawn
                .is_some_and(|old| old.kind == spawn.kind && old.set_id == spawn.set_id)
        {
            fresh.synced = self.synced;
            fresh.synced.pc = 0;
            fresh.targeting.resume_from(&self.targeting);
        }
        core::mem::replace(self, fresh)
    }
}
static STATES: Shared<BTreeMap<u16, State>> = Shared::new(BTreeMap::new());

pub(crate) fn with_state<R>(ctx: &MonsterContext<'_>, f: impl FnOnce(&mut State) -> R) -> R {
    let (result, retired) = STATES.with(|states| {
        let spawn = ctx.spawn();
        let state = states.entry(spawn.set_id).or_default();
        let retired = (state.actor != ctx.actor_address() || state.spawn != Some(spawn))
            .then(|| state.rebind(ctx));
        (f(state), retired)
    });
    // Retiring a carry can call directly back into GU hunter code.
    drop(retired);
    result
}

pub(crate) fn request(ctx: &mut MonsterContext<'_>, action: ActionId) -> bool {
    let mode = if ctx.network_controller().is_some() {
        TransitionMode::Normal
    } else {
        TransitionMode::Force
    };
    ctx.request_action(action, mode)
}

fn appearance(ctx: &mut MonsterContext<'_>, phase: u8, hidden: bool) {
    let horns = ctx.part_break_state(6);
    let severed = ctx.tail_detached();
    let mask = match phase {
        1 => 3,
        2 => 5,
        _ => 0,
    } | if horns >= 1 { 8 } else { 0 }
        | if horns >= 2 { 16 } else { 0 }
        | if severed { 32 } else { 0 };
    if horns >= 2 {
        ctx.mark_broken_parts(2);
    }
    if severed {
        ctx.mark_broken_parts(1);
    }
    for &(group, phases, required, forbidden) in port::BODY_GROUPS {
        ctx.set_draw_group_visible(
            group,
            !hidden
                && phases & (1 << phase) != 0
                && mask & required == required
                && mask & forbidden == 0,
        );
    }
}

fn body(ctx: &mut MonsterContext<'_>) {
    let (phase, hidden, changed) = with_state(ctx, |s| {
        let phase = s.synced.heat;
        (
            phase,
            s.motion.hidden,
            s.zones.replace(phase) != Some(phase),
        )
    });
    ctx.set_collision_gates(0x400, if hidden { 0x400 } else { 0 });
    if hidden {
        ctx.suppress_monster_push();
    }
    if changed {
        if phase == 2 {
            for (i, row) in port::BLAZING.iter().enumerate() {
                ctx.set_static_hit_zone(i as u8, row);
            }
        } else {
            ctx.select_alternate_zones(7, phase == 1);
        }
        ctx.set_native_enraged(phase == 2);
    }
    // 81F91C9E case 130 releases at the start of 4:4. GU already
    // accepted the secondary threshold, so retries may outlive the reaction.
    let action = ctx.current_action();
    if ctx.locally_owned()
        && !ctx.tail_detached()
        && ctx.health().0 > 0
        && !hidden
        && (action.group != 10 || with_state(ctx, |s| s.motion.clip == 65))
        && ctx
            .part_break_stage(port::TAIL_PART)
            .is_some_and(|n| n != 0)
        && let Some(pos) = ctx.character().joint_position(port::TAIL_JOINT.into())
    {
        ctx.detach_tail(port::TAIL_JOINT, pos);
    }
    appearance(ctx, phase, hidden);
}

fn advance(ctx: &mut MonsterContext<'_>) {
    if !ctx.locally_owned() {
        with_state(ctx, |s| s.motion.finished = true);
        return;
    }
    if with_state(ctx, |s| s.synced.boundary()) {
        drop(with_state(ctx, |s| s.grip.take()));
        // Keep the race worth the same share of a hunt at every GU
        // difficulty. Use the actual spawn roll and leave the final hit.
        let (hp, max) = ctx.health();
        if hp > 1 && max >= 10 {
            ctx.set_health(hp.saturating_sub(max / 10).max(1));
        }
    }
    if let Some(next) = ai::resume(ctx) {
        if next == ctx.current_action() {
            enter(ctx, next);
        } else {
            request(ctx, next);
        }
    } else {
        ctx.schedule_emc();
    }
}

unsafe extern "C" fn tick(ctx: &mut MonsterContext<'_>, action: ActionId) {
    let frames = scene_frames();
    let dead = action.group == 11 || ctx.health().0 == 0;
    let entry = ctx.entering_action();
    let present = if dead {
        false
    } else {
        if ctx.locally_owned() {
            Target::update(ctx, frames);
        }
        let hunters = ctx.hunters_in_area();
        let present = hunters.iter().any(Option::is_some);
        if present
            || with_state(ctx, |s| {
                s.grip.is_some() || s.synced.plant.pos.is_some() || s.synced.plant.seed_mask() != 0
            })
        {
            cactus::tick(ctx, frames, &hunters);
        }
        present
    };
    if entry || (dead && !with_state(ctx, |s| s.dead)) {
        combat::interrupt(ctx, dead);
        if dead {
            let retired = with_state(ctx, |s| {
                s.dead = true;
                s.motion = Motion::default();
                s.synced.pc = 0;
                s.synced.plant = Default::default();
                (s.grip.take(), core::mem::take(&mut s.visuals))
            });
            drop(retired);
            start(ctx, 68, 0);
        } else if action.group == 10 {
            control::begin(ctx, action);
        } else {
            if action == IDLE
                && ctx.locally_owned()
                && let Some(next) = ai::decide(ctx)
            {
                request(ctx, next);
            } else {
                enter(ctx, action);
            }
        }
    } else {
        let sample = ctx.character().motion_sample();
        let due = with_state(ctx, |s| {
            s.audio.sample(port::motion_sounds(s.motion.clip), sample)
        });
        for &ev in due {
            play_monster_event(ctx, ev, &BASE, &BASE);
        }
        if !dead {
            combat::sample(ctx, sample);
        }
        if dead {
            if sample >= 272. || ctx.character().motion_ended() {
                with_state(ctx, |s| s.synced.change(0));
            }
            ctx.finish_slain_motion();
        } else if action.group == 10 {
            control::tick(ctx, action, frames);
        } else if action == IDLE
            && ctx.locally_owned()
            && let Some(next) = ai::decide(ctx)
        {
            request(ctx, next);
        } else if with_state(ctx, |s| s.motion.finished) {
            if ctx.locally_owned() {
                advance(ctx);
            }
        } else {
            actions::tick_motion(ctx, action, frames, sample);
        }
    }
    let speed = with_state(ctx, |s| {
        for v in &mut s.synced.cool {
            *v = (*v - frames).max(0.);
        }
        // 81AB8EAA requires battle recognition (+2680) as well as
        // an occupied area during the fruit race.
        if present && (s.synced.heat != 1 || ctx.in_battle()) {
            s.synced.age += frames;
            if s.synced.heat == 1 {
                s.synced.previous += frames;
            }
        }
        s.motion.speed
    });
    ctx.set_motion_speed(speed);
    body(ctx);
    if !dead {
        combat::update(ctx, frames);
        network::publish(ctx, frames);
    }
}

unsafe extern "C" fn spawned(ctx: &mut MonsterContext<'_>) {
    body(ctx);
}
extern "C" fn credit_damage(ctx: &MonsterContext<'_>, slot: u8) {
    if slot < 4 {
        with_state(ctx, |s| s.targeting.credit_hit(slot));
    }
}
extern "C" fn attack_rate_bonus(ctx: &MonsterContext<'_>) -> f32 {
    let heat = with_state(ctx, |s| s.synced.heat);
    ctx.attack_rate() * (port::EMD[43 + heat as usize].floats[0] - 1.)
}
extern "C" fn destroyed(actor: u32) {
    let contacts = STATES.with(|states| {
        let s = states.values_mut().find(|s| s.actor == actor)?;
        s.actor = 0;
        if s.grip.is_some() {
            s.synced.plant.carrier = 0;
            s.synced.plant.flight = transport::Flight::Ground;
        }
        Some((
            s.grip.take(),
            core::mem::take(&mut s.combat),
            core::mem::take(&mut s.visuals),
        ))
    });
    drop(contacts);
}
extern "C" fn created(ctx: &mut MonsterContext<'_>) {
    destroyed(ctx.actor_address());
    let (hp, max) = ctx.health();
    if max == 0 || hp >= max {
        STATES.with(|states| states.remove(&ctx.spawn().set_id));
    }
    appearance(ctx, 1, false);
}
extern "C" fn bind() {
    if let Err(error) = register_port(&DEFINITION) {
        forge::log::prelude::error!("em007_11-varusaburosu: {error:?}");
    } else if !interaction::register_peer_carry(transport::peer_pickup) {
        forge::log::prelude::warn!("em007_11: field carry provider unavailable");
    }
}

// Forge 1.5 emits forge_onLoad alongside the annotated function.
#[allow(clippy::not_unsafe_ptr_arg_deref)]
mod entry {
    #[forge::entry]
    fn start() {
        super::monster::when_ready(super::bind);
    }
}
