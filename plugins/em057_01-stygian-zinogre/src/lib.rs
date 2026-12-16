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
mod shells;

use alloc::collections::BTreeMap;
use core::ffi::CStr;
use mhgu_sdk::{
    monster::{
        self, ActionDecision, ActionId, BehaviorEvent, MonsterDefinition, MonsterEntity, QuestRank,
        Replication, TransitionMode,
        behavior::BehaviorHooks,
        context::MonsterContext,
        network::{CheckedCodec, Words},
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
    charge: charge::Charge,
    parts: body::Parts,
    player: action::Player,
    replica_entry: Option<(ActionId, charge::Charge, body::Parts)>,
}

static ACTORS: Shared<BTreeMap<u32, Actor>> = Shared::new(BTreeMap::new());
fn with_actor<T>(ctx: &MonsterContext<'_>, f: impl FnOnce(&mut Actor) -> T) -> T {
    ACTORS.with(|actors| f(actors.entry(ctx.actor_address()).or_default()))
}
fn g_rank() -> bool {
    Scene::quest_rank() == Some(QuestRank::G)
}

extern "C" fn created(ctx: &mut MonsterContext<'_>) {
    destroyed(ctx.actor_address());
    unsafe {
        port::EFFECTS.preload();
        audio::BANK.preload();
    }
    body::draw(ctx, &body::Parts::default(), false, false);
}

extern "C" fn destroyed(actor: u32) {
    let previous = ACTORS.with(|actors| actors.remove(&actor));
    drop(previous);
}

extern "C" fn query(ctx: &MonsterContext<'_>, selector: u8) -> i32 {
    let state = with_actor(ctx, |a| a.charge);
    match selector {
        8 => i32::from(
            state.active && ctx.locally_owned() && Scene::quest_rank() != Some(QuestRank::Low),
        ),
        9 => i32::from(ctx.is_fatigued()),
        _ => state.query(selector),
    }
}

// 856A44 chooses a side at acceptance, before motion entry. A replica uses
// the controller's choice even if its interpolated target has already crossed.
unsafe extern "C" fn request(
    ctx: &mut MonsterContext<'_>,
    id: ActionId,
    mode: TransitionMode,
) -> ActionDecision {
    if !ctx.locally_owned() || mode == TransitionMode::Sync {
        return ActionDecision::Native;
    }
    let side = || {
        u8::from(
            ctx.target_yaw()
                .is_some_and(|target| target.units().wrapping_sub(ctx.yaw()) < 0x8000),
        )
    };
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

unsafe extern "C" fn event(ctx: &mut MonsterContext<'_>, event: BehaviorEvent) {
    if let BehaviorEvent::PartThresholdCrossed { part } = event {
        with_actor(ctx, |a| a.parts.threshold(part));
    }
}

unsafe extern "C" fn tick(ctx: &mut MonsterContext<'_>, id: ActionId) {
    // GU may run a query, pack a chained action or report a part while we
    // advance the player. Never hold the actor lock across a GU call.
    let (mut player, mut charge, mut parts, replica) = with_actor(ctx, |actor| {
        (
            core::mem::take(&mut actor.player),
            actor.charge,
            actor.parts,
            actor.replica_entry.take(),
        )
    });
    let replica = replica.filter(|(action, _, _)| *action == id && !ctx.locally_owned());
    let entry = ctx.take_action_entry() || replica.is_some() || player.action != Some(id);
    if entry {
        let before = charge.active;
        if let Some((_, synced_charge, synced_parts)) = replica {
            charge = synced_charge;
            parts = synced_parts;
            with_actor(ctx, |actor| actor.parts = parts);
        } else {
            charge.accept(
                id,
                ctx.previous_action(),
                ctx.health_ratio(),
                ctx.break_reaction_part(),
            );
        }
        // 856344 -> 911F58 requests one material on discharge, never death.
        if before && !charge.active && id.group != 11 {
            ctx.drop_material(ctx.simulation_position());
        }
        if before != charge.active || replica.is_some() {
            ctx.select_alternate_zones(6, charge.active);
        }
        with_actor(ctx, |actor| actor.charge = charge);
    }
    let outcome = player.advance(ctx, id, entry, charge, &parts);
    with_actor(ctx, |actor| actor.player = player);
    if ctx.locally_owned() {
        match outcome {
            action::Outcome::Continue => {}
            action::Outcome::Return => ctx.resume_into_next_action(|_| true),
            action::Outcome::Chain(next) => {
                if !ctx.request_action(next, TransitionMode::Interrupt) {
                    ctx.resume_emc();
                }
            }
        }
    }
}

// 76154 sends the action before its first tick. Resolve the gauge against
// the controller's HP and stagger part, which can be a tick ahead of the peer.
extern "C" fn pack(ctx: &MonsterContext<'_>, action: ActionId, words: &mut Words) {
    let (mut charge, parts) = with_actor(ctx, |a| (a.charge, a.parts));
    charge.accept(
        action,
        ctx.current_action(),
        ctx.health_ratio(),
        ctx.break_reaction_part(),
    );
    let [lo, hi] = parts.pack();
    *words = [0x3439_0000 | charge.pack(), lo, hi, 0];
}
extern "C" fn unpack(ctx: &MonsterContext<'_>, action: ActionId, words: &Words) -> bool {
    let [flags, lo, hi, reserved] = *words;
    if flags >> 16 != 0x3439 || reserved != 0 {
        return false;
    }
    let Some(charge) = charge::Charge::unpack(flags & 0xffff) else {
        return false;
    };
    with_actor(ctx, |a| {
        a.replica_entry = Some((action, charge, body::Parts::unpack([lo, hi])));
    });
    true
}

static DEFINITION: MonsterDefinition = MonsterDefinition {
    entities: &[MonsterEntity {
        hooks: Some(&BehaviorHooks {
            on_action_request: Some(request),
            on_action_tick: Some(tick),
            on_event: Some(event),
            ..BehaviorHooks::EMPTY
        }),
        emc_query: Some(query),
        note: Some(&NOTE),
        replication: Some(Replication::Checked(&CheckedCodec {
            pack,
            unpack,
            snapshot: None,
        })),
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
