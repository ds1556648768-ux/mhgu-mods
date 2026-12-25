use crate::{ai::SourceAction, begin_admitted_clip_at, flight, play_audio, playback, port, request_source, visual, with_state};
use mhgu_sdk::monster::{ActionId, TransitionMode, context::MonsterContext};

#[derive(Clone, Copy)]
struct Admission {
    before_clip:u16, before_frame:f32, left:bool, age:f32, retried:bool,
    yielded:bool, blend:f32,
}
#[derive(Clone, Copy)]
pub struct Playback {
    seed:u16,
    pending:Option<Admission>,
    slot: u8,
    clip: u16,
    hold: f32,
}

pub extern "C" fn enter(ctx: &mut MonsterContext<'_>, action: ActionId) {
    if action.group != 10 {
        return;
    }
    with_state(ctx, |state| state.reaction = None);
    if action.slot == 30 && ctx.previous_action() == ActionId::new(10, 29) {
        ctx.restart_ailment_timer();
    }
    if matches!(action.slot, 96 | 110 | 111) {
        let phase = with_state(ctx, |state| state.phase);
        if phase >= 4 {
            ctx.set_trap_frames(0.);
        } else {
            let (base, count_offset) = if action.slot == 96 {
                let base = if ctx.is_enraged() && ctx.primary_target_position().is_some() { 600 } else { 990 };
                (base, 23908)
            } else {
                (240, 23909)
            };
            let actor = ctx.actor_address();
            // C0654 has already incremented this trap type's GU use count.
            let status = unsafe { ((actor + 5160) as *const u32).read() };
            let previous = unsafe { ((status + count_offset) as *const u8).read() }.saturating_sub(1);
            let ticks = if previous >= 2 { (base / u16::from(previous)).max(30) } else { base };
            ctx.set_trap_frames(2. * f32::from(ticks));
        }
    }
}

pub fn stagger(ctx: &MonsterContext<'_>, action: ActionId) -> Option<&'static [u16]> {
    if action.group != 10 {
        return None;
    }
    let slot = action.slot;
    if matches!(slot, 114..=117) && ctx.break_reaction_part() == port::TAIL_PART {
        return Some(&[65, 83]);
    }
    match slot {
        0 => Some(&[60]),
        7 | 14 | 20 | 114..=117 => Some(&[66]),
        1 | 8 | 15 | 21 => Some(&[77, 78]),
        _ => None,
    }
}

fn play(ctx: &mut MonsterContext<'_>, slot: u8, clip: u16) {
    play_with(ctx, slot, clip, 4., 0.);
}

fn play_with(ctx: &mut MonsterContext<'_>, slot: u8, clip: u16, blend: f32, hold: f32) {
    let character=ctx.character();
    let pending=Some(Admission{before_clip:character.packed_motion()&0xff,
        before_frame:character.motion_frame().frame,left:false,age:0.,retried:false,yielded:false,blend});
    let seed=ctx.action_seed();
    // The old contact may close now. New markers, FX, sounds and timer
    // ownership may not start until GU actually binds the requested clip.
    crate::clear_contacts(ctx);
    with_state(ctx, |state| state.reaction = Some(Playback {slot,clip,hold,seed,pending}));
    ctx.play_clip_blended(clip, 0, blend);
    let _=admit(ctx,0.);
}

// GU's own enemy update runs first. If both genuine requests are missed,
// stop overriding it; never set the trap clock back to a stale snapshot or
// manufacture an ailment clear, a terminal pose or a transition to idle.
fn admit(ctx:&mut MonsterContext<'_>,frames:f32)->bool{
    let Some(state)=with_state(ctx,|s|s.reaction) else{return false;};
    let Some(mut p)=state.pending else{return true;};
    if p.yielded || state.seed!=ctx.action_seed() || ctx.health().0==0 || !crate::battle_execute(ctx){return false;}
    let character=ctx.character();
    let actual=character.packed_motion()&0xff;
    let observed=character.motion_frame();
    if actual!=state.clip {p.left=true;}
    let fresh=p.before_clip!=state.clip || p.left ||
       (playback::native_rewound(p.before_frame,observed.frame) && observed.frame<=4.+p.blend.max(0.));
    if actual==state.clip && observed.frame.is_finite() && observed.frame>=0. && !observed.ended && fresh{
        with_state(ctx,|s|if let Some(q)=s.reaction.as_mut(){q.pending=None;});
        let first=playback::first_observed_sample(0,observed.frame);
        playback::begin_reaction_at(ctx,state.clip,first);
        begin_admitted_clip_at(ctx,state.clip,0,first,observed.frame,playback::END);
        ctx.set_motion_speed(1.);
        return true;
    }
    if frames.is_finite() && frames>0. {p.age+=frames;}
    let due=p.age>=playback::ADMISSION_GRACE+p.blend.max(0.);
    if due{
        p.age=0.;
        if p.retried{p.yielded=true;}else{p.retried=true;}
    }
    with_state(ctx,|s|if let Some(q)=s.reaction.as_mut(){q.pending=Some(p);});
    if due{
        forge::log::prelude::info!("23605 R43 direct reaction missing native clip slot={} seed={} want={} observed={} retry={}",state.slot,state.seed,state.clip,actual,!p.yielded);
        if !p.yielded{ctx.play_clip_blended(state.clip,0,0.);}
    }
    false
}

fn request(ctx: &mut MonsterContext<'_>, slot: u8) {
    if ctx.locally_owned() {
        ctx.request_action(ActionId::new(10, slot), TransitionMode::Interrupt);
    }
}

fn recover(ctx: &mut MonsterContext<'_>) {
    if ctx.locally_owned() {
        ctx.resume_emc_at_state(0);
    }
}

// Playback is driven by FZ 4:11 (paralysis), 0:20/27 (fall/hold),
// 0:33/34 (recovery), 4:12/13 (pitfall), 2:23 (exit) and 4:23 (shock trap).
// GU retains buildup, countdown, trap ownership and wake-on-hit.
pub fn tick(ctx: &mut MonsterContext<'_>, action: ActionId,frames:f32) -> bool {
    if action.group != 10 {
        return false;
    }
    let slot = action.slot;
    if matches!(slot, 96 | 110 | 111) && with_state(ctx, |state| state.phase >= 4) {
        if ctx.locally_owned() {
            let mut position = ctx.simulation_position();
            if let Some(floor) = ctx.character().floor_at(position) && position[1] < floor {
                position[1] = floor;
                ctx.set_motion_position(position);
            }
            let escape = SourceAction {
                group: 4, slot: if slot == 96 { 24 } else { 26 }, bearing: 0, arena_target: false,
            };
            let heading = ctx.yaw();
            request_source(ctx, escape, heading);
        }
        return true;
    }
    let first = match slot {
        29 | 32 => 38,
        30 => 34,
        31 => 76,
        69 => 62,
        96 => 95,
        97 => 96,
        98 => 18,
        99..=102 => 97,
        110 | 111 => 60,
        _ => return false,
    };
    let Some(state) = with_state(ctx, |state| state.reaction.filter(|p| p.slot == slot && p.seed==ctx.action_seed())) else {
        flight::end(ctx);
        ctx.take_action_entry();
        let hold = if matches!(slot, 96 | 110 | 111) { ctx.trap_frames() } else { 0. };
        play_with(ctx, slot, first, 4., hold);
        return true;
    };
    if !admit(ctx,frames){return true;}
    let frame = ctx.character().motion_sample();
    let live = frame.is_finite() && ctx.character().packed_motion() & 0xff == state.clip;
    if live {
        playback::dispatch(ctx, playback::Step::whole(state.clip), frame);
        if ctx.current_action() != action { return true; }
        play_audio(ctx, frame);
        visual::update_effects(ctx, state.clip, frame);
    }

    let ended = live && ctx.character().motion_ended();
    let expired = ctx.ailment_frames() <= 0.;
    let trap_expired = ctx.trap_frames() <= 0.;
    match (slot, state.clip) {
        (110 | 111, 60) => {
            // Source starts the countdown only after its collapse animation.
            if live {ctx.set_trap_frames(state.hold);}
            if ended {
                play_with(ctx, slot, 76, 12., 0.);
            }
        }
        (110 | 111, 76) if trap_expired => play(ctx, slot, 62),
        (110 | 111, 76) if ended => play_with(ctx, slot, 76, 12., 0.),
        (110 | 111, 62) if ended => recover(ctx),
        (29, _) if ended => request(ctx, 30),
        (30, _) if expired => request(ctx, 69),
        (31, 76) | (32, 34) if expired => {
            ctx.finish_timed_ailment();
            play(ctx, slot, 62);
        }
        (32, 38) if ended => {
            // Start the full source KO hold when the fall reaches the floor.
            ctx.restart_ailment_timer();
            play(ctx, slot, 34);
        }
        (31 | 32 | 69, 62) | (98, _) if ended => recover(ctx),
        (96, 95) => {
            if live {ctx.set_trap_frames(state.hold);}
            if ended {
                request(ctx, 97);
            }
        }
        (97, _) if trap_expired => request(ctx, 98),
        (99, _) if ended && !expired => request(ctx, 100),
        (99..=102, _) if expired => request(ctx, if trap_expired { 98 } else { 97 }),
        (30 | 31 | 32 | 97 | 100..=102, _) if ended => play(ctx, slot, state.clip),
        _ => {}
    }
    true
}
