#![no_std]
extern crate alloc;
mod lightning;
use core::sync::atomic::{AtomicBool, Ordering};
use mhfz_sdk::monster::{self, MonsterPort};
use mhgu_sdk::monster::{
    ActionId, BehaviorEvent, MonsterSelector, behavior, context::MonsterContext, hit, species,
};

mod ailments;
mod breaks;
mod combat;
mod hunter_status;
#[path = "../target/assets/bindings.rs"]
mod port;
mod reaction;
mod sound;
mod tail;
mod turn;

static SPECIES: species::SpeciesDefinition = species::SpeciesDefinition {
    alerts_hunters: Some(true),
    on_create: Some(created),
    ..species::SpeciesDefinition::custom(
        port::SPECIES,
        port::RESOURCES,
        species::SpeciesName::Localized(note_text(
            c"Howling Zinogre",
            c"極吼雷狼龍",
            c"极吼雷狼龙",
        )),
        species::SpeciesIcon::Texture {
            code: 10146,
            path: c"GUI\\frontier\\species\\em057_11",
        },
    )
};
const fn note_text(
    en: &'static core::ffi::CStr,
    traditional: &'static core::ffi::CStr,
    simplified: &'static core::ffi::CStr,
) -> species::notes::NoteText {
    [
        None,
        Some(en),
        None,
        None,
        None,
        None,
        None,
        Some(traditional),
        Some(simplified),
    ]
}

static NOTE: species::notes::MonsterNote = species::notes::MonsterNote {
    description: note_text(
        c"A fanged wyvern seen in the Sanctuary.\r\nThunderbugs gather around its body as it\r\ncharges its forelegs with lightning.",
        c"現身於古跡的牙龍種。\r\n雷光蟲聚集在牠身邊，\r\n蓄積的雷電會纏繞前肢。",
        c"出没于古迹的牙龙种。\r\n雷光虫聚集在它身边，\r\n蓄积的雷电会缠绕前肢。",
    ),
    tips: note_text(
        c"Watch its forelegs when it charges.\r\nA paw slam can lead straight into another\r\nstrike. Keep moving when thunderbugs\r\ngather nearby.",
        c"蓄電時留意牠的前爪。\r\n一次拍擊之後還可能有連擊。\r\n若雷光蟲在身邊聚集，應立即移動。",
        c"蓄电时留意它的前爪。\r\n一次拍击之后还可能有连击。\r\n若雷光虫在身边聚集，及时移动。",
    ),
    unlock: species::notes::NoteUnlock::AfterHunt,
    family: Some(12), // GU's Fanged Wyvern classification.
    danger: 0,
    capturable: false,
};

static SELECTOR: MonsterSelector = MonsterSelector::for_species(port::SPECIES);
static HOOKS: behavior::BehaviorHooks = behavior::BehaviorHooks {
    on_spawn: Some(spawned),
    on_action_tick: Some(tick),
    on_event: Some(event),
    ..behavior::BehaviorHooks::EMPTY
};
static PORT: MonsterPort = MonsterPort {
    hooks: Some((&SELECTOR, &HOOKS)),
    directions: Some(&port::ATTACK_DIRECTIONS),
    on_hunter_hit: Some(hunter_status::on_hunter_hit),
    ailments: Some(&ailments::RULES),
    ..MonsterPort::new(&SPECIES)
};
unsafe extern "C" fn event(ctx: &mut MonsterContext<'_>, ev: BehaviorEvent) {
    if let BehaviorEvent::PartThresholdCrossed { part } = ev {
        reaction::on_part_threshold(ctx, part);
    }
}
unsafe extern "C" fn spawned(ctx: &mut MonsterContext<'_>) {
    forge::log::prelude::info!(
        "em108 active: area={} pos={:?} model={} scale={:?} hp={:?}",
        ctx.character().area(),
        ctx.character().position().map(|v| v as i32),
        ctx.character().has_model(),
        ctx.character().scale(),
        ctx.health()
    );
}
fn resume(ctx: &mut MonsterContext<'_>) {
    ctx.resume_into_next_action(|next| port::motion(next).is_some());
}

// 81B4166E enters rage before 0:18. 81B41506 refills the native timer
// every tick, even while the monster is waiting or reacting to a hit.
fn maintain_rage(ctx: &mut MonsterContext<'_>) {
    if !ctx.locally_owned() || ctx.health().0 == 0 {
        return;
    }
    if ctx.is_enraged() {
        ctx.extend_enrage(port::RAGE_FRAMES);
    } else {
        ctx.start_enrage(port::RAGE_FRAMES);
    }
}

extern "C" fn rage_bonus(ctx: &MonsterContext<'_>) -> f32 {
    if ctx.is_enraged() {
        ctx.attack_rate() * (port::RAGE_ATTACK - 1.)
    } else {
        0.
    }
}

unsafe extern "C" fn tick(ctx: &mut MonsterContext<'_>, action: ActionId) {
    if ctx.entering_action() {
        turn::enter(ctx, action);
    }
    maintain_rage(ctx);
    // Retire old-area projectiles before refreshing the per-area state.
    lightning::thunderbugs::update(ctx);
    lightning::advance_lights(ctx);
    let intro = port::source_action(action) == Some((0, 18));
    let recognized = turn::refresh_engagement(ctx, intro);
    tail::update(ctx);
    breaks::update(ctx, action);
    turn::advance_bug_bursts(ctx);
    if intro {
        turn::opening(ctx);
        if turn::opening_hidden(ctx) {
            breaks::hide(ctx);
        }
        return;
    }
    let bound = port::motion(action);
    if bound.is_some() && turn::recover_target(ctx, bound.is_some_and(|m| m.0 == 1), recognized) {
        lightning::update(ctx, None);
        return;
    }
    let turn_request = port::source_action(action) == Some((1, 0));
    let motion = if turn_request {
        turn::choose(ctx).map(|(clip, blend)| (clip, 0, blend, blend))
    } else {
        bound
    };
    let clip = motion.map(|(clip, ..)| clip);
    let hold = turn::update(ctx, clip);
    if clip == Some(182) {
        breaks::hide(ctx);
    }
    lightning::update(ctx, clip);
    if reaction::tick(ctx, action) {
        return;
    }
    if hold {
        return;
    }
    if turn_request && motion.is_none() {
        resume(ctx);
    } else if let Some((clip, start, incoming, outgoing)) = motion {
        if clip == 177 {
            if ctx.entering_action() {
                // Guests latch the observed gate too, but only the owner
                // can skip an ineligible pre-selection action.
                let eligible = lightning::phase(ctx);
                if ctx.locally_owned() && !eligible {
                    resume(ctx);
                    return;
                }
            }
            let phase_turn = turn::active_phase_turn(ctx);
            if !ctx.entering_action()
                && phase_turn.is_some()
                && sound::active_clip(ctx) == phase_turn
            {
                turn::steer_phase_turn(ctx);
            }
            combat::tick(ctx, clip, start, incoming, outgoing, false, phase_turn);
        } else {
            combat::tick(ctx, clip, start, incoming, outgoing, false, None);
        }
    }
}

static READY: AtomicBool = AtomicBool::new(false);

extern "C" fn created(ctx: &mut MonsterContext<'_>) {
    lightning::created(ctx);
    unsafe { port::EFFECTS.preload() };
    breaks::apply(ctx, false);
}

extern "C" fn bind() {
    if READY.load(Ordering::Acquire) {
        return;
    }
    match monster::register(&PORT) {
        Ok(()) => {
            if !mhgu_sdk::monster::network::register(port::SPECIES, &turn::CODEC) {
                forge::log::prelude::error!("em108 replication needs the SDK network service");
            }
            if !hit::register_attack_rate_bonus(port::SPECIES, rage_bonus) {
                forge::log::prelude::error!("em108 rage multiplier needs the SDK damage service");
            }
            if let Some(manager) = species::SpeciesManager::current()
                && let Err(error) = manager.register_note(port::SPECIES, &NOTE)
            {
                forge::log::prelude::error!("em108-howling-zinogre monster notes: {error:?}");
            }
            READY.store(true, Ordering::Release);
        }
        Err(error) => forge::log::prelude::error!("em108-howling-zinogre: {error:?}"),
    }
}

#[allow(clippy::not_unsafe_ptr_arg_deref)]
#[forge::entry]
fn start() {
    monster::when_ready(bind);
}
