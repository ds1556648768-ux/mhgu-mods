//! Original em155 v688/v692 mode4 1:32 -> 1:33 -> 0:22 -> 0:23.
//! The current slice covers a genuinely admitted, same-area slayed peer when
//! the original source food reservation is still known-empty (non-mode8 from
//! birth). Never remove the carve/corpse or credit native HP. A separate
//! placed-meat branch still requires its own real item/consume receipt.
use super::*;
use crate::directional::{HunterPointReceipt,turn_profile};
use crate::native_motion::{BodyAttackBinding,M10OrdinaryAdmission,M20Exit,MotionClock,SourceTurnAdmission};
use mhgu_sdk::monster::TransitionMode;
include!("peer29_profile.rs");
const TURN:ActionId=ActionId::new(3,238);const RUN:ActionId=ActionId::new(3,239);const FEED:ActionId=ActionId::new(3,240);const EXIT:ActionId=ActionId::new(3,241);
const FOOD_TURN:ActionId=ActionId::new(3,242);const FOOD_RUN:ActionId=ActionId::new(3,243);const FOOD_FEED:ActionId=ActionId::new(3,244);const FOOD_EXIT:ActionId=ActionId::new(3,245);
pub(super) fn mapped(a:ActionId)->Option<(u8,u8)>{Some(if a==TURN{(1,32)}else if a==RUN{(1,33)}else if a==FEED{(0,22)}else if a==EXIT{(0,23)}else if a==FOOD_TURN{(1,12)}else if a==FOOD_RUN{(1,13)}else if a==FOOD_FEED{(0,6)}else if a==FOOD_EXIT{(0,7)}else{return None})}
#[derive(Clone,Copy,Eq,PartialEq)] enum Stage{Request,TurnInit,Turn,Run,FeedInit,Feed17,Feed18,ExitInit,Exit,Root}
#[derive(Clone,Copy)] pub(super) struct Path{act:ActionId,dst:ActionId,from:ActionId,seed:u16,pc:(u8,u8,u32),area:u8,attempt:NonZeroU64,time:u64,point:HunterPointReceipt,stage:Stage,loops:u8,seen:bool,food:Option<bait32::Food>,fired:bool}
impl Path{pub(super) fn active_food(self)->Option<bait32::Food>{self.food}}
fn slot(c:&MonsterContext<'_>)->Option<Path>{with_controller(c,|h,i,_|h.live[i]?.opening.peer29).flatten()}
fn put(c:&MonsterContext<'_>,old:Option<Path>,new:Option<Path>)->bool{
 let k=|p:Path|(p.act,p.dst,p.from,p.seed,p.pc,p.area,p.attempt,p.time,p.stage,p.loops,p.seen,p.fired);
 with_controller(c,|h,i,_|{let Some(l)=h.live[i].as_mut()else{return false};if l.opening.peer29.map(k)!=old.map(k){return false}l.opening.peer29=new;true}).unwrap_or(false)
}
fn scope(c:&MonsterContext<'_>,q:Path)->bool{permit(c)&&admitted_attempt(c)==Some(q.attempt)&&c.character().area()==q.area&&c.emc_position()==Some(q.pc)}
fn same(c:&MonsterContext<'_>,q:Path)->bool{scope(c,q)&&q.act==c.current_action()&&q.seed==c.action_seed()}
pub(super) fn linked(c:&MonsterContext<'_>,a:ActionId)->bool{slot(c).is_some_and(|q|q.stage!=Stage::Request&&q.act==a&&same(c,q))}
pub(super) fn issuer(c:&MonsterContext<'_>,a:ActionId)->Option<ActionId>{let q=slot(c)?; (q.stage!=Stage::Request&&q.act==a&&same(c,q)&&c.entering_action()).then_some(q.from)}
pub(crate) fn owns_peer_turn29(c:&MonsterContext<'_>,a:ActionId,k:(u8,u8))->bool{matches!(k,(1,12|32))&&matches!(a,TURN|FOOD_TURN)&&slot(c).is_some_and(|q|q.stage==Stage::Turn&&same(c,q))}
pub(crate) fn owns_peer_run29(c:&MonsterContext<'_>,a:ActionId)->bool{matches!(a,RUN|FOOD_RUN)&&slot(c).is_some_and(|q|q.stage==Stage::Run&&same(c,q))}
fn guard(c:&MonsterContext<'_>)->bool{permit(c)&&c.in_battle()&&c.trap_frames()==0.&&c.ailment_frames()==0.&&receipts::inhibition(c,Some(false))==Some(false)&&admission::verified_rows(c).is_some()}
fn stage(dst:ActionId)->Stage{if matches!(dst,TURN|FOOD_TURN){Stage::TurnInit}else if matches!(dst,RUN|FOOD_RUN){Stage::Run}else if matches!(dst,FEED|FOOD_FEED){Stage::FeedInit}else if matches!(dst,EXIT|FOOD_EXIT){Stage::ExitInit}else{Stage::Root}}
#[inline(never)] fn ask(c:&mut MonsterContext<'_>,q:Path,dst:ActionId,t:u64)->bool{
 if !same(c,q)||!c.request_action(dst,if dst==IDLE{TransitionMode::Normal}else{TransitionMode::Interrupt})||!scope(c,q)||c.current_action()!=dst||!c.entering_action(){return false}
 let point=if matches!(dst,RUN|FOOD_RUN){let Some(p)=q.point.inherit_accepted(c,q.act,dst)else{return false};p}else{q.point};
 if !put(c,Some(q),Some(Path{from:q.act,act:dst,dst,seed:c.action_seed(),time:t,stage:stage(dst),point,loops:0,seen:false,..q})){return false}
 if matches!(dst,TURN|FOOD_TURN) {
    // Source v688 writes CC4.10 and v692 resets/publishes only on this
    // actual positive peer-target request, not from a zero-HP hunter.
    let _=source_controller_event(c,t,ControllerEvent::Publish);
    with_controller(c,|h,i,_|if let Some(l)=h.live[i].as_mut(){l.flags&=!1;if dst==TURN{l.flags|=0x10;}else{l.opening.no_meat29=false;}l.opening.rage_owner.peer_reset29();});
 }
 true
}
fn choose(c:&mut MonsterContext<'_>,q:Path,dst:ActionId,t:u64)->bool{let n=Path{stage:Stage::Request,dst,time:t,..q};if !put(c,Some(q),Some(n)){return false}let _=ask(c,n,dst,t);true}
#[inline(never)] pub(super) fn queue(c:&mut MonsterContext<'_>,a:ActionId,pc:(u8,u8,u32),t:u64)->bool{
 if !PEER_SOURCE_ELIGIBLE||slot(c).is_some()||!guard(c)||!target_host::can_continue(c)||c.current_action()!=a||c.entering_action()||c.emc_position()!=Some(pc){return false}
 let Some((attempt,count,ids,actors,i,reader,mode8,peer_latched))=with_controller(c,|h,i,e|{let l=h.live[i]?;
    // v666 low-energy and rage branches precede the corpse query. Source
    // food selection is not inferred from GU item inventory; admit only a
    // source scope whose separate food reservation remains known-empty.
    if t!=e||!matches!((h.plan.native_count,h.plan.quest_id),(1,crate::short_lane_trial::SOLO_QUEST)|(2,crate::short_lane_trial::PAIR_TRIAL_QUEST))||l.epoch!=e||l.flags&4!=0||!l.opening.no_meat29||l.opening.b62.is_none()||!h.receipts[i].sampled_owner26()||h.receipts[i].damage_unknown||h.tables[i].known_bit4()!=Some(false)||!h.targets[i].tracking_open(){return None}
    let rage=l.rage.flag_2726()!=0;
    if l.flags&8!=0 {if rage||h.source_meter[i]?.mode8.filter(|m|m.epoch==e)?.bounds.threshold(i32::from(crate::pair_inputs::host_readback::MODE8_LIMIT))!=Some(false){return None}}
    else if rage {if l.rage.positive_timer()!=Some(true){return None}}
    else if l.rage.pending_exact27()!=Some(false)||!live_source_meter(h,i,e)?.ordinary_recovery_above_half(){return None}
    let (ids,actors,_)=peer_absent::observed_pair58(h,i);Some((h.plan.attempt,h.plan.native_count,ids,actors,i,h.targets[i].retail_reader()?,l.flags&8!=0,l.flags&0x10!=0))
 }).flatten()else{return false};
 if mode8&&!bait32::no_request(c){
  let Some(food)=bait32::choose_food(c)else{return false};if !bait32::reserve(food){return false}
  let Some(point)=HunterPointReceipt::placed_food(c,food)else{bait32::release(food);return false};
  let q=Path{act:a,dst:FOOD_TURN,from:a,seed:c.action_seed(),pc,area:c.character().area(),attempt,time:t,point,stage:Stage::Request,loops:0,seen:false,food:Some(food),fired:false};
  if !put(c,None,Some(q)){bait32::release(food);return false}ask(c,q,FOOD_TURN,t);return true
 }
 if count!=2||peer_latched{return false}
 let Some(peer_absent::PeerState::Candidate(peer))=peer_absent::classify_live_roster(c,reader.0,ids,actors,i)else{return false};
 // Species155 C7A is 01 in the original 52-byte EMD record. Read the exact
 // translated peer point's source st461 ground and corresponding GU floor.
 if crate::native_motion::field_material20(c,peer.point).is_none_or(|tag|tag==0||tag&0x8000!=0){return false}
 let Some(point)=HunterPointReceipt::peer29(c,TURN,peer.actor,peer.spawn,peer.point)else{return false};
 let q=Path{act:a,dst:TURN,from:a,seed:c.action_seed(),pc,area:c.character().area(),attempt,time:t,point,stage:Stage::Request,loops:0,seen:false,food:None,fired:false};
 if !put(c,None,Some(q)){return false}ask(c,q,TURN,t);true
}
#[inline(never)]
fn meter(c:&MonsterContext<'_>,t:u64,delta:i32)->bool{
 with_controller(c,|h,i,e|{let Some(l)=h.live[i].as_ref()else{return false};if e!=t{return false}
  let Some(m)=h.source_meter[i].as_mut()else{return false};if l.flags&8!=0 {let Some(w)=m.mode8.as_mut()else{return false};if !w.committed_delta(e,delta,crate::pair_inputs::host_readback::MODE8_LIMIT){return false}m.value=w.bounds.exact();m.birth_epoch_only=false;return true}let Some(x)=m.at_epoch(e).and_then(|v|v.apply_committed_ordinary_delta(delta))else{return false};m.value=Some(x);m.birth_epoch_only=false;true
 }).unwrap_or(false)
}
fn rate(c:&MonsterContext<'_>)->Option<f32>{with_controller(c,|h,i,e|{let l=h.live[i]?;if l.epoch!=e{return None}Some(turn_profile::MODE_RATES[usize::from(l.flags&8!=0)+2*usize::from(l.flags&0x20!=0)]*if c.in_battle()&&l.rage.flag_2726()!=0{turn_profile::ACTIVE_RAGE_RATE}else{1.})}).flatten()}
#[inline(never)]
fn play(c:&mut MonsterContext<'_>,clip:u8,t:u64,speed:f32)->bool{crate::native_motion::start_source_clip(c,clip,0,t,speed).is_some()}
fn release_food(c:&MonsterContext<'_>,q:Path){if let Some(f)=q.food{if bait32::release(f){with_controller(c,|h,i,_|if let Some(l)=h.live[i].as_mut(){l.opening.no_meat29=true;});}}}
pub(crate) fn release_active(c:&MonsterContext<'_>){if let Some(q)=slot(c){release_food(c,q)}}
fn ended(c:&MonsterContext<'_>,clip:u16)->bool{c.character().packed_motion()==crate::species::motion(clip)&&c.character().motion_ended()&&c.character().motion_frame().frame.is_finite()}
#[inline(never)] pub(super) fn advance(c:&mut MonsterContext<'_>,a:ActionId)->bool{
 let Some(q)=slot(c)else{return false};if !same(c,q)||q.act!=a||!guard(c){release_food(c,q);put(c,Some(q),None);return false}
 let(Some(t),Some(speed))=(source_clock_epoch(c),rate(c))else{return true};
 // Share the normal per-action pose witness before any later damage debit. A
 // native frame with no current source pose cannot extend a stale script wait.
 let clip=c.character().packed_motion()&255;
 if matches!((q.stage,clip),(Stage::Turn,7|8|32)|(Stage::Run,10|11)|(Stage::Feed17,17)|(Stage::Feed18,18)|(Stage::Exit,32)){
    admission::joined_pose25(c,a,clip);
 }
 match q.stage{
 Stage::Request=>{if t>q.time{let n=Path{time:t,..q};if put(c,Some(q),Some(n)){ask(c,n,n.dst,t);}}},
 Stage::TurnInit=>{if c.entering_action()&&meter(c,t,TURN_METER_GAIN){put(c,Some(q),Some(Path{stage:Stage::Turn,..q}));}},
 Stage::Turn=>{let m=c.character().motion_frame();let r=SourceTurnAdmission{source:mapped(a).unwrap(),point:Some(q.point),logic_update:t,source_motion_control_active:!m.ended,source_turn_unblocked:m.blend==0.,contacts:None,source_rate:speed,source_speed_bonus:0,clip_speed:speed,clip_blend:0.,motion0_sha256:crate::run_profile::RUN_MOTION};if let M20Exit::NaturalRecovery=super::drive_source_turn(c,a,r){choose(c,q,if q.food.is_some(){FOOD_RUN}else{RUN},t);}},
 Stage::Run=>{let Some(rows)=admission::verified_rows(c)else{return true};let dist=if c.entering_action(){crate::directional::ordinary_distance(c,q.point)}else{None};let body=BodyAttackBinding{row:crate::native_motion::range_contact_batch::ATTACK_SDT_147_58.0,hde_sha256:rows.hde,hts_sha256:rows.hts,motion0_sha256:crate::run_profile::RUN_MOTION};let clock=MotionClock{speed,blend:0.,markers:&[],walk_motion0_sha256:Some(crate::run_profile::RUN_MOTION)};let ordinary=M10OrdinaryAdmission{point:Some(q.point),original_bit8:with_controller(c,|h,i,_|h.live[i].map(|l|l.flags&8!=0)).flatten()};let out=with_body_contact(c,|c,owner|crate::native_motion::tick_long_run(c,a,mapped(a).unwrap(),clock,body,dist,None,Some(ordinary),owner));if out==Some(M20Exit::NaturalRecovery){choose(c,q,if q.food.is_some(){FOOD_FEED}else{FEED},t);}},
 Stage::FeedInit=>{if c.entering_action()&&c.take_action_entry()&&play(c,17,t,speed)&&meter(c,t,EAT_METER_GAIN){put(c,Some(q),Some(Path{stage:Stage::Feed17,time:t,loops:EAT_FINISHED_TICKS,..q}));}},
 Stage::Feed17=>{
    let m=c.character().motion_frame();
    if !q.seen && c.character().packed_motion()==crate::species::motion(17)&&!m.ended&&m.frame.is_finite()&&m.next>m.frame{put(c,Some(q),Some(Path{seen:true,..q}));}
    // Source 81D96FA0 is a persistent +1D4==0 test. 8108D764
    // decrements +8 on three original updates; it does not reissue M17.
    else if q.seen&&t>q.time&&ended(c,17){let remaining=q.loops.saturating_sub(1);if remaining>0{put(c,Some(q),Some(Path{time:t,loops:remaining,..q}));}else if play(c,18,t,speed){put(c,Some(q),Some(Path{stage:Stage::Feed18,time:t,loops:0,seen:false,..q}));}}
 },
 Stage::Feed18=>{
    let m=c.character().motion_frame();if !q.seen&&c.character().packed_motion()==crate::species::motion(18)&&!m.ended&&m.frame.is_finite()&&m.next>m.frame{put(c,Some(q),Some(Path{seen:true,..q}));}
    else if q.seen&&!q.fired&&q.food.is_some()&&m.frame<=58.&&m.next>58. {
       if put(c,Some(q),Some(Path{fired:true,..q})){let food=q.food.unwrap();let consumed=bait32::consume(c,food);if consumed{with_controller(c,|h,i,_|if let Some(l)=h.live[i].as_mut(){l.opening.no_meat29=true;});}else{release_food(c,q);}}
    }else if q.seen&&t>q.time&&ended(c,18){if q.food.is_some()&&!q.fired{release_food(c,q)}choose(c,q,if q.food.is_some(){FOOD_EXIT}else{EXIT},t);}
 },
 Stage::ExitInit=>{if c.entering_action()&&c.take_action_entry()&&matches!(source_controller_event(c,t,ControllerEvent::Publish),Some(ControllerResult::Applied))&&play(c,32,t,speed){with_controller(c,|h,i,_|if let Some(l)=h.live[i].as_mut(){l.flags&=!1;if q.food.is_none(){l.flags|=0x40;}});put(c,Some(q),Some(Path{stage:Stage::Exit,time:t,..q}));}},
 Stage::Exit=>{if t>q.time&&ended(c,32){admission::joined_pose25(c,a,32);if admission::ordinary_return(c){choose(c,q,IDLE,t);}else if admission::queue_ordinary(c,a){put(c,Some(q),None);}}},
 Stage::Root=>{if t>q.time&&(!c.entering_action()||c.take_action_entry())&&put(c,Some(q),None){c.resume_emc_at_state(0);}},
 }
 true
}
