//! Original 81B4A890 expiry -> 81B49A9C/816991EC(1,31,4) -> v81 -> v50.
//! The private host slot has no bespoke 'exit pose'. The same v50 controller as
//! source 1:0 owns the next derivative; the old EMC call stack was reset.
use super::*;
use crate::directional::{CommittedDirection,HunterPointReceipt};
use crate::native_motion::M20Exit;
use mhgu_sdk::monster::TransitionMode;

pub(super) const ROUTE:ActionId=ActionId::new(3,224);
#[derive(Clone,Copy,Eq,PartialEq)] enum Step{Request,Dispatch,Child,Return}
#[derive(Clone,Copy)]
pub(super) struct Path{step:Step,act:ActionId,seed:u16,pc:(u8,u8,u32),zone:u8,attempt:NonZeroU64,time:u64,point:HunterPointReceipt}
fn slot(c:&MonsterContext<'_>)->Option<Path>{
    with_controller(c,|h,i,_|h.live[i]?.opening.exit_path).flatten()
}
fn set(c:&MonsterContext<'_>,before:Option<Path>,after:Option<Path>)->bool{
    let key=|v:Path|(v.step,v.act,v.seed,v.pc,v.zone,v.attempt,v.time);
    with_controller(c,|h,i,_|{let Some(l)=h.live[i].as_mut()else{return false};
       if l.opening.exit_path.map(key)!=before.map(key){return false} l.opening.exit_path=after;true
    }).unwrap_or(false)
}
fn same(c:&MonsterContext<'_>,o:Path)->bool{
    permit(c)&&c.character().area()==o.zone&&c.emc_position()==Some(o.pc)&&admitted_attempt(c)==Some(o.attempt)
}
fn current(c:&MonsterContext<'_>,o:Path)->bool{
    c.current_action()==o.act&&c.action_seed()==o.seed&&same(c,o)
}
pub(super) fn linked(c:&MonsterContext<'_>,a:ActionId)->bool{
    slot(c).is_some_and(|q|q.step!=Step::Request&&q.act==a&&current(c,q))
}
/// Some(None) is a witnessed but now invalid inherited point, NEVER permission
/// to re-read a moving hunter or borrow the removed script's direct mode1 site.
pub(super) fn child_point(c:&MonsterContext<'_>,a:ActionId)->Option<Option<HunterPointReceipt>>{
    let q=slot(c)?;if q.step!=Step::Child||q.act!=a{return None}
    Some((current(c,q)&&crate::directional::committed_bearing(c,q.point).is_some()).then_some(q.point))
}
#[inline(never)]
fn ask(c:&mut MonsterContext<'_>,q:Path,dst:ActionId,mode:TransitionMode,step:Step,t:u64)->bool{
    if !current(c,q)||!c.request_action(dst,mode)||!same(c,q)||!c.entering_action()||c.current_action()!=dst{return false}
    // Recovery 0:1 does not consume B24. For v81/v50, carry the exact position
    // issued by the original parent. Never capture a fresh hunter coordinate.
    let p=if step==Step::Return{q.point}else{
        let Some(p)=q.point.inherit_accepted(c,q.act,dst)else{set(c,Some(q),None);return false};p
    };
    set(c,Some(q),Some(Path{step,act:dst,seed:c.action_seed(),point:p,time:t,..q}))
}
/// Only called on the real naturally-completed, verified wait-0 recovery edge.
/// In v666 expiry *precedes* pending-rage, target/peer and low-energy handling.
#[inline(never)]
pub(super) fn expiry(c:&mut MonsterContext<'_>,a:ActionId,pc:(u8,u8,u32),epoch:u64)->bool{
    if slot(c).is_some()||!permit(c)||!c.in_battle()||c.current_action()!=a||c.entering_action()
       ||c.emc_position()!=Some(pc)||admission::verified_rows(c).is_none()
       ||c.trap_frames()!=0.||c.ailment_frames()!=0.||receipts::inhibition(c,Some(false))!=Some(false){return false}
    let valid=with_controller(c,|h,i,t|{let l=h.live[i]?;let r=&h.receipts[i];
        Some(t==epoch&&l.epoch==t&&l.rage.flag_2726()!=0&&l.rage.positive_timer()==Some(false)
          &&r.sampled_owner26()&&r.observed26.is_some_and(|s|s.hp==c.health())
          &&h.targets[i].tracking_open()&&h.tables[i].known_bit4()==Some(false)&&l.flags&0x48==0)
    }).flatten()==Some(true);
    if !valid{return false} // mode8/target branches require their independent live witnesses.
    let (Some(point),Some(attempt))=(original_yaw_point(c),admitted_attempt(c))
       else{return false};
    // The active/expired producer reads +AB3; it does not read the +AAD or
    // status8 begin qualifiers. The typed event carries none of those inputs.
    let r=source_controller_event(c,epoch,ControllerEvent::ExpiredRecovery{inhibited_2739:false});
    if !matches!(r,Some(ControllerResult::ResetAndRequest(1,31,4))){return false}
    let q=Path{step:Step::Request,act:a,seed:c.action_seed(),pc,zone:c.character().area(),attempt,time:epoch,point};
    if !set(c,None,Some(q)){return false}
    ask(c,q,ROUTE,TransitionMode::Interrupt,Step::Dispatch,epoch);true
}
fn derivative(c:&MonsterContext<'_>,q:Path,parent:ActionId,child:ActionId,t:u64)->bool{
    if q.act!=parent||!same(c,q)||c.current_action()!=child||!c.entering_action(){return false}
    let Some(p)=q.point.inherit_accepted(c,parent,child)else{return false};
    set(c,Some(q),Some(Path{step:Step::Child,act:child,seed:c.action_seed(),point:p,time:t,..q}))
}
/// v65's own natural mode4 child (1:15 -> 1:10/11), not an independently
/// arriving slot with the same number; the driver's positive receipt is required.
pub(super) fn nested(c:&MonsterContext<'_>,parent:ActionId,real_child:ActionId){
    let Some(q)=slot(c)else{return};if q.step!=Step::Child||q.act!=parent{return}
    if crate::native_motion::source_key(parent)!=Some((1,15))||
       !matches!(crate::native_motion::source_key(real_child),Some((1,10|11))){return}
    if let Some(t)=source_clock_epoch(c){derivative(c,q,parent,real_child,t);}
}
/// The originating script's program counter was invalidated, so the first
/// ordinary recovery of the actual derived action must not resume the old PC.
#[inline(never)]
pub(super) fn finish_child(c:&mut MonsterContext<'_>,a:ActionId,pc:(u8,u8,u32),t:u64,ordinary:impl FnOnce(&MonsterContext<'_>)->bool)->Option<bool>{
    let q=slot(c)?;if q.step!=Step::Child||q.act!=a{return None}
    if !current(c,q)||q.pc!=pc||c.entering_action()||!ordinary(c)||receipts::inhibition(c,Some(false))!=Some(false){return Some(false)}
    Some(ask(c,q,IDLE,TransitionMode::Normal,Step::Return,t))
}
#[inline(never)]
pub(super) fn advance(c:&mut MonsterContext<'_>,a:ActionId)->bool{
    let Some(q)=slot(c)else{return false};
    if !current(c,q)||q.act!=a||c.trap_frames()!=0.||c.ailment_frames()!=0.{
        set(c,Some(q),None); return false
    }
    let Some(t)=source_clock_epoch(c)else{return q.step!=Step::Child};
    match q.step {
        Step::Request=>{if t>q.time{
            let next=Path{time:t,..q};
            if set(c,Some(q),Some(next)){ask(c,next,ROUTE,TransitionMode::Interrupt,Step::Dispatch,t);}
        }},
        Step::Dispatch=>{
            // The existing source 30-Hz prelude is the single writer for v81:
            // on *accepted* 1:31, advance_controller End clears AA8/AA6/AA4/AA2.
            // Waiting for its receipt avoids clearing newly accumulated damage twice.
            let Some((admission_epoch,flags))=with_controller(c,|h,i,e|{
                let l=h.live[i]?;let k=(a,q.seed,Some(q.pc));
                (l.epoch==e&&l.rage.flag_2726()==0 && l.paid_action==Some(k)
                  &&l.opening.last_admission==Some(k)&&h.receipts[i].sampled_owner26())
                    .then_some((NonZeroU64::new(l.opening.next_admission)?,l.flags))
            }).flatten()else{return true};
            if flags&0x48!=0{return true}
            let Some(stop)=receipts::inhibition(c,Some(false))else{return true};
            let v=CommittedDirection{point:q.point,source_word_epoch:Some(admission_epoch),
                 mode8:flags&8!=0,prelude_committed:false,inhibited:stop};
            if let M20Exit::AwaitDerivative(child)=super::drive_direction_rows(c,a,(1,0),v,u8::from(c.in_battle())){
                if !derivative(c,q,a,child,t){set(c,Some(q),None);}
            }
        },
        Step::Child=>return false, // the real, existing turn/stride/side-step owner plays the action.
        Step::Return=>{if t>q.time && (!c.entering_action()||c.take_action_entry())
            &&admission::verified_rows(c).is_some()&&set(c,Some(q),None){c.resume_emc_at_state(0);}}
    }
    true
}

pub(super) fn superseded(c:&MonsterContext<'_>,a:ActionId){if let Some(q)=slot(c).filter(|q|q.stage_is_child(a)){set(c,Some(q),None);} }
impl Path {fn stage_is_child(self,a:ActionId)->bool{self.step==Step::Child&&self.act==a}}
