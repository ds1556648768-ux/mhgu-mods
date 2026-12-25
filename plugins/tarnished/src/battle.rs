use crate::{
    ash,
    controls::{self, Pad},
    equipment::{self, Binding},
    media,
    motion::PRIVATE,
    moveset::{self, Branch, Key, Move, PullStep},
};
use mhgu_sdk::{
    combat::collision::hurt::HurtScene,
    hunter::{
        Hunter,
        party::{self, HunterStates, Role},
    },
    monster::context::MonsterContext,
    weapon::{
        controller::ExitReason,
        style::{
            Input, PASS, action, guard,
            input::{self, Buttons},
            movement, remote,
        },
    },
};

pub static PLAYBACK: remote::Playback = remote::Playback {
    tick: peer,
    observe: None,
    action_state: None,
};

struct Playback {
    index: usize,
    id: u8,
    packed: u16,
    blades: media::Blades,
    take: u8,
    previous: f32,
    elapsed: f32,
    queued: Option<Branch>,
    pull: Option<PullStep>,
}

#[derive(Default)]
struct State {
    weapon: u16,
    take: u8,
    pad: Pad,
    playing: Option<Playback>,
}

static STATES: HunterStates<State> = HunterStates::new(State::default);

impl State {
    fn stop(&mut self, actor: u32) {
        if let Some(play) = self.playing.take() {
            self.take = play.take;
            unsafe {
                play.blades.cancel(actor);
                media::stop(play.index);
            }
        }
    }

    fn select(&mut self, actor: u32, binding: Binding) -> bool {
        let replaced = self.weapon != 0 && self.weapon != binding.weapon;
        if replaced {
            if let Some(play) = self.playing.take() {
                self.take = play.take;
                unsafe {
                    play.blades.cancel(actor);
                    media::stop_all(play.index);
                }
            }
            self.pad = Pad::default();
        }
        self.weapon = binding.weapon;
        replaced
    }
}

pub fn clear(actor: u32) {
    if let Some(mut state) = STATES.take(actor) {
        state.stop(actor);
    }
}

pub unsafe extern "C" fn exit(actor: u32, reason: ExitReason) {
    if reason == ExitReason::Retired {
        if let Some(play) = STATES.take(actor).and_then(|s| s.playing) {
            unsafe { media::stop_all(play.index) };
        }
    } else {
        clear(actor);
    }
}
pub unsafe extern "C" fn suspend(actor: u32) {
    clear(actor)
}

pub unsafe extern "C" fn filter(actor: u32, buttons: &mut Buttons) {
    let current = unsafe { action::current(actor) };
    if current == (1, 6) {
        return;
    }
    let active = action::custom(current.0, current.1);
    let drawn = unsafe { action::weapon_drawn(actor) };
    if unsafe { action::forced(actor) || !input::commands_enabled(actor) }
        || !(active || controls::free(current, drawn))
    {
        clear(actor);
        return;
    }
    let Some(binding) = (unsafe { equipment::resolve(actor) }) else {
        clear(actor);
        return;
    };
    STATES.with(actor, |state| {
        // During a private action the dispatcher must first reject a stale owner.
        if active && state.weapon != 0 && state.weapon != binding.weapon {
            return;
        }
        state.select(actor, binding);
        let has_ash = unsafe { ash::bound_slot_for_actor(actor, binding) }.is_some();
        if !unsafe { state.pad.capture(actor, buttons, drawn, active, has_ash) }
            && let Some(play) = &mut state.playing
        {
            play.queued = None;
        }
    });
}

pub unsafe extern "C" fn guard(actor: u32, _: *mut guard::GuardResult) -> guard::Decision {
    let (group, slot) = unsafe { action::current(actor) };
    let Some(id) = action::custom_id(group, slot) else {
        return guard::Decision::Native;
    };
    let Some(binding) = (unsafe { equipment::resolve(actor) }) else {
        return guard::Decision::Reject;
    };
    let Some((guard_id, duration)) = binding.set.graph.opening_guard else {
        return guard::Decision::Reject;
    };
    // A successful transition owns its first tick before the motion starts.
    // GU holds motion frame zero during the blend, so count scene time.
    if id == guard_id
        && !unsafe { action::forced(actor) }
        && STATES.with(actor, |state| {
            state.weapon == binding.weapon
                && match &state.playing {
                    None => unsafe { action::waiting_to_start(actor) },
                    Some(play) => play.id == id && play.elapsed < f32::from(duration),
                }
        })
    {
        guard::Decision::InPlace
    } else {
        guard::Decision::Reject
    }
}

unsafe fn affordable(actor: u32, m: &Move) -> bool {
    m.cost == 0 || unsafe { movement::has_evade_stamina(actor, f32::from(m.cost)) }
}

enum Entry {
    Draw,
    Free,
    Chain,
}

unsafe fn enter(actor: u32, binding: Binding, id: u8, entry: Entry) -> bool {
    let Some(m) = binding.set.graph.find(id) else {
        return false;
    };
    if !unsafe { affordable(actor, m) } {
        return false;
    }
    let turn = unsafe { movement::attack_turn_yaw(actor) };
    let ok = if matches!(entry, Entry::Draw) {
        unsafe { action::enter_draw_attack(actor, id) }
    } else {
        unsafe { action::enter(actor, id) }
    };
    if ok && let Some(yaw) = turn {
        // GU returns facing minus aim. Only follow-ups limit the correction to 67.5 degrees.
        let delta = -i32::from(yaw as i16);
        let turn = match entry {
            Entry::Draw | Entry::Free => delta,
            Entry::Chain => delta.clamp(-0x3000, 0x3000),
        };
        unsafe { movement::turn(actor, turn as u16) };
    }
    ok
}

unsafe fn neutral(
    actor: u32,
    input: &Input,
    binding: Binding,
    drawn: bool,
    key: Option<Key>,
) -> bool {
    if unsafe { action::activate_hunter_art(actor) } {
        return true;
    }
    let Some(key) = key else { return false };
    if !drawn
        && key == Key::X
        && input.stick_strength < 48
        && matches!(unsafe { action::current(actor) }, (1, 0 | 46))
    {
        return unsafe { action::transition_to(actor, 1, 1) };
    }
    if key == Key::Ash {
        let Some(slot) = (unsafe { ash::bound_slot_for_actor(actor, binding) }) else {
            return false;
        };
        let entry = if drawn { Entry::Free } else { Entry::Draw };
        return unsafe { enter(actor, binding, slot, entry) };
    }
    let graph = &binding.set.graph;
    let (links, entry) = if drawn {
        (graph.drawn, Entry::Free)
    } else {
        (graph.draw, Entry::Draw)
    };
    moveset::next(links, key).is_some_and(|id| unsafe { enter(actor, binding, id, entry) })
}

unsafe fn start(
    hunter: Hunter<'_>,
    binding: Binding,
    index: usize,
    m: &Move,
    controlled: bool,
    take: u8,
) -> Option<Playback> {
    let actor = hunter.actor_address();
    if controlled && !unsafe { affordable(actor, m) } {
        return None;
    }
    unsafe {
        let character = hunter.character();
        let previous = character.packed_motion();
        let sample = character.motion_frame();
        let slot = if action::weapon_drawn(actor) {
            m.slot
        } else {
            binding.set.graph.transfer.draw_variant(m.slot)
        };
        let blend = if slot == m.slot
            && sample.blend <= 0.
            && binding.set.motions.group(actor, previous).is_some()
        {
            binding
                .set
                .graph
                .blend(previous as u8 & 0x7f, sample.frame, m)
        } else {
            m.timeline.blend_in
        };
        action::start_weapon_state(actor);
        action::set_weapon_drawn(actor, true);
        let packed = action::play_motion(actor, PRIVATE | u32::from(slot), 0., f32::from(blend))?;
        if controlled && m.cost != 0 {
            movement::spend_stamina(actor, f32::from(m.cost), 0.);
        }
        Some(Playback {
            index,
            id: m.slot,
            packed,
            blades: media::Blades::default(),
            take,
            previous: -1.,
            elapsed: 0.,
            queued: None,
            pull: None,
        })
    }
}

unsafe fn advance(
    hunter: Hunter<'_>,
    binding: Binding,
    play: &mut Playback,
    m: &Move,
    controls: Option<(&Pad, Option<Key>)>,
) -> bool {
    let actor = hunter.actor_address();
    let character = hunter.character();
    let sample = character.motion_frame();
    if controls.is_none() && character.packed_motion() != play.packed {
        // GU can briefly replace a peer's layer while receiving a position packet.
        // Resume at the last evaluated frame without replaying contacts or cues.
        if let Some(packed) = unsafe {
            action::play_motion(
                actor,
                PRIVATE | u32::from(play.packed & 0x7f),
                play.previous.max(0.),
                0.,
            )
        } {
            play.packed = packed;
        }
        return true;
    }
    if character.packed_motion() != play.packed || sample.frame < play.previous {
        return false;
    }
    let now = sample.frame;
    for &(time, cue) in m.timeline.cues {
        let frame = f32::from(time);
        if play.previous < frame && now >= frame {
            unsafe { binding.set.cue(hunter, play.index, cue, &mut play.take) };
        }
    }
    for &hit in m.hits {
        if let Some(duration) = hit.remaining(play.previous, now) {
            unsafe { binding.set.strike(hunter, hit, duration, &mut play.blades) };
        }
    }
    if let Some(step) = m.pull.and_then(|pull| pull.step(play.previous, now)) {
        play.pull = Some(step);
    }
    play.previous = now;
    let Some((pad, key)) = controls else {
        return true;
    };
    play.elapsed += character.scene_frames();
    let graph = &binding.set.graph;
    if let Some(release) = graph.release(m.slot, now, pad.holding_a()) {
        // Only the owner resolves release. Send the ordinary attack as an
        // action change so peers follow the same branch without reading A.
        return !unsafe { action::enter(actor, release) };
    }
    if now >= f32::from(m.timeline.chain) && unsafe { action::activate_hunter_art(actor) } {
        return false;
    }
    let ash_slot = unsafe { ash::bound_slot_for_actor(actor, binding) };
    if let Some(branch) = m.branch(now, key, ash_slot, &mut play.queued) {
        let accepted = match branch {
            Branch::Roll(world_yaw) => unsafe {
                let accepted =
                    movement::has_evade_stamina(actor, 150.) && action::transition_to(actor, 1, 6);
                if accepted {
                    movement::set_facing(actor, world_yaw);
                }
                accepted
            },
            Branch::Sheathe => unsafe { action::transition_to(actor, 1, 2) },
            Branch::Attack(id) => {
                // A short press may already have ended in the input buffer.
                let next = graph.release(id, 0., pad.holding_a()).unwrap_or(id);
                unsafe { enter(actor, binding, next, Entry::Chain) }
            }
        };
        if accepted {
            return false;
        }
    }
    if sample.complete() || now >= f32::from(m.timeline.recover) {
        // GU's return-to-idle path adds two frames to a positive blend.
        unsafe {
            action::finish_weapon_state_with_blend(actor, m.timeline.blend_out.saturating_sub(2))
        };
        return false;
    }
    true
}

unsafe fn dispatch(
    hunter: Hunter<'_>,
    binding: Binding,
    id: u8,
    state: &mut State,
    local: bool,
    key: Option<Key>,
) {
    let actor = hunter.actor_address();
    let Some(m) = binding.set.graph.find(id) else {
        state.stop(actor);
        if local {
            unsafe { action::abort_weapon_motion(actor) };
        }
        return;
    };
    if unsafe { action::waiting_to_start(actor) }
        || (!local && state.playing.as_ref().is_none_or(|p| p.id != id))
    {
        state.stop(actor);
        state.playing = hunter.member().and_then(|member| unsafe {
            start(hunter, binding, member.index(), m, local, state.take)
        });
    }
    let Some(play) = state.playing.as_mut().filter(|p| p.id == id) else {
        state.stop(actor);
        if local {
            unsafe { action::abort_weapon_motion(actor) };
        }
        return;
    };
    if !unsafe { advance(hunter, binding, play, m, local.then_some((&state.pad, key))) } {
        state.stop(actor);
        if local && hunter.current_action() == (action::GROUP, action::slot(id)) {
            unsafe { action::abort_weapon_motion(actor) };
        }
    }
}

pub unsafe extern "C" fn update(actor: u32, input: &Input) -> u32 {
    let Some(hunter) = (unsafe { Hunter::from_raw(actor) }) else {
        return PASS;
    };
    let current = hunter.current_action();
    if current.0 == 64 || unsafe { action::forced(actor) } {
        clear(actor);
        return PASS;
    }
    if current == (1, 6) {
        return PASS;
    }
    let active = action::custom_id(current.0, current.1);
    let Some(binding) = (unsafe { equipment::resolve(actor) }) else {
        clear(actor);
        if active.is_some() {
            unsafe { action::abort_weapon_motion(actor) };
            return 0;
        }
        return PASS;
    };
    STATES
        .try_with(actor, |state| unsafe {
            let replaced = state.select(actor, binding);
            let drawn = action::weapon_drawn(actor);
            let key = state.pad.take(drawn);
            if let Some(id) = active {
                if replaced {
                    action::abort_weapon_motion(actor);
                    return 0;
                }
                dispatch(hunter, binding, id, state, true, key);
            } else {
                state.stop(actor);
                if !controls::free(current, drawn)
                    || !input::commands_enabled(actor)
                    || hunter.airborne()
                    || !neutral(actor, input, binding, drawn, key)
                {
                    return PASS;
                }
            }
            // Check the accepted action, including the first tick before its
            // motion starts. Stop refreshing as soon as GU takes over.
            let (group, slot) = hunter.current_action();
            let graph = &binding.set.graph;
            if let Some(m) = action::custom_id(group, slot).and_then(|id| graph.find(id)) {
                let armor = f32::from(graph.super_armor_frames);
                hunter.grant_super_armor(armor);
                if let Some((start, end)) = m.timeline.heavy_armor {
                    let frame = match &state.playing {
                        Some(play) if play.id == m.slot => play.previous.max(0.),
                        _ => 0.,
                    };
                    let remaining = f32::from(end) - frame;
                    if frame >= f32::from(start) && remaining > 0. {
                        hunter.grant_impact_resistance(remaining.min(armor));
                    }
                }
            }
            0
        })
        .unwrap_or(PASS)
}

unsafe extern "C" fn peer(actor: u32, id: u8) {
    let Some(member) = party::member(actor).filter(|m| m.role == Role::Remote) else {
        return;
    };
    let Some(hunter) = (unsafe { member.hunter() }) else {
        return;
    };
    if !hunter.in_displayed_area() || unsafe { action::forced(actor) } {
        clear(actor);
        return;
    }
    let Some(binding) = (unsafe { equipment::resolve(actor) }) else {
        clear(actor);
        return;
    };
    STATES.update_peer(member.index(), actor, |state, changed| {
        if changed {
            unsafe { media::stop(member.index()) };
        }
        state.select(actor, binding);
        unsafe { dispatch(hunter, binding, id, state, false, None) };
    });
}

pub extern "C" fn gravity(scene: &HurtScene<'_>, active: bool) {
    let local_actor = scene.hunter().actor_address();
    if active {
        pull_from(scene, scene.hunter());
    }
    crate::shock::step_terrain_for(scene, local_actor);
    // Only the player pass visits remote casters. A simulated hunter gets its own pass.
    if !scene
        .hunter()
        .member()
        .is_some_and(|m| m.role == Role::Player)
    {
        return;
    }
    let Some(roster) = (unsafe { party::Roster::current() }) else {
        return;
    };
    for member in roster.iter().filter(|m| m.role == Role::Remote) {
        crate::shock::step_terrain_for(scene, member.actor);
        if STATES.owner(member.actor).is_none() {
            continue;
        }
        let Some(hunter) = (unsafe { member.hunter() }) else {
            continue;
        };
        let (group, slot) = hunter.current_action();
        if !action::custom(group, slot)
            || member.style() != Some(crate::STYLE_ID)
            || hunter.area() != scene.area()
            || unsafe { action::forced(member.actor) }
        {
            clear(member.actor);
        } else {
            pull_from(scene, hunter);
        }
    }
}

fn pull_from(scene: &HurtScene<'_>, hunter: Hunter<'_>) {
    let actor = hunter.actor_address();
    let Some(step) = STATES.with(actor, |state| {
        let play = state.playing.as_mut()?;
        if hunter.current_action() != (action::GROUP, action::slot(play.id)) {
            return None;
        }
        play.pull.take()
    }) else {
        return;
    };
    let [x, y, z] = hunter.character().position();
    'targets: for target in scene.monsters().filter(|monster| monster.locally_owned()) {
        // The scene supplies live same-area uEnemy instances for this pass.
        let Some(mut enemy) = (unsafe { MonsterContext::from_raw(target.actor_address()) }) else {
            continue;
        };
        let [mx, my, mz] = enemy.simulation_position();
        let (dx, dz) = (x - mx, z - mz);
        let distance = libm::sqrtf(dx * dx + dz * dz);
        let travel = step.travel(distance);
        if travel <= 0.
            || (my - y).abs() > 80.
            || (my - enemy.ground_height()).abs() > 18.
            || scene.terrain([mx, my + 32., mz], [x, y + 32., z]).is_some()
        {
            continue;
        }
        // Preserve the old two-frame ground probe spacing even on a late tick.
        let mut destination = [mx, my, mz];
        let segments = libm::ceilf(travel / 20.) as u32;
        for i in 1..=segments {
            let ratio = travel / distance * (i as f32 / segments as f32);
            destination[0] = mx + dx * ratio;
            destination[2] = mz + dz * ratio;
            let Some(floor) = scene.surface_height(destination) else {
                continue 'targets;
            };
            if (floor - destination[1]).abs() > 24. || (floor - y).abs() > 80. {
                continue 'targets;
            }
            destination[1] = floor;
        }
        enemy.set_simulation_position(destination);
    }
}
