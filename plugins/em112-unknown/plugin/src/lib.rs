#![no_std]
#![allow(dead_code)] // Generated bindings contain unbound source rows.

extern crate alloc;
mod fhr;
mod completion;
mod network;

use alloc::{collections::BTreeMap, vec::Vec};
use mhfz_sdk::{
    monster::{EMD_AILMENTS, register_port, target::{Targeting, Tracking}},
    sound::{MonsterAudio, play_monster_events},
};
use mhgu_sdk::{
    combat::collision::scene_frames,
    geometry::Angle,
    monster::{
        self, ActionDecision, ActionId, BehaviorEvent, MonsterDefinition, MonsterEntity, Replication, TransitionMode,
        ailments::AilmentRules,
        behavior::BehaviorHooks,
        context::MonsterContext,
        world::WorldAttack,
        species::{SpeciesDefinition, SpeciesIcon, SpeciesName},
    },
    particle::Anchor,
    sound::Bank,
    sync::Shared,
};

#[rustfmt::skip]
#[allow(unused_imports)]
#[path = "../../release/em112_00.bindings.rs"]
mod port;
#[rustfmt::skip]
#[path = "../../release/routes.rs"]
mod routes;
#[rustfmt::skip]
#[path = "../../release/hit_callbacks.rs"]
mod hit_callbacks;
mod ai;
mod debug_api;
mod debug_hud;
mod bgm;
mod branches;
mod difficulty;
mod flight;
mod flight_network;
mod dynamic_flight;
mod hunter_reaction;
#[rustfmt::skip]
#[path = "../../release/hunter_reaction_data.rs"]
mod hunter_reaction_data;
mod particle;
#[path="../../local/dongshu-Frontier-SDK/src/visual_clock.rs"]
mod visual_clock;
mod banks;
mod playback;
mod projectile;
mod ground_fire;
#[rustfmt::skip]
#[path = "../../release/projectile_callbacks.rs"]
mod projectile_callbacks;
mod reactions;
mod source_fx;
mod target;
mod tail_sever;
mod terrain;
mod terrain_type8;
mod tower_cart;
mod visual;
mod dark_glide;
mod fog_carrier;
mod eye_trail;
mod eye_strip;
mod world_receipt;
mod world_objects;
mod world_ledger;
mod hde_local;
mod hde_events;
#[path="../../local/dongshu-Frontier-SDK/src/mod.rs"] mod ds_sdk;
// Reuse existing FNH1 consumer ABI; sole provider remains resident.
mod hunter {pub use crate::fhr::Life;}
#[path="../../local/dongshu-Frontier-SDK/src/hit_receipt.rs"]
mod native_hit_receipt;
// Original reaction119 native observation prepared; no unqualified row19 dispatch.
#[allow(dead_code)]
mod reaction119_motion;
mod zones;

use target::Target;

const IDLE: ActionId = ActionId::new(3, 128);
const SOURCE_A: ActionId = ActionId::new(3, 129);
const SOURCE_B: ActionId = ActionId::new(3, 130);
const PHASE_SLOT_BASE: u8 = 245;

static BASE: Bank = Bank::new(port::SOUND_BASE);
static PLUS: Bank = Bank::new(port::SOUND_PLUS);

static SPECIES: SpeciesDefinition = SpeciesDefinition {
    alerts_hunters: Some(true),
    on_create: Some(created),
    ..SpeciesDefinition::custom(
        port::SPECIES,
        port::RESOURCES,
        SpeciesName::Localized([
            Some(c"UNKNOWN"),
            Some(c"UNKNOWN"),
            None,
            None,
            None,
            None,
            None,
            Some(c"黑雌火龍"),
            Some(c"黑雌火龙"),
        ]),
        SpeciesIcon::Texture {
            code: 10100,
            path: c"GUI\\frontier\\species\\em112_00",
        },
    )
};

static AILMENTS: AilmentRules = AilmentRules {
    allow_capture: false,
    on_reaction_enter: Some(reactions::enter),
    ..EMD_AILMENTS
};

static HOOKS: BehaviorHooks = BehaviorHooks {
    on_spawn: Some(spawned),
    on_action_tick: Some(tick),
    on_action_request: Some(preserve_owned_motion),
    on_event: Some(event),
    ..BehaviorHooks::EMPTY
};



static DEFINITION: MonsterDefinition = MonsterDefinition {
    entities: &[MonsterEntity {
        ailments: Some(&AILMENTS),
        hooks: Some(&HOOKS),
        behavior_ext: Some(&completion::BEHAVIOR),
        directions: Some(&port::ATTACK_DIRECTIONS),
        replication: Some(Replication::Checked(&network::CODEC)),
        on_damage_credit: Some(credit_damage),
        on_hunter_hit: Some(accepted_hit),
        attack_rate_bonus: Some(difficulty::apply),
        ..MonsterEntity::new(&SPECIES)
    }],
    on_destroy: Some(destroyed),
};

struct State {
    scene_visible: bool,
    quest_present: bool,
    phase: u8,
    applied_difficulty: u8,
    bgm: bgm::Playback,
    final_shield: bool,
    dark_glide: dark_glide::State,
    eye_trail: eye_trail::History,
    branches: branches::State,
    reaction: Option<reactions::Playback>,
    heading: Option<u16>,
    recovery_slot: Option<usize>,
    engaged: bool,
    tracking: Tracking,
    brain: ai::Brain,
    pending_source: Option<ai::SourceAction>,
    pending_source_id: Option<ActionId>,
    source_heading: Option<u16>,
    stream: network::Stream,
    completion_pending: Option<completion::Pending>,
    explicit_idle: bool,
    idle_block_noted: bool,
    source: Option<ai::SourceAction>,
    playback: playback::Playback,
    audio: MonsterAudio,
    effects: usize,
    flight: flight::Flight,
    flight_network:flight_network::State,
    dynamic_flight:dynamic_flight::State,
    left_summit: bool,
    last_terrain_tick: Option<u32>,
    fan_audio: projectile::FanAudio,
    fires: ground_fire::Fires,
    projectiles: Vec<projectile::Projectile>,
    world_objects: world_objects::State,
    fan_ground: Vec<(u32,f32)>,
    projectile_cursor: usize,
    ground_shell_cursor: usize,
    attached: Vec<u32>,
    motion_world: Vec<u32>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            scene_visible: false,
            quest_present: false,
            phase: 1,
            applied_difficulty: 0,
            bgm: bgm::Playback::default(),
            final_shield: false,
            dark_glide: Default::default(),
            eye_trail: Default::default(),
            branches: branches::State::default(),
            reaction: None,
            heading: None,
            recovery_slot: None,
            engaged: false,
            tracking: Tracking::default(),
            brain: ai::Brain::default(),
            pending_source: None,
            pending_source_id: None,
            source_heading: None,
            stream: Default::default(),
            completion_pending: None,
            explicit_idle: false,
            idle_block_noted: false,
            source: None,
            playback: playback::Playback::default(),
            audio: MonsterAudio::default(),
            effects: 0,
            flight: flight::Flight::default(),
            flight_network:Default::default(),
            dynamic_flight:Default::default(),
            left_summit: false,
            last_terrain_tick: None,
            fan_audio: Default::default(),
            fires: Default::default(),
            projectiles: Vec::new(),
            world_objects: Default::default(),
            fan_ground: Vec::new(),
            projectile_cursor: 0,
            ground_shell_cursor: 0,
            attached: Vec::new(),
            motion_world: Vec::new(),
        }
    }
}

static STATES: Shared<BTreeMap<u32, State>> = Shared::new(BTreeMap::new());

fn with_state<R>(ctx: &MonsterContext<'_>, f: impl FnOnce(&mut State) -> R) -> R {
    STATES.with(|states| f(states.entry(ctx.actor_address()).or_default()))
}

extern "C" fn destroyed(actor: u32) {
    hde_local::close_all(actor);
    hde_events::destroy(actor);
    ds_sdk::lifecycle::destroy(actor);
    world_ledger::retire(actor);
    fog_carrier::retire(actor);
    eye_trail::retire(actor);
    eye_strip::retire(actor);
    debug_hud::clear(actor);
    let world_tracked=world_receipt::retire(actor);
    let body_tracked=hunter_reaction::retire(actor);
    // Shared FHR owner retirement is exactly once per real native entity
    // generation, even if world services came online after creation.
    if world_tracked||body_tracked{
        if let Some(provider)=fhr::api(){(provider.retire)(actor);}
    }
    let retired = STATES.with(|states| states.remove(&actor));
    drop(retired);
    particle::stop_all();
}

extern "C" fn created(ctx: &mut MonsterContext<'_>) {
    destroyed(ctx.actor_address());
    world_receipt::born(ctx.actor_address());
    world_ledger::initialize(ctx.actor_address());
    hde_local::subscribe();
    fog_carrier::preload();
    world_receipt::opt_in_quest();
    hunter_reaction::bind_owner(ctx.actor_address());
    unsafe {
        port::EFFECTS.preload();
        eye_trail::BANK.preload();
        eye_strip::BANK.preload();
        for bank in &banks::BANKS { bank.preload(); }
        terrain::BANK.preload();
        terrain_type8::BANK.preload();
        terrain_type8::AUDIO.preload();
    }
}

unsafe extern "C" fn spawned(ctx: &mut MonsterContext<'_>) {
    ds_sdk::lifecycle::spawn(ctx);
    flight::bind_arena(ctx);
}

extern "C" fn accepted_hit(ctx:&MonsterContext<'_>,hit:&mut monster::hit::HunterHit<'_>){
    if !battle_quest(){return;}
    let observed=world_ledger::capture(ctx,hit);
    hunter_reaction::accepted(ctx,hit,observed);
}

extern "C" fn credit_damage(ctx: &MonsterContext<'_>, hunter: u8) {
    if battle_quest() && hunter < 4 && ctx.locally_owned() {
        target::refresh_roster(ctx);
        with_state(ctx, |state| state.tracking.credit_hit(hunter));
    }
}

fn phase_action(phase: u8) -> ActionId {
    ActionId::new(3, PHASE_SLOT_BASE + phase)
}

fn transition_phase(action: ActionId) -> Option<u8> {
    if action.group == 3 && (247..=253).contains(&action.slot) {
        Some(action.slot - PHASE_SLOT_BASE)
    } else {
        None
    }
}

fn commit_admitted_phase(ctx:&MonsterContext<'_>) {
    let Some(phase)=transition_phase(ctx.current_action()) else{return;};
    if with_state(ctx,|s|{
        if phase<=s.phase {return false;}
        s.phase=phase;
        true
    }) {
        forge::log::prelude::info!("23605 R15 transition admitted phase={phase}");
    }
}

fn is_source(action: ActionId) -> bool {
    action == SOURCE_A || action == SOURCE_B
}

// The SDK sees the engine request before enemy_update returns to our tick.
unsafe extern "C" fn preserve_owned_motion(ctx: &mut MonsterContext<'_>, requested: ActionId, mode: TransitionMode) -> ActionDecision {
    if requested != IDLE || !matches!(mode,TransitionMode::Normal|TransitionMode::Force)
        || !ctx.locally_owned() || !crate::battle_actor(ctx) || ctx.health().0==0 {
        return ActionDecision::Native;
    }
    let current=ctx.current_action();
    let owned=(is_source(current)||transition_phase(current).is_some())
        && with_state(ctx,|s|!s.explicit_idle && s.playback.owns_nonidle());
    if owned || completion::protects_idle(ctx) {
        if !with_state(ctx,|s|core::mem::replace(&mut s.idle_block_noted,true)) {
            forge::log::prelude::info!("23605 R14 idle-request ignored from={}:{} mode={:?}",current.group,current.slot,mode);
        }
        ActionDecision::Block
    } else {
        ActionDecision::Native
    }
}

fn request(ctx: &mut MonsterContext<'_>, action: ActionId) {
    if ctx.current_action() == action {
        with_state(ctx, |state| state.playback.restart());
        return;
    }
    let before=ctx.current_action();
    let before_seed=ctx.action_seed();
    let mode = if before.group == 10 && action != IDLE {
        TransitionMode::Interrupt
    } else if ctx.network_controller().is_some() {
        TransitionMode::Normal
    } else {
        TransitionMode::Force
    };
    if action==IDLE {with_state(ctx,|s|s.explicit_idle=true);}
    ctx.request_action(action, mode);
    if action==IDLE {with_state(ctx,|s|s.explicit_idle=false);}
    let actual=ctx.current_action();
    // SDK entry request boolean proves ownership, not acceptance. Keep the
    // exact selected source and macro PC when the native terminal is vetoed.
    completion::record_request(ctx,before,before_seed,action,actual,mode);
    forge::log::prelude::info!("23605 R14 action request from={}:{} want={}:{} now={}:{}",
        before.group,before.slot,action.group,action.slot,actual.group,actual.slot);
}

fn choose(ctx: &mut MonsterContext<'_>) {
    choose_with_phase(ctx,true);
}

fn choose_with_phase(ctx: &mut MonsterContext<'_>,allow_transition:bool) {
    let (hp, max) = ctx.health();
    if hp == 0 {
        return;
    }
    let phase = with_state(ctx, |state| state.phase);
    if allow_transition && phase < 8 && max > 0 {
        let threshold = routes::PHASE_HP_SOURCE[usize::from(phase - 1)];
        if u64::from(hp) * u64::from(routes::PHASE_HP_SOURCE_MAX) <= u64::from(max) * u64::from(threshold) {
            with_state(ctx, |state| {
                state.brain.interrupt();
                state.heading = Some(ctx.yaw());
            });
            request(ctx, phase_action(phase + 1));
            return;
        }
    }
    // A native macro ending releases the next weighted draw at the same
    // decision point. Release twice at most here: continuation and new draw.
    let selection = ai::next(ctx, phase).or_else(|| ai::next(ctx, phase));
    if let Some((source, heading)) = selection {
        request_source(ctx, source, heading);
    } else {
        with_state(ctx, |state| state.heading = Some(ctx.yaw()));
        if ctx.current_action() != IDLE {
            forge::log::prelude::info!("23605 idle after phase {phase}, recognized={}", with_state(ctx, |s| s.tracking.has_recognized_hunter()));
            request(ctx, IDLE);
        }
    }
}

fn request_source(ctx: &mut MonsterContext<'_>, source: ai::SourceAction, heading: u16) {
    debug_hud::direct_request(ctx,source);
    with_state(ctx, |s| s.engaged = true);
    let action = if ctx.current_action() == SOURCE_A { SOURCE_B } else { SOURCE_A };
    with_state(ctx, |state| {
        state.heading = Some(heading);
        state.pending_source = Some(source);
        state.pending_source_id = Some(action);
    });
    request(ctx, action);
}

fn clear_motion_world(ctx: &MonsterContext<'_>) {
    let handles = with_state(ctx, |state| core::mem::take(&mut state.motion_world));
    for handle in handles {
        hde_local::retire(ctx,handle);
    }
}

fn clear_contacts(ctx: &MonsterContext<'_>) {
    clear_motion_world(ctx);
    let handles = with_state(ctx, |state| core::mem::take(&mut state.attached));
    for handle in handles {
        hde_local::retire(ctx,handle);
    }
}

unsafe extern "C" fn event(ctx: &mut MonsterContext<'_>, event: BehaviorEvent) {
    if let BehaviorEvent::AreaChanged {from,to}=event {
        ds_sdk::lifecycle::area(ctx,from,to);
        hde_events::maintenance(ctx);
        debug_hud::clear(ctx.actor_address());
        particle::stop_all();
        dark_glide::area_changed(ctx);
        eye_trail::retire(ctx.actor_address());
        eye_strip::retire(ctx.actor_address());
        with_state(ctx,|s|s.eye_trail=Default::default());
        clear_contacts(ctx);
        ctx.close_attacks();
        flight::end(ctx);
        projectile::clear(ctx);
        branches::clear(ctx);
        with_state(ctx, |state| {
            state.world_objects.clear_visuals();
            state.flight_network.clear();
            state.dynamic_flight.clear();
            state.completion_pending=None;
            state.pending_source=None;
            state.pending_source_id=None;
            state.brain.interrupt();
        });
    }
}

fn motion_steps(ctx: &MonsterContext<'_>, action: ActionId, source: Option<ai::SourceAction>) -> Vec<playback::Step> {
    if let Some(source) = source {
        let phase = with_state(ctx, |state| state.phase);
        return routes::action_steps(phase, source.group, source.slot, source.bearing)
            .iter().map(playback::Step::from_source).collect();
    }
    let idle = [routes::IDLE_CLIP];
    let death = [routes::DEATH_CLIP];
    let airborne_death = [77, 78, 82];
    let clips = if action.group == 11 {
        if action.slot == 1 { &airborne_death[..] } else { &death[..] }
    } else if let Some(clips) = reactions::stagger(ctx, action) {
        clips
    } else if let Some(phase) = transition_phase(action) {
        return routes::transition_steps(phase).iter().map(playback::Step::from_source).collect();
    } else if action == IDLE {
        &idle[..]
    } else {
        &[]
    };
    clips.iter().copied().map(playback::Step::whole).collect()
}

fn play_audio(ctx: &MonsterContext<'_>, frame: f32) {
    if !frame.is_finite() {
        return;
    }
    let due = with_state(ctx, |state| {
        state.audio.sample(port::motion_sounds(state.audio.clip), frame)
    });
    if crate::battle_visible(ctx) {
        play_monster_events(ctx, due, &BASE, &PLUS);
    }
}

fn begin_clip(ctx: &mut MonsterContext<'_>, clip: u16) -> f32 {
    begin_clip_at(ctx, clip, 0, playback::END);
    4.
}

fn begin_clip_at(ctx: &mut MonsterContext<'_>, clip: u16, first: u32, handoff: u32) {
    clear_contacts(ctx);
    flight::begin(ctx, clip, first);
    reset_clip_events(ctx, clip, first, handoff);
    play_audio(ctx, first as f32);
    visual::update_effects(ctx, clip, first as f32);
}

fn begin_admitted_clip_at(ctx:&mut MonsterContext<'_>,clip:u16,start:u32,first:u32,actual:f32,handoff:u32){
    clear_contacts(ctx);
    flight::begin(ctx,clip,start);
    reset_clip_events(ctx,clip,first,handoff);
    play_audio(ctx,actual);
    visual::update_effects(ctx,clip,actual);
}

fn reset_clip_events(ctx: &MonsterContext<'_>, clip: u16, first: u32, handoff: u32) {
    let projectile_cursor = projectile::first_event(ctx, clip, first);
    let ground_shell_cursor = projectile::first_ground_event(clip, first);
    with_state(ctx, |state| {
        let end = (handoff != playback::END).then(|| handoff.saturating_add(1));
        state.audio.begin(clip, port::motion_sounds(clip), first, end);
        state.effects = port::motion_effects(clip).partition_point(|row| u32::from(row.frame) < first);
        state.projectile_cursor = projectile_cursor;
        state.ground_shell_cursor = ground_shell_cursor;
        state.brain.begin_clip(first);
    });
}

fn motion_speed(ctx: &MonsterContext<'_>, phase: u8, clip: u16) -> f32 {
    if ctx.current_action().group != 3 || matches!(clip, 190 | 191 | 195) {
        1.
    } else if ctx.tail_detached() {
        1.4
    } else {
        routes::PHASE_SPEED[usize::from(phase - 1)]
    }
}

fn placed_position(ctx: &MonsterContext<'_>, clip: u16, stamp: u32, phase: u8, row: u16, joint: i16) -> Option<[f32; 3]> {
    let anchor = hit_callbacks::placed_anchor(clip, stamp, phase, row);
    let joint = anchor.as_ref().map_or(joint, |anchor| anchor.joint);
    let origin = ctx.simulation_position();
    let mut position = match joint {
        -1 => origin,
        -2 => Target::motion_target(ctx)?,
        _ => ctx.character().joint_position(joint as u16)?,
    };
    if let Some(anchor) = anchor {
        let [mut x, y, mut z] = anchor.offset;
        if anchor.local_offset {
            let (sin, cos) = Angle::from_units(ctx.yaw()).sin_cos();
            (x, z) = (x * cos + z * sin, -x * sin + z * cos);
        }
        position[0] += x;
        position[1] += y;
        position[2] += z;
        position[1] = match anchor.ground {
            1 => ctx.character().floor_at(origin)?,
            2 => ctx.character().floor_at(position)?,
            _ => position[1],
        };
    }
    Some(position)
}

fn on_marker(ctx: &mut MonsterContext<'_>, clip: u16, stamp: u32, sample: f32) {
    let (phase, source) = with_state(ctx, |state| (state.phase, state.source));
    dark_glide::start(ctx,clip,stamp,phase);
    let speed = motion_speed(ctx, phase, clip);
    let elapsed = (sample - stamp as f32).max(0.) / speed;
    if ctx.health().0 > 0 && battle_execute(ctx) {
        for (i,&row) in routes::strikes_for_phase(clip, stamp, phase).iter().enumerate() {
            let key=world_ledger::marker_key(ctx,clip,row);
            let handle = hde_local::attached(ctx,row,elapsed,key,(stamp<<8)|i as u32);
            if ctx.current_action().group == 10 {
                forge::log::prelude::info!("23605 R12 reaction marker clip={clip} frame={stamp} row={row} handle={handle:?}");
            }
            if let Some(handle) = handle {
                with_state(ctx, |state| state.attached.push(handle));
            }
        }
        for (i,&(row, joint)) in routes::placed_strikes_for_phase(clip, stamp, phase).iter().enumerate() {
            if clip == 156 && stamp == 60
                && source.is_some_and(|source| routes::is_slot_77(phase, source.group, source.slot, clip))
            {
                continue;
            }
            if let Some(position) = placed_position(ctx, clip, stamp, phase, row, joint) {
                if row == port::ATTACK_LEGACY_147.0 && crate::battle_visible(ctx)
                    && let Some(effect) = source_fx::placed_effect(clip, stamp, phase)
                {
                    // The paired attack rows share this anchor and one world burst.
                    unsafe { particle::burst(effect, Anchor::World(position, 0)); }
                }
                let attack = WorldAttack {
                    row,
                    yaw: ctx.yaw(),
                    position,
                    scale: 1.,
                    delay: 0.,
                    elapsed,
                    damage_flags: 0,
                };
                let handle=hde_events::spawn(ctx,&attack,world_ledger::marker_key(ctx,clip,row),0x01000000|(stamp<<8)|i as u32);
                if clip==116 {
                    forge::log::prelude::info!("23605 R12 placed clip={clip} row={row} position={position:?} handle={handle:?}");
                }
            }
        }
    }
    if battle_execute(ctx) {
        if ctx.health().0 > 0
            && let Some(row) = source_fx::motion_world_row(clip, stamp)
        {
            let attack = WorldAttack {
                row, yaw: ctx.yaw(), position: ctx.simulation_position(),
                scale: 1., delay: 0., elapsed, damage_flags: 0,
            };
            let handle = hde_events::spawn(ctx,&attack,world_ledger::marker_key(ctx,clip,row),0x02000000|(stamp<<8));
            if let Some(handle) = handle {
                with_state(ctx, |state| state.motion_world.push(handle));
            }
            forge::log::prelude::info!("23605 R22 motion world clip={clip} sample={stamp} row={row} handle={handle:?}");
        }
        source_fx::marker(ctx, clip, stamp, elapsed);
    }
    if battle_visible(ctx) {
        terrain::marker(ctx, clip, stamp);
        let anchor = Anchor::World(ctx.character().position(), ctx.yaw());
        for &particle in routes::particles(clip, stamp) {
            unsafe { crate::particle::burst(particle, anchor) };
        }
    }
}

// A missing scene or area 255 is not a rendered summit. The authoritative
// actor can still be ticking while its owner is in another area of the same
// quest; only the local content/rendering is cleared in that case.
fn battle_quest()->bool {
    matches!(mhgu_sdk::scene::Scene::current(), Some(mhgu_sdk::scene::Scene::Quest(q)) if q.number()==11023605 && q.map_id().get()==72)
}
fn battle_actor(ctx:&MonsterContext<'_>)->bool {
    battle_quest() && ctx.character().area()==1
}
fn battle_visible(ctx:&MonsterContext<'_>)->bool {
    battle_actor(ctx) && mhgu_sdk::scene::Scene::active_area()==Some(1)
}
fn battle_execute(ctx:&MonsterContext<'_>)->bool {
    battle_actor(ctx) && (ctx.locally_owned() || battle_visible(ctx))
}
fn play_visible_monster_at(ctx:&MonsterContext<'_>,cue:u8,point:[f32;3]) {
    if battle_visible(ctx){BASE.play_monster_at(ctx,cue,point);}
}
fn leave_visible_scene(ctx:&mut MonsterContext<'_>,exit:bool){
    let owner=ctx.actor_address();
    debug_hud::clear(owner);
    dark_glide::area_changed(ctx);
    eye_trail::retire(owner);
    eye_strip::retire(owner);
    // A camera/roster-area change is not an authority loss. A host still
    // owning the actual arena actor must preserve established native contacts,
    // scheduled projectile/branch state, and flight checkpoint continuity.
    let keep_owner = !exit && ctx.locally_owned() && battle_actor(ctx);
    if !keep_owner {
        clear_contacts(ctx);ctx.close_attacks();hde_local::close_all(owner);
        projectile::clear(ctx);
        branches::clear(ctx);
    }
    particle::stop_all();
    hde_events::maintenance(ctx);
    with_state(ctx,|s|{
        s.eye_trail=Default::default();
        s.world_objects.clear_visuals();
        if !keep_owner {s.flight_network.clear();s.dynamic_flight.clear();}
    });
}
unsafe extern "C" fn tick(ctx: &mut MonsterContext<'_>, action: ActionId) {
    let quest=battle_quest();
    let visible=battle_visible(ctx);
    let (left,exit)=with_state(ctx,|s|{
        (core::mem::replace(&mut s.scene_visible,visible)&&!visible,
         core::mem::replace(&mut s.quest_present,quest)&&!quest)
    });
    if left||exit {leave_visible_scene(ctx,exit);}
    if exit{
        hde_events::exit_scope(ctx);
        hde_local::exit_scope(ctx);
        fog_carrier::retire(ctx.actor_address());
        flight::end(ctx);
        bgm::update(ctx,with_state(ctx,|s|s.phase));
    }
    if !quest{return;}
    world_receipt::opt_in_quest(); // optional shared runtime may load after actor creation.
    debug_hud::observe(ctx);
    let (hp, max) = ctx.health();
    let frames = scene_frames();
    ds_sdk::lifecycle::frame(ctx,action);
    hde_local::tick(ctx,frames);
    hde_events::maintenance(ctx);
    if network::observe_authority(ctx){
        // Native authority changes invalidate every old local content contact
        // except a separately proved HLT1 retained local mask1 stationary root.
        // Do not terminate already settled hunter reactions or admitted motion.
        clear_contacts(ctx);
        projectile::retire_collision(ctx);
        branches::retire_collision(ctx);
    }
    target::refresh_roster(ctx);
    if ctx.locally_owned() && hp > 0 {
        Target::update(ctx, frames);
    }
    if with_state(ctx, |state| core::mem::take(&mut state.left_summit)) {
        projectile::clear(ctx);
        branches::clear(ctx);
    }
    eye_trail::observe(ctx,frames);
    particle::report_draws();
    particle::advance(frames, hp > 0 && crate::battle_visible(ctx));
    particle::advance_terrain(frames, terrain::active(ctx));
    if ctx.entering_action() {
        hde_local::action_entry(ctx);
        particle::end_bursts();
        clear_contacts(ctx);
        ctx.close_attacks();
        let source = with_state(ctx, |state| {
            state.idle_block_noted=false;
            state.completion_pending=None;
            let received = state.stream.take_entry(action);
            state.stream.admit(action,ctx.network_controller(),ctx.locally_owned(),received.as_ref());
            let proposed = state.pending_source.take().filter(|_| state.pending_source_id == Some(action));
            state.pending_source_id=None;
            if let Some(entry) = received {
                state.phase=state.phase.max(entry.phase);
                state.heading=Some(entry.heading);
                state.source=entry.source;
            } else {
                state.source=if ctx.locally_owned() && is_source(action) { proposed } else { None };
            }
            state.source_heading=state.source.and(state.heading);
            if (!is_source(action) && action != IDLE)
                || state.source.is_some_and(|source| source.group == 3 && matches!(source.slot, 114 | 115 | 129))
            {
                state.brain.interrupt();
            }
            state.source
        });
        let segments = motion_steps(ctx, action, source);
        with_state(ctx, |state| {
            state.final_shield &= action.group == 3 && segments.iter().any(|segment| segment.clip == 193);
            state.playback.reset(segments);
        });
    }
    // Arm event cursors only once GU has bound the expected primary clip.
    playback::admit_pending(ctx);
    if ctx.current_action()!=action {return;}
    if hp>0 && action.group==3 && ctx.locally_owned() && battle_actor(ctx)
        && let Some((segment,clip))=playback::pending_watchdog(ctx,frames) {
        clear_contacts(ctx);
        ctx.close_attacks();
        projectile::clear(ctx);
        branches::clear(ctx);
        particle::stop_all();
        flight::end(ctx);
        with_state(ctx,|state|{
            state.brain.interrupt();
            state.final_shield=false;
        });
        forge::log::prelude::info!("23605 R15 admission abandoned clip={clip} segment={segment} phase={}",
            with_state(ctx,|s|s.phase));
        choose_with_phase(ctx,false);
        return;
    }
    let current_clip = with_state(ctx, |state| state.playback.active_clip());
    let character = ctx.character();
    if hp == 0 || !battle_execute(ctx)
        || current_clip != Some(character.packed_motion() & 0xff)
    {
        clear_motion_world(ctx);
    }
    let live_sample = if current_clip.is_some_and(|clip| clip == character.packed_motion() & 0xff) {
        character.motion_sample()
    } else {
        f32::NAN
    };
    let sample = with_state(ctx, |state| state.playback.limit_sample(live_sample));
    dark_glide::advance(ctx,current_clip,sample,frames);
    network::publish_checkpoint(ctx,frames);
    fog_carrier::advance(ctx);
    eye_trail::publish(ctx,current_clip,sample);
    if hp > 0 && action.group == 3 && ctx.locally_owned() && battle_actor(ctx)
        && playback::recover(ctx, frames, sample) { return; }
    playback::refresh_loop(ctx, sample);
    let (phase, final_shield) = with_state(ctx, |state| {
        // Vita class98 #50 starts on 192@230 and releases at 193@60.
        if state.phase == 8 && current_clip == Some(192) && sample >= 230. {
            state.final_shield = true;
        } else if current_clip == Some(193) && sample >= 60. {
            state.final_shield = false;
        }
        (state.phase, state.final_shield)
    });
    if hp > 0 && max > 0 {
        flight::bind_arena(ctx);
        difficulty::refresh(ctx);
        zones::apply(ctx, phase, final_shield);
    }
    static R6_SCENE: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);
    if crate::battle_visible(ctx) && !R6_SCENE.swap(true, core::sync::atomic::Ordering::Relaxed) {
        let rule = ctx.rule_state();
        forge::log::prelude::info!("23605 R12 scene area={} actor_map={} scene={:?}",
            rule.area, rule.quest_map,
            mhgu_sdk::scene::Scene::current().and_then(|s| match s {
                mhgu_sdk::scene::Scene::Quest(q) => Some((q.number(), q.map_id().get(), q.area())),
                _ => None,
            }));
    }
    bgm::update(ctx, phase);
    visual::update_tail(ctx, phase, action);
    visual::update_model(ctx, phase);
    let source = with_state(ctx, |state| state.source);
    projectile::update(ctx, current_clip, sample, frames);
    world_objects::tick(ctx,frames);
    branches::tick(ctx, current_clip, sample, frames);
    hde_events::tick(ctx,frames);
    if reactions::tick(ctx, action,frames) {
        return;
    }
    if action.group != 3 && action.group != 11 && reactions::stagger(ctx, action).is_none() {
        flight::end(ctx);
        return;
    }

    flight_network::tick(ctx,current_clip,sample,frames);
    dynamic_flight::prepare(ctx,current_clip,sample,frames);
    let hold = branches::hold_motion(ctx, current_clip, sample, frames);
    let mut handoff = None;
    if let Some(clip) = current_clip {
        play_audio(ctx, sample);
        if action.group == 3 || matches!(clip, 77 | 78 | 82) {
            handoff = flight::update(ctx, clip, sample, frames);
            handoff = dynamic_flight::gate(ctx,clip,handoff);
            ai::turn(ctx, source, clip, sample, frames);
        }
        terrain::periodic(ctx, clip);
        visual::update_effects(ctx, clip, sample);
    }
    let dynamic_step=dynamic_flight::before_playback(ctx,current_clip,sample);
    let finished = playback::tick(ctx, sample, hold, handoff);
    dynamic_flight::after_playback(ctx,dynamic_step,finished);
    if action.group == 3 {
        if let Some(clip) = with_state(ctx, |state| state.playback.active_clip()) {
            ctx.set_motion_speed(motion_speed(ctx, phase, clip));
        }
    }
    if action.group == 11 {
        // The native gather acknowledgement follows the terminal clip only.
        if finished { ctx.finish_slain_motion(); }
    } else if ctx.locally_owned() && (finished ||
        (action == IDLE && current_clip == Some(routes::IDLE_CLIP)
            && with_state(ctx, |s| s.engaged || s.phase > 1)
            && ctx.hunters_in_area().iter().any(Option::is_some))) {
        if completion::await_native(ctx,frames){return;}
        // Native idle loops need not report motion_ended. Re-enter the original
        // selector as soon as a hunter returns to an already engaged fight.
        if action.group == 10 {
            // Ordinary plugin-owned stagger has genuinely ended. Do not
            // force the EMC idle entry before rolling a live target.
            forge::log::prelude::info!("23605 R14 stagger-to-selection slot={}",action.slot);
            choose(ctx);
        } else if let Some((source, heading)) = ai::after_charge(ctx) {
            request_source(ctx, source, heading);
        } else {
            choose(ctx);
        }
    }
}

extern "C" fn bind() {
    if let Err(error) = register_port(&DEFINITION) {
        forge::log::prelude::error!("unknown-23605: {error:?}");
        return;
    }
    particle::observe_draws();
    hunter_reaction::install();
    tail_sever::install();
    tower_cart::install();
    bgm::install();
}

#[allow(clippy::not_unsafe_ptr_arg_deref)]
mod entry {
    #[forge::entry]
    fn start() {
        super::monster::when_ready(super::bind);
    }
}
