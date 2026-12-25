//! em155 v666 low-energy priority, v4 M14, v5/v10 shared original timed turn.
use super::*;
use crate::directional::{committed_bearing,HunterPointReceipt};
use crate::native_motion::{M20Exit,SourceTurnAdmission};
use crate::pair_inputs::host_readback::MODE8_LIMIT;
use mhgu_sdk::monster::TransitionMode;
pub(super) const ENTER:ActionId=ActionId::new(3,225);
const NEAR:ActionId=ActionId::new(3,226);
const FAR:ActionId=ActionId::new(3,227);
pub(super) fn mapped(a:ActionId)->Option<(u8,u8)>{
    if a==ENTER{Some((0,4))}else if a==NEAR{Some((0,5))}else if a==FAR{Some((0,10))}else{None}
}
#[derive(Clone,Copy,Eq,PartialEq)] enum Stage{Request,Entry,PoseIssued,Play,Turn,Root,Uncertain}
#[derive(Clone,Copy)]
pub(super) struct Path{stage:Stage,act:ActionId,dst:ActionId,seed:u16,pc:(u8,u8,u32),area:u8,attempt:NonZeroU64,time:u64,point:Option<HunterPointReceipt>}
fn slot(c:&MonsterContext<'_>)->Option<Path>{with_controller(c,|h,i,_|h.live[i]?.opening.hunger).flatten()}
fn store(c:&MonsterContext<'_>,old:Option<Path>,new:Option<Path>)->bool{
    let k=|p:Path|(p.stage,p.act,p.dst,p.seed,p.pc,p.area,p.attempt,p.time);
    with_controller(c,|h,i,_|{let Some(l)=h.live[i].as_mut()else{return false};
        if l.opening.hunger.map(k)!=old.map(k){return false}l.opening.hunger=new;true}).unwrap_or(false)
}
fn scope(c:&MonsterContext<'_>,q:Path)->bool{permit(c)&&admitted_attempt(c)==Some(q.attempt)&&c.character().area()==q.area&&c.emc_position()==Some(q.pc)}
fn same(c:&MonsterContext<'_>,q:Path)->bool{scope(c,q)&&c.current_action()==q.act&&c.action_seed()==q.seed}
pub(super) fn linked(c:&MonsterContext<'_>,a:ActionId)->bool{slot(c).is_some_and(|q|q.stage!=Stage::Request&&q.act==a&&same(c,q))}
#[inline(never)]
pub(crate) fn owns_turn(c:&MonsterContext<'_>,a:ActionId,src:(u8,u8))->bool{
    matches!(src,(0,5|10)) && mapped(a)==Some(src) && slot(c).is_some_and(|q|q.stage==Stage::Turn && q.act==a && same(c,q))
}
#[inline(never)]
fn request(c:&mut MonsterContext<'_>,q:Path,dst:ActionId,mode:TransitionMode,stage:Stage,t:u64)->bool{
    if !same(c,q)||!c.request_action(dst,mode)||!scope(c,q)||c.current_action()!=dst||!c.entering_action(){return false}
    let point=q.point.and_then(|v|v.inherit_accepted(c,q.act,dst));
    store(c,Some(q),Some(Path{act:dst,dst,seed:c.action_seed(),time:t,stage,point,..q}))
}
// Preserve reset/publication order; a declined GU submission retries the selected destination,
// never v666's old energy decision at a different epoch.
fn submit_selected(c:&mut MonsterContext<'_>,q:Path,dst:ActionId,t:u64)->bool{
    let n=Path{stage:Stage::Request,dst,time:t,..q};if !store(c,Some(q),Some(n)){return false}
    let _=if dst==IDLE{request(c,n,dst,TransitionMode::Normal,Stage::Root,t)}else{request(c,n,dst,TransitionMode::Interrupt,Stage::Entry,t)};
    true
}
fn publish(c:&MonsterContext<'_>,t:u64)->bool{
    if !matches!(source_controller_event(c,t,ControllerEvent::Publish),Some(ControllerResult::Applied)){return false}
    with_controller(c,|h,i,e|{let Some(l)=h.live[i].as_mut()else{return false};if t!=e||l.epoch!=t{return false}
        l.flags&=!1;true}).unwrap_or(false)
}
fn guard(c:&MonsterContext<'_>)->bool{
    permit(c)&&c.in_battle()&&c.trap_frames()==0.&&c.ailment_frames()==0.
      &&admission::verified_rows(c).is_some()&&receipts::inhibition(c,Some(false))==Some(false)
}
/// Return true/false only when every admissible source meter agrees at v666.
/// The result is unknown if the current source epoch or independent field is lost.
pub(super) fn recovery(c:&MonsterContext<'_>)->Option<bool>{
    with_controller(c,|h,i,e|{let l=h.live[i]?;let r=h.source_meter[i]?;
        if l.epoch!=e||l.flags&8==0||!h.receipts[i].sampled_owner26(){return None}
        if let Some(w)=r.mode8.filter(|w|w.epoch==e){w.bounds.threshold(i32::from(MODE8_LIMIT))}
        else{r.at_epoch(e).map(|v|v.current_a8c>=i32::from(MODE8_LIMIT))}
    }).flatten()
}
fn authentic(c:&MonsterContext<'_>,t:u64)->bool{
    with_controller(c,|h,i,e|{let l=h.live[i]?;let r=&h.receipts[i];
      Some(t==e&&l.epoch==e&&r.sampled_owner26()&&r.observed26.is_some_and(|s|s.hp==c.health())
        &&l.rage.flag_2726()==0&&(l.flags&8!=0||(!r.damage_unknown&&l.rage.pending_exact27()==Some(false)))&&l.flags&0x40==0
        &&h.tables[i].known_bit4()==Some(false)&&h.targets[i].tracking_open()&&l.opening.b62==Some(0))
    }).flatten()==Some(true)
}
fn turn_choice(c:&MonsterContext<'_>,point:Option<HunterPointReceipt>)->Option<ActionId>{
    // 81B4A9B4 reads actor+AC and +B24, then 81694CF4 subtracts 0x4000.
    let rel=committed_bearing(c,point?)?.wrapping_sub(0x4000).wrapping_sub(c.yaw());
    Some(if rel.min(rel.wrapping_neg())>=0x4000{FAR}else{NEAR})
}
/// Called only from actual naturally completed wait-zero recovery. Low threshold
/// overrides ordinary peer arbitration; high-priority rage/target gates remain separate.
#[inline(never)]
pub(super) fn queue(c:&mut MonsterContext<'_>,a:ActionId,pc:(u8,u8,u32),t:u64)->bool{
    if slot(c).is_some()||!guard(c)||!authentic(c,t)||c.current_action()!=a||c.entering_action()||c.emc_position()!=Some(pc){return false}
    let Some((flags,low))=with_controller(c,|h,i,e|{let l=h.live[i]?;
      Some((l.flags,live_source_meter(h,i,e).map(|m|!m.ordinary_recovery_above_half())))
    }).flatten()else{return false};
    let point=original_yaw_point(c);
    let dst=if flags&8==0 && low==Some(true){ENTER}else if flags&8!=0&&recovery(c)==Some(true){
       let Some(d)=turn_choice(c,point)else{return false};d
    }else{return false};
    let Some(attempt)=admitted_attempt(c)else{return false};
    let q=Path{stage:Stage::Request,act:a,dst,seed:c.action_seed(),pc,area:c.character().area(),attempt,time:t,point};
    if !store(c,None,Some(q)){return false}
    if !publish(c,t){
        store(c,Some(q),None);return false
    }
    request(c,q,dst,TransitionMode::Interrupt,Stage::Entry,t);true
}
fn once(c:&MonsterContext<'_>,q:Path,entering:bool)->bool{
    if !same(c,q){return false}
    with_controller(c,|h,i,e|{
       let Some(l)=h.live[i].as_mut()else{return false};let Some(r)=h.source_meter[i].as_mut()else{return false};
       if l.epoch!=e||!h.receipts[i].sampled_owner26(){return false}
       if entering{
           let Some(w)=r.at_epoch(e).filter(|m|!m.ordinary_recovery_above_half()).and_then(|m|crate::source_meter::Mode8Meter::enter(m,e))else{return false};
           if l.flags&8!=0{return false}
           r.mode8=Some(w);r.value=w.bounds.exact();l.flags=(l.flags&!1)|8;
       }else{
           if l.flags&8==0{return false}
           let Some(m)=r.at_epoch(e)else{return false};
           if m.current_a8c<i32::from(MODE8_LIMIT){return false}
           let Some(next)=m.apply_committed_ordinary_delta(m.limit_a98/2)else{return false};
           l.flags&=!9;r.value=Some(next);r.mode8=None;
       }
       l.mode8_tick=None;r.birth_epoch_only=false;true
    }).unwrap_or(false)
}
#[inline(never)]
fn terminal(c:&mut MonsterContext<'_>,q:Path,t:u64){
    if !guard(c)||!authentic(c,t){store(c,Some(q),Some(Path{stage:Stage::Uncertain,time:t,..q}));return}
    if q.act==ENTER{
        match recovery(c){
          Some(true)=>{
            if let Some(dst)=turn_choice(c,q.point)
             &&publish(c,t){
                submit_selected(c,q,dst,t);
                return
            }
          },
          Some(false)=>{
              if super::peer29::queue(c,q.act,q.pc,t){store(c,Some(q),None);return}
              if super::bait32::no_request(c)&&admission::no_dead_peer(c){submit_selected(c,q,IDLE,t);return}
          },
          _=>{}
        }
    }else if admission::no_dead_peer(c) && with_controller(c,|h,i,e|live_source_meter(h,i,e).is_some_and(|v|v.ordinary_recovery_above_half())).unwrap_or(false){
       submit_selected(c,q,IDLE,t);return
    }
    // Do not wait until a later, different energy makes an unproven past branch true.
    store(c,Some(q),Some(Path{stage:Stage::Uncertain,time:t,..q}));
}
#[inline(never)]
pub(super) fn advance(c:&mut MonsterContext<'_>,a:ActionId)->bool{
    let Some(q)=slot(c)else{return false};
    if q.act!=a||!same(c,q){store(c,Some(q),None);return false}
    let Some(t)=source_clock_epoch(c)else{return true};
    match q.stage{
       Stage::Request=>{if guard(c)&&authentic(c,t){let _=if q.dst==IDLE{request(c,q,IDLE,TransitionMode::Normal,Stage::Root,t)}else{
               request(c,q,q.dst,TransitionMode::Interrupt,Stage::Entry,t)};}},
       Stage::Entry if a==ENTER=>{
          if !guard(c)||!authentic(c,t){return true}
          // Claim the actual rendered body bank before consuming an entry. R17 owns the same bank.
          if crate::native_motion::previous_source_outgoing36(c).is_none(){return true}
          if c.entering_action()&&!c.take_action_entry(){return true}
          if super::rage::play_record(c,14) && once(c,q,true){store(c,Some(q),Some(Path{stage:Stage::PoseIssued,time:t,..q}));}
       },
       Stage::Entry=>{
          if q.point.is_none()||!guard(c)||!authentic(c,t)||!c.entering_action(){return true}
          if once(c,q,false){store(c,Some(q),Some(Path{stage:Stage::Turn,time:t,..q}));}
          if let Some(n)=slot(c).filter(|p|p.stage==Stage::Turn){turn(c,n,t);}
       },
       Stage::PoseIssued=>{
          // No second play to conceal a deferred native handoff.
          if c.character().packed_motion()==crate::species::motion(14){store(c,Some(q),Some(Path{stage:Stage::Play,..q}));}
       },
       Stage::Play=>{
          let m=c.character().motion_frame();
          if c.character().packed_motion()!=crate::species::motion(14)||!m.frame.is_finite()||!m.end.is_finite()||m.frame<0. {store(c,Some(q),None);return false}
          admission::joined_pose25(c,a,14);
          if t>q.time && c.character().motion_ended(){terminal(c,q,t)}
       },
       Stage::Turn=>turn(c,q,t),
       Stage::Root=>{if t>q.time&&(!c.entering_action()||c.take_action_entry())&&store(c,Some(q),None){c.resume_emc_at_state(0);}},
       Stage::Uncertain=>{if t==q.time&&recovery(c).is_some(){terminal(c,q,t);}}
    }
    true
}
#[inline(never)]
fn turn(c:&mut MonsterContext<'_>,q:Path,t:u64){
    let Some(src)=mapped(q.act).filter(|s|matches!(s,(0,5|10)))else{return};
    let Some(f)=with_controller(c,|h,i,e|{let l=h.live[i]?;(l.epoch==e && l.flags&8==0).then_some(l.flags)}).flatten()else{return};
    let m=c.character().motion_frame();if !m.blend.is_finite()||m.blend<0.{return}
    let rate=crate::directional::turn_profile::MODE_RATES[2*usize::from(f&0x20!=0)];
    let obs=SourceTurnAdmission{source:src,point:q.point,logic_update:t,source_motion_control_active:!m.ended,
       source_turn_unblocked:m.blend==0.,contacts:None,source_rate:rate,source_speed_bonus:0,
       clip_speed:rate,clip_blend:0.,motion0_sha256:crate::run_profile::RUN_MOTION};
    if let M20Exit::NaturalRecovery=super::drive_source_turn(c,q.act,obs){terminal(c,q,t);}
}
