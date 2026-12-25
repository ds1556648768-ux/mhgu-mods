//! Shared adapter for confirmed GU-native motion bindings. No selector,
//! attack tables, clock or global hooks are owned by this module.
use mhgu_sdk::monster::{ActionId, context::{MonsterContext, MotionSegment}};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Stop {
    NaturalEnd,
    HandoffSample(u32),
}

pub struct Clip<'a> {
    pub clip: u16,
    pub start: u32,
    pub blend: f32,
    pub markers: &'a [u32],
    pub stop: Stop,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Progress { Rejected, Running, Finished }

pub fn tick_owned_motion(
    ctx: &mut MonsterContext<'_>, admitted: ActionId, spec: Clip<'_>,
    mut marker: impl FnMut(&mut MonsterContext<'_>, u32, f32),
) -> Progress {
    if ctx.current_action()!=admitted || !spec.blend.is_finite() || spec.blend<0. ||
       spec.markers.len()>=254 || spec.markers.windows(2).any(|pair| pair[0]>=pair[1]) ||
       matches!(spec.stop, Stop::HandoffSample(end) if end<=spec.start) {
        return Progress::Rejected;
    }
    let entering=ctx.entering_action();
    if !entering && ctx.character().packed_motion()!=spec.clip {
        return Progress::Rejected;
    }
    let markers=match spec.stop {
        Stop::NaturalEnd=>spec.markers,
        Stop::HandoffSample(end)=>&spec.markers[..spec.markers.partition_point(|&f| f<=end)],
    };
    let segments=[MotionSegment{clip:spec.clip, markers, transition:MotionSegment::ON_END}];
    let ended=ctx.tick_motion_sequence_local(spec.start,&segments,|_,_|spec.blend,
        |ctx, clip, sample, now| {
            if clip==spec.clip && ctx.current_action()==admitted &&
               ctx.character().packed_motion()==clip && ctx.locally_owned() &&
               ctx.health().0>0 {
                marker(ctx,sample,now);
            }
        });
    if ctx.current_action()!=admitted || ctx.character().packed_motion()!=spec.clip {
        return Progress::Rejected;
    }
    let finished=!entering && match spec.stop {
        Stop::NaturalEnd=>ended,
        Stop::HandoffSample(end)=>ctx.character().motion_sample()>=end as f32,
    };
    if finished { Progress::Finished } else { Progress::Running }
}

/// Let the actual native EMC own the next dispatch. A named but unverified
/// pending action never takes the no-pending fallback.
pub fn resume(
    ctx: &mut MonsterContext<'_>, progress: Progress,
    allowed: impl FnOnce(ActionId)->bool, allow_unqueued: bool,
) -> bool {
    if progress!=Progress::Finished || !ctx.locally_owned() || ctx.health().0==0 { return false; }
    match ctx.next_emc_action() {
        Some(next) if allowed(next)=>{
            ctx.resume_into_next_action(|pending| pending==next);
            true
        }
        None if allow_unqueued=>{
            ctx.resume_into_next_action(|_|false);
            true
        }
        _=>false
    }
}
