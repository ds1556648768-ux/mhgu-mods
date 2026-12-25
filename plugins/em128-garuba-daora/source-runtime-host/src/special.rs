//! Bridge the shared source dust/field implementation to actual owner-scoped control receipts.
//! Neither this bridge nor the detached archive enables GU runtime, resources or damage.
use crate::{Action,Ticket,garuba_dust_field::{self as dust_field,Identity,Field,FieldTick,FieldOutput,EnvAdmission,DustEmitter,DustEmission}};
fn owns(request:Ticket,id:Identity)->bool {id.owner==request.owner&&id.owner_generation==request.generation&&id.valid()}
#[derive(Clone,Copy,Debug)]
pub struct FieldLaunch {pub source:Ticket,pub controller_action:Action,pub native_substate:u8,pub motion_row:u16,pub source_crossed_62:bool,pub source_guard:bool,pub origin:[f32;3]}
#[derive(Clone,Copy,Debug)]
pub struct EnvType6Request {pub field_source:Ticket,pub target_id:u32,pub target_generation:u32,pub actual_native_tick:u64,pub damage:u16}
pub struct FieldBridge {source:Ticket,field:Field}
impl FieldLaunch {
 /// The source field is per real hunter, including owner and hunter generations. This remains
 /// disabled until the actual model/binding and source motion are ready, not a fake contact.
 pub fn admit(self,id:Identity,tick:u64,field_resource_bound:bool,local_owner_confirmed:bool)->Option<FieldBridge> {
  if !owns(self.source,id)||!field_resource_bound||self.controller_action!=Action(3,43)||self.native_substate!=1||self.motion_row!=32||!self.source_crossed_62||!self.source_guard||!self.origin.iter().all(|p|p.is_finite()) {return None}
  let field=Field::begin(id,tick,43,1,true,local_owner_confirmed)?;Some(FieldBridge{source:self.source,field})
 }
}
impl FieldBridge {
 /// Invoke ONLY once for each real source tick. Damage data can be submitted only through
 /// native environment service and true original EnvAdmission, not through ordinary HDE.
 pub fn advance(&mut self,mut tick:FieldTick,real_native_env6_service:bool)->(FieldOutput,Option<EnvType6Request>) {
  if !real_native_env6_service{tick.original_env_admission=EnvAdmission::Unknown;}
  let out=self.field.advance(tick);
  let request=(real_native_env6_service&&tick.original_env_admission==EnvAdmission::OriginalType6&&out.damage==dust_field::FIELD_DAMAGE).then_some(EnvType6Request{field_source:self.source,target_id:tick.id.hunter,target_generation:tick.id.hunter_generation,actual_native_tick:tick.source_tick,damage:out.damage as u16});
  (out,request)
 }
 #[cfg(feature="gu-bridge")]
 pub fn advance_gu(&mut self,tick:FieldTick)->(FieldOutput,crate::garuba_dust_gu::Delivery) {crate::garuba_dust_gu::field_tick(&mut self.field,tick)}
 pub fn clear(&mut self){self.field.clear();}
}
/// One emitter per authoritative boss, not one independently damaging object per remote hunter.
/// SDT51/52 active=0; callback returns a visual event only, not a strike request.
pub struct VisualDustBridge {source:Ticket,emitter:DustEmitter,live:bool}
impl VisualDustBridge {
 pub fn begin(source:Ticket,id:Identity,controller_action:Action,stage:u8,tick:u64,global_phase:u16,boss_authority:bool,resources_bound:bool)->Option<Self> {
  if !owns(source,id)||controller_action!=Action(3,42)||!boss_authority||!resources_bound{return None}
  let emitter=DustEmitter::begin(id,tick,global_phase,42,stage)?;Some(Self{source,emitter,live:true})
 }
 pub fn tick(&mut self,id:Identity,tick:u64,global_phase:u16,owner_live:bool,source_bone_flag:bool,tail_cut:bool,mut visual:impl FnMut(DustEmission)) {
  if !self.live||!owns(self.source,id)||!owner_live{self.close();return}
  self.emitter.tick(id,tick,global_phase,owner_live,source_bone_flag,tail_cut,|r|{if matches!(r.row,51|52){visual(r)}})
 }
 pub fn close(&mut self){self.live=false;self.emitter.close()}
}


/// Request passed only to a FUTURE shared FHR movement provider after actual native reaction57
/// accepted non-damage contact. Existing `magnetism_native::move_step_3d` may serve the collision
/// safe displacement implementation, but the MAGN mark/receipt system is not used.
#[derive(Clone,Copy,Debug)]
pub struct PullMovementAdmission {pub identity:Identity,pub source_tick:u64,pub delta:[f32;3]}
pub struct PullBridge {source:Ticket,identity:Identity,policy:crate::garuba_pull::PullOnce,live:bool}
impl PullBridge {
 pub fn begin(source:Ticket,identity:Identity,shared_native57_contact_and_movement_services_available:bool)->Option<Self>{
  if !owns(source,identity)||!shared_native57_contact_and_movement_services_available{return None}
  Some(Self{source,identity,policy:crate::garuba_pull::PullOnce::default(),live:true})
 }
 pub fn accept(&mut self,contact:crate::garuba_pull::PullContact,actual_source_generation:u32,actual_selected_pending_acceptance:bool)->bool {
  if !self.live||!owns(self.source,contact.id)||contact.id!=self.identity||!actual_selected_pending_acceptance||actual_source_generation==0||contact.source_generation!=actual_source_generation{return false}
  self.policy.accept(contact)
 }
 /// No artificial overlap/contact, no stale movement after a miss, no control bypass.
 pub fn consume(&mut self,frame:crate::garuba_pull::PullFrame,native_movement_gate_confirmed:bool)->Option<PullMovementAdmission>{
  if !self.live||!owns(self.source,frame.id)||frame.id!=self.identity{self.close();return None}
  let delta=self.policy.consume(frame)?; // native pointer is consumed even if movement is vetoed
  if !native_movement_gate_confirmed{return None}
  Some(PullMovementAdmission{identity:frame.id,source_tick:frame.source_tick,delta})
 }
 pub fn close(&mut self){self.live=false;self.policy.clear();}
}
