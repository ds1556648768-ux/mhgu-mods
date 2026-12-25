//! A single GU execution edge for the existing authored EMC, not a selector.
//! It has no registered entry point while the original clocks and body are missing.
use mhgu_sdk::monster::{ActionId, context::MonsterContext};

use crate::ds_sdk::motion_clock;
use crate::species::{motion as packed,attack as hde_slot,joint as gu_joint,CONTACT_MOTION};
use motion_clock::{Clip,Progress,Stop};
use mhgu_sdk::geometry::Angle;

fn replay_attached(c:&mut MonsterContext<'_>,row:u16,elapsed:f32)->Option<u32>{
    #[cfg(feature="source-main")] {crate::world_net44::attach(c,row,elapsed)}
    #[cfg(not(feature="source-main"))] {c.spawn_attached_attack_with_handle(row,elapsed)}
}

const WALK_MOTION0: [u8;32] = [211, 33, 125, 135, 12, 91, 28, 231, 150, 109, 12, 248, 67, 65, 173, 2, 130, 173, 82, 208, 139, 169, 92, 136, 177, 196, 177, 25, 208, 108, 150, 101];

#[derive(Clone, Copy)]
pub struct Binding {
    pub slot: u8,
    pub source: (u8,u8),
    pub clip: u16,
    pub start: u32,
    pub incoming: u8,
    pub outgoing: u8,
    pub handoff: u32,
    // These source actions do not return directly to the GU EMC.
    pub recovery_required: bool,
}
include!(concat!(env!("OUT_DIR"), "/native_motion_bindings.rs"));

include!(concat!(env!("OUT_DIR"), "/short_motion_bindings.rs"));
pub(crate) fn scoped_binding(action:ActionId,solo:bool)->Option<Binding> {
    if !solo{return resolved_binding(action);}
    (action.group==3).then(||SHORT_BINDINGS.iter().find(|b|b.slot==action.slot).copied()).flatten()
}
fn scope_attempt(ctx:&MonsterContext<'_>,solo:bool)->Option<core::num::NonZeroU64> {
    if solo{crate::short_lane_trial::admitted_attempt(ctx)}else{crate::pair_spawn_host::admitted_attempt(ctx)}
}

/// Pure control handlers retain their source identity without inventing a clip.
pub(crate) fn source_key(action:ActionId)->Option<(u8,u8)> {
    if action.group!=3 {return None;}
    #[cfg(feature="source-main")] if let Some(key)=crate::pair_spawn_host::opening::mapped(action){return Some(key);}
    crate::species::ROUTES.iter().find(|r|r.0==action.slot).map(|r|r.1)
}

pub(crate) fn resolved_binding(action: ActionId) -> Option<Binding> {
    if action.group!=3 {return None;}
    let row=BINDINGS.iter().find(|b|b.slot==action.slot)?;
    let &(_,source,clips)=crate::species::ROUTES.iter().find(|v|
        v.0==row.slot || (matches!(row.slot,208|209) && v.1==(3,56)))?;
    (source==row.source && clips.contains(&row.clip)).then_some(*row)
}

/// The owning combat port supplies only verified GU units and generated HDE
/// markers. An unknown clock is a refusal, not the engine's default speed.
pub struct MotionClock<'a> {
    pub speed: f32,
    pub blend: f32,
    pub markers: &'a [u32],
    /// Generated from the same body ARC whose Motion0 is registered, not an
    /// inference from the mere presence of clip 34 in a pose-only archive.
    pub walk_motion0_sha256: Option<[u8;32]>,
}

pub fn tick<'a>(
    ctx: &mut MonsterContext<'_>, action: ActionId,
    clock: impl FnOnce(&MonsterContext<'_>, Binding) -> Option<MotionClock<'a>>,
    impact: impl FnMut(&mut MonsterContext<'_>, Binding, u32, f32),
) -> bool {
    // Partial compiled leaves never gain runtime authority.
    tick_scoped(ctx,action,clock,impact,false)
}

fn tick_scoped<'a>(ctx:&mut MonsterContext<'_>,action:ActionId,
    clock:impl FnOnce(&MonsterContext<'_>, Binding)->Option<MotionClock<'a>>,
    mut impact:impl FnMut(&mut MonsterContext<'_>,Binding,u32,f32),solo:bool)->bool {
    let lease=if solo {
        crate::short_lane_trial::owns_attack(ctx,action) && action==ActionId::new(3,128)
    } else {
        crate::pair_inputs::combat_inputs_ready() && crate::pair_spawn_host::owns_spawn(ctx)
            && ctx.roster_slot().is_some()
    };
    if !lease || ctx.current_action()!=action {
        return false;
    }
    let Some(b)=scoped_binding(action,solo) else { return false; };
    let Some(c)=clock(ctx,b) else { return false; };
    if !c.speed.is_finite() || c.speed<=0. { return false; }
    let walks = matches!(b.source, (1, 21..=23));
    if walks && (b.clip != 34 || !c.walk_motion0_sha256.is_some_and(|sha|
        sha==WALK_MOTION0 || sha==m21_batch::M10_M34_MOTION0_SHA ||
        sha==m23_m24_batch::MOTION_SHA || sha==CONTACT_MOTION)) {
        return false;
    }
    let progress=sample_owned(ctx,action,b,solo,c.blend,c.markers,
        |ctx,marker,now|impact(ctx,b,marker,(now-marker as f32)/c.speed));
    match progress {
        Progress::Rejected=>false,
        Progress::Running=>{
            ctx.set_motion_speed(c.speed);
            true
        }
        // The natural motion fence is necessary but not sufficient for
        // these em155 actions. Their native recovery can publish a different
        // source selector or request a forced action. Do not hand off the
        // current GU EMC (queued or unqueued) without that continuation.
        Progress::Finished if b.recovery_required=>false,
        Progress::Finished=>motion_clock::resume(ctx,progress,
            |next|resolved_binding(next).is_some(),b.handoff==0),
    }
}

fn sample_owned(ctx:&mut MonsterContext<'_>,action:ActionId,b:Binding,solo:bool,
    blend:f32,markers:&[u32],impact:impl FnMut(&mut MonsterContext<'_>,u32,f32))->Progress {
    let walks=matches!(b.source,(1,21..=23));
    let source_recovery_receipt = !solo && (walks || matches!(b.source, (1, 8 | 9)|(3,59)));
    let entering = ctx.entering_action();
    if source_recovery_receipt && entering && !crate::pair_spawn_host::reset_motion_receipt(ctx, action, b.clip, b.start as f32) {
        return Progress::Rejected;
    }
    let stop=if b.handoff==0 { Stop::NaturalEnd } else { Stop::HandoffSample(b.handoff) };
    let progress=motion_clock::tick_owned_motion(ctx,action,
        Clip{clip:packed(b.clip),start:b.start,blend,markers,stop},
        impact);
    if source_recovery_receipt && !entering && progress != Progress::Rejected
        && ctx.character().packed_motion() == packed(b.clip)
    {
        let sample = ctx.character().motion_sample();
        if crate::pair_spawn_host::acknowledge_motion_receipt(ctx, action, b.clip, sample, progress == Progress::Finished) && walks {
            // Vita controller+0x30 aliases the owning actor for em155.
            // The SDK applies the registered native root track, not a second
            // displacement or the heading of the other spawn in the lease.
            let yaw = Angle::from_units(ctx.yaw());
            ctx.apply_motion_track(packed(b.clip), yaw);
        }
    }
    progress
}

/// No attack markers or manual rate override. The owning GU motion
/// sequence supplies the actual sample, end flag and walk displacement.
pub(crate) fn fixed_sample(ctx:&mut MonsterContext<'_>,action:ActionId,b:Binding)->bool {
    sample_owned(ctx,action,b,false,b.incoming as f32,&[],|_,_,_|{})==Progress::Finished
}

/// Existing ARC readback binds SDT147:58 to this exact HDE + HTS pair.
pub mod m10_f2 {
    include!("../build/t126-inputs/em155-m10-f2/bindings.rs");
}
pub mod m20_root_batch {
    include!("../build/t126-inputs/em155-m20-root-combined/bindings.rs");
}
fn matches_m20_root_body(body:BodyAttackBinding)->bool {
    #[cfg(feature="source-main")] if body.row==m20_batch::ATTACK_SDT_147_58.0 &&
        body.motion0_sha256==crate::run_profile::RUN_MOTION && same_linked_tables(body.hde_sha256,body.hts_sha256){return true;}
    body.row==m20_batch::ATTACK_SDT_147_58.0 &&
        matches!((body.hde_sha256,body.hts_sha256),
            (m20_root_batch::HDE_SHA,m20_root_batch::HTS_SHA)|
            (turn40_batch::HDE_SHA,turn40_batch::HTS_SHA)) &&
        body.motion0_sha256==m20_root_batch::MOTION_SHA
}
pub mod m20_batch {
    include!("../build/t126-inputs/em155-m20-combined/bindings.rs");
}

#[derive(Clone, Copy)]
pub struct M20Admission {
    pub body: BodyAttackBinding,
    /// Source actor+3268 bit 8. A missing value is not a clear bit.
    pub original_bit8: Option<bool>,
    /// Slot from the same loaded team compiler output. 3:56 only.
    pub continuation: Option<ActionId>,
    pub ordinary31:Option<M20OrdinaryControl>,
}

/// Original measured state for the 3:31 action tail. Unknown mode/turn
/// state is not simulated from a GU target or current clip.
#[derive(Clone, Copy)]
pub struct M20OrdinaryControl {
    pub point:crate::directional::HunterPointReceipt,
    pub steering_timer:i16,
    pub steering_armed:bool,
    pub steering_inhibited:bool,
    pub source_motion_finished:bool,
}

#[derive(Clone, Copy)]
struct M20OrdinaryPlayback {
    attempt:core::num::NonZeroU64,
    cursor:(u8,u8,u32),
    epoch:u64,
    last_steer:Option<u64>,
    accepted:u8,
    complete:bool,
    point:crate::directional::HunterPointReceipt,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum M20Exit {
    AwaitOwner,
    NaturalRecovery,
    NaturalFenceNeedsReaction26,
    AwaitDerivative(ActionId),
    Running,
}

pub mod m57_batch {
    include!("../build/t126-inputs/em155-m57-combined/bindings.rs");
}
pub mod m21_batch {
    include!("../build/t126-inputs/em155-m21-combined/bindings.rs");
}
pub mod m23_m24_batch {
    include!("../build/t126-inputs/em155-m23-m24-combined/bindings.rs");
}
pub mod m55_batch {
    include!("../build/t126-inputs/em155-m55-combined/bindings.rs");
}
fn matches_m55_body(body:BodyAttackBinding)->bool {
    body.row==m55_batch::ATTACK_SDT_147_58.0 && body.hde_sha256==m55_batch::HDE_SHA &&
    body.hts_sha256==m55_batch::HTS_SHA && body.motion0_sha256==m21_batch::M10_M34_MOTION0_SHA
}
// The linked candidate preserves the original HDE prefix, indexed HTS
// shapes and M29/55/57/58. M20 root-controlled 3:31 has a separate gate.
fn ordinary_contact_body(body:BodyAttackBinding)->bool {
    body.row==range_contact_batch::ATTACK_SDT_147_58.0 &&
    body.motion0_sha256==CONTACT_MOTION &&
    same_linked_tables(body.hde_sha256,body.hts_sha256)
}
fn matches_m55_playback_body(body:BodyAttackBinding)->bool {
    // Turn40 preserves original M55 plus both complete HDE rows and the
    // indexed HTS geometry byte-for-byte. Match a whole known image pair.
    #[cfg(feature="source-main")] if body.row==m55_batch::ATTACK_SDT_147_58.0 && body.motion0_sha256==crate::run_profile::RUN_MOTION && same_linked_tables(body.hde_sha256,body.hts_sha256){return true}
    ordinary_contact_body(body) || matches_m55_body(body) || (body.row==m55_batch::ATTACK_SDT_147_58.0 &&
        body.hde_sha256==turn40_batch::HDE_SHA && body.hts_sha256==turn40_batch::HTS_SHA &&
        body.motion0_sha256==m20_root_batch::MOTION_SHA)
}
fn matches_m21_body(body:BodyAttackBinding)->bool {
    matches_m55_body(body) ||
    body.row==m21_batch::ATTACK_SDT_147_58.0 && body.hde_sha256==m21_batch::HDE_SHA &&
    body.hts_sha256==m21_batch::HTS_SHA && (body.motion0_sha256==m10_f2::RUN10_MOTION0_SHA || body.motion0_sha256==m21_batch::M10_M34_MOTION0_SHA)
}
fn matches_m21_contact_row(body:BodyAttackBinding)->bool {
    #[cfg(feature="source-main")] if body.row==m21_batch::ATTACK_SDT_147_25.0 && body.motion0_sha256==crate::run_profile::RUN_MOTION && same_linked_tables(body.hde_sha256,body.hts_sha256){return true}
    body.row==m21_batch::ATTACK_SDT_147_25.0 &&
      (matches_m21_body(BodyAttackBinding{row:m21_batch::ATTACK_SDT_147_58.0,..body}) ||
       (body.hde_sha256==m23_m24_batch::HDE_SHA && body.hts_sha256==m23_m24_batch::HTS_SHA &&
        body.motion0_sha256==m23_m24_batch::MOTION_SHA))
}
fn matches_m57_body(body:BodyAttackBinding)->bool {
    matches_m21_body(body) ||
    body.row==m57_batch::ATTACK_SDT_147_58.0 && body.hde_sha256==m57_batch::HDE_SHA &&
    body.hts_sha256==m57_batch::HTS_SHA && body.motion0_sha256==m10_f2::RUN10_MOTION0_SHA
}
fn matches_m20_body(body:BodyAttackBinding)->bool {
    body.row==m20_batch::ATTACK_SDT_147_58.0 && body.hde_sha256==m20_batch::HDE_SHA &&
    body.hts_sha256==m20_batch::HTS_SHA && body.motion0_sha256==m10_f2::RUN10_MOTION0_SHA
    || matches_m57_body(body) || matches_m20_root_body(body)
}
fn matches_m10_body(body:BodyAttackBinding)->bool {
    (body.row==m10_f2::ATTACK_SDT_147_58.0 &&
        body.hde_sha256==m10_f2::HDE_SHA && body.hts_sha256==m10_f2::HTS_SHA &&
        body.motion0_sha256==m10_f2::RUN10_MOTION0_SHA)
        || matches_m20_body(body)
}

pub(crate) fn tick_m20(
    ctx:&mut MonsterContext<'_>, action:ActionId, binding:Binding, clock:MotionClock<'_>,
    admission:M20Admission, state:&mut BodyContactState,
)->M20Exit {
    tick_m20_scoped(ctx,action,binding,clock,admission,state,false)
}

pub(crate) fn tick_m20_scoped(
    ctx:&mut MonsterContext<'_>,action:ActionId,binding:Binding,clock:MotionClock<'_>,
    admission:M20Admission,state:&mut BodyContactState,solo:bool
)->M20Exit {
    let lease=if solo {
        crate::short_lane_trial::owns_attack(ctx,action) && binding.source==(3,31)
    } else {
        #[cfg(feature="source-main")] let local= matches!((binding.source,binding.clip),((3,53),55)|((3,31|56),20)) &&
            crate::pair_spawn_host::opening::verified_rows(ctx).is_some();
        #[cfg(not(feature="source-main"))] let local=false;
        (local || crate::pair_inputs::combat_inputs_ready()) && crate::pair_spawn_host::owns_spawn(ctx)
    };
    let m55 = !solo && binding.source==(3,53) && binding.clip==55;
    #[cfg(feature="source-main")] let formal=!solo&&admission.body.motion0_sha256==crate::run_profile::RUN_MOTION&&crate::pair_spawn_host::opening::verified_rows(ctx).is_some();
    #[cfg(not(feature="source-main"))] let formal=false;
    let mode_ok=admission.original_bit8==Some(false) || (formal && admission.original_bit8==Some(true));
    if !lease || ctx.current_action()!=action || binding.start!=0 ||
       !clock.speed.is_finite() || clock.speed<=0.0 ||
       if m55 { !matches_m55_playback_body(admission.body) || !mode_ok }
          else { binding.clip!=20 || !(matches_m20_body(admission.body) ||
              (!solo && binding.source==(3,56) && admission.original_bit8==Some(false) && ordinary_contact_body(admission.body))) } {
        return M20Exit::AwaitOwner;
    }
    let expected_handoff=match binding.source { (3,31)=>0, (3,56)=>104, (3,53) if m55=>0,
        _=>return M20Exit::AwaitOwner };
    if binding.handoff != expected_handoff { return M20Exit::AwaitOwner; }
    let derived=if expected_handoff!=0 {
        let Some(next)=admission.continuation.filter(|next|resolved_binding(*next).is_some_and(
          |b| b.source==(3,56) && b.clip==58 && b.start==0
        )) else {return M20Exit::AwaitOwner;};
        Some(next)
    } else {None};
    let entering=ctx.entering_action();
    let m55_scope=if m55 {
        let (Some(attempt),Some(cursor))=(scope_attempt(ctx,false),ctx.emc_position())
        else{return M20Exit::AwaitOwner;};
        let scope=(attempt,cursor,ctx.character().area());
        if !entering && state.m55_scope!=Some(scope){return M20Exit::AwaitOwner;}
        Some(scope)
    } else {None};
    let mut ordinary = None;
    let mut carried_heading=None;
    if !solo && binding.source==(3,31) {
        let Some(input)=admission.ordinary31 else{return M20Exit::AwaitOwner;};
        let (Some(attempt),Some(cursor),Some(epoch))=(scope_attempt(ctx,false),ctx.emc_position(),
            crate::pair_spawn_host::source_clock_epoch(ctx)) else{return M20Exit::AwaitOwner;};
        if !mode_ok || !matches_m20_root_body(admission.body)
            || !ctx.locally_owned(){return M20Exit::AwaitOwner;}
        let point=if entering {
            if state.long_run.as_ref().is_some_and(|s|s.requested==Some(action)) {
                let Some((point,heading))=take_long_run_ordinary(ctx,action,state) else{return M20Exit::AwaitOwner;};
                carried_heading=Some(heading);
                point
            } else {input.point}
        } else {
            let Some(prior)=state.m20_ordinary else{return M20Exit::AwaitOwner;};
            if prior.attempt!=attempt || prior.cursor!=cursor || prior.complete
                || prior.epoch.saturating_add(1)<epoch || prior.epoch>epoch {return M20Exit::AwaitOwner;}
            if let Some(live)=state.m20_ordinary.as_mut(){live.epoch=epoch;}
            prior.point
        };
        if crate::directional::committed_bearing(ctx,point).is_none(){return M20Exit::AwaitOwner;}
        ordinary=Some((input,attempt,cursor,epoch,point));
    }
    if entering {
        cancel_body_contact(ctx,state);
        if let Some((_,attempt,cursor,epoch,point))=ordinary {
            state.m20_ordinary=Some(M20OrdinaryPlayback{
                attempt,cursor,epoch,last_steer:None,accepted:0,complete:false,point,
            });
            if let Some(heading)=carried_heading{ctx.set_yaw(Angle::from_units(heading));}
        }
        state.m20_progress=Some((action,-1.,0));
        state.m55_scope=m55_scope;
    }
    if let Some(next)=state.requested_derivative {
        return M20Exit::AwaitDerivative(next);
    }
    let progress=motion_clock::tick_owned_motion(ctx,action,
        Clip{clip:packed(binding.clip),start:0,blend:clock.blend,markers:&[],stop:Stop::NaturalEnd},
        |_,_,_|{});
    if progress==Progress::Rejected {return M20Exit::AwaitOwner;}
    if entering {if !m55||admission.body.motion0_sha256==crate::run_profile::RUN_MOTION{ctx.set_motion_speed(clock.speed);}return M20Exit::Running;}
    let m=ctx.character().motion_frame();
    let Some((key,last,fired))=state.m20_progress.as_mut() else {return M20Exit::AwaitOwner;};
    if *key!=action {return M20Exit::AwaitOwner;}
    if m.frame.is_finite() && m.next.is_finite() && m.frame>=0.0 && m.next>m.frame && m.next>*last {
        let normal=admission.original_bit8==Some(false);
        let alternate=cfg!(feature="source-main")&&!solo&&admission.original_bit8==Some(true);
        // Source mode8 alternate native HDE rows: no generic substitution.
        let selected=|plain:u16,source:u8|if normal{Some(plain)}else if alternate{crate::species::ACTIVE_BODY_ROWS.iter().find(|v|v.0==source).map(|v|v.1)}else{None};
        let events = if m55 {
            #[cfg(feature="source-main")] if !solo&&admission.body.motion0_sha256==crate::run_profile::RUN_MOTION {ctx.apply_motion_track(packed(55),Angle::from_units(ctx.yaw()));}
            // M55/F36 sends both independent attached hits; the original
            // mode8 status row48 cannot be replaced by ordinary row47.
            [(36.,Some(m55_batch::ATTACK_SDT_147_36.0)),(36.,selected(m55_batch::ATTACK_SDT_147_47.0,48)),(f32::INFINITY,None)]
        } else {
            [(2.,Some(m20_batch::ATTACK_SDT_147_17.0)),
             (24.,selected(m20_batch::ATTACK_SDT_147_19.0,40)),
             (30.,Some(m20_batch::ATTACK_SDT_147_18.0))]
        };
        for (idx,(f,row)) in events.into_iter().enumerate() {
            if *fired&(1<<idx)==0 && m.frame<=f && m.next>f {
                *fired|=1<<idx;
                if let Some(row)=row
                    && let Some(attempt)=scope_attempt(ctx,solo)
                    && let Some(late)=(if m55 {
                        let dt=ctx.character().scene_frames();
                        (dt.is_finite() && dt>=0.).then_some((m.next-f)/(m.next-m.frame)*dt)
                    }else{Some((m.next-f)/clock.speed)})
                    && let Some(handle)=replay_attached(ctx,hde_slot(row),late)
                {
                    state.m20_owned[idx]=Some(crate::OwnedBodyContact{
                        actor:ctx.actor_address(),spawn:ctx.spawn(),attempt,handle,solo,
                    });
                }
            }
        }
        if let (Some((input,_,_,epoch,point)),Some(own))=(ordinary,state.m20_ordinary.as_mut()) {
            own.epoch=epoch;
            // Original 81B4F086: only source F30..56 and the selected side
            // may apply 816A2DDE's unsigned 364-unit correction.
            let yaw=ctx.yaw();
            if (30. ..56.).contains(&m.frame) && input.steering_timer<=0 &&
                input.steering_armed && !input.steering_inhibited && own.last_steer!=Some(epoch)
            {
                #[cfg(feature="source-main")] {
                 if m.blend==0. && let Some((quadrant,raw))=crate::directional::original_plane(ctx,point) &&
                    quadrant.wrapping_sub(yaw).wrapping_sub(0x4000)<0x8000 {
                    sweep::slew_original(ctx,raw.wrapping_sub(0x4000),364);own.last_steer=Some(epoch);
                 }
                }
                #[cfg(not(feature="source-main"))] {let Some(target)=crate::directional::committed_bearing(ctx,point)else{return M20Exit::AwaitOwner};
                let delta=target.wrapping_sub(yaw).wrapping_sub(0x4000);
                if delta<0x8000{ctx.set_yaw(Angle::from_units(yaw.wrapping_add(delta.min(364))));own.last_steer=Some(epoch);}}
            }
            ctx.apply_motion_track(packed(20),Angle::from_units(ctx.yaw()));
            for (i,slot) in state.m20_owned.iter().enumerate() {
                if slot.is_some(){own.accepted|=1<<i;}
            }
        }
        *last=m.next;
        if let Some(next)=derived && m.frame<=104. && m.next>104. {
            if ctx.request_action(next,mhgu_sdk::monster::TransitionMode::Normal) {
                state.requested_derivative=Some(next);
                return M20Exit::AwaitDerivative(next);
            }
            return M20Exit::AwaitOwner;
        }
    }
    if progress==Progress::Finished {
        if let Some((attempt,_,_))=m55_scope {
            #[cfg(feature="source-main")] let ordinary=crate::pair_spawn_host::opening::verified_rows(ctx).is_some()&& !solo && admission.body.motion0_sha256==crate::run_profile::RUN_MOTION;
            #[cfg(not(feature="source-main"))] let ordinary=false;
            if !ordinary{
            let [Some(first),Some(second),_] = &state.m20_owned else{return M20Exit::AwaitOwner;};
            if *last<=36. || !ctx.character().motion_ended() ||
               ctx.character().packed_motion()!=packed(55) || first.handle==second.handle ||
               [first,second].iter().any(|hit| hit.actor!=ctx.actor_address() ||
                   hit.spawn!=ctx.spawn() || hit.attempt!=attempt || hit.solo) {
                return M20Exit::AwaitOwner;
            }}
            if !ctx.character().motion_ended()||ctx.character().packed_motion()!=packed(55){return M20Exit::AwaitOwner}
        }
        if let Some((input,_,_,_,_))=ordinary {
            let Some(own)=state.m20_ordinary.as_mut() else{return M20Exit::AwaitOwner;};
            #[cfg(feature="source-main")] let registered=crate::pair_spawn_host::opening::verified_rows(ctx).is_some()&&admission.body.motion0_sha256==crate::run_profile::RUN_MOTION;
            #[cfg(not(feature="source-main"))] let registered=false;
            if !ctx.character().motion_ended()||ctx.character().packed_motion()!=packed(20)||!input.source_motion_finished||(!registered&&own.accepted!=0b111) {
                return M20Exit::AwaitOwner;
            }
            own.complete=true;
        }
        // Ordinary 3:31 and 3:53 supply the real recovery producer a receipt. It is NOT an
        // unconditional handoff to the next selector. 3:56 cannot take this.
        if derived.is_none() && *fired & 0x80 == 0 {
            *fired |= 0x80;
            return M20Exit::NaturalRecovery;
        }
        return M20Exit::AwaitOwner;
    }
    if !m55 {ctx.set_motion_speed(clock.speed);}
    M20Exit::Running
}

#[derive(Clone, Copy)]
pub struct BodyAttackBinding {
    pub row: u16,
    pub hde_sha256: [u8; 32],
    pub hts_sha256: [u8; 32],
    pub motion0_sha256: [u8; 32],
}
/// Receipt from the translated original action submitter, not a guessed
/// target fallback. Only the proven 81B49B5E classes are accepted here.
#[derive(Clone, Copy)]
pub enum M10Destination {
    OriginalTargetless,
    OriginalSelectedPoint([f32; 3]),
}
#[derive(Clone, Copy)]
pub struct M10RunAdmission {
    pub destination: M10Destination,
    pub original_size_percent: u16,
    pub original_feature2: bool,
    pub followup: ActionId,
}

mod m10_residual {
    include!("../build/t126-inputs/em155-m10-f2/residual.rs");
    pub(super) fn z(sample: f32) -> f32 {
        let sample = sample.clamp(0.0,(Z_CURVE.len()-1) as f32);
        let lo = sample as usize;
        let hi = (lo+1).min(Z_CURVE.len()-1);
        let a=f32::from(Z_CURVE[lo]);
        let b=f32::from(Z_CURVE[hi]);
        (a+(b-a)*(sample-lo as f32))*(Z_RANGE/65535.)
    }
}

#[derive(Default)]
pub(crate) struct BodyContactState {
    #[cfg(feature="source-main")] pub(crate) world:crate::world_contact::Lane,
    owned: Option<crate::OwnedBodyContact>,
    fence: Option<(ActionId, f32, bool)>,
    remaining: Option<(f32, f32, ActionId)>,
    requested_derivative: Option<ActionId>,
    m20_progress: Option<(ActionId, f32, u8)>,
    m55_scope: Option<(core::num::NonZeroU64, (u8,u8,u32), u8)>,
    m20_ordinary: Option<M20OrdinaryPlayback>,
    m20_owned: [Option<crate::OwnedBodyContact>;3],
    m21: Option<M21Progress>,
    source_turn: Option<SourceTurnPlayback>,
    source_turn_contacts: [Option<crate::OwnedBodyContact>;8],
    turn_recovery: Option<TurnRecovery>,
    m21_leaf: Option<M21LeafCursor>,
    m23_m24: Option<TwinSlashContact>,
    twin_slash: Option<TwinSlashControl>,
    branch: Option<NativeBranchProgress>,
    side_step: Option<SideStepProgress>,
    range_family: Option<RangeFamilyProgress>,
    long_run: Option<LongRunProgress>,
    #[cfg(feature="source-main")] stride: Option<stride::Playback>,
    #[cfg(feature="source-main")] sequence:Option<sequence::Playback>,
    #[cfg(feature="source-main")] sweep:Option<sweep::Playback>,
    m57_last: f32,
    m57_seen: u8,
    m57_later: Option<Ground83>,
    m57_owned: [Option<crate::OwnedBodyContact>;4],
}

impl BodyContactState {
    pub(crate) fn requested(&self, next:ActionId)->bool {
        self.requested_derivative==Some(next)
    }
}

pub(crate) fn tick_with_body_contact<'a>(
    ctx: &mut MonsterContext<'_>,
    action: ActionId,
    clock: impl FnOnce(&MonsterContext<'_>, Binding) -> Option<MotionClock<'a>>,
    body: Option<BodyAttackBinding>,
    source_run: Option<M10RunAdmission>,
    contact: &mut BodyContactState,
) -> bool {
    tick_body_scoped(ctx,action,clock,body,source_run,contact,false)
}

pub(crate) fn tick_body_scoped<'a>(
    ctx:&mut MonsterContext<'_>,action:ActionId,
    clock:impl FnOnce(&MonsterContext<'_>,Binding)->Option<MotionClock<'a>>,
    body:Option<BodyAttackBinding>,source_run:Option<M10RunAdmission>,
    contact:&mut BodyContactState,solo:bool
)->bool {
    if solo && !(crate::short_lane_trial::owns_attack(ctx,action)&&action==ActionId::new(3,128)){
        return false;
    }
    let entering = ctx.current_action() == action && ctx.entering_action();
    if !entering && let Some(next) = contact.requested_derivative {
        // A successful SDK request is not an action-entry receipt. Do not
        // resubmit while GU still reports the previous action.
        return ctx.current_action() == action || ctx.current_action() == next;
    }
    let mut advancing = None;
    if let Some(b) = scoped_binding(action,solo) && b.clip == 10 && matches!(b.source,(1,19|20)) {
        let Some(body) = body else { return false; };
        if !matches_m10_body(body) {
            return false;
        }
        if entering {
            let Some(run) = source_run else { return false; };
            let expected = if b.source.1==19 { (3,31) } else { (3,56) };
            if !scoped_binding(run.followup,solo).is_some_and(|next| next.source==expected) ||
               run.original_size_percent==0 {
                return false;
            }
            let scale=ctx.character().scale()[2];
            if !scale.is_finite() || scale<=0.0 {return false;}
            let distance=match run.destination {
                M10Destination::OriginalTargetless=>f32::from(run.original_size_percent)*10.0,
                M10Destination::OriginalSelectedPoint([x,_,z])=>{
                    let [ox,_,oz]=ctx.character().position();
                    mhgu_sdk::geometry::Bearing::between_xz((ox,oz),(x,z)).distance
                }
            };
            let distance=distance-if run.original_feature2 {500.0} else {0.0};
            if !distance.is_finite() {return false;}
            advancing=Some((distance,scale,run.followup));
        } else if contact.remaining.is_none() {
            return false;
        }
    }
    if entering {
        cancel_body_contact(ctx, contact);
        contact.fence = Some((action, -1.0, false));
        contact.remaining=advancing;
    }
    let mut approved = None;
    // Existing motion executor remains authoritative for body, motion clock,
    // action-slot and spawn admission; this edge only publishes the source hit.
    let running = tick_scoped(ctx, action, |ctx, binding| {
        let c = clock(ctx,binding)?;
        if binding.clip == 10 && matches!(binding.source,(1,16|19|20)) && binding.start == 0 {
            approved = Some((c.speed, matches!(binding.source,(1,19|20))));
        }
        Some(c)
    }, |_, _, _, _| {},solo);
    if let (true, false, Some((speed, drive_root)), Some(body), Some((key, previous, fired))) =
        (running, entering, approved, body, contact.fence.as_mut())
        && ctx.character().packed_motion() == packed(10)
        && ctx.current_action() == *key && *key == action
        && ctx.locally_owned()
        && matches_m10_body(body)
    {
        let motion=ctx.character().motion_frame();
        let (frame,now)=(motion.frame,motion.next);
        if frame.is_finite() && now.is_finite() && frame>=0.0 && now>frame && now>*previous {
            if drive_root {
                // Same Gold rig, registered axial root, physical owning actor
                // heading. The unfinished 1:16 multisegment driver is excluded.
                ctx.apply_motion_track(packed(10), Angle::from_units(ctx.yaw()));
            }
            // 81D97044 exact crossing: prev <= source F2 < next.
            if !*fired && frame <= 2.0 && now > 2.0 {
                *fired = true;
                if let Some(attempt) = scope_attempt(ctx,solo)
                    && let Some(handle) = replay_attached(ctx,hde_slot(body.row),(now-2.0)/speed)
                {
                    contact.owned = Some(crate::OwnedBodyContact {
                        actor: ctx.actor_address(), spawn: ctx.spawn(), attempt, handle,solo,
                    });
                }
            }
            *previous = now;
            if drive_root && let Some((remaining,scale,next))=contact.remaining.as_mut() {
                *remaining-=(m10_residual::z(now)-m10_residual::z(frame))*(*scale);
                if *remaining<=2400. {
                    let next=*next;
                    // 81B4CB9C/CC20 submit the actual authored derivative at
                    // this condition. Never turn the natural end into a retry.
                    if ctx.request_action(next,mhgu_sdk::monster::TransitionMode::Normal) {
                        contact.remaining=None;
                        contact.requested_derivative=Some(next);
                        return ctx.current_action()==action || ctx.current_action()==next;
                    }
                    return false;
                }
            }
        }
    }
    if !running {
        cancel_body_contact(ctx, contact);
    }
    running
}

/// The owning actor's interruption/despawn path, not the paired actor.
pub(crate) fn cancel_body_contact(ctx: &mut MonsterContext<'_>, contact: &mut BodyContactState) {
    if contact.owned.as_ref().is_some_and(|hit| hit.cancel_if_owner(ctx)) {
        contact.owned = None;
    }
    contact.fence = None;
    contact.remaining = None;
    contact.requested_derivative = None;
    contact.m20_progress = None;
    contact.m55_scope = None;
    contact.m20_ordinary = None;
    contact.m21 = None;
    contact.m21_leaf = None;
    contact.twin_slash = None;
    contact.branch = None;
    contact.side_step = None;
    contact.long_run = None;
    #[cfg(feature="source-main")] {contact.stride=None;contact.sequence=None;contact.sweep=None;}
    if let Some(mut range)=contact.range_family.take() {
        for h in &mut range.handles {
            if h.as_ref().is_some_and(|hit|hit.cancel_if_owner(ctx)){*h=None;}
        }
    }
    if let Some(mut pair)=contact.m23_m24.take(){
        for item in &mut pair.handles {
            if item.as_ref().is_some_and(|old|old.cancel_if_owner(ctx)){*item=None;}
        }
    }
    contact.source_turn = None;
    retire_turn_contacts(ctx,&mut contact.source_turn_contacts);
    contact.turn_recovery = None;
    contact.m57_last=0.0;
    contact.m57_seen=0;
    contact.m57_later=None;
    for hit in contact.m20_owned.iter_mut().chain(contact.m57_owned.iter_mut()) {
        if hit.as_ref().is_some_and(|h| h.cancel_if_owner(ctx)) { *hit = None; }
    }
}

#[derive(Clone, Copy)]
struct M21Progress {
    action: ActionId,
    prev: f32,
    desired: Option<u16>,
    last_turn:Option<u64>,
    rotation_done: bool,
    ended: bool,
}

#[derive(Clone, Copy)]
pub struct M21Admission {
    pub body: BodyAttackBinding,
    /// Original animation-rate × (100+modifier)/100, already admitted by
    /// the translated source clock. Not inferred from a stalled GU request.
    pub source_step_rate: f32,
}

pub(crate) fn tick_m21(
    ctx:&mut MonsterContext<'_>, action:ActionId, clock:MotionClock<'_>,
    admission:M21Admission, state:&mut BodyContactState,
)->M20Exit {
    let scoped_leaf=state.m21_leaf.is_some_and(|receipt|receipt.matches(ctx,action));
    if (!crate::pair_inputs::combat_inputs_ready() && !scoped_leaf)
        || !crate::pair_spawn_host::owns_spawn(ctx)
        || ctx.current_action()!=action || !matches_m21_contact_row(admission.body)
        || !resolved_binding(action).is_some_and(|b|b.source==(3,32) && b.clip==21 && b.start==0)
        || !clock.speed.is_finite() || clock.speed<=0.
        || !admission.source_step_rate.is_finite() || admission.source_step_rate<=0.
    { return M20Exit::AwaitOwner; }
    let step = ((32768_f32/39.)*admission.source_step_rate) as u32;
    if !(1..=32768).contains(&step) {return M20Exit::AwaitOwner;}
    let entering=ctx.entering_action();
    if entering {
        let leaf=state.m21_leaf;
        cancel_body_contact(ctx,state);
        state.m21_leaf=leaf;
        state.m21=Some(M21Progress{action,prev:-1.,desired:None,last_turn:None,rotation_done:false,ended:false});
    }
    let progress=motion_clock::tick_owned_motion(ctx,action,
        Clip{clip:packed(21),start:0,blend:clock.blend,markers:&[],stop:Stop::NaturalEnd},
        |_,_,_|{});
    if progress==Progress::Rejected {return M20Exit::AwaitOwner;}
    if entering {ctx.set_motion_speed(clock.speed);return M20Exit::Running;}
    let Some(owned)=state.m21.as_mut().filter(|m|m.action==action && !m.ended) else {
        return M20Exit::AwaitOwner;
    };
    let m=ctx.character().motion_frame();
    if m.frame.is_finite() && m.next.is_finite() && m.frame>=0. && m.next>m.frame && m.next>owned.prev {
        owned.prev=m.next;
        let yaw=ctx.yaw();
        #[cfg(feature="source-main")] let natural=admission.body.motion0_sha256==crate::run_profile::RUN_MOTION;
        #[cfg(not(feature="source-main"))] let natural=false;
        if natural{ctx.apply_motion_track(packed(21),Angle::from_units(yaw));}
        let epoch=crate::pair_spawn_host::source_clock_epoch(ctx);
        let open=!natural||m.blend==0.;
        let f=if natural{26.}else{24.};let hi=if natural{104.}else{102.};
        if open && owned.desired.is_none()&&m.frame<=f&&m.next.min(m.end)>f{
            owned.desired=Some(yaw.wrapping_add(32768));ctx.set_yaw(Angle::from_units(yaw.wrapping_add(step as u16)));owned.last_turn=epoch;
        }else if open&&let Some(target)=owned.desired&& !owned.rotation_done &&(f..hi).contains(&m.frame)&&(!natural||epoch.is_some()&&owned.last_turn!=epoch){
            let remaining=u32::from(target.wrapping_sub(yaw));let shortest=remaining.min(65536-remaining);
            let next=if shortest>=step{yaw.wrapping_add(step as u16)}else{target};ctx.set_yaw(Angle::from_units(next));
            owned.last_turn=epoch;owned.rotation_done=next==target;
        }
        if open&&m.frame<=24.&&m.next.min(m.end)>24.&&let Some(attempt)=scope_attempt(ctx,false){
            let dt=ctx.character().scene_frames();
            let late=if natural&&dt.is_finite()&&dt>0.{(m.next-24.)/(m.next-m.frame)*dt}else{(m.next-24.)/clock.speed};
            if let Some(handle)=replay_attached(ctx,hde_slot(m21_batch::ATTACK_SDT_147_25.0),late){
                state.owned=Some(crate::OwnedBodyContact{actor:ctx.actor_address(),spawn:ctx.spawn(),attempt,handle,solo:false});
                if let Some(leaf)=state.m21_leaf.as_mut(){leaf.attack_admitted=true;}
            }
        }
    }
    if progress==Progress::Finished {
        owned.ended=true;
        if let Some(leaf)=state.m21_leaf.as_mut() {
              #[cfg(feature="source-main")] let normal=admission.body.motion0_sha256==crate::run_profile::RUN_MOTION&&ctx.character().packed_motion()==packed(21)&&ctx.character().motion_ended();
              #[cfg(not(feature="source-main"))] let normal=false;
              leaf.completed=normal||owned.rotation_done&&leaf.attack_admitted;
          }
        // Always hand this receipt to original vslot666; never start the
        // second same-source animation from the previous owner's frame.
        return M20Exit::NaturalRecovery;
    }
    ctx.set_motion_speed(clock.speed);
    M20Exit::Running
}

#[derive(Clone, Copy)]
pub struct M57Admission {
    pub body:BodyAttackBinding,
    pub confirmed_original_mode12:Option<bool>,
    pub original_size_percent:u16,
    /// GU scene frames per original logical tick, from the owning clock adapter.
    pub source_tick_frames:Option<f32>,
    pub real_m58_continuation:Option<ActionId>,
    /// M29/M57 direct choose source collision mode at entry. True only when
    /// original 8168C4CC / follow-through can be honored for this actor.
    pub direct_motion_admitted:bool,
}
#[derive(Clone, Copy)]
struct Ground83 { child:[f32;3], direction:Angle, scale:f32, remaining:f32 }

fn ground_from_seed(ctx:&MonsterContext<'_>,[x,_,z]:[f32;3])->Option<[f32;3]> {
    if !x.is_finite() || !z.is_finite() {return None;}
    let y=ctx.character().floor_at([x,500.,z])?;
    y.is_finite().then_some([x,y,z])
}
fn world83(ctx:&mut MonsterContext<'_>,point:[f32;3],yaw:Angle,scale:f32,elapsed:f32)
    ->Option<crate::OwnedBodyContact>
{
    let attempt=crate::pair_spawn_host::admitted_attempt(ctx)?;
    // FRT1 spawn is MWA1 native HDE class 1 (actual monster owner).
    // Do not require the separate MWS1 class-2 WHP1 receipt producer.
    let attack=mhgu_sdk::monster::world::WorldAttack{row:hde_slot(m57_batch::ATTACK_SDT_147_83.0),yaw:yaw.units(),position:point,scale,delay:0.,elapsed,damage_flags:0};
    #[cfg(feature="source-main")] let id=crate::world_net44::spawn(ctx,&attack,false)?;
    #[cfg(not(feature="source-main"))] let id=crate::ds_sdk::world::spawn_world_attack(ctx,&attack)?;
    Some(crate::OwnedBodyContact{actor:ctx.actor_address(),spawn:ctx.spawn(),attempt,handle:id,solo:false})
}

/// Shared M29/M57 worlds and two real closing clips of source 3:56.
/// Original direct attacks and the F110 splice share the two registered
/// hit rows. Dispatch the real authored time for each clip, never use an
/// average, and do not waive the still-unmapped final reaction.
pub(crate) fn tick_m57_path(
    ctx:&mut MonsterContext<'_>, action:ActionId, binding:Binding, clock:MotionClock<'_>,
    input:M57Admission, state:&mut BodyContactState,
)->M20Exit {
    let initial_boundary=match (binding.source,binding.clip,binding.start,binding.handoff) {
        ((3,56),58,0,0)|((3,56),57,110,0)=>112.,
        ((3,55),57,0,0) if input.direct_motion_admitted=>112.,
        ((3,41),29,0,0) if input.direct_motion_admitted=>110.,
        _=>return M20Exit::AwaitOwner,
    };
    if !crate::pair_inputs::combat_inputs_ready() || !crate::pair_spawn_host::owns_spawn(ctx)
       || ctx.current_action()!=action || !(matches_m57_body(input.body) || ordinary_contact_body(input.body))
       || !clock.speed.is_finite() || clock.speed<=0.0 {
        return M20Exit::AwaitOwner;
    }
    let entering=ctx.entering_action();
    if entering {cancel_body_contact(ctx,state);}
    if let Some(next)=state.requested_derivative {return M20Exit::AwaitDerivative(next);}
    let progress=motion_clock::tick_owned_motion(ctx,action,
        Clip{clip:packed(binding.clip),start:binding.start,blend:clock.blend,markers:&[],stop:Stop::NaturalEnd},
        |_,_,_|{});
    if progress==Progress::Rejected {return M20Exit::AwaitOwner;}
    if entering {ctx.set_motion_speed(clock.speed);return M20Exit::Running;}
    if binding.clip==58 {
        if progress==Progress::Finished {
            let Some(next)=input.real_m58_continuation.filter(|a|resolved_binding(*a).is_some_and(
                |b| b.source==(3,56)&&b.clip==57&&b.start==110
            )) else {return M20Exit::AwaitOwner;};
            if ctx.request_action(next,mhgu_sdk::monster::TransitionMode::Normal) {
                state.requested_derivative=Some(next);return M20Exit::AwaitDerivative(next);
            }
            return M20Exit::AwaitOwner;
        }
        return M20Exit::Running;
    }
    let ticks=ctx.character().scene_frames();
    if let Some(mut branch)=state.m57_later.take() {
        if ticks.is_finite() && ticks>=0.0 {branch.remaining-=ticks;}
        if branch.remaining<=0. {
            let projected=mhgu_sdk::geometry::world_offset(branch.child,branch.direction,[0.,0.,600.*branch.scale]);
            if let Some(point)=ground_from_seed(ctx,projected) {
               state.m57_owned[3]=world83(ctx,point,branch.direction,branch.scale,(-branch.remaining).max(0.));
            }
        } else {
            state.m57_later=Some(branch);
        }
    }
    let m=ctx.character().motion_frame();
    if m.frame.is_finite() && m.next.is_finite() && m.frame>=binding.start as f32 &&
       m.next>m.frame && m.next>state.m57_last {
        if state.m57_seen&1==0 && m.frame<=initial_boundary && m.next>initial_boundary {
            state.m57_seen|=1;
            // Source scratch floor query is not the allocator anchor for 57.
            if let Some(attempt)=crate::pair_spawn_host::admitted_attempt(ctx)
                && let Some(handle)=replay_attached(ctx,
                    hde_slot(m57_batch::ATTACK_SDT_147_57.0),(m.next-initial_boundary)/clock.speed)
            {
                state.m57_owned[0]=Some(crate::OwnedBodyContact{
                    actor:ctx.actor_address(),spawn:ctx.spawn(),attempt,handle,solo:false,
                });
            }
        }
        if state.m57_seen&2==0 && m.frame<=124. && m.next>124. {
            state.m57_seen|=2;
            if let Some(special)=input.confirmed_original_mode12
                && let Some(joint)=ctx.character().joint_position(gu_joint(35))
                && let Some(point)=ground_from_seed(ctx,joint)
            {
                let scale=if special {1.5} else {f32::from(input.original_size_percent)*0.01};
                let heading=Angle::from_units(ctx.yaw());
                let elapsed=(m.next-124.)/clock.speed;
                if scale>0. {
                    state.m57_owned[1]=world83(ctx,point,heading,scale,elapsed);
                    if !special && state.m57_owned[1].is_some()
                        && let Some(step)=input.source_tick_frames.filter(|f|f.is_finite()&&*f>0.)
                    {
                        let dir=heading.offset(-16384);
                        let child=mhgu_sdk::geometry::world_offset(joint,dir,[0.,0.,1500.*scale]);
                        if let Some(child)=ground_from_seed(ctx,child) {
                            state.m57_owned[2]=world83(ctx,child,dir,scale,elapsed);
                            if state.m57_owned[2].is_some() {
                                state.m57_later=Some(Ground83{child,direction:dir,scale,remaining:(2.*step-elapsed).max(0.)});
                            }
                        }
                    }
                }
            }
        }
        // F134/147:28 is a real zero-power reaction, not safe to drop or
        // substitute. This partial action must not certify complete recovery.
        if m.frame<=134. && m.next>134. {state.m57_seen|=4;}
        state.m57_last=m.next;
    }
    if progress==Progress::Finished {
        if state.m57_seen&0x80==0 {
            state.m57_seen|=0x80;
            return M20Exit::NaturalFenceNeedsReaction26;
        }
        return M20Exit::AwaitOwner;
    }
    ctx.set_motion_speed(clock.speed);
    M20Exit::Running
}

/// The original turn adapter consumes one authoritative source logic update,
/// not an estimated time delta. Motion control is a separate source receipt,
/// not inferred from GU's current clip or the attacker's health.
#[derive(Clone, Copy)]
pub struct SourceTurnAdmission {
    pub source:(u8,u8),
    /// None for a derivative: take only the point committed by its real parent.
    pub point:Option<crate::directional::HunterPointReceipt>,
    pub logic_update:u64,
    pub source_motion_control_active:bool,
    pub source_turn_unblocked:bool,
    pub contacts:Option<SourceTurnContactInput>,
    pub source_rate:f32,
    pub source_speed_bonus:u8,
    pub clip_speed:f32,
    pub clip_blend:f32,
    pub motion0_sha256:[u8;32],
}

/// Same-image HDE/HTS and real source mode bit at the marker, never GU rage.
#[derive(Clone, Copy)]
pub struct SourceTurnContactInput {
    pub mode8:bool,
    pub hde_sha256:[u8;32],
    pub hts_sha256:[u8;32],
    pub special:Option<RangeSpecialReceipt>,
}

pub mod turn37_batch {
    include!("../build/t126-inputs/em155-turn37/bindings.rs");
}
pub mod turn40_batch {
    include!("../build/t126-inputs/em155-turn40/bindings.rs");
}
struct TurnHitRule {frame:f32,normal:u16,special:u16,always:Option<u16>}
enum TurnHit {Ordinary(u16),Special(u16)}
fn turn_hit_rule(source:(u8,u8),clip:u8,linked:bool)->Option<TurnHitRule>{
    // Historical probes have their own row order. The complete bundle
    // resolves SDT147 through BODY_ROWS before applying the bank offset.
    let row=|sdt:u8,probe:u16| {
        if !linked {return Some(probe);}
        crate::species::ACTIVE_BODY_ROWS.iter().find(|r|r.0==sdt).map(|r|r.1)
    };
    Some(match (source,clip) {
        ((3,37),26|27)=>TurnHitRule{frame:20.,normal:row(23,20)?,special:42,always:Some(row(24,21)?)},
        ((3,47),44|45)=>TurnHitRule{frame:40.,normal:row(34,22)?,special:44,always:None},
        ((3,50),46|47)=>TurnHitRule{frame:40.,normal:row(35,23)?,special:45,always:Some(row(54,24)?)},
        _=>return None,
    })
}

pub(crate) fn retire_turn_on_action_change(ctx:&mut MonsterContext<'_>,owner:&mut BodyContactState) {
    if owner.source_turn.as_ref().is_some_and(|turn|turn.action!=ctx.current_action()) {
        retire_turn_contacts(ctx,&mut owner.source_turn_contacts);
        if owner.source_turn.as_ref().is_some_and(|turn|!turn.completed) {owner.source_turn=None;}
    }
}

fn retire_turn_contacts(ctx:&mut MonsterContext<'_>, contacts:&mut [Option<crate::OwnedBodyContact>;8]) {
    for entry in contacts {
        if let Some(hit)=entry.take(){hit.cancel_if_owner(ctx);}
    }
}

struct SourceTurnPlayback {
    last_native_frame:Option<(f32,f32)>, blend_clear_at:u64,
    action:ActionId,
    attempt:core::num::NonZeroU64,
    source:(u8,u8),
    turn:crate::directional::SourceTurn,
    clip:u8,
    logical_update:u64,
    last_sample:f32,
    contact_sent:bool,
    contact_failed:bool,
    completed:bool,
    cursor:Option<(u8,u8,u32)>,
}

// 81695980: select real previous descriptor outgoing only when this incoming is zero.
// 817315F8 / 8173208A: nonzero blend/2 gains one 30 Hz weight update.
// These primary records are 1:1. A donor clip/bank is never mistaken for an em155 predecessor.
#[inline(never)]
fn start_turn_clip(ctx:&mut MonsterContext<'_>,clip:u8,epoch:u64,rate:f32)->Option<u64>{
    start_source_clip(ctx,clip,0,epoch,rate)
}
#[inline(never)]
pub(crate) fn previous_source_outgoing36(ctx:&MonsterContext<'_>)->Option<i8>{
    let prev=ctx.character().packed_motion();let prior=(prev&255) as u8;
    if prev==packed(prior.into()){
        let &(id,out,edge)=crate::directional::turn_profile::OLD_DESCRIPTOR.get(usize::from(prior))?;
        return (id==prior&&edge==0).then_some(out)
    }
    #[cfg(feature="source-main")] {crate::pair_spawn_host::opening::source_reaction_outgoing36(ctx)}
    #[cfg(not(feature="source-main"))] {None}
}
pub(crate) fn start_source_clip(ctx:&mut MonsterContext<'_>,clip:u8,start:u32,epoch:u64,rate:f32)->Option<u64>{
    use crate::directional::turn_profile::clip_rec;
    let incoming=if let Some((_,v,_))=clip_rec(clip){v}
        else{
            #[cfg(feature="source-main")] let stride=match clip{28=>stride::low_back_profile25((3,40)),34=>stride::profile((1,21)),36=>stride::profile((1,8)),37=>stride::profile((1,9)),41=>stride::profile((3,44)),52=>stride::profile((3,43)),42=>stride::side_profile((3,45)),43=>stride::side_profile((3,46)),29=>stride::back_profile_public((3,41)),57=>stride::back_profile_public((3,55)),130=>crate::common_ground20::profile((3,0)),131=>crate::common_ground20::profile((3,1)),_=>None};
            #[cfg(not(feature="source-main"))] let stride:Option<(u8,f32,i8,Option<f32>)>=None;
            #[cfg(feature="source-main")] let q=sweep::clip(clip).or_else(||sweep::leap_clip(clip)).or_else(||sequence::clip(clip)).or_else(||range_profile::clip(clip)).or_else(||carry_profile23(clip)).map(|x|x.1);
            #[cfg(not(feature="source-main"))] let q:Option<i8>=None;
            if let Some((_,_,inc,_))=stride{inc}else if let Some(inc)=q{inc}else{i8::try_from(crate::run_profile::clip(u16::from(clip))?.1).ok()?}
        };
    let out=previous_source_outgoing36(ctx)?;
    let blend=if incoming!=0 {incoming}else{out};
    if blend<0 {return None} let half=blend as u64/2;
    let duration=if half==0{0}else{half+1};
    let until=epoch.checked_add(duration)?;
    ctx.play_clip_blended(packed(clip.into()),start,(duration*2) as f32);
    ctx.set_motion_speed(rate);
    Some(until)
}
/// Only the native owner that actually completed the selected variant can submit v666.
pub(crate) fn completed_turn_clip(ctx:&MonsterContext<'_>,action:ActionId,owner:&BodyContactState)->Option<u16>{
    let p=owner.source_turn.as_ref()?;
    #[cfg(feature="source-main")] let formal=crate::pair_spawn_host::opening::verified_rows(ctx).is_some();
    #[cfg(not(feature="source-main"))] let formal=false;
    if !p.completed||(!formal&&p.contact_failed)||p.action!=action||ctx.current_action()!=action||p.cursor!=ctx.emc_position()||
       Some(p.attempt)!=crate::pair_spawn_host::admitted_attempt(ctx)||ctx.character().packed_motion()!=packed(p.clip.into())||
       !ctx.character().motion_ended(){return None} Some(p.clip.into())
}
#[inline(never)]
pub(crate) fn tick_source_turn(
    ctx:&mut MonsterContext<'_>,action:ActionId,input:SourceTurnAdmission,
    owner:&mut BodyContactState,
)->M20Exit {
    use crate::directional::{SourceTurn,SourceTurnStep};
    #[cfg(feature="source-main")] let formal=input.motion0_sha256==crate::run_profile::RUN_MOTION&&crate::pair_spawn_host::opening::verified_rows(ctx).is_some();
    #[cfg(not(feature="source-main"))] let formal=false;
    if !ctx.locally_owned() || ctx.health().0==0 || ctx.current_action()!=action
        || !(resolved_binding(action).is_some_and(|b| b.source==input.source) ||
           {#[cfg(feature="source-main")] {(crate::pair_spawn_host::opening::owns_turn(ctx,action,input.source)||crate::pair_spawn_host::opening::owns_peer_turn29(ctx,action,input.source))}
            #[cfg(not(feature="source-main"))] {false}})
        || (!formal && input.motion0_sha256!=m21_batch::M10_M34_MOTION0_SHA &&
            input.motion0_sha256!=m23_m24_batch::MOTION_SHA &&
            input.motion0_sha256!=CONTACT_MOTION &&
            input.motion0_sha256!=turn37_batch::MOTION_SHA &&
            input.motion0_sha256!=m20_root_batch::MOTION_SHA)
        || !input.clip_speed.is_finite() || input.clip_speed<=0.
        || !input.clip_blend.is_finite() || input.clip_blend<0.
        || !input.source_rate.is_finite() || input.source_rate<=0.
    {return M20Exit::AwaitOwner;}
    let Some(attempt)=crate::pair_spawn_host::admitted_attempt(ctx) else {return M20Exit::AwaitOwner;};
    let contact=if matches!(input.source,(3,37|47|50)) {
        let Some(contact)=input.contacts.filter(|c| match input.source {
            _ if same_linked_tables(c.hde_sha256,c.hts_sha256) => formal||input.motion0_sha256==CONTACT_MOTION,
            _ if cfg!(feature="native43") => false,
            (3,37) if c.hde_sha256==turn37_batch::HDE_SHA && c.hts_sha256==turn37_batch::HTS_SHA =>
                matches!(input.motion0_sha256,turn37_batch::MOTION_SHA|m20_root_batch::MOTION_SHA),
            _=>c.hde_sha256==turn40_batch::HDE_SHA && c.hts_sha256==turn40_batch::HTS_SHA
               && input.motion0_sha256==m20_root_batch::MOTION_SHA,
        }) else {return M20Exit::AwaitOwner;};
        if !formal && ctx.entering_action() && contact.mode8 && contact.special.is_none() {
            return M20Exit::AwaitOwner;
        }
        Some(contact)
    } else {None};
    if ctx.entering_action() {
        retire_turn_contacts(ctx,&mut owner.source_turn_contacts);
        owner.source_turn=None;
        owner.turn_recovery=None;
        let Some(point)=take_source_branch_point(ctx,action,owner).or(input.point)else{return M20Exit::AwaitOwner;};
        let Some(bearing)=crate::directional::committed_bearing(ctx,point) else {return M20Exit::AwaitOwner;};
        let Some((turn,clip))=SourceTurn::admit(input.source,bearing,ctx.yaw()) else {return M20Exit::AwaitOwner;};
        // Check the actual previous bank before accepting; never falsely advance the phase.
        if previous_source_outgoing36(ctx).is_none() || !ctx.take_action_entry(){return M20Exit::AwaitOwner;}
        let Some(blend_clear_at)=start_turn_clip(ctx,clip,input.logic_update,input.clip_speed)else{return M20Exit::AwaitOwner;};
        owner.source_turn=Some(SourceTurnPlayback{last_native_frame:None,blend_clear_at,
            action,attempt,source:input.source,turn,clip,logical_update:input.logic_update,
            last_sample:0.,contact_sent:false,contact_failed:false,completed:false,cursor:ctx.emc_position(),
        });
        return M20Exit::Running;
    }
    let Some(play)=owner.source_turn.as_mut().filter(|p|p.action==action && p.attempt==attempt &&
              p.source==input.source && !p.completed) else {return M20Exit::AwaitOwner;};
    if ctx.character().packed_motion()!=packed(u16::from(play.clip)) {
        retire_turn_contacts(ctx,&mut owner.source_turn_contacts);
        owner.source_turn=None;
        return M20Exit::AwaitOwner;
    }
    if play.cursor.is_none()||play.cursor!=ctx.emc_position(){return M20Exit::AwaitOwner;}
    let m=ctx.character().motion_frame();
    let sample=m.frame;
    if !sample.is_finite() || sample<0. || !m.next.is_finite() || !m.end.is_finite() || m.end<=0. {return M20Exit::AwaitOwner;}
    let last=play.last_native_frame;
    let fresh=last!=Some((m.frame,m.next));
    if fresh{
        if last.is_some_and(|(f,_)|sample<f)&&!m.ended{
            retire_turn_contacts(ctx,&mut owner.source_turn_contacts);
            owner.source_turn=None;return M20Exit::AwaitOwner;
        }
        play.last_native_frame=Some((m.frame,m.next));
        // Source flag 0x20000 disables root translation only on the close M32.
        // Sample once per actual GU primary update, independent of the 30 Hz turning cadence.
        if play.clip!=32 && !m.ended && m.next>m.frame {
            let yaw=Angle::from_units(ctx.yaw());ctx.apply_motion_track(packed(play.clip.into()),yaw);
        }
    }
    // A source mode/rage change recomputes B20; never leave the previous variant's speed on GU.
    ctx.set_motion_speed(input.clip_speed);
    // Neutral M32 genuinely has no SDT event. It still turns/finishes, or v686
    // chooses a side on the next native clip-end. Missing an attack is not a missing animation receipt.
    if let Some(input_contact)=contact && play.clip!=32 {
        let linked=same_linked_tables(input_contact.hde_sha256,input_contact.hts_sha256);
        let Some(rule)=turn_hit_rule(play.source,play.clip,linked) else {
            play.contact_failed=true;
            return M20Exit::AwaitOwner;
        };
        let m=ctx.character().motion_frame();
        if fresh && !play.contact_sent && m.frame.is_finite() && m.next.is_finite() && m.next>m.frame
           && m.next>rule.frame {
            play.contact_sent=true;
            if m.ended || m.frame>rule.frame {
                // Do not report successful recovery across a skipped source event.
                play.contact_failed=true;
            } else {
                let elapsed=(m.next-rule.frame)/input.clip_speed;
                let first=if input_contact.mode8 {TurnHit::Special(rule.special)}else{TurnHit::Ordinary(rule.normal)};
                for hit in [Some(first),rule.always.map(TurnHit::Ordinary)].into_iter().flatten() {
                    let Some(slot)=owner.source_turn_contacts.iter_mut().find(|entry|entry.is_none())
                        else {play.contact_failed=true;break;};
                    let handle=match hit {
                        TurnHit::Special(row)=>input_contact.special.and_then(|accept|accept(ctx,RangeSpecialEvent{
                            source_action:input.source,source_row:row,original_reaction:1,
                            original_status_mask:0x2000,original_status_param:10,floor_point:None,elapsed,
                        })),
                        TurnHit::Ordinary(row)=>replay_attached(ctx,hde_slot(row),elapsed),
                    };
                    if let Some(handle)=handle {
                        *slot=Some(crate::OwnedBodyContact{actor:ctx.actor_address(),
                            spawn:ctx.spawn(),attempt,handle,solo:false});
                    } else {play.contact_failed=true;}
                }
            }
        }
    }
    if input.logic_update<=play.logical_update {return M20Exit::Running;}
    if play.logical_update.checked_add(1)!=Some(input.logic_update) {
        // Missing original logic cannot be reconstructed from elapsed render frames.
        retire_turn_contacts(ctx,&mut owner.source_turn_contacts);owner.source_turn=None;
        return M20Exit::AwaitOwner;
    }
    play.logical_update=input.logic_update;
    let advancing=sample>play.last_sample;play.last_sample=sample;
    // Source animation events follow the actual clip even when the separate
    // turn controller currently suspends yaw updates.
    if !input.source_turn_unblocked || input.logic_update<play.blend_clear_at {return M20Exit::Running;}
    // Both 1:6 variants use their separate original animation callback. In [0,106)
    // 81B53038/81B53130 add local (0,0,-12) rotated by this actor's facing
    // to this actor's position once per original logic update, in addition to LMT root.
    if matches!(play.clip,12|13) && (0. ..106.).contains(&sample) && !m.ended{
        let pos=mhgu_sdk::geometry::world_offset(ctx.simulation_position(),
             Angle::from_units(ctx.yaw()),[0.,0.,-12.]);
        if !pos.iter().all(|v|v.is_finite()){return M20Exit::AwaitOwner;}
        ctx.set_simulation_position(pos);
    }
    let inside=advancing && play.turn.contains_sample(sample) && !ctx.character().motion_ended();
    match play.turn.advance(ctx.yaw(),play.clip,inside,true,input.source_motion_control_active,
                            input.source_rate,input.source_speed_bonus) {
        SourceTurnStep::Wait=>{},
        SourceTurnStep::SwitchMotion(clip) if clip!=play.clip || ctx.character().motion_ended()=>{
            let Some(until)=start_turn_clip(ctx,clip,input.logic_update,input.clip_speed)else{return M20Exit::AwaitOwner;};
            play.blend_clear_at=until;play.last_native_frame=None;
            play.clip=clip;
            play.last_sample=0.;
            play.contact_sent=false;
        },
        SourceTurnStep::SwitchMotion(_)=>{},
        SourceTurnStep::Face(yaw)=>ctx.set_yaw(Angle::from_units(yaw)),
        SourceTurnStep::SubmitRecovery=>{
            if !formal && play.contact_failed {return M20Exit::AwaitOwner;}
            play.completed=true;
            // vslot666 may select a non-EMC forced branch. Hand the genuine
            // completion to its owner instead of blindly resuming GU.
            return M20Exit::NaturalRecovery;
        }
    }
    M20Exit::Running
}

/// Ordinary vslot666 proof only (81B4A890 -> 81B4AA30).
/// Unknown branches are not ordinary fallbacks.
#[derive(Clone, Copy)]
pub struct TurnRecoveryInput {
    pub still_enraged:bool,
    pub rage_timer:i16,
    pub pending_rage:bool,
    pub mode_flags:u8,
    pub source_inhibited:bool,
    /// vslot692 returned 0 after checking the real other quest actor.
    pub no_priority_target:bool,
    pub meter:crate::source_meter::SourceCombatMeter,
    pub idle_native:ActionId,
    pub idle_motion_mode:u8,
    pub registered_motion0:[u8;32],
    /// Signed original +C9C at the vslot666 submission; not motion duration.
    pub source_wait_ticks:i16,
    /// A real priority reset (816A444C) or an equivalent interrupted owner.
    pub selector_reset:bool,
}

#[derive(Clone,Copy)]
struct TurnRecovery {
    attempt:core::num::NonZeroU64,
    idle:ActionId,
    cursor:(u8,u8,u32),
    area:u8,
    source_update:u64,
    wait_ticks:i16,
    pending:bool,
}

// Shared sender for the original v666 ordinary return. Commit A29 only
// after GU accepts 0:1, including an original 0:1 returning to itself.
// An already pending transaction never overwrites a different cursor.
#[inline(never)]
pub(crate) fn post_ordinary_return(ctx:&mut MonsterContext<'_>,owner:&mut BodyContactState,
    from:ActionId,idle:ActionId,cursor:(u8,u8,u32),source_update:u64,wait_ticks:i16)->bool {
    use mhgu_sdk::monster::TransitionMode;
    if ctx.current_action()!=from||ctx.entering_action()||ctx.emc_position()!=Some(cursor)||ctx.health().0==0||!ctx.locally_owned(){return false}
    let Some(attempt)=crate::pair_spawn_host::admitted_attempt(ctx) else{return false};
    if owner.turn_recovery.is_some_and(|r|r.pending){return false}
    let area=ctx.character().area();
    let actor=ctx.actor_address();let spawn=ctx.spawn();
    if !ctx.request_action(idle,TransitionMode::Normal){return false}
    // aa659e2 returns true after sending the call even if GU refuses it.
    // 76154's actual commit writes the requested group/slot and resets phase
    // to zero. The input was a consumed phase, so this also proves a *new*
    // genuine native receipt for a 0:1 -> 0:1 handback with the same slot.
    if ctx.current_action()!=idle||!ctx.entering_action()||ctx.spawn()!=spawn||ctx.actor_address()!=actor||
        ctx.emc_position()!=Some(cursor)||ctx.character().area()!=area||!ctx.locally_owned(){return false}
    owner.turn_recovery=Some(TurnRecovery{attempt,idle,cursor,area,source_update,wait_ticks,pending:true});
    true
}

pub(crate) fn tick_turn_recovery(
    ctx:&mut MonsterContext<'_>,action:ActionId,owner:&mut BodyContactState,input:TurnRecoveryInput,
    source_update:u64,
)->M20Exit {
    if !ctx.locally_owned() || ctx.current_action()!=action || ctx.health().0==0 ||
       (input.registered_motion0!=m21_batch::M10_M34_MOTION0_SHA &&
        input.registered_motion0!=m23_m24_batch::MOTION_SHA &&
        input.registered_motion0!=CONTACT_MOTION &&
        input.registered_motion0!=turn37_batch::MOTION_SHA &&
        input.registered_motion0!=m20_root_batch::MOTION_SHA)
    {return M20Exit::AwaitOwner;}
    if input.selector_reset {
        owner.turn_recovery=None;
        owner.source_turn=None;
        owner.m21_leaf=None;
        return M20Exit::AwaitOwner;
    }
    let Some(attempt)=crate::pair_spawn_host::admitted_attempt(ctx) else {return M20Exit::AwaitOwner;};
    if owner.turn_recovery.is_none() {
        if input.source_inhibited || input.mode_flags&0x0c!=0 || !input.no_priority_target ||
           (input.still_enraged && input.rage_timer<=0) ||
           (!input.still_enraged && (input.pending_rage || !input.meter.ordinary_recovery_above_half()))
        {return M20Exit::AwaitOwner;}
        let from_turn=owner.source_turn.as_ref().filter(|p|p.action==action && p.attempt==attempt && p.completed)
            .and_then(|turn|turn.cursor);
        let from_m20=owner.m20_ordinary.filter(|m|m.complete && m.attempt==attempt
            && owner.m20_progress.is_some_and(|(key,_,_)|key==action))
            .map(|m|m.cursor);
        let from_slash=owner.twin_slash.as_ref().filter(|p|p.action==action && p.attempt==attempt && p.completed)
            .and_then(|p|p.cursor);
        let from_side=owner.side_step.as_ref().filter(|p|p.action==action && p.attempt==attempt && p.completed)
            .and_then(|p|p.cursor);
        let from_run=owner.long_run.as_ref().filter(|p|p.action==action && p.attempt==attempt && p.complete)
            .map(|p|p.cursor);
        let from_compiled_leaf=owner.m21_leaf.filter(|p|p.matches(ctx,action) && p.completed)
            .map(|p|p.cursor);
        let from_range=owner.range_family.as_ref().filter(|r|
            r.action==action && r.attempt==attempt && r.complete && !r.required_missed && r.clip==48)
            .map(|r|r.cursor);
        let Some(cursor)=from_turn.or(from_m20).or(from_slash).or(from_side).or(from_run)
            .or(from_compiled_leaf).or(from_range).filter(|pc|Some(*pc)==ctx.emc_position())
            else {return M20Exit::AwaitOwner;};
        if input.idle_native==action || !post_ordinary_return(ctx,owner,action,input.idle_native,cursor,source_update,input.source_wait_ticks){
            return M20Exit::AwaitOwner;
        }
        // 81B4A890 sets +A29=1; ordinary 81B4AA30 does not call the
        // reset routine 816A444C. Commit the pending flag only after the
        // ordinary mode-0 native request reports acceptance.
        return M20Exit::AwaitDerivative(input.idle_native);
    }
    let Some(_rec)=owner.turn_recovery.as_ref().filter(|r|r.attempt==attempt && r.idle==action &&
      r.idle==input.idle_native && r.area==ctx.character().area() &&
      Some(r.cursor)==ctx.emc_position() && r.pending)
        else {return M20Exit::AwaitOwner;};
    // Idle playback is presentation only if original pending arbitration
    // has not replaced the accepted idle before its phase-zero dispatch.
    let clip=if input.idle_motion_mode==1 {2} else {1};
    if ctx.entering_action() {
        if !ctx.take_action_entry() {return M20Exit::AwaitOwner;}
        ctx.play_clip(packed(clip),0);
    }
    M20Exit::Running
}

/// SDK think hook only; original 816A135C owner runs before custom action
/// dispatch. The short native fixture and inactive release do not register it.
pub(crate) fn step_turn_recovery(
    ctx:&mut MonsterContext<'_>,owner:&mut BodyContactState,source_update:u64,
) {
    let Some(attempt)=crate::pair_spawn_host::admitted_attempt(ctx) else {return;};
    let Some(rec)=owner.turn_recovery.as_mut() else {return;};
    if rec.attempt!=attempt || ctx.current_action()!=rec.idle || rec.area!=ctx.character().area() ||
       Some(rec.cursor)!=ctx.emc_position() || !ctx.locally_owned() || ctx.health().0==0 {
        owner.turn_recovery=None;
        return;
    }
    if !rec.pending {return;}
    // 816A135C runs in the local actor update BEFORE action dispatch.
    // A positive C9C is decremented without consuming A29 that tick;
    // exactly the next eligible non-positive update advances the interpreter.
    if source_update>rec.source_update {
        if rec.source_update.checked_add(1)!=Some(source_update) {
            owner.turn_recovery=None;
            return;
        }
        rec.source_update=source_update;
        if rec.wait_ticks<=0 {
            rec.pending=false;
            ctx.schedule_emc();
            return;
        }
        rec.wait_ticks-=1;
    }
 }

/// Compiler scope for the one fully translated original macro. A fresh caller
/// supplies the same registered table/state image. The real GU live cursor must
/// still point immediately after the corresponding request on this actor.
#[derive(Clone, Copy)]
pub struct M21LeafImage {
    table:u8,
    state:u8,
}
impl M21LeafImage {
    pub fn from_compiled_row(table:u8,state:u8,code:&[u8])->Option<Self> {
        let raw=crate::pair_inputs::LEAVES.iter().find(|row|row.0==10)?.1;
        if table==0 || table>=21 || raw!=[0,3,232,0,3,232,255] || code!=raw {
            return None;
        }
        Some(Self{table,state})
    }
}

#[derive(Clone,Copy)]
struct M21LeafCursor {
    image:M21LeafImage,
    attempt:core::num::NonZeroU64,
    cursor:(u8,u8,u32),
    attack_admitted:bool,
    completed:bool,
}
impl M21LeafCursor {
    fn matches(self,ctx:&MonsterContext<'_>,action:ActionId)->bool {
        action==ActionId::new(3,232) && ctx.locally_owned() && ctx.health().0>0
            && ctx.current_action()==action && ctx.emc_position()==Some(self.cursor)
            && self.image.table==self.cursor.0 && self.image.state==self.cursor.1
            && crate::pair_spawn_host::admitted_attempt(ctx)==Some(self.attempt)
    }
}

pub(crate) fn tick_compiled_m21_leaf(
    ctx:&mut MonsterContext<'_>,action:ActionId,clock:MotionClock<'_>,admission:M21Admission,
    image:M21LeafImage,state:&mut BodyContactState,
)->M20Exit {
    if ctx.entering_action() {
        let Some(attempt)=crate::pair_spawn_host::admitted_attempt(ctx) else {return M20Exit::AwaitOwner;};
        let Some((table,slot,offset))=ctx.emc_position() else {return M20Exit::AwaitOwner;};
        if (table,slot)!=(image.table,image.state) || !matches!(offset,3|6) ||
           action!=ActionId::new(3,232) {return M20Exit::AwaitOwner;}
        // The second dispatch must come from the original next instruction,
        // not a manual replay or the previous holder's partial attack.
        if offset==6 && !state.m21_leaf.is_some_and(|p|
            p.cursor==(table,slot,3) && p.attempt==attempt && p.completed) {
            return M20Exit::AwaitOwner;
        }
        state.turn_recovery=None;
        state.m21_leaf=Some(M21LeafCursor{image,attempt,cursor:(table,slot,offset),
            attack_admitted:false,completed:false});
    }
    tick_m21(ctx,action,clock,admission,state)
}

/// Legacy trial owners can prescribe an independently verified rate. Native
/// source-main actions inherit the rate actually in effect; never feed a
/// guessed 1.0 back into GU or advance a hit while playback is paused.
pub enum MeleePlayback<'a> {
    Explicit(MotionClock<'a>),
    Inherited { blend:f32 },
}
impl MeleePlayback<'_> {
    fn blend(&self)->f32 {match self {Self::Explicit(c)=>c.blend,Self::Inherited{blend}=>*blend}}
    fn valid(&self)->bool {
        self.blend().is_finite() && self.blend()>=0. &&
        match self {Self::Explicit(c)=>c.speed.is_finite()&&c.speed>0.,Self::Inherited{..}=>true}
    }
    fn prescribe(&self,c:&mut MonsterContext<'_>){if let Self::Explicit(v)=self{c.set_motion_speed(v.speed);}}
    fn rate(&self,c:&MonsterContext<'_>)->Option<f32>{
        let rate=match self {Self::Explicit(v)=>v.speed, Self::Inherited{..}=>{
            let frame=c.character().motion_frame();let dt=c.character().scene_frames();
            if !frame.frame.is_finite()||!frame.next.is_finite()||!dt.is_finite()||dt<=0.||frame.ended{return None}
            (frame.next-frame.frame)/dt
        }};
        (rate.is_finite()&&rate>0.).then_some(rate)
    }
}
fn matches_slash_tables(body:BodyAttackBinding)->bool{
    (body.hde_sha256==m23_m24_batch::HDE_SHA && body.hts_sha256==m23_m24_batch::HTS_SHA &&
       body.motion0_sha256==m23_m24_batch::MOTION_SHA) ||
    (same_linked_tables(body.hde_sha256,body.hts_sha256) && (body.motion0_sha256==CONTACT_MOTION || (cfg!(feature="source-main")&&body.motion0_sha256==crate::run_profile::RUN_MOTION)))
}

struct TwinSlashContact {
    action:ActionId,
    clip:u16,
    cursor:f32,
    consumed:u8,
    handles:[Option<crate::OwnedBodyContact>;2],
}

/// Body contact portion shared by original 3:35/M23 and 3:36/M24.
/// Call after their separately bound real steering/locomotion has started
/// the native animation. This callback never claims target-facing or recovery.
pub(crate) fn tick_twin_slash_contacts(
    ctx:&mut MonsterContext<'_>, action:ActionId,source:(u8,u8),speed:f32,
    body:BodyAttackBinding, state:&mut BodyContactState,
)->bool {
    let (clip,row)=match source{
        (3,35)=>(23,m23_m24_batch::ATTACK_SDT_147_22.0),
        (3,36)=>(24,m23_m24_batch::ATTACK_SDT_147_69.0),
        _=>return false,
    };
    if body.row!=row || !matches_slash_tables(body) {return false;}
    let rows=[row,m23_m24_batch::ATTACK_SDT_147_61.0];
    if ctx.current_action()!=action || !ctx.locally_owned() || ctx.health().0==0 ||
       ctx.character().packed_motion()!=packed(clip) || !speed.is_finite() || speed<=0. {
        return false;
    }
    let Some(attempt)=crate::pair_spawn_host::admitted_attempt(ctx) else {return false;};
    if state.m23_m24.is_none() {
        state.m23_m24=Some(TwinSlashContact{
            action,clip,cursor:0.,consumed:0,handles:[None,None],
        });
    }
    let Some(own)=state.m23_m24.as_mut().filter(|r|r.action==action && r.clip==clip) else {return false;};
    let now=ctx.character().motion_frame();
    if !now.frame.is_finite() || !now.next.is_finite() || now.frame<0. || now.next<=now.frame ||
       now.next<=own.cursor || now.ended {return false;}
    for (index,(f,row)) in [60.,110.].into_iter().zip(rows).enumerate() {
        let bit=1<<index;
        if own.consumed&bit!=0 || !(now.frame<=f && f<now.next) {continue;}
        own.consumed|=bit;
        if let Some(handle)=replay_attached(ctx,hde_slot(row),(now.next-f)/speed){
            own.handles[index]=Some(crate::OwnedBodyContact{
                actor:ctx.actor_address(),spawn:ctx.spawn(),attempt,handle,solo:false,
            });
        }
    }
    own.cursor=now.next;
    true
}

struct TwinSlashControl {
    action:ActionId,
    attempt:core::num::NonZeroU64,
    source_tick:u64,
    point:crate::directional::HunterPointReceipt,
    cursor:Option<(u8,u8,u32)>,
    step:u16,
    last_root:Option<(f32,f32)>,
    completed:bool,
}

/// Two mirror source actions use identical F12..40/F70..96 windows, source
/// EMD row 23 (also for M24), and movement checks. Only direction flags and
/// their F60 body row differ; F110 and recovery are common.
pub(crate) fn tick_twin_slash(
    ctx:&mut MonsterContext<'_>, action:ActionId, source:(u8,u8),
    point:crate::directional::HunterPointReceipt, clock:MeleePlayback<'_>,
    body:BodyAttackBinding,state:&mut BodyContactState,
)->M20Exit {
    let (clip,hit,mirror)=match source {
        (3,35)=>(23,m23_m24_batch::ATTACK_SDT_147_22.0,false),
        (3,36)=>(24,m23_m24_batch::ATTACK_SDT_147_69.0,true),
        _=>return M20Exit::AwaitOwner,
    };
    if ctx.current_action()!=action || !ctx.locally_owned() || ctx.health().0==0 ||
       body.row!=hit || !matches_slash_tables(body) || !clock.valid() {return M20Exit::AwaitOwner;}
    let Some(attempt)=crate::pair_spawn_host::admitted_attempt(ctx) else {return M20Exit::AwaitOwner;};
    let Some(source_tick)=crate::pair_spawn_host::source_clock_epoch(ctx) else {return M20Exit::AwaitOwner;};
    let turn=((m23_m24_batch::TURN_DEGREES as f32*65536.)/360.+0.5) as u16;
    let entering=ctx.entering_action();
    if entering {
        let Some(bearing)=crate::directional::committed_bearing(ctx,point) else {return M20Exit::AwaitOwner;};
        let adjusted=if mirror{ctx.yaw().wrapping_sub(turn)}else{ctx.yaw().wrapping_add(turn)};
        let delta=bearing.wrapping_sub(adjusted);
        cancel_body_contact(ctx,state);
        state.twin_slash=Some(TwinSlashControl{action,attempt,source_tick,point,
            cursor:ctx.emc_position(),step:{#[cfg(feature="source-main")] {let Some(k)=sweep::entry_step(ctx,point,mirror)else{return M20Exit::AwaitOwner};k}
            #[cfg(not(feature="source-main"))]{delta.min(delta.wrapping_neg())/14}},last_root:None,completed:false});
    }
    let pulse=motion_clock::tick_owned_motion(ctx,action,
        Clip{clip:packed(clip),start:0,blend:clock.blend(),markers:&[],stop:Stop::NaturalEnd},|_,_,_|{});
    if pulse==Progress::Rejected {return M20Exit::AwaitOwner;}
    if entering {clock.prescribe(ctx);return M20Exit::Running;}
    let Some(control)=state.twin_slash.as_mut().filter(|s|s.action==action && s.attempt==attempt && !s.completed)
        else {return M20Exit::AwaitOwner;};
    if source_tick>control.source_tick {
        if control.source_tick.checked_add(1)!=Some(source_tick) {return M20Exit::AwaitOwner;}
        control.source_tick=source_tick;
        let frame=ctx.character().motion_sample();
        if !frame.is_finite() {return M20Exit::AwaitOwner;}
        let m=ctx.character().motion_frame();
        #[cfg(feature="source-main")] if m.blend==0. && (12. ..40.).contains(&frame){sweep::first_steer(ctx,control.point,mirror,control.step);}
        #[cfg(not(feature="source-main"))] if (12. ..40.).contains(&frame) {
            let Some(bearing)=crate::directional::committed_bearing(ctx,control.point) else {return M20Exit::AwaitOwner;};
            let yaw=ctx.yaw();
            let gate_yaw=if mirror{yaw.wrapping_add(turn)}else{yaw.wrapping_sub(turn)};
            let back_half=bearing.wrapping_sub(gate_yaw).wrapping_sub(0x4000)<0x8000;
            let gap=bearing.wrapping_sub(yaw.wrapping_add(turn));
            if back_half==mirror && gap.min(gap.wrapping_neg())>=0x038e {
                let desired=if mirror {bearing.wrapping_sub(0x8000)} else{bearing};
                let difference=desired.wrapping_sub(yaw) as i16;
                let cap=control.step as i16;
                ctx.set_yaw(Angle::from_units(yaw.wrapping_add(difference.clamp(-cap,cap) as u16)));
            }
        }
        if m.blend==0. && (70. ..96.).contains(&frame) {
            let pos=ctx.simulation_position();
            let next=mhgu_sdk::geometry::world_offset(pos,Angle::from_units(ctx.yaw()),
                [0.,0.,m23_m24_batch::SOURCE_STEP]);
            ctx.set_motion_position(next);
        }
    }
    #[cfg(feature="source-main")] {
        let m=ctx.character().motion_frame();
        if m.next>m.frame && m.frame.is_finite()&&m.next.is_finite() && control.last_root!=Some((m.frame,m.next)){
            ctx.apply_motion_track(packed(clip),Angle::from_units(ctx.yaw()));
            control.last_root=Some((m.frame,m.next));
        }
    }
    if pulse==Progress::Finished {
        control.completed=true;
        return M20Exit::NaturalRecovery;
    }
    if let Some(rate)=clock.rate(ctx){tick_twin_slash_contacts(ctx,action,source,rate,body,state);}
    clock.prescribe(ctx);
    M20Exit::Running
}

struct NativeBranchProgress {
    parent:ActionId,
    source:(u8,u8),
    attempt:core::num::NonZeroU64,
    cursor:(u8,u8,u32),
    epoch:u64,
    input:crate::directional::CommittedDirection,
    child:Option<ActionId>,
}

pub(crate) fn tick_source_branch(
    ctx:&mut MonsterContext<'_>, admitted:ActionId, source:(u8,u8),
    input:crate::directional::CommittedDirection, source_idle_music_mode:u8,
    rows:&[crate::directional::NativeBranchRow],state:&mut BodyContactState,
)->M20Exit {
    if !matches!(source,(1,0|15|18)) {return M20Exit::AwaitOwner;}
    tick_native_branch(ctx,admitted,source,input,source_idle_music_mode,rows,state,None)
}

#[derive(Clone,Copy)]
pub struct LeafRangeBranchState {
    /// Source actor +A1A committed for this phase-one update.
    pub selected_band:u8,
    /// Source actor +AB3 on that same update.
    pub recovery_inhibited:bool,
}

pub(crate) fn tick_leaf_range_branch(
    ctx:&mut MonsterContext<'_>, admitted:ActionId, source:(u8,u8),
    input:crate::directional::CommittedDirection, source_idle_music_mode:u8,
    source_state:Option<LeafRangeBranchState>,
    rows:&[crate::directional::NativeBranchRow],state:&mut BodyContactState,
)->M20Exit {
    if !matches!(source,(3,33|54|42|79|82)) ||
       !resolved_binding(admitted).is_some_and(|b|b.source==source) {
        return M20Exit::AwaitOwner;
    }
    tick_native_branch(ctx,admitted,source,input,source_idle_music_mode,rows,state,source_state)
}

// Original 81B4F940/8108EA1C, group3 setter mode0 -> immediate 8182BB80.
// Do not share the deferred capture/transfer request transaction. Retain the actual native acceptance.
#[cfg(feature="source-main")]
#[inline(never)]
fn submit_fan_mode0(ctx:&mut MonsterContext<'_>,parent:ActionId,key:(u8,u8),request:(u8,u8,u8))->Option<ActionId>{
 let (g,s,mode)=request;
 if !matches!((key,request),((3,42),(3,43|44,0))|((3,79),(3,80|81,0))) ||
    ctx.current_action()!=parent || !resolved_binding(parent).is_some_and(|b|b.source==key) ||
    crate::pair_spawn_host::opening::verified_rows(ctx).is_none() ||
    !crate::species::DERIVATIVES.contains(&(key,(g,s),mode)){return None}
 let targets=crate::species::ROUTES.iter().filter(|(_,source,_)|*source==(g,s));
 let mut targets=targets;let &(slot,_,_)=targets.next()?; if targets.next().is_some(){return None}
 let dst=ActionId::new(3,slot);let binding=resolved_binding(dst)?;let clip=crate::ordinary_branch::opening((g,s))?.clip;
 if binding.source!=(g,s)||binding.clip!=clip||dst==parent{return None}
 let pc=ctx.emc_position()?;
 let parent_seed=(!ctx.entering_action()&&ctx.current_action()==parent).then(||ctx.action_seed());
 let sent=ctx.request_action(dst,mhgu_sdk::monster::TransitionMode::Interrupt);
 let ok=sent&&ctx.current_action()==dst&&ctx.entering_action()&&ctx.emc_position()==Some(pc);
 if ok {crate::pair_spawn_host::opening::child23::recorded(ctx,parent,dst,0,parent_seed);}
 ok.then_some(dst)
}
#[cfg(feature="source-main")]
pub(crate) fn fan_parent_witness(owner:&BodyContactState,dst:ActionId,t:core::num::NonZeroU64,pc:(u8,u8,u32))
 -> Option<(ActionId,crate::directional::HunterPointReceipt)>{
 let b=owner.branch.as_ref()?;
 (b.child==Some(dst)&&matches!(b.source,(3,42|79|33|54|82))&&b.attempt==t&&b.cursor==pc).then_some((b.parent,b.input.point))
}
fn tick_native_branch(
    ctx:&mut MonsterContext<'_>, admitted:ActionId, source:(u8,u8),
    mut input:crate::directional::CommittedDirection, source_idle_music_mode:u8,
    rows:&[crate::directional::NativeBranchRow],state:&mut BodyContactState,
    source_state:Option<LeafRangeBranchState>,
)->M20Exit {
    if ctx.current_action()!=admitted || !ctx.locally_owned() || ctx.health().0==0 ||
       !crate::pair_spawn_host::owns_spawn(ctx) {return M20Exit::AwaitOwner;}
    let Some(attempt)=crate::pair_spawn_host::admitted_attempt(ctx) else{return M20Exit::AwaitOwner;};
    let Some(cursor)=ctx.emc_position() else{return M20Exit::AwaitOwner;};
    let Some(epoch)=crate::pair_spawn_host::source_clock_epoch(ctx) else{return M20Exit::AwaitOwner;};
    if ctx.entering_action() {
        if crate::directional::committed_bearing(ctx,input.point).is_none(){return M20Exit::AwaitOwner;}
        if !ctx.take_action_entry(){return M20Exit::AwaitOwner;}
        // vslot686 source 81B4AA60: M2 iff A78==1, otherwise M1;
        // existing matching packed clip must keep its current sample.
        let clip=if source_idle_music_mode==1 {2} else {1};
        if ctx.character().packed_motion()!=packed(clip) {ctx.play_clip_blended(packed(clip),0,6.);}
        input.prelude_committed=true;
        // 81B4C188 and 81B4CB0C fall through in the same source tick.
        // Only an admitted real 30Hz update may consume that first decision;
        // other GU subframes stage it for the next real source update.
        let child=if matches!(source,(1,0|18)) &&
           crate::pair_spawn_host::source_clock_advanced(ctx) {
            crate::directional::commit_source_branch(ctx,admitted,source,input,rows)
        } else {None};
        state.branch=Some(NativeBranchProgress{parent:admitted,source,attempt,cursor,epoch,input,child});
        return child.map_or(M20Exit::Running,M20Exit::AwaitDerivative);
    }
    let Some(branch)=state.branch.as_mut().filter(|b|b.parent==admitted && b.source==source &&
      b.attempt==attempt && b.cursor==cursor) else{return M20Exit::AwaitOwner;};
    if let Some(child)=branch.child {return M20Exit::AwaitDerivative(child);}
    if epoch<=branch.epoch {return M20Exit::Running;}
    if branch.epoch.checked_add(1)!=Some(epoch){return M20Exit::AwaitOwner;}
    branch.epoch=epoch;
    branch.input.inhibited=input.inhibited;
    let child=if matches!(source,(3,42|79|82)) {
        use crate::ordinary_branch::{ChoiceInput,choose};
        let choice=if source==(3,82) {
            source_state.map(|s|ChoiceInput::Band{band:s.selected_band,inhibited:s.recovery_inhibited})
        } else {
            crate::directional::committed_bearing(ctx,branch.input.point)
                .map(|bearing|ChoiceInput::Bearing{relative:bearing.wrapping_sub(ctx.yaw())})
        };
        choice.and_then(|c|choose(source,c))
            .and_then(|req|{
                #[cfg(feature="source-main")] if matches!(source,(3,42|79)) {return submit_fan_mode0(ctx,admitted,source,req);}
                #[cfg(feature="source-main")] if source==(3,82) {
                    let phase=source_state?;if req.2!=4||phase.recovery_inhibited||!crate::species::DERIVATIVES.contains(&(source,(req.0,req.1),4)){return None}
                    return crate::directional::commit_range_destination(ctx,admitted,source,phase.selected_band,rows);
                }
                crate::pair_spawn_host::target_host::branch_request(ctx,req)
            })
    } else if matches!(source,(3,33|54)) {
        // v183/v204: phase zero returns after v686. On a later source
        // update the committed +AB3 gate precedes the +A1A dispatch.
        source_state.filter(|s| !s.recovery_inhibited).and_then(|s|
            crate::directional::commit_range_destination(ctx,admitted,source,s.selected_band,rows))
    } else {
        crate::directional::commit_source_branch(ctx,admitted,source,branch.input,rows)
    };
    if let Some(child)=child {
        branch.child=Some(child);
        return M20Exit::AwaitDerivative(child);
    }
    M20Exit::AwaitOwner
}

#[cfg(feature="source-main")]
#[inline(never)]
pub(crate) fn tracked_yaw25(c:&mut MonsterContext<'_>,p:crate::directional::HunterPointReceipt,cap:u16)->bool{
    let Some((_,reverse))=crate::directional::original_plane(c,p)else{return false};
    let yaw=c.yaw();let delta=reverse.wrapping_sub(0x4000).wrapping_sub(yaw);
    let step=if delta<=0x8000 {i32::from(delta.min(cap))}else{-i32::from(delta.wrapping_neg().min(cap))};
    c.set_yaw(Angle::from_units(yaw).offset(step));true
}
#[cfg(feature="source-main")]
#[inline(never)]
fn commit_attached_sdt(c:&mut MonsterContext<'_>,attempt:core::num::NonZeroU64,sdt:u8,late:f32,owned:&mut [Option<crate::OwnedBodyContact>;8])->bool{
 if !late.is_finite()||late<0.||c.current_action().group!=3{return false}
 let Some((_,row,_))=crate::species::ACTIVE_BODY_ROWS.iter().find(|x|x.0==sdt)else{return false};
 let Some(dst)=owned.iter_mut().find(|v|v.is_none())else{return false};
 let Some(handle)=replay_attached(c,hde_slot(*row),late)else{return false};
 *dst=Some(crate::OwnedBodyContact{actor:c.actor_address(),spawn:c.spawn(),attempt,handle,solo:false});true
}
#[cfg(feature="source-main")]
pub(crate) fn source_sweep(c:&mut MonsterContext<'_>,a:ActionId,b:Binding,rate:f32,p:Option<crate::directional::HunterPointReceipt>,s:&mut BodyContactState)->M20Exit{sweep::advance(c,a,b,rate,p,s)}
#[cfg(feature="source-main")]
pub(crate) fn sweep_receipt(c:&MonsterContext<'_>,a:ActionId,s:&BodyContactState)->Option<u16>{sweep::receipt(c,a,s)}
#[cfg(feature="source-main")]
pub(crate) mod ordinary22_profile {include!("regular22_profile.rs");}
#[cfg(feature="source-main")]
pub(crate) fn source_combo(c:&mut MonsterContext<'_>,a:ActionId,b:Binding,rate:f32,mode8:bool,point:Option<crate::directional::HunterPointReceipt>,s:&mut BodyContactState)->M20Exit{
 sequence::advance(c,a,b,rate,mode8,point,s)
}
#[cfg(feature="source-main")]
pub(crate) fn source_combo_receipt(c:&MonsterContext<'_>,a:ActionId,s:&BodyContactState)->Option<u16>{sequence::receipt(c,a,s)}
#[cfg(feature="source-main")]
pub(crate) fn source_run_derivative(s:&BodyContactState,a:ActionId,t:core::num::NonZeroU64,pc:(u8,u8,u32))->Option<(ActionId,crate::directional::HunterPointReceipt)>{sequence::parent(s,a,t,pc)}
#[cfg(feature="source-main")]
pub(crate) fn fan_sampling(c:&MonsterContext<'_>,a:ActionId,clip:u16,epoch:u64,s:&BodyContactState)->bool{
 stride::open(c,a,clip,epoch,s)
}
#[cfg(feature="source-main")]
pub(crate) fn source_stride(c:&mut MonsterContext<'_>,a:ActionId,b:Binding,rate:f32,p:Option<crate::directional::HunterPointReceipt>,mode8:bool,
    owner:&mut BodyContactState)->M20Exit{stride::update(c,a,b,rate,p,mode8,owner)}
pub(crate) fn take_source_branch_point(
    ctx:&MonsterContext<'_>,child:ActionId,state:&mut BodyContactState,
)->Option<crate::directional::HunterPointReceipt> {
    let branch=state.branch.as_ref()?;
    if branch.child!=Some(child) || Some(branch.cursor)!=ctx.emc_position() ||
       Some(branch.attempt)!=crate::pair_spawn_host::admitted_attempt(ctx) {return None;}
    let point=branch.input.point.inherit_accepted(ctx,branch.parent,child)?;
    state.branch=None;
    Some(point)
}

struct SideStepProgress {
    action:ActionId,
    attempt:core::num::NonZeroU64,
    cursor:Option<(u8,u8,u32)>,
    last:f32,
    progress_units:f32,
    last_heading:u16,
    completed:bool,
}

/// Shared source 1:10/1:11 action implementation, never borrowed from 1:8
/// or 1:9. Those happen to use the same clips but lack the lateral root and
/// source 816A2FEA distance accounting / heading latch.
pub(crate) fn tick_source_side_step(
    ctx:&mut MonsterContext<'_>,action:ActionId,source:(u8,u8),clock:MeleePlayback<'_>,
    state:&mut BodyContactState,
)->M20Exit {
    let clip=match source{(1,10)=>36,(1,11)=>37,_=>return M20Exit::AwaitOwner};
    if !ctx.locally_owned() || ctx.current_action()!=action || ctx.health().0==0 ||
       !clock.valid() ||
       match &clock {
          MeleePlayback::Explicit(v)=>!v.walk_motion0_sha256.is_some_and(|sha|sha==m23_m24_batch::MOTION_SHA||sha==CONTACT_MOTION),
          MeleePlayback::Inherited{..}=>false, // input admitted after native source ARC and the exact generated slot
       } {return M20Exit::AwaitOwner;}
    let Some(attempt)=crate::pair_spawn_host::admitted_attempt(ctx) else{return M20Exit::AwaitOwner;};
    let entering=ctx.entering_action();
    if entering {
        if take_source_branch_point(ctx,action,state).is_none(){return M20Exit::AwaitOwner;}
        cancel_body_contact(ctx,state);
        state.side_step=Some(SideStepProgress {
            action,attempt,cursor:ctx.emc_position(),last:0.,progress_units:0.,
            last_heading:ctx.yaw(),completed:false,
        });
    }
    let phase=motion_clock::tick_owned_motion(ctx,action,Clip{
        clip:packed(clip),start:0,blend:clock.blend(),markers:&[],stop:Stop::NaturalEnd
    },|_,_,_|{});
    if phase==Progress::Rejected {return M20Exit::AwaitOwner;}
    if entering {clock.prescribe(ctx);return M20Exit::Running;}
    let Some(own)=state.side_step.as_mut().filter(|s|s.action==action && s.attempt==attempt && !s.completed)
        else{return M20Exit::AwaitOwner;};
    let sample=ctx.character().motion_sample();
    if !sample.is_finite() || sample<own.last {return M20Exit::AwaitOwner;}
    if sample>own.last {
        let [ox,_,oz]=ctx.simulation_position();
        ctx.apply_motion_track(packed(clip),Angle::from_units(ctx.yaw()));
        let [nx,_,nz]=ctx.simulation_position();
        let delta=mhgu_sdk::geometry::Bearing::between_xz((ox,oz),(nx,nz)).distance;
        if !delta.is_finite(){return M20Exit::AwaitOwner;}
        own.progress_units+=delta;
        own.last=sample;
    }
    own.last_heading=ctx.yaw();
    if phase==Progress::Finished {
        own.completed=true;
        return M20Exit::NaturalRecovery;
    }
    clock.prescribe(ctx);
    M20Exit::Running
}

/// Shared source controller for 3:62-67. 3:62-64 use signed EMD row22
/// +0x20 and the true M22 motion end before M48. 3:65-67 use +0x22 and
/// retain M22 until its F100 at/after fence, then turn by 0x4000 into M56.
#[cfg(feature="source-main")] mod range_profile {include!("range16_profile.rs");}
#[cfg(feature="source-main")] include!("carry_motion23.rs");
#[derive(Clone, Copy)]
pub struct RangeProfile {
    close_distance:f32,
    manual_z:f32,
    followup:u16,
    source_turn:u16,
}
impl RangeProfile {
    pub fn for_source(source:(u8,u8))->Option<Self> {
        // em155 EMD group 0 row 22. Phase zero writes +10/+14/+18
        // into actor+470; phase one uses signed +20 or +22.
        let (close_distance,manual_z,followup,source_turn)=match source {
            (3,62)=>(200.,0.,48,0),
            (3,63)=>(200.,5.,48,0),
            (3,64)=>(200.,10.,48,0),
            (3,65)=>(1500.,0.,56,0x4000),
            (3,66)=>(1500.,5.,56,0x4000),
            (3,67)=>(1500.,10.,56,0x4000),
            #[cfg(feature="source-main")] (3,n@83..=85)=>(range_profile::DIST[1],range_profile::STRIDE[usize::from(n-83)],25,0),
            _=>return None,
        };
        #[cfg(feature="source-main")] {
            let index=usize::from(if source.1>=83{source.1-83}else{(source.1-62)%3});
            if close_distance!=range_profile::DIST[usize::from(source.1>=65)] || manual_z!=range_profile::STRIDE[index]{return None}
        }
        Some(Self{close_distance,manual_z,followup,source_turn})
    }
}

struct RangeFamilyProgress {
    action:ActionId,
    source:(u8,u8),
    attempt:core::num::NonZeroU64,
    cursor:(u8,u8,u32),
    clip:u16,
    last:f32,
    epoch:u64,
    remaining:f32,
    reached:bool,
    shifted:bool,
    contact_cursor:f32,
    contact_mask:u16,
    root_queued:f32,
    required_missed:bool,
    complete:bool,
    #[cfg(feature="source-main")] scope:RangeInstance,
    handles:[Option<crate::OwnedBodyContact>;18],
}
#[cfg(feature="source-main")]
struct RangeInstance {seed:u16,area:u8,point:crate::directional::HunterPointReceipt,blend_until:u64,
                      previous:Option<(f32,f32)>,last_heading:u16,pursuit:Option<pursuit17::Captured>}
#[cfg(feature="source-main")]
#[inline(never)]
fn range_steer(ctx:&mut MonsterContext<'_>,point:crate::directional::HunterPointReceipt,cap:u16,z_bias:u16)->bool{
    let Some(b)=crate::directional::committed_bearing(ctx,point)else{return false};
    let yaw=ctx.yaw();let delta=b.wrapping_sub(z_bias).wrapping_sub(yaw);
    let turn=if delta<=0x8000{i32::from(delta.min(cap))}else{-i32::from(delta.wrapping_neg().min(cap))};
    ctx.set_yaw(Angle::from_units(yaw).offset(turn));true
}
#[cfg(feature="source-main")]
#[inline(never)]
pub(super) fn range_motion_receipt(ctx:&MonsterContext<'_>,a:ActionId,s:&BodyContactState)->Option<u16>{
   let f=s.range_family.as_ref()?;
   (ctx.current_action()==a && f.action==a && f.scope.seed==ctx.action_seed() && f.scope.area==ctx.character().area() &&
     Some(f.cursor)==ctx.emc_position()&&Some(f.attempt)==crate::pair_spawn_host::admitted_attempt(ctx)&&
     ctx.character().packed_motion()==packed(f.clip)).then_some(f.clip)
}
#[derive(Clone,Copy)]
pub struct RangeAdmission {
    /// Registered root-resource hash, checked by the ABI using body leases.
    pub motion0:[u8;32],
    pub hde:[u8;32],
    pub hts:[u8;32],
    pub source_mode8:bool,
    pub authenticated_size_percent:u16,
    /// Source ownership handoff +AB3 (816B143A / 8169E1E6) on this
    /// actor. None is unknown, not a successful local recovery receipt.
    pub original_recovery_inhibited:Option<bool>,
    /// Source-equivalent actor+516==0 receipt. Both M22 families
    /// use it for manual motion windows; M56 also uses it at F100.
    pub original_m22_controller_open:Option<bool>,
    /// Installed provider must own the source-typed reaction, not merely
    /// create the team encoder's normalized contact row.
    pub special_receipt:Option<RangeSpecialReceipt>,
    /// True if the current source sequence's known normalized combat rows
    /// are installed for THIS actor, not just present in an offline ARC.
    pub ordinary_profile_admitted:bool,
    #[cfg(feature="source-main")] pub pursuit_floor:Option<PursuitFloorProbe>,
}

/// Source evaluation yields a real native unconsumed event cursor, followed
/// by the separate HDE/held owner. A special event that lacks its real
/// constructor never gets certified by a motion-end receipt alone.
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum RangeReceipt {
    Held,
    Active(u16),
    StartedClosing(u16),
    FenceNeedsContacts(u16),
    NaturalRecovery,
}

pub(crate) fn tick_range_family(
    ctx:&mut MonsterContext<'_>,action:ActionId,source:(u8,u8),clock:MotionClock<'_>,
    admission:RangeAdmission,state:&mut BodyContactState,
)->RangeReceipt {
    let Some(rule)=RangeProfile::for_source(source) else{return RangeReceipt::Held;};
    if ctx.current_action()!=action || !ctx.locally_owned() || ctx.health().0==0 ||
       !resolved_binding(action).is_some_and(|r|r.source==source && r.clip==22) ||
       !admission.ordinary_profile_admitted ||
       clock.walk_motion0_sha256!=Some(admission.motion0) ||
       !(admission.motion0==CONTACT_MOTION || {
            #[cfg(feature="source-main")] {admission.motion0==crate::run_profile::RUN_MOTION}
            #[cfg(not(feature="source-main"))] {false}
       }) || !same_contact_tables(admission.hde,admission.hts) || admission.authenticated_size_percent==0 ||
       !clock.speed.is_finite() || clock.speed<=0. || !clock.blend.is_finite() || clock.blend<0.
    {return RangeReceipt::Held;}
    let Some(attempt)=crate::pair_spawn_host::admitted_attempt(ctx) else{return RangeReceipt::Held;};
    let Some(cursor)=ctx.emc_position() else{return RangeReceipt::Held;};
    let Some(epoch)=crate::pair_spawn_host::source_clock_epoch(ctx) else{return RangeReceipt::Held;};
    if ctx.entering_action() {
        let Some(point)=take_source_branch_point(ctx,action,state) else{return RangeReceipt::Held;};
        let Some(remaining)=point.planar_distance(ctx) else{return RangeReceipt::Held;};
        cancel_body_contact(ctx,state);
        if !ctx.take_action_entry(){return RangeReceipt::Held;}
        #[cfg(feature="source-main")]
        let Some(blend_until)=range_profile::clip(22).and_then(|(base,_)|start_source_clip(ctx,22,0,epoch,clock.speed*base))
            else{return RangeReceipt::Held};
        #[cfg(not(feature="source-main"))] {ctx.play_clip_blended(packed(22),0,clock.blend);ctx.set_motion_speed(clock.speed);}
        state.range_family=Some(RangeFamilyProgress{action,source,attempt,cursor,
            clip:22,last:0.,epoch,remaining,reached:false,shifted:false,contact_cursor:0.,
            contact_mask:0,root_queued:0.,required_missed:false,complete:false,
            #[cfg(feature="source-main")] scope:RangeInstance{seed:ctx.action_seed(),area:ctx.character().area(),point,blend_until,previous:None,last_heading:ctx.yaw(),pursuit:None},
            handles:core::array::from_fn(|_|None)});
        return RangeReceipt::Active(22);
    }
    let Some(own)=state.range_family.as_mut().filter(|p|p.action==action&&p.source==source&&
        p.attempt==attempt&&p.cursor==cursor&&!p.complete&&ctx.character().packed_motion()==packed(p.clip))
    else{return RangeReceipt::Held;};
    #[cfg(feature="source-main")] if own.scope.seed!=ctx.action_seed()||own.scope.area!=ctx.character().area(){return RangeReceipt::Held}
    let frame=ctx.character().motion_frame();
    let dt=ctx.character().scene_frames(); let sample=frame.frame;
    if !sample.is_finite()||!frame.next.is_finite()||!frame.end.is_finite()||!dt.is_finite()||dt<=0.||
       sample<own.last&&!frame.ended || frame.next<sample&&!frame.ended {return RangeReceipt::Held;}
    #[cfg(feature="source-main")] let open=epoch>=own.scope.blend_until&&frame.blend==0.;
    #[cfg(not(feature="source-main"))] let open=admission.original_m22_controller_open==Some(true);
    #[cfg(feature="source-main")] {
        let Some((base,_))=range_profile::clip(own.clip as u8) else{return RangeReceipt::Held};
        ctx.set_motion_speed(clock.speed*base);
    }
    let source_update=epoch>own.epoch;
    if source_update && own.epoch.checked_add(1)!=Some(epoch){return RangeReceipt::Held;}
    let moved=frame.next>sample && {
        #[cfg(feature="source-main")] {own.scope.previous!=Some((sample,frame.next))}
        #[cfg(not(feature="source-main"))] {sample>own.last}
    };
    #[cfg(feature="source-main")] if source_update&&!frame.ended {
        if own.clip==22&&!own.reached {own.scope.last_heading=ctx.yaw();if !range_steer(ctx,own.scope.point,256,0x4000){return RangeReceipt::Held}}
        if own.clip==56&&open&&(50. ..120.).contains(&sample) && !range_steer(ctx,own.scope.point,546,0){return RangeReceipt::Held}
    }
    if moved {
        let [ox,_,oz]=ctx.simulation_position();let heading=Angle::from_units(ctx.yaw());
        ctx.apply_motion_track(packed(own.clip),heading);
        let [nx,_,nz]=ctx.simulation_position();let (sin,cos)=heading.sin_cos();
        let source_z=(nx-ox)*sin+(nz-oz)*cos;
        if !source_z.is_finite(){return RangeReceipt::Held}
        if own.clip==22&&!own.reached || own.clip==56&&open&&(50. ..120.).contains(&sample){own.root_queued+=source_z;}
        #[cfg(feature="source-main")] if own.clip==25 && (!open || (0. ..30.).contains(&sample)){own.root_queued+=source_z;}
        #[cfg(feature="source-main")] {own.scope.previous=Some((sample,frame.next));}
    }
    own.last=sample;
    if open {step_range_contacts(ctx,own,clock.speed,admission,#[cfg(feature="source-main")] &mut state.world);}
    #[cfg(feature="source-main")] if own.clip==25 {
        if source_update {own.epoch=epoch;own.remaining-=core::mem::take(&mut own.root_queued);}
        return pursuit17::advance(ctx,own,epoch,source_update,sample,frame.next.min(frame.end),open,admission)
    }
    // A true crossing can fall on the GU half-update between two original logic ticks.
    // Only accept a crossing AFTER phase-one early movement was committed (never a late >=108).
    #[cfg(feature="source-main")] if rule.followup==25 && own.clip==22 && own.reached &&
            pursuit17::launch(ctx,own,&clock,epoch,sample,frame.next.min(frame.end),open) {
        return RangeReceipt::StartedClosing(25)
    }
    if source_update {
        own.epoch=epoch;
        let already_reached=own.reached;
        if own.clip==22 && !already_reached {
            // 816A310E subtracts actor+470 and the root Z in this order
            // during every phase-one tick. The world move has a separate
            // playback-window gate, even on the tick that reaches range.
            own.remaining-=rule.manual_z;
            own.remaining-=core::mem::take(&mut own.root_queued);
            if own.remaining<=rule.close_distance {own.reached=true;}
            if rule.manual_z!=0. && ((40. ..60.).contains(&sample) ||
                (104. ..124.).contains(&sample) || (174. ..194.).contains(&sample)) {
                match Some(open) {
                    Some(true)=>{
                        let position=mhgu_sdk::geometry::world_offset(ctx.simulation_position(),
                            Angle::from_units(ctx.yaw()),[0.,0.,rule.manual_z]);
                        ctx.set_simulation_position(position);
                    }
                    Some(false)=>{},
                    None=>own.required_missed=true,
                }
            }
        }
        // Original separate phases: the tick changing phase 1->2 must
        // not also enter the phase-2 completion branch.
        if own.clip==22 && already_reached &&
           ((rule.followup==48 && own.last>0. && ctx.character().motion_ended()) ||
            (rule.followup==56 && open && sample>=100.)) {
            // A skipped frame window dispatches no callback. Check the
            // outgoing clip before resetting its per-clip contact mask.
            let mut required=0u16;
            for (boundary,bits) in [(40.,0x043),(100.,0x084),(110.,0x008),
                                    (170.,0x110),(180.,0x020)] {
                if rule.followup==48 || sample>boundary {required|=bits;}
            }
            own.required_missed |= own.contact_mask & required != required;
            if rule.source_turn!=0 && !own.shifted {
                ctx.set_yaw(Angle::from_units(ctx.yaw().wrapping_add(rule.source_turn)));
                own.shifted=true;
            }
            own.clip=rule.followup;
            own.last=0.;
            own.contact_cursor=0.;
            own.contact_mask=0;
            #[cfg(feature="source-main")] {
                let Some((base,_))=range_profile::clip(own.clip as u8)else{return RangeReceipt::Held};
                let blend=if own.clip==56 {
                   // v215..217 set CB3.1 before v670. 81695980 consumes this once as -99, forcing blend zero.
                   ctx.play_clip_blended(packed(56),0,0.);ctx.set_motion_speed(base*clock.speed);Some(epoch)
                }else{start_source_clip(ctx,own.clip as u8,0,epoch,base*clock.speed)};
                let Some(until)=blend else{return RangeReceipt::Held};own.scope.blend_until=until;own.scope.previous=None;
            }
            #[cfg(not(feature="source-main"))] {ctx.play_clip_blended(packed(own.clip),0,clock.blend);ctx.set_motion_speed(clock.speed);}
            return RangeReceipt::StartedClosing(own.clip);
        }
        if own.clip==56&&open&&(50. ..120.).contains(&sample){own.remaining-=core::mem::take(&mut own.root_queued);}
        if own.clip!=22 && own.last>0. && ctx.character().motion_ended() &&
           (own.clip!=48 || admission.original_recovery_inhibited==Some(false)) {
            own.complete=true;
            if own.clip==56 {
                own.required_missed |= own.contact_mask & 0x601 != 0x601;
            }
            // em155 M48 slot499 only presents F70/F162 effects; it does
            // not own a projectile. Actual closure depends on M22 hits.
            // M56 phase 3 accounts source root Z into +C94 in [50,120),
            // with its own motion-control gate and a -99 transition rule
            // set at M56 entry. This carrier still lacks that proof.
            #[cfg(feature="source-main")] {return RangeReceipt::NaturalRecovery;}
            #[cfg(not(feature="source-main"))] return if own.required_missed || own.clip==56 {
                RangeReceipt::FenceNeedsContacts(own.clip)
            } else {RangeReceipt::NaturalRecovery};
        }
    }
    RangeReceipt::Active(own.clip)
}

fn same_linked_tables(hde:[u8;32],hts:[u8;32])->bool {
    #[cfg(feature="native43")]
    {
        #[cfg(feature="source-main")] if (crate::world_contact::ArcIdentity{hde,hts}).admitted(){return true;}
        hde==crate::species::NATIVE43_HDE_SHA && hts==crate::species::NATIVE43_HTS_SHA}
    #[cfg(not(feature="native43"))]
    {hde==crate::species::ORDINARY_HDE_SHA && hts==crate::species::ORDINARY_HTS_SHA}
}
fn same_contact_tables(hde:[u8;32],hts:[u8;32])->bool {
    same_linked_tables(hde,hts) || (!cfg!(feature="native43") &&
        hde==range_contact_batch::HDE_SHA && hts==range_contact_batch::HTS_SHA)
}

pub mod range_contact_batch {
    include!("../build/t126-inputs/em155-range-contact-combined/bindings.rs");
}

/// Source-native contact qualifiers for the two common range families. Values
/// identify source rows, not arbitrary replacement GU reaction bytes.
#[derive(Clone,Copy)]
pub struct RangeSpecialEvent {
    pub source_action:(u8,u8),
    pub source_row:u16,
    pub original_reaction:u16,
    pub original_status_mask:u32,
    pub original_status_param:u32,
    pub floor_point:Option<[f32;3]>,
    pub elapsed:f32,
}

pub type RangeSpecialReceipt=fn(&mut MonsterContext<'_>,RangeSpecialEvent)->Option<u32>;
#[cfg(feature="source-main")]
#[inline(never)]
pub(crate) fn original_defense39(c:&mut MonsterContext<'_>,e:RangeSpecialEvent)->Option<u32>{
 // Only real source branch qualification from existing turn executor, never a global inflicted status.
 if !matches!((e.source_action,e.source_row),((3,37),42)|((3,47),44)|((3,50),45))||
 e.original_reaction!=1||e.original_status_mask!=0x2000||e.original_status_param!=10||e.floor_point.is_some()||
 !e.elapsed.is_finite()||e.elapsed<0.||crate::pair_spawn_host::admitted_attempt(c).is_none(){return None}
 let (_,row,_)=crate::species::ACTIVE_BODY_ROWS.iter().find(|r|u16::from(r.0)==e.source_row)?;
 replay_attached(c,hde_slot(*row),e.elapsed)
}

fn step_range_contacts(ctx:&mut MonsterContext<'_>,own:&mut RangeFamilyProgress,speed:f32,
    admission:RangeAdmission, #[cfg(feature="source-main")] world:&mut crate::world_contact::Lane,
) {
    use range_contact_batch::*;
    let entries:&[(f32,u16)]=match own.clip {
        22=>&[(40.,ATTACK_SDT_147_21.0),(40.,ATTACK_SDT_147_59.0),
             (100.,ATTACK_SDT_147_21.0),(110.,ATTACK_SDT_147_60.0),
             (170.,ATTACK_SDT_147_21.0),(180.,ATTACK_SDT_147_59.0)],
        // em155 slot499/81B554AC: F70/F162 presentation only.
        48=>return,
        #[cfg(feature="source-main")] 25=>&[],
        56=>&[(90.,ATTACK_SDT_147_57.0)],
        _=>return,
    };
    let sample=ctx.character().motion_frame();
    if !sample.frame.is_finite() || !sample.next.is_finite() || sample.next<=sample.frame ||
       sample.next<=own.contact_cursor || sample.ended {return;}
    let crosses=|f:f32| sample.frame<=f && f<sample.next.min(sample.end);
    for (i,&(boundary,row)) in entries.iter().enumerate() {
        let bit=1<<i;
        if own.contact_mask&bit!=0 || !crosses(boundary){continue;}
        own.contact_mask|=bit;
        let dt=ctx.character().scene_frames();
        if !dt.is_finite()||dt<=0.{continue}
        if let Some(handle)=replay_attached(ctx,hde_slot(row),(sample.next-boundary)/(sample.next-sample.frame)*dt) {
            track_range_contact(ctx,own,handle);
        } else {own.required_missed=true;}
    }
    #[cfg(feature="source-main")] if own.clip==25 {
        // Original v476 uses same actor's actual world origin for both authored attack constructors.
        for (ix,(f,row,reaction)) in [(72.,37,147),(96.,50,26)].into_iter().enumerate(){
            let bit=1<<ix;if own.contact_mask&bit!=0 || !crosses(f){continue}
            own.contact_mask|=bit;
            let pos=ctx.simulation_position();
            if own.scope.pursuit.as_ref().is_none_or(|p|p.unverified_geometry())||!pos.iter().all(|v|v.is_finite()){
                own.required_missed=true;continue
            }
            let evt=RangeSpecialEvent{source_action:own.source,source_row:row,original_reaction:reaction,
                  original_status_mask:0,original_status_param:0,floor_point:Some(pos),elapsed:(sample.next-f)/speed};
            if let Some(handle)=admission.special_receipt.and_then(|accept|accept(ctx,evt)){track_range_contact(ctx,own,handle)}
            else{own.required_missed=true}
        }
    }
    if own.clip==56 && own.contact_mask&0x0200==0 && crosses(100.) {
        own.contact_mask|=0x0200;
        #[cfg(feature="source-main")] {
            world.emit_ground83(ctx,crate::world_contact::ArcIdentity{hde:admission.hde,hts:admission.hts},
                   (sample.next-100.)/(sample.next-sample.frame)*ctx.character().scene_frames());
        }
        #[cfg(not(feature="source-main"))] if let Some(seed)=ctx.character().joint_position(gu_joint(35)) &&
           let Some(point)=ground_from_seed(ctx,seed) &&
           let Some(hit)=world83(ctx,point,Angle::from_units(ctx.yaw()),
               f32::from(admission.authenticated_size_percent)*0.01,(sample.next-100.)/speed)
        {own.handles[11]=Some(hit);} else {own.required_missed=true;}
    }
    if own.clip==22 {
        let (row, reaction, status)=if admission.source_mode8{(41,3,0x2000)}else{(20,3,0)};
        for (i,f) in [40.,100.,170.].into_iter().enumerate(){
            let bit=1<<(6+i);
            if own.contact_mask&bit!=0 || !crosses(f){continue;}
            own.contact_mask|=bit;
            let event=RangeSpecialEvent{source_action:own.source,source_row:row,
                original_reaction:reaction,original_status_mask:status,original_status_param:if status==0 {0}else{10},floor_point:None,
                elapsed:(sample.next-f)/speed};
            if let Some(handle)=admission.special_receipt.and_then(|accept|accept(ctx,event)){
                track_range_contact(ctx,own,handle);
            } else {own.required_missed=true;}
        }
    }
    if own.clip==56 && own.contact_mask&0x0400==0 && crosses(114.){
        own.contact_mask|=0x0400;
        if let Some(point)=ctx.character().joint_position(gu_joint(35)).and_then(|p|ground_from_seed(ctx,p)) &&
           let Some(handle)=admission.special_receipt.and_then(|accept|accept(ctx,RangeSpecialEvent{
              source_action:own.source,source_row:28,original_reaction:26,
              original_status_mask:0,original_status_param:0,floor_point:Some(point),elapsed:(sample.next-114.)/speed,
           })){
            track_range_contact(ctx,own,handle);
        } else {own.required_missed=true;}
    }
    own.contact_cursor=sample.next;
}

fn track_range_contact(ctx:&MonsterContext<'_>,own:&mut RangeFamilyProgress,handle:u32){
    if let Some(cell)=own.handles.iter_mut().find(|item|item.is_none()){
        *cell=Some(crate::OwnedBodyContact{actor:ctx.actor_address(),spawn:ctx.spawn(),
            attempt:own.attempt,handle,solo:false});
    } else {own.required_missed=true;}
}

#[derive(Clone,Copy)]
enum SourceRunExit {
    Motion11,
    Mode0Action { source:(u8,u8), native:ActionId },
}

/// Both the target point and the mode flag come from original admitted state.
#[derive(Clone,Copy)]
pub struct M10OrdinaryAdmission {
    pub point:Option<crate::directional::HunterPointReceipt>,
    pub original_bit8:Option<bool>,
}

include!("stride14.rs");
include!("pursuit17.rs");
#[cfg(feature="source-main")] pub(crate) fn field_material20(c:&MonsterContext<'_>,p:[f32;3])->Option<u16>{pursuit17::material20(c,p)}
#[cfg(feature="source-main")] pub(crate) fn field_peer_material30(c:&MonsterContext<'_>,p:[f32;3])->Option<u16>{pursuit17::peer_material30(c,p)}
#[cfg(feature="source-main")] pub use pursuit17::FloorProbe as PursuitFloorProbe;
#[cfg(feature="source-main")] pub(super) fn pursuit_derivative(parent:(u8,u8),dest:(u8,u8),mode:u8)->bool{
  pursuit17::DERIVATIVES.contains(&(parent,dest,mode))
}
include!("sequence15.rs");
include!("sweep20.rs");
struct LongRunProgress {
    action:ActionId,
    attempt:core::num::NonZeroU64,
    cursor:(u8,u8,u32),
    clip:u16,
    remaining:f32,
    root_queued:f32,
    last:f32,
    epoch:u64,
    accepted_hit:bool,
    attempted_hit:bool,
    ordinary_point:Option<crate::directional::HunterPointReceipt>,
    complete:bool,
    failed:bool,
    exit:SourceRunExit,
    requested:Option<ActionId>,
    // +8D0 is latched by 1:19/20 on each real source update in phase one.
    published_heading:Option<u16>,
}

fn source_run_exit(source:(u8,u8),follow:Option<ActionId>)->Option<SourceRunExit> {
    let key=match source {
        (1,13)|(1,16)|(1,33)=>return follow.is_none().then_some(SourceRunExit::Motion11),
        (1,19)=>(3,31),
        (1,20)=>(3,56),
        _=>return None,
    };
    let native=follow?;
    let binding=resolved_binding(native)?;
    (binding.source==key && binding.start==0)
        .then_some(SourceRunExit::Mode0Action{source:key,native})
}

/// Shared original M10 family: 1:16 uses row10+0x10, plays M11, then
/// vslot666; 1:19/20 use row10+0x14 and dispatch 3:31/56 in source mode0.
/// Requires the true committed C94. It is not live target distance.
pub(crate) fn tick_long_run(
    ctx:&mut MonsterContext<'_>,action:ActionId,source:(u8,u8),clock:MotionClock<'_>,body:BodyAttackBinding,
    source_remaining:Option<f32>,follow:Option<ActionId>,ordinary:Option<M10OrdinaryAdmission>,state:&mut BodyContactState,
)->M20Exit {
    let Some(exit)=source_run_exit(source,follow) else{return M20Exit::AwaitOwner;};
    if !ctx.locally_owned() || ctx.current_action()!=action || ctx.health().0==0 ||
       !(resolved_binding(action).is_some_and(|b|b.source==source && b.clip==10) ||
         {#[cfg(feature="source-main")] {matches!(source,(1,13|33))&&crate::pair_spawn_host::opening::owns_peer_run29(ctx,action)}
          #[cfg(not(feature="source-main"))]{false}}) ||
       body.row!=range_contact_batch::ATTACK_SDT_147_58.0 ||
       ((!same_contact_tables(body.hde_sha256,body.hts_sha256) ||
       body.motion0_sha256!=CONTACT_MOTION) && !matches_m20_root_body(body)) ||
       !clock.speed.is_finite() || clock.speed<=0. || !clock.blend.is_finite() || clock.blend<0.
    {return M20Exit::AwaitOwner;}
    let Some(attempt)=crate::pair_spawn_host::admitted_attempt(ctx) else{return M20Exit::AwaitOwner;};
    let Some(cursor)=ctx.emc_position() else{return M20Exit::AwaitOwner;};
    let Some(epoch)=crate::pair_spawn_host::source_clock_epoch(ctx) else{return M20Exit::AwaitOwner;};
    let natural=cfg!(feature="source-main") && body.motion0_sha256==crate::run_profile::RUN_MOTION;
    if (source==(1,19)||natural) && !ordinary.is_some_and(|proof|proof.original_bit8==Some(false) || (natural && proof.original_bit8==Some(true))) {
        return M20Exit::AwaitOwner;
    }
    if ctx.entering_action(){
        let Some(remaining)=source_remaining.filter(|r|r.is_finite()) else{return M20Exit::AwaitOwner;};
        let ordinary_point=if source==(1,19)||natural {
            let Some(point)=ordinary.and_then(|proof|proof.point)
                .filter(|&point|crate::directional::committed_bearing(ctx,point).is_some())
            else{return M20Exit::AwaitOwner;};
            Some(point)
        } else {None};
        // A genuinely admitted source setter from the same native bank only. Don't consume phase 0 on a mismatched bank.
        if natural && previous_source_outgoing36(ctx).is_none(){return M20Exit::AwaitOwner;}
        cancel_body_contact(ctx,state);
        if !ctx.take_action_entry(){return M20Exit::AwaitOwner;}
        if natural {if start_turn_clip(ctx,10,epoch,clock.speed*crate::run_profile::clip(10).unwrap().0).is_none(){return M20Exit::AwaitOwner;}}
        else{ctx.play_clip_blended(packed(10),0,clock.blend);ctx.set_motion_speed(clock.speed);}
        state.long_run=Some(LongRunProgress{action,attempt,cursor,clip:10,remaining,
            root_queued:0.,last:0.,epoch,accepted_hit:false,attempted_hit:false,ordinary_point,
            complete:false,failed:false,exit,requested:None,
            published_heading:None});
        return M20Exit::Running;
    }
    if state.long_run.as_ref().is_some_and(|p| p.action==action&&p.attempt==attempt&&p.cursor==cursor&&
        p.clip==11&&p.complete&&!p.failed&&ctx.character().packed_motion()==packed(11)&&(matches!(source,(1,13|33))||ctx.character().motion_ended())){
        return M20Exit::NaturalRecovery;}
    let Some(own)=state.long_run.as_mut().filter(|s|s.action==action && s.attempt==attempt &&
        s.cursor==cursor && packed(s.clip)==ctx.character().packed_motion() && !s.complete && !s.failed)
        else{return M20Exit::AwaitOwner;};
    if let Some(native)=own.requested{return M20Exit::AwaitDerivative(native);}
    if (source==(1,19)||natural) && !own.ordinary_point.is_some_and(|point|
      crate::directional::committed_bearing(ctx,point).is_some()) {return M20Exit::AwaitOwner;}
    let frame=ctx.character().motion_frame();
    if !frame.frame.is_finite() || !frame.next.is_finite() || frame.frame<0. {return M20Exit::AwaitOwner;}
    if natural && own.clip==10 && epoch>own.epoch {
        if own.epoch.checked_add(1)!=Some(epoch){own.failed=true;return M20Exit::AwaitOwner;}
        let Some(target)=own.ordinary_point.and_then(|p|crate::directional::committed_bearing(ctx,p))
             else{return M20Exit::AwaitOwner;};
        let yaw=ctx.yaw(); let delta=target.wrapping_sub(0x4000).wrapping_sub(yaw);
        // 816A2DDE's exact half turn is positive, unlike the GU convenience helper.
        let step=if delta<=0x8000 {delta.min(512) as i32}
            else{-(i32::from(delta.wrapping_neg().min(512)))};
        ctx.set_yaw(Angle::from_units(yaw).offset(step));
    }
    if natural && own.clip==11 && frame.next>frame.frame && frame.next>own.last {
        ctx.apply_motion_track(packed(11),Angle::from_units(ctx.yaw()));own.last=frame.next;
    }
    if own.clip==10 && frame.next>own.last && frame.next>frame.frame {
        if !own.attempted_hit && frame.frame<=2. && frame.next>2. {
            own.attempted_hit=true;
            if let Some(handle)=replay_attached(ctx,hde_slot(body.row),if natural {
                  (frame.next-2.)/(frame.next-frame.frame)*ctx.character().scene_frames()
                }else{(frame.next-2.)/clock.speed}){
                own.accepted_hit=true;
                state.owned=Some(crate::OwnedBodyContact{
                    actor:ctx.actor_address(),spawn:ctx.spawn(),attempt,handle,solo:false,
                });
            }
        }
        let [ox,_,oz]=ctx.simulation_position();
        let heading=Angle::from_units(ctx.yaw());
        ctx.apply_motion_track(packed(10),heading);
        let [nx,_,nz]=ctx.simulation_position();
        let (sin,cos)=heading.sin_cos();
        // 81699568 provides a signed local Z component to 816A310E;
        // Euclidean distance would erroneously turn backwards travel positive.
        let source_z=if natural{
            // 81699568 takes local root delta times actor size, *before* world collision response.
            let scale=ctx.character().scale()[2];if !scale.is_finite()||scale<=0.{return M20Exit::AwaitOwner;}
            (m10_residual::z(frame.next)-m10_residual::z(frame.frame))*scale
        }else{(nx-ox)*sin+(nz-oz)*cos};
        if !source_z.is_finite() {return M20Exit::AwaitOwner;}
        own.root_queued+=source_z;
        own.last=frame.next;
    }
    if epoch>own.epoch {
        if own.epoch.checked_add(1)!=Some(epoch){return M20Exit::AwaitOwner;}
        // 8108D9AA phase2 is the next source update with AB3 clear, not M11's
        // natural terminal frame. Peer owner already requires the real AB3
        // negative guard; wait for a genuinely running M11 rather than a
        // native request number. Normal 1:16 remains natural M11 completion.
        if matches!(source,(1,13|33))&&own.clip==11 && frame.next>frame.frame {
            own.complete=true;return M20Exit::NaturalRecovery;
        }
        own.epoch=epoch;
        if own.clip==10 {
            own.remaining-=core::mem::take(&mut own.root_queued);
            match own.exit {
                SourceRunExit::Motion11 if own.remaining<=if source==(1,33){400.}else if source==(1,13){512.}else{range_contact_batch::M10_RUN_REMAINING_FENCE}=>{
                    own.clip=11;own.last=0.;
                    if natural {if start_turn_clip(ctx,11,epoch,clock.speed*crate::run_profile::clip(11).unwrap().0).is_none(){
                        own.failed=true;return M20Exit::AwaitOwner;}}
                    else{ctx.play_clip_blended(packed(11),0,clock.blend);ctx.set_motion_speed(clock.speed);}
                    return M20Exit::Running;
                }
                SourceRunExit::Mode0Action{native,..}=>{
                    own.published_heading=Some(ctx.yaw());
                    if own.remaining<=range_contact_batch::M10_RUN_DERIVATIVE_FENCE {
                        // The research-only attachment probe kept an allocation gate. In the real
                        // v69 recovery the native distance, NOT the previous row58 allocation, commits 3:31.
                        if !natural && source==(1,19) && own.attempted_hit && !own.accepted_hit {
                            own.failed=true;
                            return M20Exit::AwaitOwner;
                        }
                        #[cfg(feature="source-main")] let parent_seed=(!ctx.entering_action()&&ctx.current_action()==action).then(||ctx.action_seed());
                        let sent=ctx.request_action(native,mhgu_sdk::monster::TransitionMode::Normal);
                        if sent && (!natural || (ctx.current_action()==native&&ctx.entering_action()&&ctx.emc_position()==Some(cursor))) {
                            #[cfg(feature="source-main")] if natural {crate::pair_spawn_host::opening::child23::recorded(ctx,action,native,0,parent_seed);}
                            own.requested=Some(native);
                            return M20Exit::AwaitDerivative(native);
                        }
                        // Source commits phase 10 before requesting, not a
                        // retry of mode0 on every following source update.
                        own.failed=true;
                        return M20Exit::AwaitOwner;
                    }
                }
                _=>{}
            }
        }
    }
    if own.clip==11 && ctx.character().motion_ended() {
        own.complete=true;
        return M20Exit::NaturalRecovery;
    }
    M20Exit::Running
}

// Do not invoke external game APIs while the instance ledger is borrowed. The caller revalidates actor/cursor.
#[cfg(feature="source-main")]
pub(crate) fn original_run_owner_point(s:&BodyContactState,entering:bool,child:ActionId,
    attempt:core::num::NonZeroU64,pc:(u8,u8,u32))->Option<(crate::directional::HunterPointReceipt,Option<ActionId>)>{
    if entering {let p=s.long_run.as_ref()?;
        (p.attempt==attempt&&p.cursor==pc&&p.requested==Some(child)&&!p.failed).then_some(())?;
        Some((p.ordinary_point?,Some(p.action)))
    }else{let p=s.m20_ordinary?;
        (p.attempt==attempt&&p.cursor==pc&&!p.complete).then_some((p.point,None))}
}
#[cfg(feature="source-main")]
pub(crate) fn run_clip_receipt(ctx:&MonsterContext<'_>,action:ActionId,s:&BodyContactState)->Option<u16>{
    let p=s.long_run.as_ref()?; (p.action==action&&p.cursor==ctx.emc_position()? && !p.failed &&
        Some(p.attempt)==crate::pair_spawn_host::admitted_attempt(ctx)&&ctx.current_action()==action&&
        ctx.character().packed_motion()==packed(p.clip)).then_some(p.clip)
}
/// Handoff the +8D0 heading receipt only on actual child admission, never
/// a requested action or another spawn; retain the bound compiler cursor.
pub(crate) fn take_long_run_heading(ctx:&MonsterContext<'_>, action:ActionId,
    state:&mut BodyContactState)->Option<u16>
{
    let saved=state.long_run.as_ref()?;
    let SourceRunExit::Mode0Action{source,native}=saved.exit else {return None;};
    if saved.requested!=Some(action) || native!=action || ctx.current_action()!=action ||
       !ctx.entering_action() || !ctx.locally_owned() ||
       Some(saved.attempt)!=crate::pair_spawn_host::admitted_attempt(ctx) ||
       Some(saved.cursor)!=ctx.emc_position() ||
       !resolved_binding(action).is_some_and(|b|b.source==source) {return None;}
    (source!=(3,31)).then_some(())?;
    state.long_run.take()?.published_heading
}

/// Original mode0 commits without re-running target publication. Transfer
/// the parent's B24 and +8D0 once, and only on actual 3:31 entry.
fn take_long_run_ordinary(ctx:&MonsterContext<'_>,action:ActionId,state:&mut BodyContactState)
    ->Option<(crate::directional::HunterPointReceipt,u16)>
{
    let saved=state.long_run.as_ref()?;
    let SourceRunExit::Mode0Action{source:(3,31),native}=saved.exit else{return None;};
    if saved.requested!=Some(action) || native!=action || ctx.current_action()!=action ||
       !ctx.entering_action() || !ctx.locally_owned() || saved.failed ||
       Some(saved.attempt)!=crate::pair_spawn_host::admitted_attempt(ctx) ||
       Some(saved.cursor)!=ctx.emc_position() ||
       !resolved_binding(action).is_some_and(|b|b.source==(3,31)) {return None;}
    let point=saved.ordinary_point?.inherit_accepted(ctx,saved.action,action)?;
    let heading=saved.published_heading?;
    state.long_run.take()?;
    Some((point,heading))
}

#[cfg(feature="source-main")]impl BodyContactState{fn stable_except_stride50(&self)->bool{self.stable_except_turn54(false,false,0)}
 fn stable_except_turn54(&self,allow_turn:bool,allow_return:bool,attack:u8)->bool{
 self.world.stable48()&&self.owned.is_none()&&self.remaining.is_none()&&self.requested_derivative.is_none()&&self.m20_progress.is_none()&&self.m55_scope.is_none()&&self.m20_ordinary.is_none()&&self.m20_owned.iter().all(Option::is_none)&&self.m21.is_none()&&(allow_turn||self.source_turn.is_none())&&(attack>=3||self.source_turn_contacts.iter().all(Option::is_none))&&(allow_return||self.turn_recovery.is_none())&&self.m21_leaf.is_none()&&self.m23_m24.is_none()&&self.twin_slash.is_none()&&self.branch.is_none()&&(matches!(attack,1|4)||self.range_family.is_none())&&self.long_run.is_none()&&self.sequence.is_none()&&(matches!(attack,2|5)||self.sweep.is_none())&&self.m57_later.is_none()&&self.m57_owned.iter().all(Option::is_none)
}}
#[cfg(feature="source-main")]impl BodyContactState{
 pub(crate) fn stable48(&self)->bool{self.stable_except_stride50()&&self.stride.is_none()&&self.side_step.is_none()}
 pub(crate) fn checkpoint_stride50(&self,c:&MonsterContext<'_>,epoch:u64,attempt:core::num::NonZeroU64)->Option<[u32;15]>{if !self.stable_except_stride50()||self.side_step.is_some(){return None}stride::checkpoint50(c,self.stride.as_ref()?,epoch,attempt)}
 pub(crate) fn restore_stride50(c:&MonsterContext<'_>,attempt:core::num::NonZeroU64,member:mhgu_sdk::hunter::party::Member,w:[u32;15])->Option<(Self,crate::directional::HunterPointReceipt)>{
   let (v,point)=stride::restore50(c,attempt,member,w)?;Some((Self{stride:Some(v),..Self::default()},point))
 }
}

#[cfg(feature="source-main")]impl BodyContactState{
 /// Source 1:10/11 uses exactly one native motion segment with no markers.
 /// Source accepted nonterminal state has consumed the entry (native phase1).
 pub(crate) fn checkpoint_side51(&self,c:&MonsterContext<'_>,attempt:core::num::NonZeroU64)->Option<[u32;15]>{
  if !self.stable_except_stride50()||self.stride.is_some()||c.entering_action(){return None}
  let o=self.side_step.as_ref()?;let b=resolved_binding(c.current_action())?;let m=c.character().motion_frame();
  if !matches!((b.source,b.clip),((1,10),36)|((1,11),37))||o.action!=c.current_action()||o.attempt!=attempt||o.cursor!=c.emc_position()||o.completed||m.ended||c.character().packed_motion()!=packed(b.clip)||o.last!=c.character().motion_sample()||!o.last.is_finite()||o.last<0.||!o.progress_units.is_finite()||o.progress_units<0.||o.last_heading!=c.yaw(){return None}
  let pos=c.simulation_position();if !pos.iter().all(|v|v.is_finite())||!m.next.is_finite()||!m.blend.is_finite(){return None}
  Some([u32::from(b.source.0)|(u32::from(b.source.1)<<8)|(u32::from(b.clip)<<16),1,o.last.to_bits(),o.progress_units.to_bits(),u32::from(o.last_heading),m.frame.to_bits(),m.next.to_bits(),m.blend.to_bits(),pos[0].to_bits(),pos[1].to_bits(),pos[2].to_bits(),0,0,0,0])
 }
 pub(crate) fn restore_side51(c:&MonsterContext<'_>,attempt:core::num::NonZeroU64,w:[u32;15])->Option<Self>{
  // Only the native unconsumed entry can be initialized with the stock
  // take_action_entry() after all other adoption conditions have passed.
  // Never overwrite an unknown nonzero action phase or restart the clip.
  if !c.entering_action()||w[1]!=1||w[11..].iter().any(|&v|v!=0){return None}
  let b=resolved_binding(c.current_action())?;let m=c.character().motion_frame();if !matches!((b.source,b.clip),((1,10),36)|((1,11),37))||w[0]!=u32::from(b.source.0)|(u32::from(b.source.1)<<8)|(u32::from(b.clip)<<16)||m.ended||c.character().packed_motion()!=packed(b.clip)||c.character().motion_sample().to_bits()!=w[2]||u32::from(c.yaw())!=w[4]||[m.frame.to_bits(),m.next.to_bits(),m.blend.to_bits()]!=[w[5],w[6],w[7]]||c.simulation_position().map(f32::to_bits)!=[w[8],w[9],w[10]]{return None}
  let progress=f32::from_bits(w[3]);if !progress.is_finite()||progress<0.{return None}
  Some(Self{side_step:Some(SideStepProgress{action:c.current_action(),attempt,cursor:c.emc_position(),last:f32::from_bits(w[2]),progress_units:progress,last_heading:c.yaw(),completed:false}),..Default::default()})
 }
}

#[cfg(feature="source-main")]impl BodyContactState{
 /// Ordinary no-contact turn family only. The earlier actual native sample
 /// has been consumed, and no completion callback has been published.
 pub(crate) fn checkpoint_turn54(&self,c:&MonsterContext<'_>,epoch:u64,attempt:core::num::NonZeroU64)->Option<[u32;15]>{
  if !self.stable_except_turn54(true,false,0)||self.stride.is_some()||self.side_step.is_some()||c.entering_action(){return None}
  let o=self.source_turn.as_ref()?;let b=resolved_binding(c.current_action())?;let m=c.character().motion_frame();
  if !matches!(b.source,(0,5|10)|(1,5|6|12|32))||o.source!=b.source||o.action!=c.current_action()||o.attempt!=attempt||o.cursor!=c.emc_position()||o.completed||o.contact_sent||o.contact_failed||m.ended||o.last_native_frame!=Some((m.frame,m.next))||o.logical_update!=epoch||c.character().packed_motion()!=packed(u16::from(o.clip))||!o.last_sample.is_finite()||o.last_sample<0.||o.last_sample>m.frame{return None}
  let pos=c.simulation_position();if !pos.iter().all(|v|v.is_finite())||!m.frame.is_finite()||!m.next.is_finite()||!m.blend.is_finite(){return None}
  Some([u32::from(o.source.0)|(u32::from(o.source.1)<<8)|(u32::from(o.clip)<<16),u32::try_from(epoch).ok()?,u32::try_from(o.blend_clear_at).ok()?,u32::from(o.turn.aim),o.last_sample.to_bits(),m.frame.to_bits(),m.next.to_bits(),m.blend.to_bits(),pos[0].to_bits(),pos[1].to_bits(),pos[2].to_bits(),u32::from(c.yaw()),0,0,0])
 }
 pub(crate) fn restore_turn54(c:&MonsterContext<'_>,attempt:core::num::NonZeroU64,w:[u32;15])->Option<Self>{
  if !c.entering_action()||w[3]>u32::from(u16::MAX)||w[0]>>24!=0{return None}
  let b=resolved_binding(c.current_action())?;let m=c.character().motion_frame();let clip=(w[0]>>16)as u8;
  if !matches!(b.source,(0,5|10)|(1,5|6|12|32))||(w[0]as u8,(w[0]>>8)as u8)!=b.source||m.ended||c.character().packed_motion()!=packed(u16::from(clip))||[m.frame.to_bits(),m.next.to_bits(),m.blend.to_bits()]!=[w[5],w[6],w[7]]||c.simulation_position().map(f32::to_bits)!=[w[8],w[9],w[10]]||u32::from(c.yaw())!=w[11]{return None}
  let turn=crate::directional::SourceTurn::restore_turn54(b.source,w[3]as u16,clip)?;let last_sample=f32::from_bits(w[4]);if !last_sample.is_finite()||last_sample<0.||last_sample>m.frame{return None}
  Some(Self{source_turn:Some(SourceTurnPlayback{last_native_frame:Some((m.frame,m.next)),blend_clear_at:u64::from(w[2]),action:c.current_action(),attempt,source:b.source,turn,clip,logical_update:u64::from(w[1]),last_sample,contact_sent:false,contact_failed:false,completed:false,cursor:c.emc_position()}),..Default::default()})
 }
}

/// Same verified read-only native phase as the pinned team MonsterContext::
/// entering_action()/schedule_emc(). A pending A29 may be resumed only in the
/// real consumed-but-not-scheduled idle phase, never phase255.
#[cfg(feature="source-main")]fn native_phase56(c:&MonsterContext<'_>)->Option<u8>{
 if !mhgu_sdk::service::on_game_thread()||!c.locally_owned()||c.actor_address()==0{return None}let addr=c.actor_address().checked_add(5160)?;if addr&3!=0{return None}let status=unsafe{(addr as *const u32).read_volatile()};if status==0||status&3!=0{return None}Some(unsafe{(status.checked_add(417)? as *const u8).read_volatile()})
}
#[cfg(feature="source-main")]impl BodyContactState{
 /// Actual accepted ordinary 0:1 return, still pending its one A29 schedule.
 /// Only known terminal locomotion predecessors (no contacts) can be omitted.
 pub(crate) fn checkpoint_return55(&self,c:&MonsterContext<'_>,epoch:u64,attempt:core::num::NonZeroU64)->Option<[u32;15]>{
  if !self.stable_except_turn54(true,true,0)||native_phase56(c)!=Some(1)||c.current_action()!=crate::pair_spawn_host::opening::IDLE{return None}
  let r=self.turn_recovery?;if !r.pending||r.attempt!=attempt||r.idle!=c.current_action()||r.area!=c.character().area()||Some(r.cursor)!=c.emc_position()||r.source_update!=epoch{return None}
  if self.source_turn.as_ref().is_some_and(|x|!x.completed||x.contact_failed||x.contact_sent||x.attempt!=attempt||x.action==c.current_action()||x.cursor!=c.emc_position())||self.side_step.as_ref().is_some_and(|x|!x.completed||x.attempt!=attempt||x.action==c.current_action()||x.cursor!=c.emc_position())||self.stride.as_ref().is_some_and(|x|!stride::retired_idle55(x,c,attempt)){return None}
  let (g,v,pc)=r.cursor;Some([u32::try_from(epoch).ok()?,u32::from(r.wait_ticks as u16),u32::from(g)|(u32::from(v)<<8),pc,u32::from(r.area),0,0,0,0,0,0,0,0,0,0])
 }
 pub(crate) fn restore_return55(c:&MonsterContext<'_>,attempt:core::num::NonZeroU64,w:[u32;15])->Option<Self>{
  if native_phase56(c)!=Some(1)||c.current_action()!=crate::pair_spawn_host::opening::IDLE||w[1]>65535||w[2]>65535||w[4]!=u32::from(c.character().area())||w[5..].iter().any(|&v|v!=0){return None}
  let cursor=(w[2]as u8,(w[2]>>8)as u8,w[3]);if Some(cursor)!=c.emc_position(){return None}
  Some(Self{turn_recovery:Some(TurnRecovery{attempt,idle:c.current_action(),cursor,area:c.character().area(),source_update:u64::from(w[0]),wait_ticks:w[1]as u16 as i16,pending:true}),..Default::default()})
 }
}

#[cfg(feature="source-main")]impl BodyContactState{
 /// Before the first actually emitted source contact, transfer the source
 /// M22 approach or sweep owner and continue the original attack driver.
 /// No native handle or accepted hit ledger exists in these windows.
 pub(crate) fn checkpoint_attack56(&self,c:&MonsterContext<'_>,epoch:u64,attempt:core::num::NonZeroU64,admission:u64)->Option<(u8,[u32;24])>{
  if self.side_step.is_some()||native_phase56(c)!=Some(1){return None}
  let settled_handles=|extra:&[Option<crate::OwnedBodyContact>]|->Option<bool>{
    let mut handles=alloc::vec::Vec::new();for h in self.source_turn_contacts.iter().chain(extra).flatten(){if h.actor!=c.actor_address()||h.spawn!=c.spawn()||h.attempt!=attempt||h.solo{return None}handles.push(h.handle);}
    Some(crate::world_net44::retired_source57(c,attempt,admission,&handles))
  };
  if let Some(o)=self.stride.as_ref(){if !self.stable_except_turn54(false,false,3){return None}let retired=settled_handles(&[])?;if !retired&&self.source_turn_contacts.iter().any(Option::is_some){return None}return Some((10,stride::checkpoint_attack56(c,o,epoch,attempt,retired)?))}
  if let Some(o)=self.range_family.as_ref(){
    if !self.stable_except_turn54(false,false,4){return None}let retired=settled_handles(&o.handles)?;if !retired&&(self.source_turn_contacts.iter().any(Option::is_some)||o.handles.iter().any(Option::is_some)){return None}let m=c.character().motion_frame();let b=resolved_binding(c.current_action())?;let rule=RangeProfile::for_source(b.source)?;let mask=match o.clip{22=>0x1ff,48 if rule.followup==48=>0,56 if rule.followup==56=>0x601,_=>return None};
    if !matches!(b.source,(3,62..=67|83..=85))||b.clip!=22||o.source!=b.source||o.action!=c.current_action()||o.attempt!=attempt||Some(o.cursor)!=c.emc_position()||o.scope.seed!=c.action_seed()||o.scope.area!=c.character().area()||o.epoch!=epoch||o.contact_mask&!mask!=0||o.required_missed||o.complete||(!retired&&(o.clip!=22||o.shifted||o.contact_mask!=0||m.next>40.))||o.scope.pursuit.is_some()||m.ended||o.scope.previous!=Some((m.frame,m.next))||o.last!=m.frame||c.character().packed_motion()!=packed(o.clip){return None}
    let (seat,point)=o.scope.point.checkpoint50(c,attempt)?;let pos=c.simulation_position();if ![o.remaining,o.root_queued,o.contact_cursor,m.frame,m.next,m.blend].iter().chain(pos.iter()).all(|v|v.is_finite())||(!retired&&o.contact_cursor>40.)||m.next<m.frame{return None}
    let mut w=[0u32;24];w[..19].copy_from_slice(&[u32::from(b.source.0)|(u32::from(b.source.1)<<8)|(u32::from(o.clip)<<16),u32::try_from(epoch).ok()?,u32::try_from(o.scope.blend_until).ok()?,o.last.to_bits(),o.remaining.to_bits(),o.root_queued.to_bits(),o.contact_cursor.to_bits(),u32::from(o.reached)|(u32::from(o.shifted)<<1),m.frame.to_bits(),m.next.to_bits(),m.blend.to_bits(),pos[0].to_bits(),pos[1].to_bits(),pos[2].to_bits(),u32::from(c.yaw())|(u32::from(o.scope.last_heading)<<16),u32::from(seat),point[0].to_bits(),point[1].to_bits(),point[2].to_bits()]);w[19]=u32::from(o.contact_mask);w[20]=u32::from(retired);return Some((8,w))
  }
  if self.stable_except_turn54(false,false,5){let retired=settled_handles(&[])?;if !retired&&self.source_turn_contacts.iter().any(Option::is_some){return None}return Some((9,sweep::checkpoint56(c,self.sweep.as_ref()?,epoch,attempt,retired)?))}None
 }
 pub(crate) fn restore_attack56(c:&MonsterContext<'_>,attempt:core::num::NonZeroU64,member:mhgu_sdk::hunter::party::Member,kind:u32,w:[u32;24])->Option<Self>{
  if !matches!(native_phase56(c),Some(0|1)){return None}
  if kind==9{return Some(Self{sweep:Some(sweep::restore56(c,attempt,member,w)?),..Default::default()})}if kind==10{return Some(Self{stride:Some(stride::restore_attack56(c,attempt,member,w)?),..Default::default()})}
  if kind!=8||w[7]>3||w[19]>0x7ff||w[20]>1||w[21..].iter().any(|&v|v!=0)||w[20]==0&&w[19]!=0{return None}let b=resolved_binding(c.current_action())?;let m=c.character().motion_frame();let clip=(w[0]>>16)as u16;let rule=RangeProfile::for_source(b.source)?;let mask=match clip{22=>0x1ff,48 if rule.followup==48=>0,56 if rule.followup==56=>0x601,_=>return None};
  if !matches!(b.source,(3,62..=67|83..=85))||b.clip!=22||w[0]!=u32::from(b.source.0)|(u32::from(b.source.1)<<8)|(u32::from(clip)<<16)||w[19]&!mask!=0||m.ended||w[20]==0&&(clip!=22||w[7]&2!=0||m.next>40.)||[m.frame.to_bits(),m.next.to_bits(),m.blend.to_bits()]!=[w[8],w[9],w[10]]||w[3]!=w[8]||c.character().packed_motion()!=packed(clip)||c.simulation_position().map(f32::to_bits)!=[w[11],w[12],w[13]]||u32::from(c.yaw())!=w[14]&65535||w[15]!=u32::from(member.slot){return None}
  let remaining=f32::from_bits(w[4]);let root_queued=f32::from_bits(w[5]);let contact_cursor=f32::from_bits(w[6]);if ![remaining,root_queued,contact_cursor].iter().all(|v|v.is_finite())||contact_cursor<0.||w[20]==0&&contact_cursor>40.{return None}
  let point=crate::directional::HunterPointReceipt::restore50(c,attempt,member,[f32::from_bits(w[16]),f32::from_bits(w[17]),f32::from_bits(w[18])])?;
  Some(Self{range_family:Some(RangeFamilyProgress{action:c.current_action(),source:b.source,attempt,cursor:c.emc_position()?,clip,last:m.frame,epoch:u64::from(w[1]),remaining,reached:w[7]&1!=0,shifted:w[7]&2!=0,contact_cursor,contact_mask:w[19]as u16,root_queued,required_missed:false,complete:false,scope:RangeInstance{seed:c.action_seed(),area:c.character().area(),point,blend_until:u64::from(w[2]),previous:Some((m.frame,m.next)),last_heading:(w[14]>>16)as u16,pursuit:None},handles:core::array::from_fn(|_|None)}),..Default::default()})
 }
}
