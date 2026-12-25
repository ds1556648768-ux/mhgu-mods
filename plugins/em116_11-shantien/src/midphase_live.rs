//! Single-owner 60% source movement. No clip/hit substitution.
use mhgu_sdk::{geometry::{Angle,world_offset},monster::{ActionId,TransitionMode,context::MonsterContext},sync::Shared};
use crate::{landing,midphase_core as m,midphase_patrol::Patrol,midphase_successors as successors,native,rd,runtime,SESSION_MAGIC};
use m::{Cue,Path};
use crate::{air_courage,flight_contact::Contact,midphase_sweep::{Sweep,Cue as SweepCue}};

#[derive(Clone,Copy)]
struct Stage {
 actor:u32,lease:u32,status:u32,bank:u32,room:u8,clip:u16,path:Option<Path>,last:f32,
 ground:[f32;3],yaw:u16,finished:bool,reason:u8,quiet:f32,retries:u8,
 patrol:Option<Patrol>,sweep:Option<Sweep>,slot:u8,selector:u16,spawn_random:u16,
 nearby_done:bool,previous_cue:u8,last_cue:[u8;2],contact:Contact,
 authored_air:Option<[f32;3]>,
}
const EMPTY:Stage=Stage{actor:0,lease:0,status:0,bank:0,room:255,clip:u16::MAX,path:None,last:0.,
 ground:[0.;3],yaw:0,finished:false,reason:0,quiet:0.,retries:0,patrol:None,sweep:None,slot:40,
 selector:0,spawn_random:0,nearby_done:false,previous_cue:0,last_cue:[0;2],contact:Contact::EMPTY,authored_air:None};
static STATE:Shared<Stage>=Shared::new(EMPTY);
fn get()->Stage{STATE.with(|s|*s)}
fn save(s:Stage){STATE.with(|x|*x=s);}
impl Stage { fn moving(&self)->bool{self.path.is_some()||self.patrol.is_some()||self.sweep.is_some()} }
// If the earlier deck cycle needs C86, retain the same seed for
// the 60% formation and the final arena instead of drawing it twice.
#[cfg(feature="formal-original-deck")]
static EARLY:Shared<Option<(u32,u32,[u16;2])>>=Shared::new(None);
// Accepted 60% formation residue survives ordinary battle and control transfer.
#[cfg(feature="formal-original-deck")]
static COMMITTED:Shared<Option<(u32,u32,[u16;2])>>=Shared::new(None);
#[cfg(feature="formal-original-deck")]
pub(super) fn physical_seed(actor:u32,lease:u32)->[u16;2]{
 if let Some(pair)=source_spawn_residue(actor,lease){return pair}
 if let Some((a,l,pair))=EARLY.with(|x|*x)&&a==actor&&l==lease{return pair}
 let pair=runtime::source_phase_seed();
 EARLY.with(|x|*x=Some((actor,lease,pair)));pair
}
// GU clears the correction flags before the regular action callback.
// Scope the SDK's CommonLarge terrain policy to authored flight only.
#[cfg(feature="formal-original-deck")]
pub(super) fn install_flight(){
 use core::sync::atomic::{AtomicBool,Ordering};
 static INSTALLED:AtomicBool=AtomicBool::new(false);
 if !INSTALLED.swap(true,Ordering::AcqRel){
   let base=forge::mem::text_addr();
   forge::install_hook!(base,flight_terrain);
 }
}
#[cfg(feature="formal-original-deck")]
#[forge::hook(offset=0xa6298)]
unsafe fn flight_terrain(actor:u32)->u32{
 if mhgu_sdk::service::on_game_thread(){
   let s=get();
   if actor!=0&&s.actor==actor&&s.moving()&&s.clip!=151&&
      unsafe{rd::<u32>(actor+0x1428)}==s.status&&
      native::source_phase(actor,s.lease,s.status)==Some(2)&&
      let Some(mut ctx)=unsafe{MonsterContext::from_raw(actor)}&&
      ctx.character().area()==1&&ctx.in_active_area()&&ctx.locally_owned()&&
      ctx.health().0>0&&native::same_driver(ctx.current_action(),ActionId::new(0,0))&&
      ctx.character().packed_motion()==s.clip&&native::source_actor_scope(&ctx,s.lease){
     ctx.suppress_terrain_correction();
   }
 }
 original!(actor)
}
pub(super) fn reset(){
 #[cfg(feature="formal-original-deck")] {EARLY.with(|x|*x=None);COMMITTED.with(|x|*x=None);}
 save(EMPTY)
}
#[cfg(feature="original-collapse-development")]
pub(super) fn source_spawn_residue(actor:u32,lease:u32)->Option<[u16;2]>{
 let s=get();
 // A pending retry has no committed source seed.
 let state=(s.actor==actor&&s.lease==lease&&s.bank!=0&&s.clip!=u16::MAX).then_some([s.spawn_random,s.selector]);
 #[cfg(feature="formal-original-deck")]
 {state.or_else(||COMMITTED.with(|x|x.filter(|v|(v.0,v.1)==(actor,lease)).map(|v|v.2)))}
 #[cfg(not(feature="formal-original-deck"))]
 {state}
}
pub(super) fn running(actor:u32,lease:u32)->bool{
 let s=get();s.actor==actor&&s.lease==lease&&s.moving()
}
fn stop_at(mut s:Stage,ctx:&mut MonsterContext<'_>,why:u8){
 forge::log::prelude::info!("T156 R48 formation stopped slot={} clip={} reason={}",s.slot,s.clip,why);
 s.contact.close(ctx);s.path=None;s.patrol=None;s.sweep=None;s.finished=true;s.reason=why;s.quiet=0.;save(s)
}
#[cfg(feature="formal-original-deck")]
pub(super) fn pause_contact(ctx:&mut MonsterContext<'_>,lease:u32){
 let mut s=get();
 if s.actor==ctx.actor_address()&&s.lease==lease&&s.moving(){
   s.contact.release(ctx);
   save(s);
 }
}
pub(super) fn cancel(ctx:&mut MonsterContext<'_>,lease:u32){
 let s=get();
 if s.actor==ctx.actor_address()&&s.lease==lease&&s.moving(){stop_at(s,ctx,8);}
}
fn play(s:&mut Stage,ctx:&mut MonsterContext<'_>,clip:u16)->bool{
 if !runtime::midphase_pose(s.bank,clip){return false}
 s.contact.close(ctx);
 ctx.play_clip(clip,0);
 if ctx.character().packed_motion()!=clip{return false}
 s.clip=clip;s.last=0.;s.quiet=0.;true
}
fn air(s:&mut Stage,ctx:&mut MonsterContext<'_>)->bool{
 let Some(mut path)=s.path else{return false};
 let p=ctx.simulation_position();
 if !p.into_iter().all(f32::is_finite)||!ctx.set_flying(true){return false}
 // Original 10D11C57 sets mode, then 10D11E19 clamps the native world
 // Y and forward boundary. Never use hunter Z or a fake floor.
 let p=[p[0],0.,p[2].min(m::SOURCE_Z_MAX)];
 // 3:43 uses the source-selected hunter, independently of local camera/facility operation.
 let target=if s.slot==40 {m::ORIGINAL_TARGET}else{
  if !native::source_actor_scope(ctx,s.lease)||ctx.character().area()!=s.room{return false}
  if native::select_live_hunter(ctx).is_none(){return false}
  let Some(hunter)=native::selected_hunter(ctx)else{return false};
  let hunter_pos=unsafe{rd::<[f32;3]>(hunter+0x40)};
  let Some(l)=successors::orbit_40_to_43_target(s.slot,s.spawn_random,1,p,hunter_pos)else{return false};
  l
 };
 let delta=[target[0]-p[0],target[2]-p[2]];
 let dist=libm::hypotf(delta[0],delta[1]);
 let heading=runtime::heading(delta[0],delta[1]);
 if !path.set_air_target(heading,ctx.yaw(),dist){return false}
 let Cue::Play(clip)=path.air_enter(1.,0) else{return false}; // proven B20/B71 default pair
 if !play(s,ctx,clip){return false}
 ctx.suppress_terrain_correction();
 ctx.set_motion_pose(p,Angle::from_units(ctx.yaw()));
 s.authored_air=Some(p);s.path=Some(path);true
}
pub(super) fn tick(ctx:&mut MonsterContext<'_>,action:ActionId,lease:u32)->bool{
 let actor=ctx.actor_address();
 if !landing::profile(ctx,lease){cancel(ctx,lease);return false}
 let c=ctx.character();let room=c.area();let bank=unsafe{rd::<u32>(actor+0xf04)};
 let st=unsafe{rd::<u32>(actor+0x1428)};
 if st==0||bank==0{return false}
 let Some(phase)=native::source_phase(actor,lease,st)else{return false};
 let mode=unsafe{rd::<u8>(st+442)};
 let mut s=get();
 if (s.actor,s.lease)!=(actor,lease){s=Stage{actor,lease,status:st,bank,room,..EMPTY}}
 if s.finished{return false}
 // A rejected start holds no clip, contacts, seed or native phase. Its
 // old bank is not a lease on the next motion bank. Retry only the same
 // scoped, uncommitted transition; the full bank/HP/floor gates below
 // revalidate the live bank before the first action is requested.
 if s.reason==4&&!s.moving()&&s.clip==u16::MAX&&phase==1&&
    (s.status,s.room)==(st,room){s.bank=bank;}
 if (s.status,s.bank,s.room)!=(st,bank,room)||mode>1||!ctx.locally_owned()||
    action.group>=10 {if s.moving(){stop_at(s,ctx,8);}return false}
 if !s.moving(){
   let (hp,total)=ctx.health();
   let dt=c.scene_frames();
   if phase!=1||m::target_phase(hp,total).is_none_or(|p|p<2)||!dt.is_finite()||dt<=0.||
       runtime::phase_lease_busy(actor,lease)||landing::busy(lease)||!runtime::midphase_bank(bank) {
      return false
   }
   let at=ctx.simulation_position();
   if !at.into_iter().all(f32::is_finite)||mode==0&&landing::floor(ctx,at).is_none(){return false}
   let Some((path,cue))=Path::new(mode==1,0,ctx.yaw(),0.) else{return false};
   if !ctx.request_action(ActionId::new(0,0),TransitionMode::Interrupt)||
       ctx.current_action()!=ActionId::new(0,0){return false}
   s.path=Some(path);s.ground=at;s.yaw=ctx.yaw();
   let ok=match cue {Cue::Play(clip)=>play(&mut s,ctx,clip),Cue::AirEntry=>air(&mut s,ctx),_=>false};
   if !ok {
     // No source phase was granted. A rejected first clip is not an ended
     // phase; release its provisional contacts and retry only when the
     // same native phase and ownership requalify on an advancing tick.
     s.contact.close(ctx);
     save(Stage{actor,lease,status:st,bank,room,reason:4,..EMPTY});
     return false
   }
   // Only the accepted original takeoff/air entry can advance the phase.
   // Slot 40 first uses ORIGINAL_TARGET; do not spend its continuation seed on a rejection.
   if !native::accept_source_entry(ctx,lease,st,native::SourceEntry::Formation60){
     s.contact.close(ctx);return false
   }
   #[cfg(feature="formal-original-deck")]
   let pair=physical_seed(actor,lease);
   #[cfg(not(feature="formal-original-deck"))]
   let pair=runtime::source_phase_seed();
   [s.spawn_random,s.selector]=pair;
   #[cfg(feature="formal-original-deck")] COMMITTED.with(|x|*x=Some((actor,lease,pair)));
   #[cfg(feature="original-collapse-development")]
   crate::ambient_music::accepted(actor,lease,2);
   save(s);return true
 }
 #[cfg(feature="formal-original-deck")]
 let mode=if mode==0&&phase==2&&s.clip!=151&&native::same_driver(action,ActionId::new(0,0))&&
    ctx.character().packed_motion()==s.clip&&ctx.set_flying(true){
    // BC8B0 may reset an off-deck native floor to (0,0,0). This remains
   // the same authenticated original flight; restore only the last committed
   // source position, not an arbitrary anchor or fabricated deck ground.
   if let Some(pos)=s.authored_air {
     ctx.suppress_terrain_correction();
     ctx.set_motion_pose(pos,Angle::from_units(ctx.yaw()));
   }
   forge::log::prelude::info!("T156 R62 restored source flight clip={} pos={:?}",s.clip,ctx.simulation_position());
    unsafe{rd::<u8>(st+442)}
 }else{mode};
 let c=ctx.character();let q=c.motion_frame();let d= c.scene_frames();
 if phase!=2||!native::same_driver(action,ActionId::new(0,0))||c.packed_motion()!=s.clip||!d.is_finite()||
     !q.frame.is_finite()||!q.next.is_finite()||s.clip!=151&&mode!=1 {
   forge::log::prelude::info!("T156 R48 lost driver phase={} action={}:{} actual={} mode={} dt={}",phase,action.group,action.slot,c.packed_motion(),mode,d);
   stop_at(s,ctx,2);return false
 }
 if d<=0.{return true}
 let frame=q.frame;
 let previous=s.last;
 let wrap=matches!(s.clip,106|166)&&frame<previous&&q.restart==0.;
 if frame<s.last&&!wrap{stop_at(s,ctx,3);return false}
 let terminal=q.ended&&q.next==frame;
 // An unchanged nonterminal sample cannot advance the authored curve. Give
 // the native driver time to recover, then close only this formation lease.
 #[cfg(feature="formal-original-deck")]
 if frame==s.last&&!wrap&&(!terminal||match s.clip {
    151=>frame!=134.||unsafe{rd::<u8>(actor+0x4b8)}&4==0,
    165=>frame!=58.,168=>frame!=120.,171=>frame!=160.,_=>false,
 }) {
   s.quiet+=d.min(2.);
   if s.quiet>=60.{stop_at(s,ctx,9);return false}
 }else{s.quiet=0.;}
 let delta=if s.clip==151 {
   let final_sample=terminal&&frame==134.&&unsafe{rd::<u8>(actor+0x4b8)}&4!=0;
   let Some(p)=m::recorded_151_root(s.ground,s.yaw,frame,final_sample)else {stop_at(s,ctx,3);return false};
   ctx.set_motion_position(p);
   [0.;3]
 }else {
   let Some(delta)=m::source_local_delta(s.clip,s.last,frame,wrap)else{stop_at(s,ctx,3);return false};
   // In R61's actual ARC, 49/50/56/165/168/171 contain the converted
   // bone255 RootTranslation carrier. GU has already advanced it before
   // this post-update callback. Only 53/105/106/107/166 have that carrier
   // removed and require manual integration of their original MOT curves.
   let manual=matches!(s.clip,53|105|106|107|166);
   let at=ctx.simulation_position();
   let mut p=if manual{world_offset(at,Angle::from_units(ctx.yaw()),delta)}else{at};
   p[1]=0.;if s.sweep.is_none(){p[2]=p[2].min(m::SOURCE_Z_MAX)}
   #[cfg(feature="formal-original-deck")]
   {
     // Only the source curve advances the patrol, including over empty space.
     ctx.suppress_terrain_correction();
     ctx.set_motion_pose(p,Angle::from_units(ctx.yaw()));
   }
   #[cfg(not(feature="formal-original-deck"))]
   ctx.set_motion_position(p);
   s.authored_air=Some(p);
   delta
 };
 s.contact.sample(ctx,s.clip,frame,q.next,d);
 let advanced=frame>s.last||wrap;
 s.last=frame;
 let terminated=if s.clip==151{
  terminal&&frame==134.&&unsafe{rd::<u8>(actor+0x4b8)}&4!=0
 }else{terminal};
 if let Some(mut t)=s.sweep{
   let Some(cue)=t.next(s.clip,previous,frame,terminated,advanced,ctx.simulation_position(),ctx.yaw(),delta[2]) else{stop_at(s,ctx,3);return false};
   s.sweep=Some(t);
   match cue{
    SweepCue::Wait=>{},SweepCue::Facing(y)=>ctx.set_yaw(Angle::from_units(y)),
    SweepCue::Play(k)=>if !play(&mut s,ctx,k){stop_at(s,ctx,4);return false},
    SweepCue::Select=>return continue_source(s,ctx),
   }
   save(s);return true
 }
 // Only original 3:40-equivalent and 3:52 sections use the nearby cue.
 observe_nearby(&mut s,ctx);
 if matches!(s.slot,41..=43|52)&&let Some(hunter)=native::selected_hunter(ctx){
  if native::source_actor_scope(ctx,s.lease)&&ctx.character().area()==s.room{
   crate::flight_fx::burst(ctx,s.lease,hunter,ctx.simulation_position(),2200.,&mut s.selector);
  }
 }
 if let Some(mut p)=s.patrol{
   let Some(step)=p.step(s.clip,previous,frame,terminated,advanced,wrap,ctx.simulation_position(),ctx.yaw(),delta[2]) else{stop_at(s,ctx,3);return false};
   s.patrol=Some(p);
   if let Some(yaw)=step.yaw{ctx.set_yaw(Angle::from_units(yaw));}
   if let Some(clip)=step.clip{if !play(&mut s,ctx,clip){stop_at(s,ctx,4);return false}}
   if step.end{return continue_source(s,ctx)}
   save(s);return true
 }
 let Some(mut path)=s.path else{return false};
 let event=path.step(s.clip,frame,terminated,ctx.yaw(),delta[2],wrap);
 s.path=Some(path);
 let success=match event {
   Cue::None|Cue::AwaitOriginalCurve=>true,
   Cue::Lift=>ctx.set_flying(true),
   Cue::AirEntry=>air(&mut s,ctx),
   Cue::Facing(yaw)=>{ctx.set_yaw(Angle::from_units(yaw));true},
   Cue::Play(clip)=>play(&mut s,ctx,clip),
   Cue::NextSourceAction=>return continue_source(s,ctx),
   Cue::Reject=>false,
 };
 if !success{stop_at(s,ctx,4);return false}
 save(s);true
}
fn observe_nearby(s:&mut Stage,ctx:&MonsterContext<'_>){
 if s.clip==151||s.nearby_done{return}
 if !native::source_actor_scope(ctx,s.lease)||ctx.character().area()!=s.room{return}
 let Some(hunter)=native::selected_hunter(ctx)else{return};
 let [hx,_,hz]=unsafe{rd::<[f32;3]>(hunter+0x40)};
 let [x,_,z]=ctx.simulation_position();
 let r=libm::hypotf(hx-x,hz-z);
 if s.slot==52{
  if r<1600.{s.nearby_done=true;s.last_cue=[16,0];crate::presentation::airborne_near(ctx,[16,0]);}
 }else if let Some(seq)=successors::orbit_proximity_cues(r,s.nearby_done,&mut s.previous_cue,&mut s.selector){
  s.nearby_done=true;s.last_cue=seq;crate::presentation::airborne_near(ctx,seq);
 }
}
fn continue_source(mut s:Stage,ctx:&mut MonsterContext<'_>)->bool{
 // A previous bank still supports 40–43 and 52. Only the R6 bank
 // with every original sweep clip may consume the normal-shot counter.
 let sweep_bank=[53,105,106,107].into_iter().all(|k|runtime::midphase_pose(s.bank,k));
 let grade=if sweep_bank{air_courage::value(s.actor,s.lease)}else{0};
 let next=m::continuation(s.slot,grade,&mut s.selector);
 s.slot=next;s.path=None;s.patrol=None;s.sweep=None;s.nearby_done=false;
 s.last_cue=[0;2];
 let success=match next{
  41..=43=>{
    if let Some((p,_))=Path::new(true,0,ctx.yaw(),0.){s.path=Some(p);air(&mut s,ctx)}else{false}
  }
  52=>{
    if !runtime::midphase_pose(s.bank,168){false}else if let Some((p,clip))=Patrol::begin(s.spawn_random,ctx.simulation_position(),ctx.yaw()){
      s.patrol=Some(p);play(&mut s,ctx,clip)
    }else{false}
  }
  54=>{
    if let Some((p,k))=Sweep::start(ctx.simulation_position(),ctx.yaw()){
     if play(&mut s,ctx,k){
      s.sweep=Some(p);air_courage::consume(s.actor,s.lease);true
     }else{false}
    }else{false}
  }
  _=>false,
 };
 if !success{stop_at(s,ctx,6);return true}
 s.retries=0;save(s);true
}
/// A successful class95 4:7 returns to source 0:1 after the REAL M64 end.
/// The interrupted aerial formation is not a second event to restart.
#[cfg(feature="formal-original-deck")]
pub(super) fn binder_returned_to_ground(ctx:&MonsterContext<'_>,lease:u32){
 let mut s=get();
 if (s.actor,s.lease)!=(ctx.actor_address(),lease)||s.reason!=8||!s.finished||
   s.room!=1||s.status==0||unsafe{rd::<u32>(s.actor+0x1428)}!=s.status||
   unsafe{rd::<u8>(s.status+442)}!=0||native::source_phase(s.actor,lease,s.status)!=Some(2)||
   ctx.character().packed_motion()!=64||!ctx.character().motion_ended(){return}
 s.reason=10;save(s);
}
/// The existing source 3:52 resume owner remains eligible after a refused
/// native request. Do not pretend the patrol clip started, and do not
/// consume the final binder receipt merely for one pending native callback.
pub(super) fn binder_resume_pending(ctx:&MonsterContext<'_>,lease:u32)->bool{
 let s=get();let actor=ctx.actor_address();
 (s.actor,s.lease)==(actor,lease)&&s.finished&&s.reason==8&&s.retries<2&&
 s.status!=0&&unsafe{rd::<u32>(actor+0x1428)}==s.status&&
 s.bank!=0&&unsafe{rd::<u32>(actor+0xf04)}==s.bank&&
 native::source_phase(actor,lease,s.status)==Some(2)&&ctx.locally_owned()&&
 ctx.in_active_area()&&ctx.character().area()==s.room&&ctx.health().0>0&&
 native::same_driver(ctx.current_action(),ActionId::new(0,0))
}
pub(super) fn resume_formation(ctx:&mut MonsterContext<'_>,lease:u32)->bool{
 let actor=ctx.actor_address();
 if !landing::profile(ctx,lease)||!native::same_driver(ctx.current_action(),ActionId::new(0,0)){
  return false
 }
 let mut s=get();
 if (s.actor,s.lease)!=(actor,lease)||s.status==0||s.bank==0||
    !s.finished||!matches!(s.reason,2|3|4|6|8|9)||
    s.retries>=2||unsafe{rd::<u32>(actor+0x1428)}!=s.status||
    unsafe{rd::<u32>(actor+0xf04)}!=s.bank||
    native::source_phase(actor,lease,s.status)!=Some(2)||!ctx.locally_owned()||
    !ctx.in_active_area()||ctx.character().area()!=s.room||ctx.health().0==0||
    !ctx.hunters_in_area().iter().any(Option::is_some){return false}
 let c=ctx.character();let mode=unsafe{rd::<u8>(s.status+442)};
 if c.scene_frames()<=0.||!c.scene_frames().is_finite()||mode>1{return false}
 let q=c.motion_frame();
 if !q.frame.is_finite()||!q.next.is_finite(){return false}
 // Don't interrupt a native neutral transition on a single callback. R46's
 // M171/0:1 never changed samples afterwards and never issued the end bit.
 if s.reason!=8&&!q.ended {
   if q.frame==s.last{s.quiet+=c.scene_frames().min(2.);}else{s.last=q.frame;s.quiet=0.;}
   save(s);
   if s.quiet<30.{return false}
 }
 let at=ctx.simulation_position();
 if !at.into_iter().all(f32::is_finite){return false}
 s.retries+=1;s.quiet=0.;save(s);
 let on_floor=landing::floor(ctx,at).is_some_and(|y|(y-at[1]).abs()<=1.);
 let restart_air=mode==0&&!matches!(s.clip,151|u16::MAX)&&
    c.packed_motion()==s.clip&&!on_floor&&
    runtime::midphase_pose(s.bank,168)&&ctx.set_flying(true)&&
    unsafe{rd::<u8>(s.status+442)}==1;
 if mode==0&&!restart_air {
   // Restart the original grounded 60% entrance only on real current
   // terrain: no position snap or fabricated flight. Keep committed phase.
   if !on_floor{return false}
   let Some((path,Cue::Play(clip)))=Path::new(false,0,ctx.yaw(),0.)else{return false};
   if !play(&mut s,ctx,clip){return false}
   s.path=Some(path);s.patrol=None;s.sweep=None;s.slot=40;s.ground=at;s.yaw=ctx.yaw();
   s.reason=0;s.finished=false;save(s);return true
 }
 if !runtime::midphase_pose(s.bank,168){return false}
 let Some((p,clip))=Patrol::begin(s.spawn_random,ctx.simulation_position(),ctx.yaw())else{return false};
 if !play(&mut s,ctx,clip){return false}
 s.patrol=Some(p);s.path=None;s.sweep=None;s.slot=52;s.reason=0;s.finished=false;s.nearby_done=false;
 save(s);true
}
// If two restarts were refused/interrupted, yield from this lease only on
// real native ground. The caller re-enters the original selector, not a
// guessed attack or table, and continues to admit source collapse always.
#[cfg(feature="formal-original-deck")]
pub(super) fn exhausted_on_deck(ctx:&MonsterContext<'_>,lease:u32)->bool{
 let mut s=get(); let actor=ctx.actor_address();
 if (s.actor,s.lease)!=(actor,lease)||!s.finished||s.retries<2||s.reason==10||
    s.status==0||s.bank==0||ctx.character().area()!=s.room||!ctx.in_active_area()||
    !ctx.locally_owned()||ctx.health().0==0||unsafe{rd::<u32>(actor+0x1428)}!=s.status||
    unsafe{rd::<u32>(actor+0xf04)}!=s.bank||native::source_phase(actor,lease,s.status)!=Some(2)||
    unsafe{rd::<u8>(s.status+442)}!=0||
    !native::same_driver(ctx.current_action(),ActionId::new(0,0)){return false}
 let at=ctx.simulation_position();
 if !at.into_iter().all(f32::is_finite)||landing::floor(ctx,at).is_none_or(|y|(y-at[1]).abs()>1.){
   return false
 }
 s.reason=10;save(s);
 forge::log::prelude::info!("T156 R48 grounded formation yielded to original selector clip={}",s.clip);
 true
}
#[unsafe(no_mangle)]
pub extern "C" fn shantien_midphase_source_status(abi:u32,actor:u32)->u32{
 if abi!=SESSION_MAGIC||actor==0||native::source_identity(actor).is_none(){return 0}
 let s=get();
 if actor!=s.actor{return 0}
 u32::from(s.slot)|u32::from(s.reason)<<8|u32::from(s.last_cue[0])<<16|u32::from(s.last_cue[1])<<24
}


#[cfg(feature="formal-original-deck")]
#[inline(never)]
pub(super) fn checkpoint(ctx:&MonsterContext<'_>,lease:u32)->Option<[u32;23]>{
 let s=get();let q=ctx.character().motion_frame();
 if (s.actor,s.lease,s.room)!=(ctx.actor_address(),lease,1)||s.clip!=ctx.character().packed_motion()||s.finished||!s.moving()||
    s.last!=q.frame||!q.blend.is_finite()||q.blend>0.||!s.last.is_finite()||!s.quiet.is_finite()||s.quiet<0.||
    s.status==0||s.status!=unsafe{rd::<u32>(s.actor+0x1428)}||s.bank!=unsafe{rd::<u32>(s.actor+0xf04)}||
    !s.ground.into_iter().all(f32::is_finite){return None}
 let mode=unsafe{rd::<u8>(s.status+442)};if mode>1{return None}
 let written=s.contact.checkpoint_for(ctx)?;
 let mut motion=[0u32;10];
 let class=match (s.path,s.patrol,s.sweep){
  (Some(p),None,None)=>{motion[..8].copy_from_slice(&p.checkpoint()?);0},
  (None,Some(p),None)=>{motion.copy_from_slice(&p.checkpoint()?);1},
  (None,None,Some(p))=>{motion[..5].copy_from_slice(&p.checkpoint()?);2},
  _=>return None
 };
 let air=s.authored_air.unwrap_or([0.;3]);if !air.into_iter().all(f32::is_finite){return None}
 let mut w=[0u32;23];w[..13].copy_from_slice(&[
 u32::from(s.clip)|(u32::from(s.slot)<<16)|(u32::from(mode)<<24)|(u32::from(s.authored_air.is_some())<<25)|(u32::from(s.nearby_done)<<26),
 s.last.to_bits(),s.quiet.to_bits(),u32::from(s.yaw)|(u32::from(ctx.yaw())<<16),u32::from(s.selector)|(u32::from(s.spawn_random)<<16),
 u32::from(s.previous_cue)|(u32::from(s.last_cue[0])<<8)|(u32::from(s.last_cue[1])<<16)|(u32::from(s.retries)<<24),
 s.ground[0].to_bits(),s.ground[1].to_bits(),s.ground[2].to_bits(),air[0].to_bits(),air[1].to_bits(),air[2].to_bits(),class|(u32::from(written)<<8)]);
 w[13..].copy_from_slice(&motion);Some(w)
}
#[cfg(feature="formal-original-deck")]
pub(super) fn checkpoint_matches(ctx:&MonsterContext<'_>,w:&[u32;23])->bool{
 let status=unsafe{rd::<u32>(ctx.actor_address()+0x1428)};let q=ctx.character().motion_frame();
 ctx.locally_owned()&&ctx.in_active_area()&&ctx.character().area()==1&&status!=0&&Contact::owned_serial(ctx.actor_address(),status).is_none()&&ctx.current_action().group==0&&ctx.current_action().slot<=1&&
 w[0]&0xf8000000==0&&ctx.character().packed_motion()==w[0]as u16&&ctx.yaw()==(w[3]>>16)as u16&&q.frame==f32::from_bits(w[1])&&q.blend<=0.&&
 unsafe{rd::<u8>(status+442)}==((w[0]>>24)&1)as u8
}
#[cfg(feature="formal-original-deck")]
#[inline(never)]
pub(super) fn resume_checkpoint(ctx:&MonsterContext<'_>,lease:u32,w:[u32;23])->bool{
 if !checkpoint_matches(ctx,&w){return false}
 let actor=ctx.actor_address();let status=unsafe{rd::<u32>(actor+0x1428)};let bank=unsafe{rd::<u32>(actor+0xf04)};let clip=w[0]as u16;
 if bank==0||!runtime::midphase_bank(bank)||!runtime::midphase_pose(bank,clip)||native::source_phase(actor,lease,status)!=Some(2){return false}
 let last=f32::from_bits(w[1]);let quiet=f32::from_bits(w[2]);let ground=[w[6],w[7],w[8]].map(f32::from_bits);let air=[w[9],w[10],w[11]].map(f32::from_bits);
 let slot=(w[0]>>16)as u8;let retries=(w[5]>>24)as u8;let previous_cue=w[5]as u8;
 if !last.is_finite()||last<0.||!quiet.is_finite()||!(0. ..60.).contains(&quiet)||!ground.into_iter().chain(air).all(f32::is_finite)||retries>2||previous_cue>=6||w[12]>>16!=0{return false}
 let Some(contact)=Contact::restore((w[12]>>8)as u8)else{return false};
 let (path,patrol,sweep)=match w[12]&255{
  0 if matches!(slot,40..=43)=>(Path::restore(w[13..21].try_into().unwrap(),clip),None,None),
  1 if slot==52=>(None,Patrol::restore(w[13..23].try_into().unwrap(),clip),None),
  2 if slot==54=>(None,None,Sweep::restore(w[13..18].try_into().unwrap(),clip)),
  _=>return false
 };
 if path.is_none()&&patrol.is_none()&&sweep.is_none(){return false}
 save(Stage{actor,lease,status,bank,room:1,clip,path,patrol,sweep,last,ground,yaw:w[3]as u16,quiet,retries,slot,
 selector:w[4]as u16,spawn_random:(w[4]>>16)as u16,nearby_done:w[0]&(1<<26)!=0,previous_cue,last_cue:[(w[5]>>8)as u8,(w[5]>>16)as u8],
 contact,authored_air:(w[0]&(1<<25)!=0).then_some(air),..EMPTY});
 COMMITTED.with(|x|*x=Some((actor,lease,[(w[4]>>16)as u16,w[4]as u16])));true
}



#[cfg(feature="formal-original-deck")]
pub(super) fn early_seed_snapshot(actor:u32,lease:u32)->Option<[u16;2]>{EARLY.with(|x|x.filter(|v|(v.0,v.1)==(actor,lease)).map(|v|v.2))}
#[cfg(feature="formal-original-deck")]
pub(super) fn restore_early_seed(actor:u32,lease:u32,seed:Option<[u16;2]>){EARLY.with(|x|*x=seed.map(|s|(actor,lease,s)));}


#[cfg(feature="formal-original-deck")]
#[inline(never)]
pub(super) fn restore_committed_residue(ctx:&MonsterContext<'_>,lease:u32,pair:[u16;2])->bool{
 let actor=ctx.actor_address();let status=unsafe{rd::<u32>(actor+0x1428)};
 if lease==0||status==0||native::source_phase(actor,lease,status)!=Some(2)||running(actor,lease)||!ctx.locally_owned(){return false}
 COMMITTED.with(|x|*x=Some((actor,lease,pair)));true
}
