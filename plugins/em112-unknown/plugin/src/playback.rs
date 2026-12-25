//! Per-clip motion playback with authored entry and handoff samples.
use alloc::vec::Vec;
use mhgu_sdk::monster::context::MonsterContext;

use crate::{ai, begin_admitted_clip_at, clear_contacts, on_marker, reset_clip_events, routes, with_state};

pub const END: u32 = u32::MAX;
// Clocked in native scene frames; never unbounded on a missed admission.
pub(super) const ADMISSION_GRACE: f32 = 18.;

#[derive(Clone, Copy)]
pub struct Step {
    pub clip: u16,
    pub start: u32,
    pub handoff: u32,
    pub blend: f32,
}

impl Step {
    pub fn whole(clip: u16) -> Self {
        Self { clip, start: 0, handoff: END, blend: 4. }
    }
    pub fn from_source(step: &routes::MotionStep) -> Self {
        Self {
            clip: step.clip,
            start: step.start,
            handoff: step.handoff,
            blend: f32::from(step.blend),
        }
    }

}

#[derive(Default)]
pub struct Playback {
    steps: Vec<Step>,
    segment: usize,
    source_loop:u8,
    source_loop_valid:bool,
    source_identity_valid:bool,
    marker: usize,
    previous: f32,
    started: bool,
    admitted: bool,
    wait_for_seek: bool,
    issued_sample: f32,
    issued_ended: bool,
    authored_reentry: bool,
    seek_left_clip: bool,
    wait_frames: f32,
    retried: bool,
    finished: bool,
    restart: bool,
    missing: f32,
    restored: bool,
}

impl Playback {
    pub fn reset(&mut self, steps: Vec<Step>) {
        self.missing = 0.;
        self.restored = false;
        self.steps = steps;
        self.segment = 0;
        self.source_loop=0;
        self.source_loop_valid=true;
        self.source_identity_valid=true;
        self.marker = 0;
        self.previous = 0.;
        self.started = false;
        self.admitted = false;
        self.wait_for_seek = false;
        self.issued_sample = f32::NAN;
        self.issued_ended = false;
        self.authored_reentry = false;
        self.seek_left_clip = false;
        self.wait_frames = 0.;
        self.retried = false;
        self.finished = false;
        self.restart = false;
    }

    pub fn restart(&mut self) {
        self.restart = true;
        // Same native action without a fresh authored accept cannot claim a new source identity.
        self.source_identity_valid=false;
    }

    pub(super) fn current_segment(&self)->usize{self.segment}
    pub fn source_segment(&self,clip:u16)->Option<(u8,u8)>{
        (self.source_identity_valid&&self.source_loop_valid&&self.active_clip()==Some(clip)).then_some(())?;
        Some((u8::try_from(self.segment).ok()?,self.source_loop))
    }
    pub fn active_clip(&self) -> Option<u16> {
        (self.started && self.admitted && !self.restart)
            .then(|| self.steps.get(self.segment))
            .flatten()
            .map(|step| step.clip)
    }
    /// Actual admitted terminal of the authored playback, not a request receipt.
    pub fn finished(&self) -> bool {self.started && self.admitted && self.finished && !self.restart}
    pub fn owns_nonidle(&self) -> bool {
        !self.finished && !self.restart
            && self.steps.get(self.segment).is_some_and(|step|step.clip!=routes::IDLE_CLIP)
    }
    pub fn limit_sample(&self, sample: f32) -> f32 {
        if sample.is_finite() {
            self.steps.get(self.segment).map_or(sample, |step| sample.min(step.handoff as f32))
        } else {
            sample
        }
    }

}

fn start(ctx: &mut MonsterContext<'_>, step: Step, cutoff: Option<Step>) {
    crate::clear_motion_world(ctx);
    ctx.take_action_entry();
    let previous=ctx.character().packed_motion()&0xff;
    let prior=ctx.character().motion_frame();
    with_state(ctx, |state| {
        let playback = &mut state.playback;
        playback.missing = 0.;
        playback.restored = false;
        playback.started = true;
        playback.source_loop=0;
        playback.source_loop_valid=true;
        playback.admitted = false;
        playback.wait_for_seek = previous == step.clip && step.clip != routes::IDLE_CLIP;
        playback.issued_sample = prior.frame;
        playback.issued_ended = prior.ended;
        // Caller proves it just consumed the preceding authored window.
        // Do not relax arbitrary same-slot restarts (including native loops).
        playback.authored_reentry = cutoff.is_some_and(|old| {
            old.clip == step.clip && previous == step.clip
                && old.handoff != END && prior.frame.is_finite()
                && prior.frame + 0.01 >= old.handoff as f32
                && (old.handoff as f32) - (step.start as f32) > 4.
        });
        playback.seek_left_clip = false;
        playback.wait_frames = 0.;
        playback.retried = false;
        playback.previous = step.start as f32;
        playback.marker = routes::markers(step.clip).partition_point(|&stamp| stamp < step.start);
    });
    // An existing idle loop is already admitted playback, not a new attack.
    if previous != routes::IDLE_CLIP || step.clip != routes::IDLE_CLIP {
        ctx.play_clip_blended(step.clip, step.start, step.blend);
    }
    admit_pending(ctx);
}

pub fn admit_pending(ctx: &mut MonsterContext<'_>) {
    let character=ctx.character();
    let actual=character.packed_motion()&0xff;
    let observed=character.motion_frame();
    let combat=ctx.current_action().group==3;
    let next=with_state(ctx,|state|{
        let p=&mut state.playback;
        if !p.started || p.admitted || p.finished || p.restart {return None;}
        let step=*p.steps.get(p.segment)?;
        if actual!=step.clip {
            p.seek_left_clip=true;
            return None;
        }
        if !observed.frame.is_finite() {return None;}
        let authored=step.start as f32;
        if combat && step.clip!=routes::IDLE_CLIP {
            if observed.ended || observed.frame+0.01<authored
                || (step.handoff!=END && observed.frame>step.handoff as f32) {
                return None;
            }
            // An identity match alone cannot acknowledge a same-clip seek.
            // Prove a reset relative to the actual pre-request sample or
            // observe the engine leaving and re-entering that clip.
            let rewound = native_rewound(p.issued_sample,observed.frame);
            let authored_restart = p.authored_reentry && rewound
                && observed.frame <= authored + 4. + step.blend.max(0.);
            if p.wait_for_seek && !p.seek_left_clip
                && !(p.issued_ended && rewound) && !authored_restart {
                return None;
            }
        } else if !combat && p.wait_for_seek
            && (observed.ended || (observed.frame-authored).abs()>4.) {
            // Preserve R14 noncombat handoff behavior. The living combat
            // watchdog cannot acknowledge, or forge completion of, death.
            return None;
        }
        // A late receipt is real; do not emit events crossed while waiting.
        // Keep the exact on-start event in its authored initial sample.
        let first=first_observed_sample(step.start,observed.frame);
        p.admitted=true;
        p.previous=observed.frame;
        p.marker=routes::markers(step.clip).partition_point(|&stamp|stamp<first);
        Some((p.segment,step,first))
    });
    let Some((index,step,first))=next else{return;};
    forge::log::prelude::info!("23605 R15 motion admit action={}:{} segment={} clip={} from={} native={} events_from={}",
        ctx.current_action().group,ctx.current_action().slot,index,step.clip,step.start,observed.frame,first);
    if index==0 {crate::commit_admitted_phase(ctx);}
    crate::debug_hud::admit(ctx,index,step,observed.frame);
    begin_admitted_clip_at(ctx,step.clip,step.start,first,observed.frame,step.handoff);
    dispatch(ctx,step,observed.frame);
}

// Only live, locally owned combat runs this clock. Never manufacture a
// playback or motion-end receipt; no retries reset event cursors.
pub fn pending_watchdog(ctx:&mut MonsterContext<'_>,frames:f32)->Option<(usize,u16)>{
    let actual=ctx.character().packed_motion()&0xff;
    let prior=ctx.character().motion_frame();
    let sample=prior.frame;
    let next=with_state(ctx,|state|{
        let p=&mut state.playback;
        if !p.started || p.admitted || p.finished || p.restart {return None;}
        let step=*p.steps.get(p.segment)?;
        if frames.is_finite() && frames>0. {p.wait_frames+=frames;}
        if p.wait_frames<ADMISSION_GRACE+step.blend.max(0.) {return None;}
        p.wait_frames=0.;
        if p.retried {
            p.finished=true;
            return Some((p.segment,step,false));
        }
        p.retried=true;
        p.wait_for_seek=actual==step.clip && step.clip!=routes::IDLE_CLIP;
        // Preserve a still-armed segment cutoff across the one retry. The
        // current sample could be the late result of the first seek.
        if !p.authored_reentry || !p.wait_for_seek {
            p.issued_sample=sample;
            p.issued_ended=prior.ended;
        }
        p.seek_left_clip=false;
        Some((p.segment,step,true))
    });
    let (segment,step,retry)=next?;
    forge::log::prelude::info!("23605 R15 admission timeout action={}:{} segment={} want={} got={} native={} retry={}",
        ctx.current_action().group,ctx.current_action().slot,segment,step.clip,actual,sample,retry);
    if retry {
        ctx.play_clip_blended(step.clip,step.start,0.);
        // Defer all entry until the next native observation.
        None
    } else {
        Some((segment,step.clip))
    }
}

// Only the owner of an admitted running action may repair a later native fallback to idle.
// Keep marker, audio and projectile cursors across the seek.
pub fn recover(ctx: &mut MonsterContext<'_>, frames: f32, sample: f32) -> bool {
    let actual = ctx.character().packed_motion() & 0xff;
    let idle = actual == routes::IDLE_CLIP;
    let result = with_state(ctx, |s| {
        let p = &mut s.playback;
        if !p.admitted || sample.is_finite() || p.finished || !p.started || p.restart {
            p.missing = 0.;
            return None;
        }
        let step = *p.steps.get(p.segment)?;
        if step.clip == routes::IDLE_CLIP || actual == step.clip {
            p.missing = 0.;
            return None;
        }
        if frames.is_finite() && frames > 0. { p.missing += frames; }
        // Never try to seek over a different active native animation.
        // Allow the original action slot to change first. If it stayed
        // under our ownership and this mismatch persisted, reselect once.
        let grace = if idle { 2. } else { ADMISSION_GRACE };
        if p.missing < step.blend.max(0.) + grace { return None; }
        p.missing = 0.;
        let retry = idle && !p.restored;
        p.restored = true;
        Some((step.clip, p.previous.max(step.start as f32) as u32, retry))
    });
    let Some((clip, at, retry)) = result else { return false };
    forge::log::prelude::info!("23605 R31 motion mismatch expected={clip} actual={actual} at={at} resume={retry}");
    if retry {
        ctx.play_clip_blended(clip, at, 0.);
        return true;
    }
    crate::clear_contacts(ctx);
    ctx.close_attacks();
    crate::projectile::clear(ctx);
    crate::branches::clear(ctx);
    crate::particle::stop_all();
    crate::flight::end(ctx);
    with_state(ctx, |s| {
        s.brain.interrupt();
        s.final_shield = false;
        s.playback.finished = true;
    });
    crate::choose(ctx);
    true
}

pub fn refresh_loop(ctx: &MonsterContext<'_>, sample: f32) {
    if !sample.is_finite() {
        return;
    }
    let restarted = with_state(ctx, |state| {
        let playback = &mut state.playback;
        let step = *playback.steps.get(playback.segment)?;
        if !playback.started || !playback.admitted || playback.finished || playback.restart {
            return None;
        }
        let previous = core::mem::replace(&mut playback.previous, sample);
        if step.handoff != END || sample + 1. >= previous {
            return None;
        }
        if let Some(next)=playback.source_loop.checked_add(1){playback.source_loop=next;}else{playback.source_loop_valid=false;}
        // The running contact is born at sample 2 once per charge. Keep
        // that serial across the looping stride so it cannot hit again
        // simply because the converted animation crossed its end.
        if step.clip != 17 {
            playback.marker = routes::markers(step.clip).partition_point(|&stamp| stamp < step.start);
        }
        Some(step)
    });
    if let Some(step) = restarted {
        if step.clip != 17 {
            clear_contacts(ctx);
        }
        // Native looped clips keep their action clocks and root motion, but
        // sound, FX and hit markers replay over the next animation cycle.
        let repeat_start = if step.clip == 17 { 16 } else { step.start };
        reset_clip_events(ctx, step.clip, repeat_start, step.handoff);
    }
}

// Same native evidence and late marker policy for scripted combat and direct
// GU ailment actions. A command to play a motion is not an animation receipt.
pub(super) fn native_rewound(previous:f32,current:f32)->bool{
    previous.is_finite() && current.is_finite() && current + 0.01 < previous
}
pub(super) fn first_observed_sample(start:u32,frame:f32)->u32{
    if frame<(start as f32)+1. {return start;}
    let whole=frame as u32;
    whole.saturating_add(u32::from((whole as f32)<frame))
}
pub(super) fn begin_reaction_at(ctx: &MonsterContext<'_>,clip:u16,first:u32) {
    with_state(ctx, |state| state.playback.marker =
         routes::markers(clip).partition_point(|&stamp|stamp<first));
}

pub(super) fn dispatch(ctx: &mut MonsterContext<'_>, step: Step, sample: f32) {
    if !sample.is_finite() {
        return;
    }
    let limit = sample.min(step.handoff as f32);
    let rows = routes::markers(step.clip);
    let action = ctx.current_action();
    loop {
        let marker = with_state(ctx, |state| {
            let i = state.playback.marker;
            let &stamp = rows.get(i)?;
            if stamp as f32 > limit {
                return None;
            }
            state.playback.marker = i + 1;
            Some(stamp)
        });
        let Some(stamp) = marker else {
            break;
        };
        on_marker(ctx, step.clip, stamp, limit);
        if ctx.current_action() != action {
            break;
        }
    }
}

/// Called after processing the current animated pose on both peers.
pub fn tick(ctx: &mut MonsterContext<'_>, sample: f32, hold: bool, handoff: Option<bool>) -> bool {
    let (step, started, admitted, finished) = with_state(ctx, |state| {
        let playback = &mut state.playback;
        if playback.restart {
            playback.segment = 0;
            playback.marker = 0;
            playback.finished = false;
            playback.started = false;
            playback.admitted = false;
            playback.wait_for_seek = false;
            playback.restart = false;
        }
        (playback.steps.get(playback.segment).copied(), playback.started, playback.admitted, playback.finished)
    });
    let Some(step) = step else {
        ctx.take_action_entry();
        return true;
    };
    if finished {
        return true;
    }
    if !started {
        start(ctx, step, None);
        return false;
    }
    if !admitted || !sample.is_finite() {
        return false;
    }
    let action = ctx.current_action();
    dispatch(ctx, step, sample);
    if ctx.current_action() != action || hold {
        return false;
    }
    let complete = handoff.unwrap_or_else(|| if step.handoff == END {
        ctx.character().motion_ended()
    } else {
        sample.is_finite() && sample >= step.handoff as f32
    });
    if !complete {
        return false;
    }
    let next = with_state(ctx, |state| {
        let playback = &mut state.playback;
        if let Some(next) = playback.steps.get(playback.segment + 1).copied() {
            playback.segment += 1;
            return Some(next);
        }
        playback.finished = true;
        None
    }).or_else(|| {
        let step = ai::turn_continuation(ctx, step.clip)?;
        with_state(ctx, |state| {
            let playback = &mut state.playback;
            let index = playback.segment;
            playback.steps[index] = step;
            playback.source_identity_valid=false;
            playback.finished = false;
        });
        Some(step)
    });
    if let Some(next) = next {
        // Indexing by segment preserves consecutive instances of the same
        // original clip, each with its own sound, FX and hit cursor.
        start(ctx, next, Some(step));
        false
    } else {
        true
    }
}
