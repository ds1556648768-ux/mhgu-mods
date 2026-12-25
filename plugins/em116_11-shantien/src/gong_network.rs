//! The existing HCM1 native player wire carries gong mode entry and the
//! actual sender's one-shot F48 receipt. No second generic guest transport.
use mhgu_sdk::{entity::MonsterSpawn,hunter::{Hunter,party::{Member,Role,Roster}},monster::context::MonsterContext,scene::Scene,
 sync::Shared,service::on_game_thread,weapon::{controller,style::{action,input::{Buttons,PadButton}}}};
use crate::{deck_gong::{self,MODE,MOTIONS,STRIKE,SOURCE_LEN},formal_deck,native,rd};
#[derive(Clone,Copy,PartialEq,Eq)]
pub(super) struct Scope{pub quest:u32,pub descriptor:u32,number:u32,spawn:MonsterSpawn,pub controller:u8}
#[derive(Clone,Copy)]
pub(super) struct Receipt{scope:Scope,member:Member,controller:u8,serial:u32}
#[derive(Clone,Copy)]
struct Run{scope:Scope,member:Member,packed:u16,previous:f32,struck:bool,synced:bool}
struct State{runs:[Option<Run>;4],pending:[Option<Receipt>;4],serial:u32}
const EMPTY:State=State{runs:[None;4],pending:[None;4],serial:0};
static STATE:Shared<State>=Shared::new(EMPTY);
/// Genuine loaded formal map and same-quest native body; never use a solo
/// pilot lease as a guest player's proof or a roster slot without generation.
pub(super) fn scope()->Option<Scope>{
 if !on_game_thread()||!crate::private_host::final_files_present()||!formal_deck::actual_hunt(Some(1)){return None}
 let party=crate::quest_party::network_hunt()?;
 // Native departure stays valid while a peer is late loading or not in our area.
 if party.local_area!=1||party.loaded&(1<<party.local_slot)==0{return None}
 let Scene::Quest(q)=Scene::current()?else{return None};
 let mut bodies=q.displayed_monsters().filter(|m|m.spawn().kind==crate::private_host::KIND&&m.health().0>0&&m.area()==1&&m.spawn().set_id!=u16::MAX&&m.network_controller().is_some());
 let body=bodies.next()?;let spawn=body.spawn();let controller=body.network_controller()?;if controller>=4||party.departed&party.loaded&(1<<controller)==0||party.simulated&(1<<controller)!=0||bodies.next().is_some(){return None}
 let quest=unsafe{rd::<u32>(forge::mem::text_addr()+0x188ad90)};if quest==0{return None}
 let descriptor=unsafe{rd::<u32>(quest+164)};
 (descriptor!=0&&unsafe{rd::<u32>(descriptor+8)}==q.number()&&unsafe{rd::<u8>(descriptor+16)}==71).then_some(Scope{quest,descriptor,number:q.number(),spawn,controller})
}
pub(super) fn matches_scope(ctx:&MonsterContext<'_>,s:Scope)->bool{ctx.spawn()==s.spawn&&ctx.network_controller()==Some(s.controller)&&ctx.character().area()==1&&scope()==Some(s)}
fn member(actor:u32)->Option<Member>{
 let m=mhgu_sdk::hunter::party::member(actor)?;
 crate::quest_party::active_member(m).then_some(m)
}
fn valid_hunter(m:Member)->bool{
 unsafe{m.hunter()}.is_some_and(|h|h.is_quest()&&h.area()==1&&h.in_displayed_area()&&unsafe{h.is_alive()&&!h.is_restrained()}&&!h.airborne())
}
fn current(actor:u32)->Option<Run>{
 let m=member(actor)?;let scope=scope()?;
 STATE.with(|s|s.runs[m.index()].filter(|r|r.member==m&&r.scope==scope))
}
fn can_start(actor:u32)->bool{
 let Some(m)=member(actor).filter(|m|m.role==Role::Player)else{return false};
 valid_hunter(m)&&scope().is_some()&&unsafe{m.hunter()}.is_some_and(|h|deck_gong::station(h)&&deck_gong::available(actor,h))
}
pub(super) fn matches(actor:u32)->Option<bool>{
 scope()?;Some(current(actor).is_some()||can_start(actor))
}
pub(super) fn select(actor:u32,value:&mut u16)->Option<u32>{
 scope()?;
 if current(actor).is_some(){return Some(1)}
 if can_start(actor)&&unsafe{Buttons::native(actor)}.pressed&(PadButton::A as u16)!=0{*value=1;Some(1)}else{Some(0)}
}
pub(super) fn prompt(actor:u32)->bool{current(actor).is_none()&&can_start(actor)}
pub(super) fn enter(actor:u32,peer:bool,value:u16)->Option<bool>{
 let Some(scope)=scope()else{return peer.then_some(false)};
 let Some(m)=member(actor)else{return Some(false)};
 if (peer&&m.role!=Role::Remote)||(!peer&&m.role!=Role::Player)||value!=1||!valid_hunter(m){return Some(false)}
 let Some(h)=(unsafe{m.hunter()})else{return Some(false)};
 if !deck_gong::station(h){return Some(false)}
 // Team HCM1 already accepted the actual reserved native hunter slot.
 if h.current_action()!=(16,MODE.slot){return Some(false)}
 let Some(packed)=(unsafe{MOTIONS.encode(actor,0,0)})else{return Some(false)};
 let request=u32::from(packed>>8)*1000+u32::from(packed&255);
 if unsafe{action::play_motion(actor,request,0.,0.)}!=Some(packed)||unsafe{MOTIONS.group(actor,packed)}!=Some(0){return Some(false)}
 unsafe{action::start_weapon_state(actor)};
 STATE.with(|s|{
  s.runs[m.index()]=Some(Run{scope,member:m,packed,previous:0.,struck:false,synced:false});
  s.pending[m.index()]=None;
 });
 // Crucial: even peer entry with valid native motion never makes a pulse.
 Some(true)
}
fn active_hunter(r:Run)->Option<Hunter<'static>>{
 let h=unsafe{Hunter::from_raw(r.member.actor)}?;
 (scope()==Some(r.scope)&&r.member.current()&&valid_hunter(r.member)&&h.current_action()==(16,MODE.slot)&&
   h.character().packed_motion()==r.packed&&unsafe{MOTIONS.group(r.member.actor,r.packed)}==Some(0)).then_some(h)
}
fn controlling(scope:Scope)->Option<u8>{
 let Scene::Quest(q)=Scene::current()?else{return None};
 let m=q.find_spawn(scope.spawn)?;
 (m.locally_owned()&&m.area()==1&&m.health().0>0).then(||m.network_controller()).flatten()
}
fn present_and_queue(r:Run,h:Hunter<'_>){
 // Presentation and authoritative battle commit are separate real owners.
 let visual=crate::deck_gong_slot::start_network(r.scope,r.member);
 if visual{
   let _=crate::deck_scene_audio::gong_cue(h,39,[7585.,93.,10455.]);
   let _=crate::deck_scene_audio::gong_cue(h,14,[7975.7,526.9,10554.6]);
 }
 if let Some(controller)=controlling(r.scope){
  STATE.with(|s|{
   s.serial=s.serial.wrapping_add(1).max(1);
   s.pending[r.member.index()]=Some(Receipt{scope:r.scope,member:r.member,controller,serial:s.serial});
  });
 }
}
pub(super) fn update(actor:u32)->Option<u32>{
 let r=current(actor)?;
 let Some(h)=active_hunter(r)else{return Some(controller::FINISH)};
 let q=h.character().motion_frame();
 if !q.frame.is_finite()||!q.next.is_finite()||!q.end.is_finite()||q.frame<r.previous||q.next<q.frame||q.end<STRIKE||q.end>SOURCE_LEN+1.{return Some(controller::FINISH)}
 let local=r.member.role==Role::Player;
 let hit=local&&!r.struck&&r.previous<=STRIKE&&q.frame>=STRIKE;
 STATE.with(|s|if let Some(p)=s.runs[r.member.index()].as_mut().filter(|p|p.member==r.member&&p.scope==r.scope){p.previous=q.frame;p.struck|=hit;});
 if hit{
  if deck_gong::station(h){present_and_queue(r,h);}else{return Some(controller::FINISH)}
 }
 if local&&(hit||r.struck&&!r.synced)&&unsafe{MODE.sync(actor,2)}{
   STATE.with(|s|if let Some(p)=s.runs[r.member.index()].as_mut().filter(|p|p.member==r.member){p.synced=true;});
 }
 Some(if q.complete(){controller::FINISH}else{0})
}
/// Team HCM1 accepted a newer value from this actual remote player's live
/// native mode. Only value2 = sender actually crossed its source F48.
pub(super) fn receive(actor:u32,value:u16){
 if value!=2{return}
 let Some(r)=current(actor).filter(|r|r.member.role==Role::Remote&&!r.struck)else{return};
 let Some(h)=active_hunter(r).filter(|h|deck_gong::station(*h))else{return};
 let accepted=STATE.with(|s|{
  let Some(p)=s.runs[r.member.index()].as_mut().filter(|p|p.member==r.member&&p.scope==r.scope&&!p.struck)else{return false};
  p.struck=true;true
 });
 if accepted{present_and_queue(r,h)}
}
pub(super) fn pulse_scope(ctx:&MonsterContext<'_>,lease:u32,e:Receipt)->bool{
 scope()==Some(e.scope)&&ctx.spawn()==e.scope.spawn&&ctx.network_controller()==Some(e.controller)&&
 native::facility_authority(ctx,lease,e.scope.quest,e.scope.descriptor)
}
/// Real monster AI controller alone consumes one accepted F48 receipt, earliest
/// receive order on this authority. All other simultaneous requests retire.
pub(super) fn take_authority(ctx:&MonsterContext<'_>,lease:u32)->Option<Receipt>{
 if !ctx.locally_owned(){return None}
 let Some(scope)=scope()else{return None};
 if !native::facility_authority(ctx,lease,scope.quest,scope.descriptor)||ctx.spawn()!=scope.spawn{return None}
 let controller=ctx.network_controller()?;
 let pending=STATE.with(|s|core::mem::take(&mut s.pending));
 pending.into_iter().flatten().filter(|e|e.scope==scope&&e.controller==controller&&valid_hunter(e.member)).min_by_key(|e|e.serial)
}
pub(super) fn exit(actor:u32){
 STATE.with(|s|for item in &mut s.runs{if item.is_some_and(|r|r.member.actor==actor){*item=None}});
}
pub(super) fn leave_deck(){STATE.with(|s|{s.runs=[None;4];s.pending=[None;4];})}
pub(super) fn destroy(){STATE.with(|s|*s=EMPTY)}

pub(super) fn checkpoint_idle()->bool{STATE.with(|s|s.serial==0&&s.runs.iter().all(Option::is_none)&&s.pending.iter().all(Option::is_none))}


pub(super) fn settled_checkpoint()->Option<u32>{STATE.with(|s|(s.runs.iter().all(Option::is_none)&&s.pending.iter().all(Option::is_none)).then_some(s.serial))}
pub(super) fn settled_resume(serial:u32)->bool{STATE.with(|s|{if s.runs.iter().any(Option::is_some)||s.pending.iter().any(Option::is_some){return false}s.serial=s.serial.max(serial);true})}


impl Scope{pub(super) fn same_run(self,other:Self)->bool{(self.quest,self.descriptor,self.number,self.spawn)==(other.quest,other.descriptor,other.number,other.spawn)}}
