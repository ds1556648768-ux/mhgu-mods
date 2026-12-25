//! Original HD source 4:6 on the Shantien deck, not generic GU reactions.
use core::ptr::write_volatile;
use mhgu_sdk::{monster::{ActionId,TransitionMode,context::MonsterContext},sync::Shared};
use crate::{rd,runtime,stagger::{self,Stagger}};
const SOURCE_DECK:u32=343;
#[derive(Clone,Copy)]
struct Scope{room:u8,lease:u32,head:u8,flight:Option<Descent>,stagger:Option<Stagger>,failed:Option<(u32,u32,u32)>}
#[derive(Clone,Copy)]
struct Descent{owner:u32,epoch:u32,status:u32,f:f32,initial_y:f32,yaw:u16,touch:Option<Touch>}
#[derive(Clone,Copy)]
struct Touch{position:[f32;3],status:u32,attempts:u8,ground:bool}
const CONTACT_ATTEMPTS:u8=3; // native receipt retries, never extend the clip clock
const EMPTY:Scope=Scope{room:255,lease:0,head:0,flight:None,stagger:None,failed:None};
static STATE:Shared<Scope>=Shared::new(EMPTY);
pub(super) fn reset(){STATE.with(|s|*s=EMPTY);}
pub(super) fn select_profile(source:u32,room:u32)->bool{
 if source!=SOURCE_DECK||room>=255{return false}
 STATE.with(|s|*s=Scope{room:room as u8,..EMPTY});true
}
pub(super) fn bind(ctx:&MonsterContext<'_>,lease:u32){
 STATE.with(|s|if s.room==ctx.character().area(){s.lease=lease;s.head=ctx.part_break_state(0);});
}
pub(super) fn in_box(p:[f32;3])->bool{crate::ds_sdk::arena::inside_xz(p,crate::action_batch::DECK_BOUNDS,0.)}
pub(super) fn floor(ctx:&MonsterContext<'_>,[x,y,z]:[f32;3])->Option<f32>{
 if ![x,y,z].into_iter().all(f32::is_finite){return None}
 let hit=mhgu_sdk::stage::trace_segment(ctx.character().area(),
     [x,y+1200.,z],[x,y-1800.,z],1,0x02000000)?;
 hit.position[1].is_finite().then_some(hit.position[1])
}
/// Shared landing/stagger admission. CommonLarge may report either native
/// neutral driver slot after a successful Interrupt (verified same_driver).
/// Preserve real request and clip acceptance; do not interpret a failed
/// request as a successful reaction.
pub(super) fn admit_neutral(ctx:&mut MonsterContext<'_>)->bool{
 let neutral=ActionId::new(0,0);
 let accepted=ctx.request_action(neutral,TransitionMode::Interrupt);
 let actual=ctx.current_action();
 let live=accepted&&crate::native::same_driver(actual,neutral);
 if accepted&&!live{
   forge::log::prelude::warn!("T156 R66 landing neutral request mismatch actual={}:{}",actual.group,actual.slot);
 }
 live
}
pub(super) fn reaction(ctx:&mut MonsterContext<'_>,a:ActionId,lease:u32){
 let actor=ctx.actor_address();
 let st=unsafe{rd::<u32>(actor+0x1428)};
 let room=ctx.character().area();
 let count=ctx.part_break_state(0);
 let (prior,planned)=STATE.with(|s|{
  if s.lease!=lease||s.room!=room||lease==0{return (0,false)}
  s.flight=None;
  s.stagger=None;s.failed=None;
  let prior=s.head;
  if count!=prior{s.head=count;}
  (prior,true)
 });
 if !planned||st==0||a.slot!=8||count!=prior.saturating_add(1)||count>2||ctx.break_reaction_part()!=0||
    unsafe{rd::<u8>(st+442)}!=1||crate::native::source_phase(actor,lease,st)!=Some(1){return}
 // Native GU has just completed its own accepted head stagger and refilled
 // the authored rank-0 base (500). Preserve original FZ growth on that
 // one refill, not an arbitrary counter or every later in-flight hit.
 let remaining=(st+958) as *mut u16;
 // A quest-scaled refill still owns its accepted stagger animation.
 // Only the unchanged base value qualifies for the original growth write.
 if unsafe{rd::<u16>(st+958)}==500{
   unsafe{write_volatile(remaining,500*(u16::from(count)+1))};
 }
 let pos=ctx.simulation_position();
 if count==1||!in_box(pos){
   let trace=stagger::arm(ctx,lease,pos);
   STATE.with(|s|s.stagger=trace);
   return
 }
 if floor(ctx,pos).is_none()||!runtime::descent_shape(actor){return}
 if !admit_neutral(ctx){return}
 ctx.play_clip(152,0);
 if ctx.character().packed_motion()!=152{return}
 let trace=Descent{owner:actor,epoch:lease,status:unsafe{rd::<u32>(actor+0x1428)},f:0.,initial_y:pos[1],yaw:ctx.yaw(),touch:None};
 STATE.with(|s|{s.flight=Some(trace);s.failed=None});
}
/// Keep the original observed M152 edge armed only while this exact
/// descent's real floor contact is awaiting the native ground/M153 commit.
pub(super) fn awaiting_ground_commit(owner:u32,lease:u32)->bool{
 STATE.with(|s|s.flight.is_some_and(|d|d.owner==owner&&d.epoch==lease&&d.f>=84.&&d.touch.is_some()))
}
fn clear_descent(d:&Descent){STATE.with(|s|if s.flight.is_some_and(|x|(x.owner,x.epoch)==(d.owner,d.epoch)){s.flight=None;})}
/// The SDK reports the requested move mode, not the game-side committed mode.
/// Require the same actual status and mode before any ground/air continuation.
pub(super) fn native_mode_transition(ctx:&mut MonsterContext<'_>,status:u32,flying:bool)->bool{
 if status==0||unsafe{rd::<u32>(ctx.actor_address()+0x1428)}!=status||!ctx.locally_owned(){return false}
 if !ctx.set_flying(flying){return false}
 (unsafe{rd::<u32>(ctx.actor_address()+0x1428)})==status&&unsafe{rd::<u8>(status+442)}==u8::from(flying)
}
/// Failed facility requests return through a real stock mode and live source
/// clip; unrelated accepted actions are never displaced.
pub(super) fn return_to_native_mode(ctx:&mut MonsterContext<'_>,lease:u32,status:u32,owned:&[u16])->bool{
 let a=ctx.actor_address();
 if status==0||!ctx.locally_owned()||ctx.roster_slot().is_none()||
    !profile(ctx,lease)||unsafe{rd::<u32>(a+0x1428)}!=status||
    !crate::native::same_driver(ctx.current_action(),ActionId::new(0,0))||
    !owned.contains(&ctx.character().packed_motion()){return false}
 let mode=unsafe{rd::<u8>(status+442)};
 if !matches!(mode,0|1){return false}
 let clip=if mode==0{1}else{11};
 let bank=unsafe{rd::<u32>(a+0xf04)};
 let mut accepted=false;
 if unsafe{runtime::recovery::clip_shape(bank,clip.into(),if mode==0{58}else{57},if mode==0{301}else{295})}{
   ctx.play_clip(clip,0);
   accepted=ctx.character().packed_motion()==clip;
 }
 #[cfg(feature="formal-original-deck")]
 crate::native::queue_deck(ctx);
 accepted
}
fn resume_after_failed_descent(ctx:&mut MonsterContext<'_>,d:&Descent,why:&'static str){
 clear_descent(d);
 // No write after a changed owner, status, native driver or different clip.
 if ctx.actor_address()!=d.owner||!profile(ctx,d.epoch)||!ctx.locally_owned()||
    ctx.roster_slot().is_none()||!crate::native::same_driver(ctx.current_action(),ActionId::new(0,0))||
    !matches!(ctx.character().packed_motion(),152|153){return}
 let st=unsafe{rd::<u32>(d.owner+0x1428)};
 if st==0||st!=d.status{return}
 let mode=unsafe{rd::<u8>(st+442)};
 if !matches!(mode,0|1)||d.touch.is_some_and(|x|x.ground&&mode!=0){return}
 unsafe{runtime::shantien_observed_cancel(d.owner,d.epoch)};
 let accepted=return_to_native_mode(ctx,d.epoch,st,&[152,153]);
 // This flag permits only the existing native selector to consume a genuine
 // failed, orphaned descent if the return clip itself was refused. No fake
 // touchdown, no synthetic reaction or new behavior table.
 STATE.with(|s|s.failed=(!accepted).then_some((d.owner,d.epoch,d.status)));
 forge::log::prelude::warn!("T156 R71 descent retired reason={} native_mode={} source_return={}",why,mode,accepted);
}
#[cfg(feature="formal-original-deck")]
pub(super) fn retired_orphan(ctx:&MonsterContext<'_>,lease:u32)->bool{
 let Some((a,e,st))=STATE.with(|s|s.failed)else{return false};
 let valid=a==ctx.actor_address()&&e==lease&&st!=0&&unsafe{rd::<u32>(a+0x1428)}==st&&
    matches!(unsafe{rd::<u8>(st+442)},0|1)&&matches!(ctx.character().packed_motion(),152|153)&&
    crate::native::same_driver(ctx.current_action(),ActionId::new(0,0))&&profile(ctx,lease)&&ctx.locally_owned();
 if !valid{STATE.with(|s|s.failed=None)}
 valid
}
fn commit_touch(ctx:&mut MonsterContext<'_>,lease:u32,mut d:Descent)->bool{
 let Some(mut contact)=d.touch else{return false};
 let actor=ctx.actor_address();
 if actor!=d.owner||lease!=d.epoch||!ctx.locally_owned(){clear_descent(&d);return false}
 // Only at real source contact, never a timer-only ground transition.
 let st=unsafe{rd::<u32>(actor+0x1428)};
 let mode=if st==0{255}else{unsafe{rd::<u8>(st+442)}};
 let Some(slot)=ctx.roster_slot()else{resume_after_failed_descent(ctx,&d,"roster lost");return false};
 if st!=d.status||st!=contact.status||!matches!(mode,0|1)||contact.ground&&mode!=0{
   clear_descent(&d);unsafe{runtime::shantien_observed_cancel(actor,lease)};
   forge::log::prelude::warn!("T156 R67 touchdown owner changed, relinquished without native write");return false
 }
 if contact.attempts>=CONTACT_ATTEMPTS{resume_after_failed_descent(ctx,&d,"native receipt timeout");return false}
 contact.attempts+=1;
 if !contact.ground {
   if !native_mode_transition(ctx,st,false){
      d.touch=Some(contact);STATE.with(|s|s.flight=Some(d));return false
   }
   let actual=unsafe{rd::<u32>(actor+0x1428)};
   if actual!=st||unsafe{rd::<u8>(actual+442)}!=0{
      d.touch=Some(contact);STATE.with(|s|s.flight=Some(d));return false
   }
   // BC8B0 resets native collision position; the original floor cast for
   // the real M152 endpoint remains authoritative for this one commit.
   ctx.set_motion_position(contact.position);contact.ground=true;
 }
 d.touch=Some(contact);STATE.with(|s|s.flight=Some(d));
 ctx.play_clip(153,0);
 if ctx.character().packed_motion()!=153{
   if ctx.character().packed_motion()!=152{resume_after_failed_descent(ctx,&d,"native clip replaced");}
   return false
 }
 // At the real accepted clip boundary, consume the existing observer's
 // same-owner/native-roster edge before dropping the descent owner. No
 // synthetic recovery serial, no separate scheduler, no retry of a running
 // M153 if the original start receipt was refused.
 let ok=unsafe{runtime::shantien_observed_step(actor,lease,slot as u32)}==1;
 if !ok{
   resume_after_failed_descent(ctx,&d,"M153 recovery start refused");
   return false
 }
 clear_descent(&d);
 forge::log::prelude::info!("T156 R67 real touchdown committed clip153 owner={} lease={} attempt={}",actor,lease,contact.attempts);
 true
}
pub(super) fn step(ctx:&mut MonsterContext<'_>,lease:u32)->bool{
 let Some(mut d)=STATE.with(|s|s.flight) else{return false};
 let c=ctx.character();
 if d.owner!=ctx.actor_address()||d.epoch!=lease||!profile(ctx,lease)||c.packed_motion()!=152||
    !crate::native::same_driver(ctx.current_action(),ActionId::new(0,0))||
    unsafe{rd::<u32>(ctx.actor_address()+0x1428)}!=d.status{
    clear_descent(&d);return false
 }
 if ctx.yaw()!=d.yaw||!runtime::descent_shape(ctx.actor_address()){
   resume_after_failed_descent(ctx,&d,"descent yaw or motion bank changed");return false
 }
 let clocks=c.motion_frame();
 let dt=c.scene_frames();
 if !clocks.frame.is_finite()||!clocks.next.is_finite()||clocks.next<clocks.frame||clocks.next<d.f||!dt.is_finite(){
   resume_after_failed_descent(ctx,&d,"native descent clock invalid");return false
 }
 if dt<=0.{return false}
 let n=clocks.next.min(104.);
 if d.touch.is_some(){return commit_touch(ctx,lease,d)}
 // On every crossed authored interval, X/Z comes from the captured native
 // (152) actor root curve. Original 4:6 vertical speed starts -50, then
 // decreases another 10 per unit source tick.
 let k=libm::floorf(n);
 let fall=50.*n+5.*k*(k-1.)+10.*k*(n-k);
 if n>d.f {
   let at=ctx.simulation_position();
   unsafe{runtime::descent_root(ctx.actor_address(),d.f,n,d.yaw)};
   let mut pos=ctx.simulation_position();
   let Some(y_ground)=floor(ctx,pos) else {
      ctx.set_motion_position(at);resume_after_failed_descent(ctx,&d,"actual deck floor missing before touchdown");return false
   };
   let y=(d.initial_y-fall).max(y_ground);
   pos[1]=y;ctx.set_motion_position(pos);
   d.f=n;
   if n>=84.&&y<=y_ground {
     d.touch=Some(Touch{position:pos,status:unsafe{rd::<u32>(d.owner+0x1428)},attempts:0,ground:false});
     STATE.with(|s|s.flight=Some(d));
     return commit_touch(ctx,lease,d)
   }
   STATE.with(|s|s.flight=Some(d));
 }
 // A truly completed source descent without real contact is a failure, not
 // a successful knockdown. Never leave 152 excluded from natural selection.
 if clocks.ended&&n>=104.{resume_after_failed_descent(ctx,&d,"source descent completed without contact");}
 false
}

pub(super) fn profile(ctx:&MonsterContext<'_>,lease:u32)->bool{
 STATE.with(|s|s.lease==lease&&lease!=0&&s.room==ctx.character().area())
}

pub(super) fn stagger_running(lease:u32)->bool{
 STATE.with(|s|s.stagger.is_some_and(|x|x.lease==lease))
}
/// handled, accepted original return to 2:2 / M11.
pub(super) fn stagger_step(ctx:&mut MonsterContext<'_>,lease:u32)->(bool,bool){
 let Some(mut d)=STATE.with(|s|s.stagger) else{return (false,false)};
 let handled=d.lease==lease&&d.step(ctx);
 let active=handled&&d.active();
 STATE.with(|s|s.stagger=active.then_some(d));
 (handled,handled&&!active)
}

pub(super) fn profile_scope(room:u8,lease:u32)->bool{STATE.with(|s|s.lease==lease&&lease!=0&&s.room==room)}

pub(super) fn busy(lease:u32)->bool {
 STATE.with(|s|s.lease==lease&&(s.flight.is_some()||s.stagger.is_some()))
}

/// Source gong hit reaction4:5/4:23 share the already verified stagger
/// and descent/recovery chains; no part-break counters are touched.
#[cfg(feature="formal-original-deck")]
pub(super) fn gong_start(ctx:&mut MonsterContext<'_>,lease:u32,inner:bool)->Result<(),&'static str>{
 if !profile(ctx,lease){return Err("source_deck_not_bound")}
 if busy(lease){return Err("prior_landing_owner")}
 let pos=ctx.simulation_position();let actor=ctx.actor_address();
 if !pos.into_iter().all(f32::is_finite){return Err("invalid_pose")}
 if !inner{
    if !runtime::stagger_shape(actor){return Err("M92/M11_bank")}
    let trace=stagger::arm(ctx,lease,pos).ok_or("M92_action_or_clip_refused")?;
    STATE.with(|s|s.stagger=Some(trace));
    return Ok(())
 }
 if floor(ctx,pos).is_none(){return Err("actual_deck_floor_missing")}
 if !runtime::descent_shape(actor){return Err("M152/153/63/64_bank")}
 if !admit_neutral(ctx){return Err("M152_action_refused")}
 ctx.play_clip(152,0);
 if ctx.character().packed_motion()!=152{return Err("M152_clip_refused")}
 STATE.with(|s|{s.flight=Some(Descent{owner:actor,epoch:lease,status:unsafe{rd::<u32>(actor+0x1428)},f:0.,initial_y:pos[1],yaw:ctx.yaw(),touch:None});s.failed=None});
 Ok(())
}
