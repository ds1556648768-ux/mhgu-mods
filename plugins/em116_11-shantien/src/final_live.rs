//! Original 23585d0 6:3 source movie/terminal gate. No guessed door or
//! synthetic placement is installed while the event route is missing.
use mhgu_sdk::{geometry::Angle,monster::{ActionId,TransitionMode,context::MonsterContext},
               service::on_game_thread,sync::Shared};
use crate::{binder_camera,handoff::{self,AuditScope},landing,midphase_core,native,rd,runtime,SESSION_MAGIC};

const FILM_TICKS:f32=501.;
use crate::stage_transition::{Identity,Receipt,ROUTE,Transfer};
const CLIP:u16=ROUTE.terminal;
const LAST_FRAME:f32=1001.;
// Initial native clip acceptance can be published on a later scene tick.
const START_WINDOW:f32=12.;
const START_NEAR:f32=4.;
// Host retry pacing only. The original threshold, animation and event authorization are unchanged.
const RETRY_INTERVAL:f32=120.;
const START:[f32;3]=[7990.,0.,8750.];
const NEUTRAL:ActionId=ActionId::new(0,0);
#[derive(Clone,Copy)]
struct State{
 transfer:Transfer,#[cfg(feature="formal-original-deck")] adopted:Option<crate::collapse_network::Arrival>,#[cfg(feature="formal-original-deck")] adopted_final:bool,#[cfg(feature="formal-original-deck")] terminal_residue:Option<[u16;2]>,start:Option<AuditScope>,start_wait:f32,start_tries:u8,
 actor:u32,lease:u32,bank:u32,motion_status:u32,id:Option<AuditScope>,paused:Option<AuditScope>,
 film:f32,pose:f32,report:u8,terminal:bool,advanced:bool,collapse_fx_seen:bool,wait:f32,attempts:u8,
 #[cfg(feature="original-collapse-development")]
 voice_until:f32,
}
const EMPTY:State=State{transfer:Transfer::EMPTY,#[cfg(feature="formal-original-deck")] adopted:None,#[cfg(feature="formal-original-deck")] adopted_final:false,#[cfg(feature="formal-original-deck")] terminal_residue:None,start:None,start_wait:0.,start_tries:0,actor:0,lease:0,bank:0,motion_status:0,id:None,paused:None,
 film:0.,pose:0.,report:0,terminal:false,advanced:false,collapse_fx_seen:false,wait:0.,attempts:0,
 #[cfg(feature="original-collapse-development")]
 voice_until:0.,
};
static STATE:Shared<State>=Shared::new(EMPTY);
fn get()->State{STATE.with(|s|*s)}
fn save(s:State){STATE.with(|out|*out=s);}

pub(super) fn running(actor:u32,lease:u32)->bool{
 let s=get();(s.actor,s.lease)==(actor,lease)&&(s.id.is_some()||s.start.is_some())
}
pub(super) fn camera_sample(hunter:u32)->Option<(usize,usize)>{
 let s=get();
 let id=s.id?;
 if s.film>=FILM_TICKS|| hunter!=id.hunter || handoff::original_route(s.actor)!=Some(id){return None}
 Some((3,s.film as usize))
}
pub(super) fn reset(){crate::crash_route::release();save(EMPTY);}
pub(super) fn interrupted(ctx:&mut MonsterContext<'_>,lease:u32){
 let s=get();
 if (s.actor,s.lease)==(ctx.actor_address(),lease)&&(s.id.is_some()||s.start.is_some()){
  ctx.set_motion_speed(1.);
  save(State{id:None,start:None,paused:s.id.or(s.paused),report:6,..s});
 }
}
pub(super) fn tick(ctx:&mut MonsterContext<'_>,action:ActionId,lease:u32)->bool{
 let actor=ctx.actor_address();
 let mut s=get();
 if (s.actor,s.lease)!=(actor,lease){s=State{actor,lease,..EMPTY}}
 if s.terminal {return false}
 let st=unsafe{rd::<u32>(actor+0x1428)};
 let bank=unsafe{rd::<u32>(actor+0xf04)};
 if st==0||bank==0||!landing::profile(ctx,lease)||!ctx.locally_owned(){
  interrupted(ctx,lease);return false
 }
 let Some(phase)=native::source_phase(actor,lease,st)else{return false};
 if let Some(start)=s.start{
   // A queued request may not publish its native track in this callback.
   // Once issued, neither reissue nor accept under a different owner.
   let c=ctx.character();
   let pose=c.motion_frame();
   let dt=c.scene_frames();
   if s.bank!=bank||s.motion_status!=st||handoff::original_route(actor)!=Some(start)||
      !native::same_driver(ctx.current_action(),NEUTRAL)||s.paused.is_some()&&phase!=ROUTE.next_phase||
      s.paused.is_none()&&phase!=ROUTE.phase||!dt.is_finite()||dt<0.{
      interrupted(ctx,lease);return false
   }
   if c.packed_motion()==CLIP&&!pose.ended&&(0. ..=START_NEAR).contains(&pose.frame)&&
      (pose.frame..LAST_FRAME).contains(&pose.next){
     let restart=s.paused.is_some();
     if !restart&&!native::accept_source_entry(ctx,lease,st,native::SourceEntry::Collapse40){
       interrupted(ctx,lease);return false
     }
     let (hp,_)=ctx.health();
     forge::log::prelude::info!("T156 R49 collapse start hp={} restart={}",hp,restart);
     crate::midphase_live::cancel(ctx,lease);
     ctx.set_yaw(Angle::from_units(0));
     ctx.set_motion_position(START);
     ctx.set_motion_speed(2.);
     #[cfg(feature="original-collapse-development")]
     if !restart{crate::ambient_music::accepted(actor,lease,u32::from(ROUTE.next_phase));}
     s.paused=None;s.start=None;s.pose=pose.frame;s.film=0.;s.wait=0.;s.attempts=0;
     s.advanced=false;s.collapse_fx_seen=false;s.id=Some(start);s.report=3;
     #[cfg(feature="original-collapse-development")]
     {s.voice_until=0.;}
     save(s);return true
   }
   s.start_wait=(s.start_wait+dt.min(2.)).min(START_WINDOW);
   if s.start_wait<START_WINDOW{save(s);return true}
   s.start=None;s.report=14;
   forge::log::prelude::warn!("T156 R64 collapse start unacknowledged actor={} lease={} attempt={} motion={} frame={}",actor,lease,s.start_tries,c.packed_motion(),pose.frame);
   save(s);return false
 }
 if s.id.is_none(){
  let (hp,max)=ctx.health();
  // Collapse commits the phase on clip entry. A reaction can steal the
  // clip before the terminal event, but cannot undo that commitment.
  let restart=s.paused.is_some();
  if restart {
    if phase!=ROUTE.next_phase||st!=s.motion_status||bank!=s.bank||hp==0||hp>max||
       !native::same_driver(action,NEUTRAL)||ctx.current_action()!=action{return false}
  }else if !ROUTE.eligible(phase,hp,max,ctx.character().area())||
     midphase_core::target_phase(hp,max)!=Some(ROUTE.next_phase){return false}
  if action.group>=10||
     landing::busy(lease)||runtime::phase_lease_busy(actor,lease){return false}
  let previous=s.report;
  s.report=1;
  if !runtime::final_pose(bank){save(s);return false}
  s.report=7;
  if !crate::private_host::final_files_present(){save(s);return false}
  s.report=2;
  let Some(id)=handoff::original_route(actor)else{
    if previous!=2{handoff::trace_route(actor);}
    save(s);return false
  };
  s.report=11;
  if restart&&s.paused!=Some(id){return false}
  // Two unacknowledged native starts used to suppress this source event
  // forever, even after the right owner and native stage are ready again.
  // Re-arm only while all original admission and ownership gates still pass.
  if s.start_tries>=2{
    let dt=ctx.character().scene_frames();
    if !dt.is_finite()||dt<=0.{save(s);return false}
    s.wait=(s.wait+dt.min(2.)).min(RETRY_INTERVAL);
    if s.wait<RETRY_INTERVAL{save(s);return false}
    s.start_tries=0;s.wait=0.;
    forge::log::prelude::info!("T156 R64 collapse start retry rearmed actor={} lease={} phase={}",actor,lease,phase);
  }
  binder_camera::install();
  if !binder_camera::installed()||id.lease!=lease||
     !ctx.request_action(NEUTRAL,TransitionMode::Interrupt)||!native::same_driver(ctx.current_action(),NEUTRAL){
    save(s);return false
  }
  s.report=12;s.start=Some(id);s.start_wait=0.;s.start_tries+=1;s.wait=0.;
  s.bank=bank;s.motion_status=st;
  ctx.play_clip(CLIP,0);
  save(s);return true
 }
 let id=s.id.unwrap();
 let c=ctx.character();let pose=c.motion_frame();let dt=c.scene_frames();
 if phase!=ROUTE.next_phase||!native::same_driver(action,NEUTRAL)||actor!=id.actor||st!=s.motion_status||
    bank!=s.bank||handoff::original_route(actor)!=Some(id)||
    c.packed_motion()!=CLIP||!pose.frame.is_finite()||!pose.next.is_finite()||
    pose.frame<s.pose||!dt.is_finite()||dt<0.{
   interrupted(ctx,lease);return false
 }
 #[cfg(feature="original-collapse-development")]
 if dt>0.{crate::volcano_voice::tick(ctx,CLIP,&pose,&mut s.voice_until);}
 #[cfg(feature="formal-original-deck")]
 if dt>0.&&pose.blend<=0. {crate::world_child_fx::collapse_at_frame(ctx,lease,&mut s.collapse_fx_seen,pose.frame,pose.next);}
 if dt>0.&&pose.frame>s.pose&&pose.frame<LAST_FRAME&&!pose.ended{s.advanced=true;s.start_tries=0;}
 s.pose=pose.frame;s.film=(s.film+dt).min(FILM_TICKS);
 if pose.frame==LAST_FRAME&&pose.next==pose.frame&&pose.ended{
  // An immediate stale-terminal snapshot is not this playback's end.
  // Restore ordinary motion speed and allow the same committed phase
  // to restart through the existing identity-checked recovery path.
  if !s.advanced{interrupted(ctx,lease);return false}
  if s.attempts>0{
    s.wait=(s.wait+dt.min(2.)).min(RETRY_INTERVAL);
    if s.wait<RETRY_INTERVAL{save(s);return true}
  }
  #[cfg(feature="formal-original-deck")]
  if crate::quest_party::network_hunt().is_some()&&!crate::collapse_network::authority_ready(ctx,lease){
   save(s);return true
  }
  // Retry at most once per interval, and only a genuinely unsubmitted
  // request. handoff::request_original checks the current settled scene,
  // exact actor/hunter, live SIS and ended source motion again.
  let retry_cycle=s.attempts>=6;
  if retry_cycle{s.attempts=0;}
  s.attempts+=1;s.wait=0.;
  // The camera and animation have distinct clocks. Only the original
  // authored motion-end event is a GU scene request authorizer.
  // Commit the receipt only once GU has enqueued a scene. A refusal
  // leaves the original terminal pose eligible on the next live tick.
  let mut transfer=s.transfer;
  let mut request=handoff::Request::NotSubmitted;
  let accepted=transfer.submit(&ROUTE,identity(id),ctx.health(),ctx.character().area(),CLIP,
       pose.ended,||{
         request=handoff::request_original(id);
         matches!(request,handoff::Request::Accepted)
       });
  if matches!(request,handoff::Request::NotSubmitted){
    if s.report!=10{forge::log::prelude::info!("T156 R48 native transfer waiting");}
    s.report=if s.attempts>=6{13}else{10};
    if s.report==13{
     forge::log::prelude::warn!("T156 R64 terminal validated, native transfer still refused (6 spaced attempts; original request not submitted)");
     handoff::trace_route(actor);
    }else if retry_cycle{
     forge::log::prelude::info!("T156 R64 terminal retry cycle actor={} lease={}",actor,lease);
    }
    save(s);return true
  }
  // RetainFailed also consumed the scene request. Never send it twice.
  ctx.set_motion_speed(1.);
  s.transfer=transfer;s.terminal=true;s.id=None;
  s.report=if accepted{4}else{5};
  if !accepted{forge::log::prelude::warn!("T156 R64 transfer consumed without retain acknowledgement actor={} lease={}",actor,lease);}
  forge::log::prelude::info!("T156 R48 collapse submit accepted={} frame={} hp={}",accepted,pose.frame,ctx.health().0);
  save(s);return true
 }
 save(s);true
}
#[cfg(feature="original-collapse-development")]
pub(super) fn arrival(ctx:&MonsterContext<'_>,id:AuditScope)->bool{
 let mut s=get();
 if (s.actor,s.lease)!=(id.actor,id.lease)||id.phase!=3{return false}
 #[cfg(feature="formal-original-deck")]
 if s.adopted.is_some()||s.adopted_final{return ctx.locally_owned()&&ctx.character().area()==2&&ctx.in_active_area()}
 if s.transfer.receipt==Receipt::Arrived{return true}
 let st=unsafe{rd::<u32>(id.actor+0x1428)};
 if st==0{return false}
 // handoff phase 3 is emitted only after the real native loader has
 // settled; verify same instance and its preserved HP/phase separately.
 let Some(phase)=native::source_phase(id.actor,id.lease,st)else{return false};
 let ok=s.transfer.commit(&ROUTE,identity(id),ctx.health(),phase,
    ctx.character().area(),unsafe{rd(id.hunter+0x1054)},ctx.in_active_area());
 if ok{forge::log::prelude::info!("DS140 deck_arrival actor={} lease={}",id.actor,id.lease);s.report=8;
    #[cfg(feature="formal-original-deck")] crate::collapse_network::publish_arrived(ctx,id.lease);
 }else if s.transfer.receipt==Receipt::Rejected{s.report=9}
 save(s);ok
}
fn identity(id:AuditScope)->Identity{
 Identity{actor:id.actor,lease:id.lease,hunter:id.hunter,epoch:id.epoch}
}
#[unsafe(no_mangle)]
pub extern "C" fn shantien_final_source_status(abi:u32,actor:u32)->u32{
 if abi!=SESSION_MAGIC||actor==0||!on_game_thread(){return 0}
 let s=get();
 if actor!=s.actor{return 0}
 u32::from(s.report)
}

// Map 63 +0x30 changes at the terminal notice. Do not open the
// destination while GU still has an uncommitted stage request.
#[cfg(feature="formal-original-deck")]
pub(super) fn camp_exit(actor:u32,lease:u32)->Option<u8>{
 let s=get();
 if s.actor!=0&&(s.actor,s.lease)!=(actor,lease){return None}
 if (s.adopted.is_some()||s.adopted_final)&&s.terminal{return Some(ROUTE.to)}
 match s.transfer.receipt{
   Receipt::Idle if !s.terminal=>Some(ROUTE.from),
   Receipt::Arrived if s.terminal=>Some(ROUTE.to),
   _=>None,
 }
}


#[cfg(feature="formal-original-deck")]
pub(super) fn primary_voice_reserved(actor:u32,lease:u32,clip:u16)->bool{
 clip==CLIP&&running(actor,lease)
}


#[cfg(feature="formal-original-deck")]
pub(super) fn adopt_arrival(ctx:&MonsterContext<'_>,lease:u32,a:crate::collapse_network::Arrival)->bool{
 if !crate::collapse_network::matches_arrival(ctx,a,Some(lease)){return false}
 save(State{actor:ctx.actor_address(),lease,adopted:Some(a),terminal:true,report:8,..EMPTY});true
}
#[cfg(feature="formal-original-deck")]
pub(super) fn adopt_final(ctx:&MonsterContext<'_>,lease:u32,r:crate::volcano_checkpoint::Resume)->bool{
 if !crate::volcano_checkpoint::native_matches(ctx,r)||!handoff::owned_audit_scope(ctx.actor_address()).is_some_and(|id|id.phase==3&&id.lease==lease){return false}
 save(State{actor:ctx.actor_address(),lease,adopted_final:true,terminal:true,report:8,..EMPTY});true
}
#[cfg(feature="formal-original-deck")]
pub(super) fn adopted_residue(actor:u32,lease:u32)->Option<[u16;2]>{
 let s=get();if (s.actor,s.lease)!=(actor,lease){None}else{s.adopted.map(|a|a.residue).or(s.terminal_residue)}
}
#[cfg(not(feature="formal-original-deck"))]
pub(super) fn adopted_residue(_actor:u32,_lease:u32)->Option<[u16;2]>{None}

#[cfg(feature="formal-original-deck")]
pub(super) fn terminal_checkpoint(ctx:&MonsterContext<'_>,lease:u32)->Option<([u16;2],f32,u8,bool,f32)>{
 let s=get();let id=s.id?;let q=ctx.character().motion_frame();
 if (s.actor,s.lease)!=(ctx.actor_address(),lease)||s.terminal||s.start.is_some()||s.paused.is_some()||s.transfer.receipt!=Receipt::Idle||
    !s.advanced||s.pose!=LAST_FRAME||q.frame!=LAST_FRAME||q.next!=LAST_FRAME||!q.ended||ctx.character().packed_motion()!=CLIP||
    handoff::original_route(s.actor)!=Some(id)||s.film<FILM_TICKS||s.wait<0.||!s.wait.is_finite()||s.attempts>6{return None}
 let residue=s.terminal_residue.or_else(||crate::midphase_live::source_spawn_residue(s.actor,lease))?;
 if !s.voice_until.is_finite(){return None}Some((residue,s.wait,s.attempts,s.collapse_fx_seen,s.voice_until))
}
#[cfg(feature="formal-original-deck")]
pub(super) fn resume_terminal(ctx:&MonsterContext<'_>,lease:u32,residue:[u16;2],wait:f32,attempts:u8,collapse_fx_seen:bool,voice_until:f32)->bool{
 if !(0. ..=RETRY_INTERVAL).contains(&wait)||attempts>6||!(0. ..=LAST_FRAME+1.).contains(&voice_until){return false}
 let actor=ctx.actor_address();let Some(id)=handoff::original_route(actor)else{return false};
 let q=ctx.character().motion_frame();let st=unsafe{rd::<u32>(actor+0x1428)};let bank=unsafe{rd::<u32>(actor+0xf04)};
 if id.lease!=lease||st==0||bank==0||native::source_phase(actor,lease,st)!=Some(3)||ctx.character().packed_motion()!=CLIP||
    q.frame!=LAST_FRAME||q.next!=LAST_FRAME||!q.ended||!native::same_driver(ctx.current_action(),NEUTRAL){return false}
 save(State{actor,lease,bank,motion_status:st,id:Some(id),film:FILM_TICKS,pose:LAST_FRAME,advanced:true,collapse_fx_seen,
    report:10,wait,attempts,voice_until,terminal_residue:Some(residue),..EMPTY});true
}

#[cfg(feature="formal-original-deck")]
pub(super) fn movie_checkpoint(ctx:&MonsterContext<'_>,lease:u32)->Option<(f32,f32)>{
 let s=get();let id=s.id?;let q=ctx.character().motion_frame();
 ((s.actor,s.lease)==(ctx.actor_address(),lease)&&!s.terminal&&s.start.is_none()&&s.paused.is_none()&&
 handoff::original_route(s.actor)==Some(id)&&ctx.locally_owned()&&ctx.character().packed_motion()==CLIP&&q.frame==s.pose&&
 (0. ..FILM_TICKS).contains(&s.film)&&(0. ..=LAST_FRAME).contains(&s.pose)).then_some((s.film,s.pose))
}

#[cfg(feature="formal-original-deck")]
#[inline(never)]
pub(super) fn active_collapse_checkpoint(ctx:&MonsterContext<'_>,lease:u32)->Option<([u16;2],f32,f32,f32,bool,f32)>{
 let s=get();let id=s.id?;let q=ctx.character().motion_frame();
 if (s.actor,s.lease)!=(ctx.actor_address(),lease)||s.terminal||s.start.is_some()||s.paused.is_some()||
    s.transfer.receipt!=Receipt::Idle||!s.advanced||s.wait!=0.||s.attempts!=0||
    ctx.character().packed_motion()!=CLIP||q.frame!=s.pose||q.ended||q.blend!=0.||
    !(0. ..LAST_FRAME).contains(&q.frame)||!(q.frame..=LAST_FRAME).contains(&q.next)||
    !(0. ..FILM_TICKS).contains(&s.film)||!(0. ..=LAST_FRAME+1.).contains(&s.voice_until)||
    handoff::original_route(s.actor)!=Some(id){return None}
 let residue=s.terminal_residue.or_else(||crate::midphase_live::source_spawn_residue(s.actor,lease))?;
 Some((residue,s.film,q.frame,q.next,s.collapse_fx_seen,s.voice_until))
}
#[cfg(feature="formal-original-deck")]
#[inline(never)]
pub(super) fn resume_active_collapse(ctx:&mut MonsterContext<'_>,lease:u32,r:crate::collapse_checkpoint::Resume)->bool{
 let actor=ctx.actor_address();let Some(id)=handoff::original_route(actor)else{return false};
 let q=ctx.character().motion_frame();let st=unsafe{rd::<u32>(actor+0x1428)};let bank=unsafe{rd::<u32>(actor+0xf04)};
 if id.lease!=lease||st==0||bank==0||native::source_phase(actor,lease,st)!=Some(3)||!ctx.locally_owned()||
    ctx.character().packed_motion()!=CLIP||q.ended||q.blend!=0.||q.frame!=r.pose||q.next!=r.next||
    !(0. ..LAST_FRAME).contains(&r.pose)||!(r.pose..=LAST_FRAME).contains(&r.next)||
    !(0. ..FILM_TICKS).contains(&r.film)||!(0. ..=LAST_FRAME+1.).contains(&r.voice)||
    !native::same_driver(ctx.current_action(),NEUTRAL){return false}
 // Original accepted M160 source enters rate2; retain that rate but do not
 // issue a new action or reset position/camera/event clock.
 ctx.set_motion_speed(2.);
 binder_camera::install();
 save(State{actor,lease,bank,motion_status:st,id:Some(id),film:r.film,pose:r.pose,advanced:true,
    collapse_fx_seen:r.fx_seen,report:3,voice_until:r.voice,terminal_residue:Some(r.residue),..EMPTY});
 true
}
