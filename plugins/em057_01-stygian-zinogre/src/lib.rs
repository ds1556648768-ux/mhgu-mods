//! Stygian Zinogre, MH4U em049. The shared em048 scripts are specialized at build time.
#![no_std]
extern crate alloc;

#[allow(dead_code)]
#[path = "../target/assets/bindings.rs"]
mod port;

mod action;
mod audio;
mod body;
mod charge;
mod effects;
mod interaction;
mod network;
mod shells;

use alloc::collections::BTreeMap;
use core::ffi::CStr;
use mhgu_sdk::{
    monster::{
        self, ActionDecision, ActionId, MonsterDefinition, MonsterEntity, QuestRank, Replication,
        TransitionMode,
        behavior::BehaviorHooks,
        context::MonsterContext,
        species::{
            MonsterBase, SpeciesDefinition, SpeciesIcon, SpeciesName,
            notes::{MonsterNote, NoteText, NoteUnlock},
        },
    },
    scene::Scene,
    sync::Shared,
};

const fn text(
    jp: &'static CStr,
    en: &'static CStr,
    traditional: &'static CStr,
    simplified: &'static CStr,
) -> NoteText {
    [
        Some(jp),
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

static SPECIES: SpeciesDefinition = SpeciesDefinition {
    base: MonsterBase::CommonLarge,
    alerts_hunters: Some(true),
    on_create: Some(created),
    ..SpeciesDefinition::custom(
        port::SPECIES_BODY,
        port::RESOURCES_BODY,
        SpeciesName::Localized(text(
            c"ジンオウガ亜種",
            c"Stygian Zinogre",
            c"獄狼龍",
            c"狱狼龙",
        )),
        SpeciesIcon::Texture {
            code: 14049,
            path: c"GUI\\mh4u\\species\\em057_01",
        },
    )
};
static NOTE: MonsterNote = MonsterNote {
    description: text(
        c"蝕龍蟲と共生するジンオウガの亜種。\r\n龍気を蓄えると黒い体毛が逆立ち、\r\n赤い光をまとう。",
        c"A black-furred subspecies of Zinogre.\r\nDracophage Bugs gather on its back and\r\nfill its body with dragon energy.",
        c"與蝕龍蟲共生的雷狼龍亞種。\r\n蓄積龍氣時，全身的黑毛會豎起，\r\n背部和前爪會泛起紅光。",
        c"与蚀龙虫共生的雷狼龙亚种。\r\n蓄积龙气时，全身的黑毛会竖起，\r\n背部和前爪会泛起红光。",
    ),
    tips: text(
        c"蝕龍蟲は弧を描いて飛んでくる。\r\n連続攻撃の後も油断は禁物。転倒中、\r\n背中で虫あみを使ってみよう。",
        c"Watch for bugs curving back after a swipe.\r\nWhen it falls, use a Bug Net on its back\r\nto gather Dracophage Bugs.",
        c"牠揮爪後仍要留意沿弧線飛來的蝕龍蟲。\r\n趁牠倒地時，可在背部使用捕蟲網。",
        c"它挥爪后仍要留意沿弧线飞来的蚀龙虫。\r\n趁它倒地时，可在背部使用捕虫网。",
    ),
    unlock: NoteUnlock::AfterHunt,
    family: Some(12),
    danger: 6,
    capturable: true,
};

#[derive(Default)]
struct Actor {
    synced: network::Synced,
    stream: network::Stream,
    player: action::Player,
}

static ACTORS: Shared<BTreeMap<u32, Actor>> = Shared::new(BTreeMap::new());
fn with_actor<T>(ctx: &MonsterContext<'_>, f: impl FnOnce(&mut Actor) -> T) -> T {
    ACTORS.with(|actors| f(actors.entry(ctx.actor_address()).or_default()))
}
fn g_rank() -> bool {
    Scene::quest_rank() == Some(QuestRank::G)
}

// Both playback and GU query 12 use the accepted action's synchronized word.
fn paw_variant(ctx: &MonsterContext<'_>) -> i32 {
    port::emc_rank_roll(ctx.current_action(), g_rank(), ctx.action_seed())
}

extern "C" fn created(ctx: &mut MonsterContext<'_>) {
    destroyed(ctx.actor_address());
    unsafe {
        port::EFFECTS.preload();
        audio::BANK.preload();
    }
    body::draw(ctx, false, false);
}

extern "C" fn destroyed(actor: u32) {
    let previous = ACTORS.with(|actors| actors.remove(&actor));
    drop(previous);
}

extern "C" fn query(ctx: &MonsterContext<'_>, selector: u8) -> i32 {
    match selector {
        8 => i32::from(
            with_actor(ctx, |a| a.synced.charge.active)
                && ctx.locally_owned()
                && Scene::quest_rank() != Some(QuestRank::Low),
        ),
        9 => i32::from(ctx.is_fatigued()),
        12 => paw_variant(ctx),
        13 => i32::from(with_actor(ctx, |a| a.player.target_found == Some(true))),
        _ => with_actor(ctx, |a| a.synced.charge.query(selector)),
    }
}

// GU's EMC has already selected a side. For direct requests use 856A44's
// remapping. A replica always accepts the controller's choice.
unsafe extern "C" fn request(
    ctx: &mut MonsterContext<'_>,
    id: ActionId,
    mode: TransitionMode,
) -> ActionDecision {
    if matches!(mode, TransitionMode::Sync | TransitionMode::Normal) {
        return ActionDecision::Native;
    }
    let side = || u8::from(ctx.emc_target_positive());
    let slot = match (id.group, id.slot) {
        (2, 63..=70) => 63 + (id.slot - 63) / 2 * 2 + side(),
        (7, 4 | 5) => 4 + side(),
        (7, 207 | 208) => 207 + side(),
        (7, 186 | 187) if g_rank() => id.slot + 29,
        _ => id.slot,
    };
    if slot == id.slot {
        ActionDecision::Native
    } else {
        ActionDecision::Replace {
            action: ActionId::new(id.group, slot),
            mode,
        }
    }
}

unsafe extern "C" fn tick(ctx: &mut MonsterContext<'_>, id: ActionId) {
    // GU may run a query, pack a chained action or report a part while we
    // advance the player. Never hold the actor lock across a GU call.
    let native = interaction::handler(id);
    // Native handlers must see phase zero on their first tick.
    let entering = if native.is_some() {
        ctx.entering_action()
    } else {
        ctx.take_action_entry()
    };
    let (mut player, charge, entry) = with_actor(ctx, |actor| {
        let player = core::mem::take(&mut actor.player);
        let entry = network::begin(ctx, actor, id, entering || player.action != Some(id));
        (player, actor.synced.charge, entry)
    });
    if let Some(change) = &entry {
        // 856344 -> 911F58 requests one material on discharge, never death.
        if change.discharged {
            effects::discharge(ctx, id.group == 11);
            if id.group != 11 {
                ctx.drop_material(ctx.simulation_position());
            }
        }
        if change.refresh_zones {
            ctx.select_alternate_zones(6, charge.active);
        }
    }
    let outcome = player.advance(ctx, id, entry.is_some(), charge);
    with_actor(ctx, |actor| actor.player = player);
    if let Some(run) = native {
        // GU can request another action here, including a synchronous codec call.
        unsafe {
            run(ctx.actor_address());
        }
        return;
    }
    match outcome {
        action::Outcome::Continue | action::Outcome::Hold => {}
        action::Outcome::Return => {
            if !ctx.locally_owned() {
                return;
            }
            match port::emc_step(id, ctx.emc_position()) {
                port::EmcStep::Native => ctx.resume_into_next_action(|_| true),
                port::EmcStep::Continue => ctx.schedule_emc(),
                port::EmcStep::Detached => {
                    if let Some(next) =
                        port::emc_follow_up(id, |q| query(ctx, q), || ctx.emc_target_positive())
                    {
                        ctx.request_action(next, TransitionMode::Interrupt);
                    } else {
                        // The old owner's macro return stack was not sent.
                        ctx.resume_emc_at_state(0);
                    }
                }
            }
        }
        action::Outcome::Chain(next) => {
            ctx.request_action(next, TransitionMode::Interrupt);
        }
    }
}

static DEFINITION: MonsterDefinition = MonsterDefinition {
    entities: &[MonsterEntity {
        hooks: Some(&BehaviorHooks {
            on_action_request: Some(request),
            on_action_tick: Some(tick),
            ..BehaviorHooks::EMPTY
        }),
        emc_query: Some(query),
        note: Some(&NOTE),
        replication: Some(Replication::Checked(&network::CODEC)),
        ..MonsterEntity::new(&SPECIES)
    }],
    on_destroy: Some(destroyed),
};

extern "C" fn battle_music(_: u16) -> u32 {
    port::BGM_TRACK_PHASE1
}

extern "C" fn bind() {
    if let Err(error) = monster::register(&DEFINITION) {
        forge::log::prelude::error!("em057_01-stygian-zinogre: {error:?}");
        return;
    }
    if !mhgu_sdk::sound::bgm::register(port::SPECIES_BODY, port::BGM_STQR, battle_music) {
        forge::log::prelude::error!("em057_01-stygian-zinogre BattleBgmV1 unavailable");
    }
}

// Forge generates two extern callbacks with loader-owned pointer arguments.
#[allow(clippy::not_unsafe_ptr_arg_deref)]
mod entry {
    #[forge::entry]
    fn start() {
        mhgu_sdk::monster::when_ready(super::bind);
    }
}
