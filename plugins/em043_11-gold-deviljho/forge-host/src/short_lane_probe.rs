//! ARM-only isolated proof exports. None are registered in the target client.
//! An actual task owner must supply a verified, distinct custom trial ID.
use em043_11_source_bindings::{native_motion::m10_f2,short_lane_trial as lane};
use mhgu_sdk::monster::{ActionId,context::MonsterContext};

#[unsafe(no_mangle)]
pub unsafe extern "C" fn Em155TrialSpawn(ctx:&MonsterContext<'_>,allocated_trial_id:u32)->bool {
    lane::on_solo_spawn(ctx,allocated_trial_id)
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn Em155TrialDetect(ctx:&MonsterContext<'_>)->bool {
    lane::native_detected(ctx)
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn Em155TrialSlain(ctx:&mut MonsterContext<'_>,action:ActionId,
    confirmed_ordinary_and_matching_resource:bool)->bool {
    lane::tick_solo_slain(ctx,action,confirmed_ordinary_and_matching_resource,m10_f2::RUN10_MOTION0_SHA)
}
#[unsafe(no_mangle)]
pub extern "C" fn Em155TrialExit()->bool {
    lane::observe_solo_exit()
}
#[unsafe(no_mangle)]
pub extern "C" fn Em155TrialMacro46Length()->usize {
    lane::ORIGINAL_MACRO_46.len()
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn Em155TrialOrdinaryOpener(
    ctx:&mut MonsterContext<'_>, input:&lane::SourceTurnInput,
    source_recovery:Option<&lane::SourceTurnRecovery>
)->bool {
    lane::tick_ordinary_opener(ctx,*input,source_recovery.copied())
}

use em043_11_source_bindings::native_motion::{BodyAttackBinding,M10RunAdmission,MotionClock,M20Exit};

#[unsafe(no_mangle)]
pub unsafe extern "C" fn Em155TrialRun(ctx:&mut MonsterContext<'_>,
    combat:&mut lane::SoloCombat, clock:&MotionClock<'_>, body:&BodyAttackBinding,
    admission:&M10RunAdmission)->bool {
    combat.tick_run(ctx,MotionClock{speed:clock.speed,blend:clock.blend,markers:clock.markers,
        walk_motion0_sha256:clock.walk_motion0_sha256},*body,*admission)
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn Em155TrialAttack(ctx:&mut MonsterContext<'_>,
    combat:&mut lane::SoloCombat, clock:&MotionClock<'_>, body:&BodyAttackBinding,
    source_bit8:Option<&bool>,
    entry_order:Option<&em043_11_source_bindings::source_meter::SourceEntryOrder>)->u8 {
    match combat.tick_contact(ctx,MotionClock{speed:clock.speed,blend:clock.blend,markers:clock.markers,
        walk_motion0_sha256:clock.walk_motion0_sha256},*body,source_bit8.copied(),entry_order.copied()) {
        M20Exit::Running=>1,
        M20Exit::NaturalRecovery=>2,
        _=>0
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn Em155TrialOrdinaryRecovery(ctx:&mut MonsterContext<'_>,
    combat:&mut lane::SoloCombat, state:&lane::SourceTurnRecovery,
    idle:&lane::SourceIdlePlayback)->bool {
    combat.tick_recover(ctx,*state,*idle)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn Em155TrialSourceOrdinaryInit(ctx:&MonsterContext<'_>,
    exact_source_init:bool)->bool {
    lane::observe_ordinary_source_init(ctx,exact_source_init)
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn Em155TrialSourceMeterCommit(ctx:&MonsterContext<'_>,
    source_stream_sequence:u64,signed_source_delta:Option<&i32>)->bool {
    lane::observe_source_meter_event(ctx,source_stream_sequence,signed_source_delta.copied())
}
