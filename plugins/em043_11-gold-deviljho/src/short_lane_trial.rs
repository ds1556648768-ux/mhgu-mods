//! Isolated single-actor short lane; never usable by the original double task.
use alloc::{ffi::CString,format};
use crate::source_meter::{SourceCombatMeter,SourceEntryOrder};
use mhgu_sdk::{
    entity::MonsterSpawn, monster::{ActionId,context::{MonsterContext,MotionSegment}},
    quest::QuestManager,scene::Scene,sync::Shared,
};

pub const ORIGINAL_MACRO_46: &[u8] =
    include_bytes!("../build/t126-inputs/short-lane-46/leaf-46.bin");
const SPECIES:u16=2859;
pub(crate) const SOLO_QUEST:u32=11954851;
const MAP:u8=70;
const AREA:u8=1;
const BIRTH:[f32;3]=[435.,0.,-363.];
const BOSS_SET:&[u8]=b"b_m70em043_11";
const M108: u16=108;

struct Active {attempt:core::num::NonZeroU64, quest:u32, actor:u32, spawn:MonsterSpawn, completed:bool, opener:Option<Opener>, run_admitted:bool, meter:Option<SourceCombatMeter>, meter_seeded:bool, m20_meter_committed:bool, meter_stream_seq:u64}
static SOLO:Shared<Option<Active>>=Shared::new(None);
static SEQ:core::sync::atomic::AtomicU32=core::sync::atomic::AtomicU32::new(0);

fn word16(d:&[u8],at:usize)->Option<u16>{
    Some(u16::from_le_bytes(d.get(at..at+2)?.try_into().ok()?))
}
fn word32(d:&[u8],at:usize)->Option<u32>{
    Some(u32::from_le_bytes(d.get(at..at+4)?.try_into().ok()?))
}
fn is_scene(quest:u32, s:&Scene)->bool {
    matches!(s,Scene::Quest(q) if q.number()==quest&&q.map_id().0==MAP&&!q.is_night())
}
pub fn mounted_solo(quest:u32)->Option<bool>{
    let board=QuestManager::current()?;
    let ext=CString::new(format!("nativeNX/loc/quest/questData/questData_{:07}.ext",quest)).ok()?;
    let link=CString::new(format!("nativeNX/loc/quest/questLink/questLink_{:07}.qdl",quest)).ok()?;
    let ext=board.read_romfs(&ext).ok()??;
    let link=board.read_romfs(&link).ok()??;
    let set=link.get(12..28)?;
    Some(ext.len()==369&&link.len()==308&&word32(&ext,12)==Some(quest)
      && ext.get(16)==Some(&1)&&ext.get(20)==Some(&MAP)&&ext.get(31)==Some(&1)
      && word16(&ext,32)==Some(SPECIES)&&word16(&ext,34)==Some(1)
      && word16(&ext,100)==Some(SPECIES)&&ext.get(113..165)?.iter().all(|&b|b==0)
      && set.starts_with(BOSS_SET)&&set[BOSS_SET.len()..].iter().all(|&b|b==0))
}

/// Arm only from a true same-species, isolated Slay1 spawn. No source-space
/// placeholder ID, dual task, or inferred actor identity is accepted.
pub fn on_solo_spawn(ctx:&MonsterContext<'_>, quest:u32)->bool {
    if !mhgu_sdk::service::on_game_thread() || !mhgu_sdk::quest::is_valid_custom_quest_id(quest)
       || quest!=SOLO_QUEST || ctx.kind().0!=SPECIES || !ctx.locally_owned() || ctx.character().area()!=AREA
       || ctx.simulation_position()!=BIRTH || !Scene::current().is_some_and(|s|is_scene(quest,&s))
       || mounted_solo(quest)!=Some(true) {return false;}
    let spawn=ctx.spawn();
    if spawn.set_id==u16::MAX {return false;}
    SOLO.with(|state| {
        if state.is_some(){return false;}
        let Some(attempt)=core::num::NonZeroU64::new(u64::from(SEQ.fetch_add(1,core::sync::atomic::Ordering::Relaxed))+1) else{return false;};
        *state=Some(Active{attempt,quest,actor:ctx.actor_address(),spawn,completed:false,opener:None,run_admitted:false,meter:None,meter_seeded:false,m20_meter_committed:false,meter_stream_seq:0});
        true
    })
}

pub fn owned(ctx:&MonsterContext<'_>)->bool{
    let actor=ctx.actor_address();let spawn=ctx.spawn();
    SOLO.with(|s|s.as_ref().filter(|p|p.actor==actor&&p.spawn==spawn).map(|p|p.quest))
    .is_some_and(|q|Scene::current().is_some_and(|s|is_scene(q,&s)))
}

/// Read real native target acquisition. It does not replace source macro 46's
/// own selector, facing family or recovery permissions.
pub fn native_detected(ctx:&MonsterContext<'_>)->bool{
    (owned(ctx)||pair_attempt(ctx).is_some())&&ctx.in_battle()&&ctx.health().0>0
      && ctx.primary_hunter().is_some_and(|h|h<4&&(ctx.detected_hunters()&(1<<h))!=0)
      && ctx.primary_target_zone()==Some(ctx.character().area())
}

/// With a verified ordinary (not mode12) source handler and the same model
/// bank, play M108 only after GU has entered its genuine Slay action.
pub fn tick_solo_slain(ctx:&mut MonsterContext<'_>,action:ActionId,
    ordinary_mode_confirmed:bool, motion0_sha:[u8;32])->bool
{
    if !ordinary_mode_confirmed || motion0_sha!=crate::native_motion::m10_f2::RUN10_MOTION0_SHA
       || action!=ctx.current_action() || action.group!=11 || ctx.health().0!=0
       || !owned(ctx) || !ctx.locally_owned(){return false;}
    if SOLO.with(|s|s.as_ref().is_some_and(|a|a.completed)){return true;}
    let ended=ctx.tick_motion_sequence_local(0,&[MotionSegment{
        clip:M108,markers:&[],transition:MotionSegment::ON_END
    }],|_,_|0.0,|_,_,_,_|{});
    if ended && ctx.current_action()==action && ctx.character().packed_motion()==M108
        && ctx.character().motion_ended() && owned(ctx) {
        let actor=ctx.actor_address();
        let spawn=ctx.spawn();
        let committed=SOLO.with(|s| {
            let Some(a)=s.as_mut().filter(|a|a.actor==actor&&a.spawn==spawn&&!a.completed)else{return false;};
            a.completed=true;true
        });
        if committed {
            // SDK-native corpse gather completion, not a kill counter or prize grant.
            ctx.finish_slain_motion();
        }
    }
    true
}

pub fn observe_solo_exit()->bool{
    let Some(scene)=Scene::current() else{return false;};
    SOLO.with(|s|{
        let exits=s.as_ref().is_some_and(|a|match &scene{
            Scene::Village(_)|Scene::Lobby(_)=>true,
            Scene::Quest(q)=>q.number()!=a.quest,
            _=>false,
        });
        if exits {*s=None;} exits
    })
}

// The isolation adapts the ordinary 1:18 -> 1:5 branch only. It uses
// GU's already accepted action word as the corresponding owned RNG input,
// not a new generator or the unrelated source interpreter 0x84 state.
#[derive(Clone, Copy)]
pub struct SourceTurnInput {
    pub motion_speed:f32,
    pub motion_blend:f32,
    pub motion0_sha:[u8;32],
}
#[derive(Clone, Copy)]
struct Opener { hunter:u32, target_yaw:u16, clip:u16, last:f32, turn_complete:bool, scheduled:bool }
#[derive(Clone, Copy)]
pub struct SourceTurnRecovery {
    /// Same spawn's authoritative em155 values consumed by 81b4a890.
    /// Do not fill these from unrelated GU fields or a successful request.
    pub rage_since_active_aa6:bool,
    pub rage_remaining_aa4:i16,
    pub pending_rage_aa8:bool,
    pub branch_flags_cc4:u8,
    pub source_meter:crate::source_meter::SourceCombatMeter,
    /// Native/translated original consumer has reached its verified normal
    /// macro-return edge (0:1 is NOT itself proof of this publication).
    pub original_macro_return:bool,
}
impl SourceTurnRecovery {
    fn ordinary_fallback(self)->bool {
        if self.branch_flags_cc4&0x0c!=0
            || (self.rage_since_active_aa6 && self.rage_remaining_aa4<=0)
            || (!self.rage_since_active_aa6 && self.pending_rage_aa8) {
            return false;
        }
        // Bit8 clear: +A8C <= signed(+A98/2) requests 0:4 when
        // not currently enraged. Not a universal reset on motion end.
        self.rage_since_active_aa6 ||
            self.source_meter.ordinary_recovery_above_half()
    }
}

const TURN:ActionId=ActionId::new(3,130);
const RUN:ActionId=ActionId::new(3,128);
const HUNTER_BANDS:&[u8;32]=include_bytes!("../build/t126-inputs/short-lane-46/em155-hunter-profile-0-1.bin");

fn same_local_hunter<'a>(ctx:&'a MonsterContext<'_>)->Option<mhgu_sdk::hunter::Hunter<'a>> {
    // Source 816B143A distinguishes locally controlled same-player target.
    // Our isolated lane excludes remote hunter/replica and object targets.
    if !mhgu_sdk::service::on_game_thread() || !native_detected(ctx){return None;}
    let target=ctx.primary_hunter_actor()?;
    let local=unsafe { mhgu_sdk::hunter::Hunter::local()? };
    (target.actor_address()==local.actor_address()
        && target.area()==ctx.character().area()
        && target.is_quest()).then_some(target)
}

fn source_hunter_band(ctx:&MonsterContext<'_>,native:[f32;3])->Option<usize> {
    // Source 8169C81C uses the selected hunter's actual XYZ, not planar range.
    let origin=ctx.simulation_position();
    let [dx,dy,dz]=core::array::from_fn(|i|native[i]-origin[i]);
    let distance_squared=dx*dx+dy*dy+dz*dz;
    if !distance_squared.is_finite(){return None;}
    let rank=usize::from(ctx.is_enraged());
    let bytes=&HUNTER_BANDS[rank*16..(rank+1)*16];
    Some(bytes.chunks_exact(4).position(|b|{
        let limit=f32::from_le_bytes(b.try_into().expect("4 byte band"));
        limit>=0. && distance_squared<=limit*limit
    }).unwrap_or(4))
}

pub fn tick_ordinary_opener(ctx:&mut MonsterContext<'_>, input:SourceTurnInput,
    recovery:Option<SourceTurnRecovery>)->bool {
    use mhgu_sdk::geometry::Angle;
    if !native_detected(ctx) || !ctx.locally_owned()
        || input.motion0_sha!=crate::native_motion::m10_f2::RUN10_MOTION0_SHA {return false;}
    let action=ctx.current_action();
    if action==RUN {
        // Scheduling or an SDK bool is not arrival. Only current native slot
        // on the matching, live trial actor confirms execution handover.
        return SOLO.with(|state| {
            let Some(a)=state.as_mut() else{return false;};
            if let Some(opener)=a.opener.take(){a.run_admitted=opener.scheduled;}
            a.run_admitted
        });
    }
    if action!=TURN || ctx.next_emc_action()!=Some(RUN) {return false;}
    let yaw=Angle::from_units(ctx.yaw());
    if ctx.entering_action() {
        // Both source readers (81b4cb24 and 816a35d2) use the same saved
        // point and bearing-to-yaw transform, not two independent bearings.
        // The narrow real-hunter route uses GU's native selected target
        // position and snapshots its heading at action entry. Exclude
        // rounding-ambiguous edges between source and GU angle encoders.
        let Some(live_hunter)=same_local_hunter(ctx) else{return false;};
        let hunter=live_hunter.actor_address();
        let point=live_hunter.character().position();
        let Some(band)=source_hunter_band(ctx,point) else{return false;};
        let from=ctx.simulation_position();
        if (from[0],from[2])==(point[0],point[2]) {return false;}
        let target=mhgu_sdk::geometry::Bearing::between_xz(
            (from[0],from[2]),(point[0],point[2])).yaw;
        let delta=yaw.delta_to(target);
        let absolute=delta.unsigned_abs();
        if ctx.action_seed()%3==0 || matches!(band,1..=3) || absolute>=16382
            || absolute.abs_diff(4096)<=2
            || !input.motion_speed.is_finite() || input.motion_speed<=0.
            || !input.motion_blend.is_finite() || input.motion_blend<0. {return false;}
        let clip=if absolute<=4096 {32} else if delta<0 {7} else {8};
        SOLO.with(|s| {
            if let Some(owner)=s.as_mut() {
                owner.run_admitted=false;
                owner.m20_meter_committed=false;
                owner.opener=Some(Opener{hunter,target_yaw:target.units(),clip,last:-1.,turn_complete:false,scheduled:false});
            }
        });
        // 6..42 is the turn controller's window and rate divisor. The
        // source playback call itself is clip(..., first=0, flags=0).
        ctx.tick_motion_sequence_local(0,&[MotionSegment{
            clip,markers:&[],transition:MotionSegment::ON_END
        }],|_,_|input.motion_blend,|_,_,_,_|{});
        ctx.set_motion_speed(input.motion_speed);
        return true;
    }
    let Some(hunter)=same_local_hunter(ctx).map(|h|h.actor_address()) else {return false;};
    let f=ctx.character().motion_frame();
    let (turn,terminal)=SOLO.with(|s|{
        let Some(active)=s.as_mut().and_then(|a|a.opener.as_mut()) else{return (None,false);};
        if active.hunter!=hunter || active.clip!=ctx.character().packed_motion()||active.scheduled {return (None,false);}
        if active.turn_complete{return (None,true);}
        if !f.frame.is_finite()||!f.next.is_finite()||f.next<=f.frame
            || f.frame<=active.last || !(6. ..42.).contains(&f.frame)
            || !input.motion_speed.is_finite() || input.motion_speed<=0. {return (None,false);}
        active.last=f.frame;
        // 816a36ca uses 16384 / ((42-6)/2), times source animation rate
        // and percent modifier. This ordinary submit route clears that
        // modifier. Cap domain; do not clamp an invalid clock to default.
        let step=(16384_f32/18.*input.motion_speed) as u32;
        if !(1..=16384).contains(&step) {return (None,false);}
        let target=Angle::from_units(active.target_yaw);
        let signed=yaw.delta_to(target);
        if u32::from(signed.unsigned_abs())<step {
            if signed==0 {active.turn_complete=true;}
            return (Some(target),active.turn_complete);
        }
        (Some(yaw.step_toward(target,step as u16)),false)
    });
    if let Some(heading)=turn {ctx.set_yaw(heading);}
    if terminal && recovery.is_some_and(|r|live_source_meter(ctx)==Some(r.source_meter) &&
        r.ordinary_fallback() && r.original_macro_return) {
        // Real GU queued EMC, same macro's already compiled M10; no second selector.
        SOLO.with(|s| {
            if let Some(active)=s.as_mut().and_then(|a|a.opener.as_mut()){active.scheduled=true;}
        });
        ctx.schedule_emc();
    }
    true
}

pub(crate) fn owns_attack(ctx:&MonsterContext<'_>,action:ActionId)->bool {
    ctx.locally_owned()&&ctx.health().0>0&&ctx.current_action()==action
       && ((owned(ctx) && SOLO.with(|s|s.as_ref().is_some_and(|a|a.run_admitted)))
           || pair_attempt(ctx).is_some())
}


// Registered source-equivalent init and event stream must confirm the fresh
// ordinary source instance. The offline probe does not claim that coverage.
pub fn observe_ordinary_source_init(ctx:&MonsterContext<'_>, exact_source_init:bool)->bool {
    if !exact_source_init || !owned(ctx) || !ctx.locally_owned() ||
       ctx.health().0==0 || ctx.in_battle() {return false;}
    SOLO.with(|state| {
        let Some(a)=state.as_mut() else{return false;};
        if a.meter_seeded{return false;}
        a.meter_seeded=true;
        a.meter=Some(SourceCombatMeter::ORDINARY_INIT);
        true
    })
}

/// Notification is after real source-equivalent meter settlement. A missing
/// signed delta invalidates the mirror; do not subtract HP or count a guard.
pub fn observe_source_meter_event(ctx:&MonsterContext<'_>,sequence:u64,committed_delta:Option<i32>)->bool {
    if !owned(ctx)||!ctx.locally_owned(){return false;}
    SOLO.with(|state|{
        let Some(a)=state.as_mut().filter(|a|a.meter_seeded) else{return false;};
        if sequence==0 || sequence<=a.meter_stream_seq {return false;}
        if a.meter_stream_seq.checked_add(1)!=Some(sequence) {
            a.meter=None; a.meter_stream_seq=sequence;
            return false;
        }
        a.meter_stream_seq=sequence;
        a.meter=a.meter.zip(committed_delta).and_then(|(m,d)|m.apply_committed_ordinary_delta(d));
        a.meter.is_some()
    })
}

fn observe_m20_meter(ctx:&MonsterContext<'_>, order:Option<SourceEntryOrder>) {
    if !owns_attack(ctx,ActionId::new(3,129)) || ctx.character().packed_motion()!=20 {return;}
    SOLO.with(|state|{
        let Some(a)=state.as_mut().filter(|a|a.meter_seeded&&!a.m20_meter_committed) else{return;};
        a.m20_meter_committed=true;
        a.meter=a.meter.zip(order).and_then(|(m,o)|m.apply_short_lane_m20(o));
    });
}

fn live_source_meter(ctx:&MonsterContext<'_>)->Option<SourceCombatMeter>{
    if !owned(ctx)||!ctx.locally_owned(){return None;}
    SOLO.with(|state|state.as_ref().and_then(|a|a.meter))
}

// State is held by the allocated isolated quest owner and never borrowed from
// the two-roster lease. The contact implementation and hit records are shared.
#[derive(Default)]
pub struct SoloCombat {
    contact:crate::native_motion::BodyContactState,
    recovery_fence:bool,
    recovery:Option<RecoveryMotion>,
}
struct RecoveryMotion { clip:u16, progressed:bool, handed_back:bool }
#[derive(Clone,Copy)]
pub struct SourceIdlePlayback {
    /// Source vslot686 selects record 2 only when actor+A78 is exactly 1.
    pub source_music_mode_a78:u8,
    pub motion0_sha:[u8;32],
    pub speed:f32,
    pub blend:f32,
}
impl SoloCombat {
    pub fn tick_run(&mut self,ctx:&mut MonsterContext<'_>,clock:crate::native_motion::MotionClock<'_>,
       body:crate::native_motion::BodyAttackBinding,
       run:crate::native_motion::M10RunAdmission)->bool {
        use crate::native_motion;
        if run.followup!=ActionId::new(3,129) ||
            body.hde_sha256!=native_motion::m20_batch::HDE_SHA ||
            body.hts_sha256!=native_motion::m20_batch::HTS_SHA {return false;}
        if !owns_attack(ctx,RUN) {return false;}
        if ctx.entering_action() {
            // Only the next actual begin, after the original turn lease
            // admitted it, can clear the prior recovery for another cycle.
            self.recovery=None;self.recovery_fence=false;
        }
        native_motion::tick_body_scoped(ctx,RUN,|_,_|Some(clock),Some(body),Some(run),&mut self.contact,true)
    }

    pub fn tick_contact(&mut self,ctx:&mut MonsterContext<'_>,clock:crate::native_motion::MotionClock<'_>,
        body:crate::native_motion::BodyAttackBinding,bit8:Option<bool>,
        order:Option<SourceEntryOrder>)->crate::native_motion::M20Exit {
        use crate::native_motion::{self,M20Exit};
        let action=ActionId::new(3,129);
        let Some(b)=native_motion::scoped_binding(action,true) else{return M20Exit::AwaitOwner;};
        if ctx.entering_action() && !self.contact.requested(action) {return M20Exit::AwaitOwner;}
        if bit8!=Some(false)||body.hde_sha256!=native_motion::m20_batch::HDE_SHA||
            body.hts_sha256!=native_motion::m20_batch::HTS_SHA {return M20Exit::AwaitOwner;}
        if self.recovery_fence || self.recovery.is_some() {return M20Exit::AwaitOwner;}
        let entering=ctx.entering_action();
        let result=native_motion::tick_m20_scoped(ctx,action,b,clock,
            native_motion::M20Admission{body,original_bit8:bit8,continuation:None,ordinary31:None},&mut self.contact,true);
        if entering && result==M20Exit::Running {observe_m20_meter(ctx,order);}
        if result==M20Exit::NaturalRecovery { self.recovery_fence=true; }
        result
    }

    /// The isolated vslot666 ordinary fallback runs original 0:1 playback
    /// before handing the unchanged cursor back. Refuse to guess a new
    /// selector state, an unregistered continuation, or any forced branch.
    pub fn tick_recover(&mut self,ctx:&mut MonsterContext<'_>,src:SourceTurnRecovery,
        idle:SourceIdlePlayback)->bool {
        let action=ActionId::new(3,129);
        if !owns_attack(ctx,action) || same_local_hunter(ctx).is_none() ||
            !live_source_meter(ctx).is_some_and(|m|m==src.source_meter) ||
            !src.ordinary_fallback() ||
            idle.motion0_sha!=crate::native_motion::m10_f2::RUN10_MOTION0_SHA ||
            !idle.speed.is_finite() || idle.speed<=0. ||
            !idle.blend.is_finite() || idle.blend<0. {return false;}
        if self.recovery.is_none() {
            if !self.recovery_fence || ctx.character().packed_motion()!=20
                || !ctx.character().motion_ended() {return false;}
            self.recovery_fence=false;
            crate::native_motion::cancel_body_contact(ctx,&mut self.contact);
            let clip=if idle.source_music_mode_a78==1 {2} else {1};
            self.recovery=Some(RecoveryMotion{clip,progressed:false,handed_back:false});
            ctx.restart_motion_sequence();
            ctx.tick_motion_sequence_local(0,&[MotionSegment{
                clip,markers:&[],transition:MotionSegment::ON_END
            }],|_,_|idle.blend,|_,_,_,_|{});
            ctx.set_motion_speed(idle.speed);
            return true;
        }
        let Some(run)=self.recovery.as_mut() else{return false;};
        if ctx.character().packed_motion()!=run.clip {return false;}
        if run.handed_back{return true;}
        let f=ctx.character().motion_frame();
        run.progressed|=f.frame.is_finite()&&f.next.is_finite()&&f.frame>0.&&f.next>f.frame;
        if run.progressed && ctx.character().motion_ended() && src.original_macro_return {
            // A registered original continuation is required. A partial
            // offline leaf may not force restart, loop itself, or guess state.
            if ctx.emc_position().is_none(){return false;}
            run.handed_back=true;
            ctx.schedule_emc();
        }
        true
    }

    pub fn cancel_contact(&mut self,ctx:&mut MonsterContext<'_>) {
        if (owned(ctx)||pair_attempt(ctx).is_some()) && ctx.locally_owned(){crate::native_motion::cancel_body_contact(ctx,&mut self.contact);
            self.recovery=None;self.recovery_fence=false;}
    }
}

pub(crate) fn admitted_attempt(ctx:&MonsterContext<'_>)->Option<core::num::NonZeroU64> {
    if let Some(attempt)=pair_attempt(ctx){return Some(attempt);}
    if !mhgu_sdk::service::on_game_thread() || !ctx.locally_owned() || !owned(ctx){return None;}
    SOLO.with(|s|s.as_ref().map(|a|a.attempt))
}

// Deliberately synthetic GU loop for the internal #11954851 harness only.
// These edges never export or consume original vslot666/0x9a claims.
pub fn native_trial_files_present()->bool {mounted_solo(SOLO_QUEST)==Some(true)}
pub fn native_trial_target(ctx:&MonsterContext<'_>)->Option<[f32;3]> {
    let h=same_local_hunter(ctx)?;
    let p=h.character().position();
    let o=ctx.simulation_position();
    let [x,y,z]=core::array::from_fn(|i|p[i]-o[i]);
    let d=x*x+y*y+z*z;
    // Limit artificial loop to a normal useful M10 range instead of
    // making an arbitrarily distant target a valid melee trial.
    (d.is_finite()&&d>1.&&d<=6000.*6000.).then_some(p)
}
pub fn admit_native_trial_run(ctx:&MonsterContext<'_>)->bool {
    if !ctx.locally_owned() || ctx.current_action()!=RUN || native_trial_target(ctx).is_none() {
        return false;
    }
    SOLO.with(|s|{
        let Some(a)=s.as_mut() else{return false;};
        a.run_admitted=true;
        true
    })
}
pub fn detach_trial_actor(actor:u32)->bool {
    SOLO.with(|s|{
        if s.as_ref().is_some_and(|p|p.actor==actor) {*s=None;true}
        else {false}
    })
}

pub const PAIR_TRIAL_QUEST:u32=11954852;
fn pair_attempt(ctx:&MonsterContext<'_>)->Option<core::num::NonZeroU64>{
    if !Scene::current().is_some_and(|s|is_scene(PAIR_TRIAL_QUEST,&s)){return None;}
    crate::pair_spawn_host::admitted_attempt(ctx)
}
pub fn native_pair_admitted(ctx:&MonsterContext<'_>)->bool{pair_attempt(ctx).is_some()}
pub fn tick_pair_slain(ctx:&mut MonsterContext<'_>,action:ActionId,completed:&mut bool){
    if *completed || action!=ctx.current_action() || action.group!=11
        || ctx.health().0!=0 || pair_attempt(ctx).is_none(){return;}
    let ended=ctx.tick_motion_sequence_local(0,&[MotionSegment{
        clip:M108,markers:&[],transition:MotionSegment::ON_END
    }],|_,_|0.0,|_,_,_,_|{});
    if ended && ctx.current_action()==action && ctx.character().packed_motion()==M108
        && ctx.character().motion_ended() && pair_attempt(ctx).is_some(){
        *completed=true;
        // Per-actor native corpse completion. Native Slay2 owns quest counting.
        ctx.finish_slain_motion();
    }
}

pub fn native_solo_admitted(ctx:&MonsterContext<'_>)->bool{owned(ctx)}
