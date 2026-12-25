#![no_std]
//! Detached control library: no registration or gameplay enabled until native actor
//! completion, resource map, rank and special query receipts have independent evidence.
#[derive(Clone,Copy,PartialEq,Eq,Debug)]
pub struct Action(pub u8,pub u8);
#[derive(Clone,Copy,Debug)]
pub struct Macro { pub turn:Option<u8>, pub actions:&'static [Action] }
include!("generated.rs");
pub mod source_events;
#[cfg(feature="gu-bridge")]
pub mod native_attached;
#[path="dust_field.rs"]
pub mod garuba_dust_field;
#[cfg(feature="gu-bridge")]
#[path="dust_gu.rs"]
pub mod garuba_dust_gu;
pub mod special;
#[path="pull.rs"]
pub mod garuba_pull;
/// Callback source address, true occurrence sequence and exact source motion state from
/// a successfully bound native motion actor. This is not generated from elapsed GU time.
#[derive(Clone,Copy,Debug)]
pub struct ObjectReceipt {pub request:Ticket,pub occurrence:u32,pub source_motion:u16,pub source_address:u32,pub source_guard:bool,pub origin:[f32;3],pub source_state_pair:[u8;2]}
/// Candidate data for the shared world attack service. Not a fake hit or a contact receipt.
#[derive(Clone,Copy,Debug)]
pub struct ObjectAdmission {pub producer:Ticket,pub occurrence:u32,pub event:&'static source_events::ObjectEvent,pub strike:&'static source_events::Strike,pub origin:[f32;3],pub source_state_pair:[u8;2],pub native_motion:u16}
impl ObjectAdmission {
 pub fn still_owned(self,owner:u32,generation:u32,state:[u8;2],motion:u16)->bool {
  self.producer.owner==owner && self.producer.generation==generation && source_events::still_owned(self.event.flags,self.source_state_pair,state,self.native_motion,motion)
 }
}
#[derive(Clone,Copy,PartialEq,Eq,Debug)]
pub enum Error { BadInput, UnsupportedMacro(u8), Busy, Stale, MissingBinding, Interrupted }
#[derive(Clone,Copy,PartialEq,Eq,Debug)]
pub struct Ticket { pub owner:u32, pub generation:u32, pub serial:u32, pub action:Action }
#[derive(Clone,Copy,PartialEq,Eq,Debug)]
pub enum Completion { Finished(NativeClosure), Interrupted(Ticket) }
/// Completion is the original action controller closing and resuming the saved VM continuation
/// (source 816AAEE2 / 816AD59A), NOT simply an LMT reaching its final frame.
#[derive(Clone,Copy,PartialEq,Eq,Debug)]
pub struct NativeClosure { pub request:Ticket,pub original_controller_closed:bool,pub saved_continuation_resumed:bool,pub native_phase_closed:bool,pub required_child_closed:bool }
/// Group1 slot3/4 selection follows 81AA9C46 target yaw difference; caller supplies target yaw
/// (slot4 uses original target yaw +0x8000). Actual motion playback and turn continuation are
/// separate, requiring real source completion gates from 81AA9D88.
pub fn source_turn_motion(current_yaw:u16,target_yaw:u16,reverse:bool)->u8 {
 let yaw=if reverse{target_yaw.wrapping_add(0x8000)}else{target_yaw};let diff=yaw.wrapping_sub(current_yaw);
 if diff>0x2aab&&diff<0xd555 {if diff<0x8000{8}else{9}}else{7}
}
#[derive(Clone,Copy,PartialEq,Eq,Debug)]
pub enum Step { Request(Ticket), AwaitReceipt, ReturnToOriginalTable }
/// Source rank and distance are not GU rank or guessed unit conversion. Caller must
/// supply the original 8184A0FA rank, original distance-band index and original RNG.
pub fn source_macro(original_rank:u8,rage:bool,band:u8,ticket:u8)->Result<u8,Error> {
 if band>4 || ticket>31 {return Err(Error::BadInput)}
 let table=2*usize::from(original_rank!=7)+usize::from(rage);
 Ok(SELECTORS[table][band as usize][ticket as usize])
}
/// Original macro 5 requests two actions; angle macros turn only when original predicate holds.
/// No timer-based finish or fake idle: all consumers must report the same owner/generation/serial.
pub struct Execution { owner:u32, generation:u32, next:u32, active:Option<Ticket>, parent:Option<Ticket>, plan:Option<Macro>, turn:bool, cursor:usize, last_event:Option<u32> }
impl Execution {
 pub const fn new(owner:u32,generation:u32)->Self {Self {owner,generation,next:0,active:None,parent:None,plan:None,turn:false,cursor:0,last_event:None}}
 /// native_stage_key is the result of original normalization 818E37EA. Query0 is
 /// a real target qualification receipt, needed only on original stage 278.
 pub fn begin(&mut self,source:u8,source_angle_gate:bool,native_stage_key:u16,query0:Option<bool>)->Result<(),Error> {
  if self.active.is_some()||self.plan.is_some(){return Err(Error::Busy)}
  let p=if source==29 {
   // 15 00 01 15 01 01 16: the final two bytes are a stage key, NEVER opcode 16.
   // Stage 278 invokes query0; stage 343/344 in quest 23489 take the default.
   let use_special=native_stage_key==278;
   if use_special && query0.is_none(){return Err(Error::BadInput)}
   if use_special && query0==Some(false) {Macro{turn:None,actions:&[Action(3,5)]}}
   else {Macro{turn:Some(20),actions:&[Action(3,41)]}}
  }else {MACROS.get(source as usize).copied().flatten().ok_or(Error::UnsupportedMacro(source))?};
  self.turn=p.turn.is_some()&&source_angle_gate;self.cursor=0;self.plan=Some(p);Ok(())
 }
 pub fn advance(&mut self,binding:impl FnOnce(Action)->bool)->Result<Step,Error> {
  if self.active.is_some(){return Ok(Step::AwaitReceipt)}
  let p=self.plan.ok_or(Error::BadInput)?;
  let (action,turn)=if self.turn {(Action(1,3),true)}else if let Some(a)=p.actions.get(self.cursor){(*a,false)}else{self.plan=None;return Ok(Step::ReturnToOriginalTable)};
  if !binding(action){return Err(Error::MissingBinding)}
  self.next=self.next.checked_add(1).ok_or(Error::BadInput)?;
  let issued=Ticket{owner:self.owner,generation:self.generation,serial:self.next,action};
  if turn{self.turn=false}else{self.cursor+=1};self.active=Some(issued);self.last_event=None;Ok(Step::Request(issued))
 }
 /// Only source callbacks and actual converted HDE/HTS registry may admit a strike.
 /// Failed admission does not create an object or publish a hit receipt. A successful
 /// caller must create through native world attack API and read its actual contact.
 pub fn admit_object(&mut self,receipt:ObjectReceipt,registered:impl FnOnce(u16)->bool)->Result<ObjectAdmission,Error> {
  if self.active!=Some(receipt.request)||self.last_event.is_some_and(|x|receipt.occurrence<=x){return Err(Error::Stale)}
  let (event,strike)=source_events::admit(receipt.source_address,receipt.source_motion,receipt.source_guard,receipt.origin).ok_or(Error::MissingBinding)?;
  if !registered(event.row){return Err(Error::MissingBinding)}
  self.last_event=Some(receipt.occurrence);
  Ok(ObjectAdmission{producer:receipt.request,occurrence:receipt.occurrence,event,strike,origin:receipt.origin,source_state_pair:receipt.source_state_pair,native_motion:receipt.source_motion})
 }
 /// The genuine 81AA9E86 terminal of the travel prelude dispatches 3:3 mode4
 /// before resuming its own macro. The child owns its own source hit callbacks.
 pub fn begin_travel_child(&mut self,parent:Ticket)->Result<Ticket,Error>{
  if self.active!=Some(parent)||self.parent.is_some()||parent.action.0!=1||!(5..=9).contains(&parent.action.1){return Err(Error::Stale)}
  self.next=self.next.checked_add(1).ok_or(Error::BadInput)?;
  let child=Ticket{owner:self.owner,generation:self.generation,serial:self.next,action:Action(3,3)};
  self.parent=Some(parent);self.active=Some(child);self.last_event=None;Ok(child)
 }
 pub fn close_travel_child(&mut self,child:NativeClosure)->Result<Ticket,Error>{
  if self.active!=Some(child.request)||child.request.action!=Action(3,3)||!child.original_controller_closed||!child.saved_continuation_resumed||!child.native_phase_closed||!child.required_child_closed{return Err(Error::Stale)}
  let parent=self.parent.take().ok_or(Error::BadInput)?;
  self.active=Some(parent);self.last_event=None;Ok(parent)
 }
 pub fn complete(&mut self,receipt:Completion)->Result<(),Error> {
  if self.parent.is_some(){return Err(Error::Busy)}
  let t=match receipt {Completion::Finished(r)=>r.request,Completion::Interrupted(t)=>t};
  if let Completion::Finished(r)=receipt {
   // 81AA9E86 slots 1:5..9 force child action 3:3 (mode4) after source row31.
   // The parent request remains owned until this chain has actually closed.
   if !r.original_controller_closed||!r.saved_continuation_resumed||!r.native_phase_closed||
       (t.action.0==1&&(5..=9).contains(&t.action.1)&&!r.required_child_closed){return Err(Error::Busy)}
  }
  if self.active!=Some(t){return Err(Error::Stale)}
  self.active=None;
  if matches!(receipt,Completion::Interrupted(_)){self.plan=None;self.turn=false;return Err(Error::Interrupted)}
  Ok(())
 }
 pub fn invalidate(&mut self,owner:u32,generation:u32){*self=Self::new(owner,generation)}
}





#[cfg(feature="gu-bridge")]
pub mod native_motion_host;


#[cfg(feature="gu-bridge")]
pub mod appearance;



#[cfg(feature="gu-bridge")]
pub mod native_world;

pub mod multi_aerial;
