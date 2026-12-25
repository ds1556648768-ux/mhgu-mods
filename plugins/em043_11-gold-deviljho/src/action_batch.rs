//! Dispatch only the source action already admitted by the team EMC.
//! Marker arrays are borrowed from the compiled resource, never synthesized.
use super::{ActionId,MonsterContext};
use crate::native_motion::*;
use crate::pair_inputs::{family,Family};
use crate::directional::{CommittedDirection,HunterPointReceipt};

pub enum Input {
    NativeSample,
    #[cfg(feature="source-main")] Sweep(f32,Option<HunterPointReceipt>),
    #[cfg(feature="source-main")] Combo(f32,bool,Option<HunterPointReceipt>),
    #[cfg(feature="source-main")] Stride(f32,Option<HunterPointReceipt>,bool),
    Motion(MotionClock<'static>),
    NativeStep,
    NativeSlash(HunterPointReceipt,BodyAttackBinding),
    Direction(CommittedDirection,u8,Option<bool>),
    Turn(SourceTurnAdmission),
    Slash(MotionClock<'static>,HunterPointReceipt,BodyAttackBinding),
    Range(MotionClock<'static>,RangeAdmission),
    M57(MotionClock<'static>,M57Admission),
    M20(MotionClock<'static>,M20Admission),
    M21(MotionClock<'static>,M21Admission,M21LeafImage),
    Run(MotionClock<'static>,BodyAttackBinding,Option<f32>,Option<M10OrdinaryAdmission>),
}
pub enum Exit { Motion(bool), Action(M20Exit), Range(RangeReceipt) }

pub struct Inputs {
    pub read:fn(&MonsterContext<'_>,Binding,Family)->Option<Input>,
    pub finish:fn(&mut MonsterContext<'_>,ActionId,Exit),
}

#[cfg(feature="source-main")]
pub(super) static NATURAL:Inputs=Inputs{read:super::opening::input,finish:super::opening::finish};
pub(super) static FIXED:Inputs=Inputs{read:read_fixed,finish:finish_fixed};

pub(super) fn read_fixed(ctx:&MonsterContext<'_>,row:Binding,group:Family)->Option<Input> {
    if group!=Family::Motion || !ctx.locally_owned() || ctx.health().0==0 ||
       ctx.roster_slot().is_none() || row.handoff!=0 || !row.recovery_required ||
       !matches!((row.source,row.clip),((1,8),36)|((1,9),37)|((1,21..=23),34)|((3,59),54)) ||
       !super::target_host::attached(ctx) {return None;}
    Some(Input::NativeSample)
}

pub(super) fn finish_fixed(ctx:&mut MonsterContext<'_>,action:ActionId,exit:Exit) {
    if let Exit::Motion(true)=exit && let Some(row)=resolved_binding(action) {
        super::target_host::finish_fixed(ctx,action,row);
    }
}

pub(super) fn tick(ctx:&mut MonsterContext<'_>,action:ActionId,inputs:&Inputs) {
    if !super::owns_spawn(ctx) || ctx.current_action()!=action {return;}
    let Some(row)=resolved_binding(action) else {return};
    let group=match row.slot {
        208|209 if row.source==(3,56)=>Family::Contact,
        _=>{let Some(group)=family(row.slot) else {return};group}
    };
    // The source-controller tick, not a GU subframe, owns all target phases.
    if group==Family::Target || matches!(row.source,(3,58)) {return;}
    // Whole fixed-motion family: admission requires the same source record,
    // entry frame and blend as the species compiler recovered.
    if group==Family::Motion && !crate::species::STARTS.contains(
        &(row.source,row.clip,row.start,row.incoming,row.outgoing)) {return;}
    let Some(data)=(inputs.read)(ctx,row,group) else {return};
    let source=row.source;
    let exit=match (group,data) {
        #[cfg(feature="source-main")]
        (Family::Motion|Family::Projectile|Family::Contact,Input::Stride(rate,point,mode8))=>Exit::Action(super::with_body_contact(ctx,|c,owner|
            crate::native_motion::source_stride(c,action,row,rate,point,mode8,owner)).unwrap_or(M20Exit::AwaitOwner)),
        #[cfg(feature="source-main")]
        (Family::Contact,Input::Sweep(rate,point))=>Exit::Action(super::with_body_contact(ctx,|c,owner|
            crate::native_motion::source_sweep(c,action,row,rate,point,owner)).unwrap_or(M20Exit::AwaitOwner)),
        #[cfg(feature="source-main")]
        (Family::Contact,Input::Combo(rate,mode8,point))=>Exit::Action(super::with_body_contact(ctx,|c,owner|
            crate::native_motion::source_combo(c,action,row,rate,mode8,point,owner)).unwrap_or(M20Exit::AwaitOwner)),
        (Family::Motion,Input::NativeSample)=>Exit::Motion(fixed_sample(ctx,action,row)),
        (Family::Step,Input::Motion(clock))=>Exit::Action(
            super::drive_source_side_step(ctx,action,source,MeleePlayback::Explicit(clock))),
        (Family::Step,Input::NativeStep)=>Exit::Action(super::drive_source_side_step(ctx,action,source,MeleePlayback::Inherited{blend:f32::from(row.incoming)})),
        (Family::Directional|Family::RangeChoice|Family::Branch,Input::Direction(input,mode,gate))=>Exit::Action(
            super::drive_compiled_direction(ctx,action,source,input,mode,gate)),
        (Family::Turn,Input::Turn(input)) if input.source==source=>Exit::Action(
            super::drive_source_turn(ctx,action,input)),
        (Family::Slash,Input::Slash(clock,point,body))=>Exit::Action(
            super::drive_twin_slash(ctx,action,source,point,MeleePlayback::Explicit(clock),body)),
        (Family::Slash,Input::NativeSlash(point,body))=>Exit::Action(super::drive_twin_slash(ctx,action,source,point,MeleePlayback::Inherited{blend:f32::from(row.incoming)},body)),
        (Family::Range|Family::Projectile,Input::Range(clock,input))=>Exit::Range(
            super::drive_range_family(ctx,action,source,clock,input)),
        (Family::Contact,Input::M20(clock,mut input)) if matches!((source,row.clip),((3,53),55)|((3,56),20))=>{
            if source==(3,56) {input.continuation=Some(ActionId::new(3,208));}
            Exit::Action(super::tick_admitted_m20(ctx,action,clock,input))
        }
        (Family::Contact,Input::M57(clock,mut input)) if matches!(source,(3,41|55|56))=>{
            if row.clip==58 {input.real_m58_continuation=Some(ActionId::new(3,209));}
            Exit::Action(super::tick_admitted_m57_path(ctx,action,clock,input))
        }
        (Family::Melee,Input::M20(clock,input)) if source==(3,31)=>Exit::Action(
            super::tick_admitted_m20(ctx,action,clock,input)),
        (Family::Melee,Input::M21(clock,input,image)) if source==(3,32)=>Exit::Action(
            super::drive_compiled_m21_leaf(ctx,action,clock,input,image)),
        (Family::Run,Input::Run(clock,body,remaining,ordinary))=>{
            if source==(1,16) {
                Exit::Action(super::drive_leaf96_run(ctx,action,clock,body,remaining,ordinary))
            } else {
                let next=match source {(1,19)=>(3,31),(1,20)=>(3,56),_=>return};
                let Some(&(slot,_,_))=crate::species::ROUTES.iter().find(|(_,key,_)|*key==next)
                    else {return};
                Exit::Action(super::drive_m10_derivative(ctx,action,source,clock,body,remaining,
                                                        ActionId::new(3,slot),ordinary))
            }
        }
        _=>return,
    };
    (inputs.finish)(ctx,action,exit);
}
