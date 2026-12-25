/// Native primary motion readback -> true source 81733142 crossing -> admitted object -> MWD1.
/// Requires an actual ticket already admitted by Execution and a verified source controller
/// state. Does not substitute a GU clip ID for a source controller state, or claim a hit.
use crate::{Action,Execution,Ticket,ObjectReceipt,ObjectAdmission,Error,native_attached::{self,Scope,AttachedHandle,Submit}};
use mhgu_sdk::{monster::{ActionId,MonsterKind,context::MonsterContext},scene::Scene,service,entity::MonsterSpawn};
struct Marker{motion:u16,sample:u16,row:u16,site:u32,end:u32}
include!("native_motion_markers.rs");
#[derive(Clone,Copy)]
struct Pending{admission:ObjectAdmission,elapsed:f32,marker:u16}
#[derive(Clone,Copy)]
pub struct Binding {pub source:Action,pub row:u16,pub native:ActionId,pub quest:u32,pub area:u8}
/// These four source entry branches have one literal clip request under original substate0.
/// Other source branches must provide verified row binding using their own controller.
pub fn single_literal(action:Action)->Option<(u16,u16)>{
 match action {Action(3,3)=>Some((97,2)),Action(3,6)=>Some((84,6)),Action(3,16)=>Some((83,0)),Action(3,31)=>Some((101,4)),_=>None}
}
pub struct Host {
 ticket:Ticket, binding:Binding, seed:u16, spawn:MonsterSpawn,
 occurrence:u32, seen:u16, accepted:u16, prev:f32, playback_verified:bool,
 pending:[Option<Pending>;3], active:[Option<AttachedHandle>;3],
}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum Tick { Playing, NativeMotionEnded, Interrupted, Unbound }
impl Host {
 /// The resource claim must be proven by original target builder and actual native resource
 /// readiness before entering a GU registered action. No direct fallback clip.
 /// This starts actual GU playback only; no generic completion or next-action is forced.
 pub fn start_literal(ctx:&mut MonsterContext<'_>,ticket:Ticket,binding:Binding,resource_ready:bool)->Option<Self>{
  let (row,blend)=single_literal(ticket.action)?;
  if binding.source!=ticket.action||binding.row!=row||!resource_ready||!identity(ctx,ticket,binding){return None}
  let mut h=Self::attach(ctx,ticket,binding)?;
  ctx.play_clip_blended(row,0,f32::from(blend));
  h.playback_verified=ctx.character().packed_motion()==row;
  Some(h)
 }
 /// Source controller selected the real clip, including multi-state actions.
 /// It remains responsible for movement/special phase/next table closure.
 pub fn attach(ctx:&MonsterContext<'_>,ticket:Ticket,binding:Binding)->Option<Self>{
  Self::attach_after(ctx,ticket,binding,0)
 }
 pub fn attach_after(ctx:&MonsterContext<'_>,ticket:Ticket,binding:Binding,prior_occurrence:u32)->Option<Self>{
  if !identity(ctx,ticket,binding)||binding.source!=ticket.action||!allowed_source_motion(binding.source,binding.row)||!MARKERS.iter().any(|m|m.motion==binding.row){return None}
  Some(Self{ticket,binding,seed:ctx.action_seed(),spawn:ctx.spawn(),occurrence:prior_occurrence,seen:0,accepted:0,prev:-1.,playback_verified:false,pending:[None;3],active:[None;3]})
 }
 pub fn occurrence(&self)->u32{self.occurrence}
 pub fn close(&mut self,ctx:&MonsterContext<'_>){
  if self.spawn==ctx.spawn()&&self.ticket.owner==ctx.actor_address(){
   for handle in self.active.iter_mut().filter_map(Option::take){ctx.cancel_world_attack(handle.handle)}
  }
  self.pending=[None;3];self.active=[None;3]
 }
 /// Call once per real accepted source callback. This is not elapsed-animation approximation.
 /// Native primary frame and next sample exactly replace FZ's frame + delta after
 /// 817315F8 clears blend; GU 951A80 decrements +1268 and clears active blend.
 /// The source controller supplies the actual state pair; if it changed, no contact is kept.
 pub fn tick(&mut self, ctx:&mut MonsterContext<'_>, exec:&mut Execution, generation:u32, source_state:[u8;2], source_motion:u16)->Tick{
  if !identity(ctx,self.ticket,self.binding)||self.spawn!=ctx.spawn()||self.seed!=ctx.action_seed()
    ||generation!=self.ticket.generation||source_state!=[self.ticket.action.0,self.ticket.action.1]{
      self.close(ctx);return Tick::Interrupted
  }
  // Maintain native handles across same source action; native natural expiry is not a hit receipt.
  for slot in &mut self.active {if let Some(h)=*slot{if !h.retain_or_cancel(ctx,generation,source_state,source_motion){*slot=None}}}
  let ch=ctx.character();
  if source_motion!=self.binding.row||ch.packed_motion()!=self.binding.row{
   if self.playback_verified{self.close(ctx);return Tick::Interrupted}
   return Tick::Unbound
  }
  self.playback_verified=true;
  let f=ch.motion_frame();
  let Some(end)=MARKERS.iter().find(|m|m.motion==source_motion).map(|m|m.end as f32)else{return Tick::Unbound};
  if ![f.frame,f.next,f.end,f.blend].iter().all(|x|x.is_finite())||f.frame<0.||f.frame>f.end|| (f.end-end).abs()>1.0{
    self.close(ctx);return Tick::Unbound
  }
  // Converted slots are explicitly non-looping. Backward jumps imply a different
  // source phase or unauthorized replay; never renew damage based on old markers.
  if self.prev>=0.&&f.frame<self.prev{self.close(ctx);return Tick::Interrupted}
  let dt=ch.scene_frames();
  if self.prev>=0.&&dt.is_finite()&&dt>=0.{
   for p in self.pending.iter_mut().flatten(){p.elapsed+=dt}
  }
  self.prev=f.frame;
  if f.blend==0.&&!f.ended{
   let next=f.next.min(end);
   for (i,m) in MARKERS.iter().enumerate(){
    if m.motion!=source_motion||self.seen&(1<<i)!=0||!(f.frame<=f32::from(m.sample)&&next>f32::from(m.sample)){continue}
    // Do not re-admit this callback on repeated animation sample.
    self.seen|=1<<i;
    let Some(slot)=self.pending.iter_mut().find(|p|p.is_none())else{self.close(ctx);return Tick::Interrupted};
    self.occurrence=match self.occurrence.checked_add(1){Some(v)=>v,None=>{self.close(ctx);return Tick::Interrupted}};
    let receipt=ObjectReceipt{request:self.ticket,occurrence:self.occurrence,source_motion,source_address:m.site,source_guard:true,origin:ch.position(),source_state_pair:source_state};
    match exec.admit_object(receipt,|row|row==m.row&&native_attached::supports_source_row(row)){
     Ok(admission)=>*slot=Some(Pending{admission,elapsed:0.,marker:1<<i}),
     Err(Error::Stale)=>{self.close(ctx);return Tick::Interrupted},
     Err(_)=>{self.close(ctx);return Tick::Unbound}
    }
   }
  }
  for p in &mut self.pending{
   let Some(pend)=*p else{continue};
   let scope=Scope{active:self.ticket,quest:self.binding.quest,area:self.binding.area,native_action:self.binding.native,native_seed:self.seed,elapsed_scene_frames:pend.elapsed};
   match native_attached::submit(ctx,pend.admission,scope){
    Submit::Spawned(h)=>{
     // Max three markers per mapped clip. Each native handle has independent
     // lifetime; no artificial replacement of overlapping contacts.
     if let Some(free)=self.active.iter_mut().find(|x|x.is_none()){*free=Some(h);self.accepted|=pend.marker;*p=None}
     else {ctx.cancel_world_attack(h.handle);*p=None;return Tick::Unbound}
    }
    Submit::Deferred=>{},
    Submit::Expired=>{*p=None;return Tick::Unbound},
    Submit::Unbound|Submit::Invalid=>{*p=None;return Tick::Unbound}
   }
  }
  if f.ended{
   let expected=MARKERS.iter().enumerate().filter(|(_,m)|m.motion==source_motion).fold(0u16,|v,(i,_)|v|(1<<i));
   if self.accepted!=expected||self.pending.iter().any(Option::is_some){self.close(ctx);return Tick::Unbound}
   // This is solely the actual native animation terminal, not the original
   // 81AB2616 controller closure, child closure or saved-EMC resume receipt.
   Tick::NativeMotionEnded
  } else {Tick::Playing}
 }
}
fn identity(ctx:&MonsterContext<'_>,ticket:Ticket,binding:Binding)->bool{
 service::on_game_thread()&&ticket.owner==ctx.actor_address()&&ticket.generation!=0&&ctx.locally_owned()&&ctx.in_active_area()&&ctx.health().0>0&&ctx.character().has_model()
 &&ctx.kind()==MonsterKind::large(128,0).unwrap()&&ctx.current_action()==binding.native
 &&binding.area==ctx.character().area()
 &&matches!(Scene::current(),Some(Scene::Quest(q)) if q.number()==binding.quest&&q.area()==binding.area)
}
