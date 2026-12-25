//! Natural source action3:14: shared states -> source object callback -> owned
//! native world contact -> actual body HDE and landing -> original continuation.
//! Original 3:15 shares states and uses the source-proven dynamic joint126 capsule.
use alloc::{collections::BTreeMap,vec::Vec};
use garuba_native_control::{Action,Execution,Ticket,ObjectReceipt,native_motion_host::{Host,Binding,Tick},native_world::{Projectile,Step,Beam,BeamStep},multi_aerial::{Controller,Route,Phase,Sample}};
use mhgu_sdk::{monster::{ActionId,context::MonsterContext},entity::MonsterSpawn,sync::Shared,service};
use crate::{travel,world_fx};
struct Live{projectile:Projectile,fx:world_fx::ProjectileFx,ticket:Ticket}
struct Stationary{handle:u32,fx:world_fx::ProjectileFx,ticket:Ticket,seed:u16,action:ActionId}
struct Owned{spawn:MonsterSpawn,controller:Option<u8>,area:u8,items:Vec<Live>,ground:Vec<u32>,stationary:Vec<Stationary>}
static FAILED:Shared<BTreeMap<u32,Vec<Ticket>>>=Shared::new(BTreeMap::new());
fn fail(actor:u32,t:Ticket){FAILED.with(|m|{let v=m.entry(actor).or_default();if !v.contains(&t){v.push(t);}});}
fn failed(actor:u32,t:Ticket)->bool{FAILED.with(|m|{let Some(v)=m.get_mut(&actor)else{return false};let hit=v.contains(&t);v.retain(|x|x.generation>=t.generation&&*x!=t);hit})}

static LIVE:Shared<BTreeMap<u32,Owned>>=Shared::new(BTreeMap::new());
pub fn forget(actor:u32){FAILED.with(|m|{m.remove(&actor);});LIVE.with(|m|{m.remove(&actor);});}
pub fn tick_objects(ctx:&mut MonsterContext<'_>,able:bool){
 let actor=ctx.actor_address();let dt=ctx.character().scene_frames();
 LIVE.with(|m|{
  let Some(o)=m.get_mut(&actor)else{return};
  if o.spawn!=ctx.spawn()||o.controller!=ctx.network_controller()||o.area!=ctx.character().area()||!able||ctx.health().0==0{
   if o.spawn==ctx.spawn(){for x in &o.items{x.projectile.cancel(ctx)}for &h in &o.ground{ctx.cancel_world_attack(h)}for x in &o.stationary{ctx.cancel_world_attack(x.handle)}}
   m.remove(&actor);return
  }
  let mut i=0;
  while i<o.items.len(){
   let x=&mut o.items[i];
   let keep=match x.projectile.tick(ctx,dt){
    Step::Live=>{let ok=x.fx.tick(ctx,x.projectile.handle(),dt);if !ok{fail(actor,x.ticket);}ok},
    Step::Ground{handle,position}=>{if world_fx::ground(ctx,handle,position){o.ground.push(handle)}else{ctx.cancel_world_attack(handle);fail(actor,x.ticket);}false},
    Step::Expired=>false,
    Step::Interrupted=>{fail(actor,x.ticket);false},
   };
   if keep{i+=1}else{let x=o.items.swap_remove(i);x.projectile.cancel(ctx);}
  }
  let mut j=0;
  while j<o.stationary.len(){
   let x=&mut o.stationary[j];
   let same=x.seed==ctx.action_seed()&&x.action==ctx.current_action();
   let live=ctx.world_motion_sample(x.handle).is_some();
   let keep=same&&live&&x.fx.tick(ctx,x.handle,dt);
   if keep{j+=1}else{let mut x=o.stationary.swap_remove(j);if !live{x.fx.finish_natural();}if same&&live{fail(actor,x.ticket);}ctx.cancel_world_attack(x.handle);}
  }
  o.ground.retain(|&h|ctx.world_motion_sample(h).is_some());
  if o.items.is_empty()&&o.ground.is_empty()&&o.stationary.is_empty(){m.remove(&actor);}
 });
}
fn push(ctx:&mut MonsterContext<'_>,projectile:Projectile,fx:world_fx::ProjectileFx,ticket:Ticket)->bool{
 let addr=ctx.actor_address();LIVE.with(|m|{
  let o=m.entry(addr).or_insert_with(||Owned{spawn:ctx.spawn(),controller:ctx.network_controller(),area:ctx.character().area(),items:Vec::new(),ground:Vec::new(),stationary:Vec::new()});
  if o.spawn!=ctx.spawn()||o.controller!=ctx.network_controller()||o.area!=ctx.character().area(){return false}
  o.items.push(Live{projectile,fx,ticket});true
 })
}
fn muzzle(ctx:&MonsterContext<'_>)->Option<[f32;3]>{
 let ch=ctx.character();let m=ch.joint_transform(36)?;let p=ch.joint_position(38)?;
 let len=libm::sqrtf(m[8]*m[8]+m[9]*m[9]+m[10]*m[10]);
 if !len.is_finite()||len<=0.||!p.iter().all(|v|v.is_finite()){return None}
 let q=[p[0]+150.*m[8]/len,p[1]+150.*m[9]/len,p[2]+150.*m[10]/len];q.iter().all(|v|v.is_finite()).then_some(q)
}
fn launch_pitch(origin:[f32;3],target:[f32;3])->u16{
 let d=libm::hypotf(origin[0]-target[0],origin[2]-target[2]);
 (( (libm::atan2f(origin[1]-target[1],d)*(65536./core::f32::consts::TAU)+0.5)as i32)as u16).min(0x2000)
}
pub fn qualifies(ctx:&MonsterContext<'_>,route:Route)->bool{
 let sc=ctx.character().scale();
 service::on_game_thread()&&ctx.rule_state().move_mode==0&&travel::aerial_target(ctx).is_some()&&muzzle(ctx).is_some()&&
 sc.iter().all(|x|x.is_finite())&&sc[0]==sc[2]&&sc[1]==sc[2]&&sc[2]>0.&&
 match route{Route::Fourteen=>garuba_native_control::native_attached::world_row_ready(ctx,42)&&garuba_native_control::native_attached::world_row_ready(ctx,43),Route::Fifteen=>garuba_native_control::native_attached::world_row_ready(ctx,44)}&&world_fx::ready()
}
pub struct Aerial{c:Controller,target:[f32;3],occurrence:u32,body:Option<Host>,beam:Option<Beam>,seen:bool,ticket:Ticket,wrapper:ActionId,spawn:MonsterSpawn,controller:Option<u8>}
pub enum Result{Playing,Closed,Invalid}
impl Aerial{
 pub fn start(ctx:&mut MonsterContext<'_>,ticket:Ticket,wrapper:ActionId)->Option<Self>{
  let route=match ticket.action{Action(3,14)=>Route::Fourteen,Action(3,15)=>Route::Fifteen,_=>return None};
  if !qualifies(ctx,route){return None}
  let target=travel::aerial_target(ctx)?;
  ctx.play_clip_blended(10,0,0.);
  Some(Self{c:Controller::new(route),target,occurrence:0,body:None,beam:None,seen:false,ticket,wrapper,spawn:ctx.spawn(),controller:ctx.network_controller()})
 }
 pub fn close(&mut self,ctx:&MonsterContext<'_>){if let Some(h)=self.body.as_mut(){h.close(ctx)}self.body=None;if let Some(b)=self.beam.take(){b.cancel(ctx)}travel::forget(ctx.actor_address());}
 pub fn tick(&mut self,ctx:&mut MonsterContext<'_>,execution:&mut Execution,generation:u32,quest:u32)->Result{
  if self.spawn!=ctx.spawn()||self.controller!=ctx.network_controller()||self.ticket.generation!=generation||self.wrapper!=ctx.current_action(){self.close(ctx);return Result::Invalid}
  if failed(ctx.actor_address(),self.ticket){return Result::Invalid}
  let ch=ctx.character();let f=ch.motion_frame();let row=self.c.row();
  if ch.packed_motion()!=row{return if self.seen{Result::Invalid}else{Result::Playing}}
  self.seen=true;
  if let Some(b)=self.beam.as_mut(){match b.tick(ctx,ch.scene_frames()){
   BeamStep::Live=>{},
   BeamStep::GroundFx{position,first_remaining,count}=>{for i in 0..count{if !world_fx::periodic(ctx,first_remaining-i*8,position){return Result::Invalid}}},
   BeamStep::Expired=>{b.cancel(ctx);self.beam=None;},
   BeamStep::Interrupted=>return Result::Invalid,
  }}
  if let Some(h)=self.body.as_mut(){
   match h.tick(ctx,execution,generation,[self.ticket.action.0,self.ticket.action.1],row){
    Tick::Playing=>{},
    Tick::NativeMotionEnded=>{h.close(ctx);self.body=None;self.c.confirm_body_end();},
    _=>return Result::Invalid,
   }
  }
  let Ok(e)=self.c.tick(Sample{row,frame:f.frame,next:f.next,end:f.end,blend:f.blend,ended:f.ended})else{return Result::Invalid};
  if !ctx.set_flying(e.flying){return Result::Invalid}
  // True original 816A2FEA cap and saved target; no auto tracking/renewed roll.
  travel::aerial_steer(ctx,self.target,e.steer_units);
  if e.forward!=0.{
   let p=ctx.simulation_position();let(s,c)=mhgu_sdk::geometry::Angle::from_units(ctx.yaw()).sin_cos();
   let dest=[p[0]+s*e.forward,p[1],p[2]+c*e.forward];
   if !dest.iter().all(|x|x.is_finite()){return Result::Invalid}
   // Source 81AACAB8 updates position by 7.5 per original logic step.
   // SDK owner simulation position is consumed by native terrain collision/pose.
   ctx.set_simulation_position(dest);if ctx.simulation_position()!=dest{return Result::Invalid}
  }
  if let Some(42)=e.world_launch{
   let Some(origin)=muzzle(ctx)else{return Result::Invalid};
   self.occurrence=match self.occurrence.checked_add(1){Some(n)=>n,None=>return Result::Invalid};
   let receipt=ObjectReceipt{request:self.ticket,occurrence:self.occurrence,source_motion:51,source_address:0x81ab18b8,source_guard:true,origin,source_state_pair:[3,14]};
   let Ok(admission)=execution.admit_object(receipt,|r|r==42&&garuba_native_control::native_attached::world_row_ready(ctx,r))else{return Result::Invalid};
   let Some(projectile)=Projectile::start(ctx,admission,Some(self.target))else{return Result::Invalid};
   let Some(fx)=world_fx::ProjectileFx::start(ctx,projectile.handle(),42,projectile.yaw())else{projectile.cancel(ctx);return Result::Invalid};
   let angles=[launch_pitch(origin,self.target),ctx.yaw(),0];
   if !world_fx::launch(ctx,origin,angles)||!push(ctx,projectile,fx,self.ticket){projectile.cancel(ctx);return Result::Invalid}
   self.c.confirm_world_spawn();
  }else if let Some(44)=e.world_launch{
   if self.beam.is_some(){return Result::Invalid}
   let Some(origin)=ctx.character().joint_position(36)else{return Result::Invalid};
   self.occurrence=match self.occurrence.checked_add(1){Some(n)=>n,None=>return Result::Invalid};
   let receipt=ObjectReceipt{request:self.ticket,occurrence:self.occurrence,source_motion:50,source_address:0x81ab18f0,source_guard:true,origin,source_state_pair:[3,15]};
   let Ok(admission)=execution.admit_object(receipt,|r|r==44&&garuba_native_control::native_attached::world_row_ready(ctx,r))else{return Result::Invalid};
   let Some(beam)=Beam::start(ctx,admission)else{return Result::Invalid};self.beam=Some(beam);
   self.c.confirm_world_spawn();
  }else if e.world_launch.is_some(){return Result::Invalid}
  if let Some(next)=e.next_row{
   if e.body==Some(next){
    let binding=Binding{source:self.ticket.action,row:next,native:self.wrapper,quest,area:ctx.character().area()};
    let Some(h)=Host::attach_after(ctx,self.ticket,binding,self.occurrence)else{return Result::Invalid};self.body=Some(h);
   }
   ctx.play_clip_blended(next,0,0.);self.seen=false;
  }
  if e.completed&&self.c.phase()==Phase::Complete&&self.body.is_none(){self.close(ctx);return Result::Closed}
  Result::Playing
 }
}

fn push_stationary(ctx:&MonsterContext<'_>,handle:u32,fx:world_fx::ProjectileFx,ticket:Ticket)->bool{
 let addr=ctx.actor_address();LIVE.with(|m|{
  let o=m.entry(addr).or_insert_with(||Owned{spawn:ctx.spawn(),controller:ctx.network_controller(),area:ctx.character().area(),items:Vec::new(),ground:Vec::new(),stationary:Vec::new()});
  if o.spawn!=ctx.spawn()||o.controller!=ctx.network_controller()||o.area!=ctx.character().area(){return false}
  o.stationary.push(Stationary{handle,fx,ticket,seed:ctx.action_seed(),action:ctx.current_action()});true
 })
}
/// Source 81AABCB4 and 81AAC436. 3:8 has one primary clip46, its own
/// launcher F76/80 and source F100 floor-conditioned 2000-forward sphere.
pub fn blast_qualifies(ctx:&MonsterContext<'_>)->bool{
 service::on_game_thread()&&ctx.rule_state().move_mode==0&&ctx.character().joint_position(38).is_some()&&
 garuba_native_control::native_attached::world_row_ready(ctx,41)&&garuba_native_control::native_attached::world_row_ready(ctx,50)&&world_fx::ready()
}
pub struct Blast{ticket:Ticket,wrapper:ActionId,spawn:MonsterSpawn,controller:Option<u8>,seen:bool,previous:f32,issued:u8,occurrence:u32}
impl Blast{
 pub fn start(ctx:&mut MonsterContext<'_>,t:Ticket,wrapper:ActionId)->Option<Self>{
  if t.action!=Action(3,8)||!blast_qualifies(ctx){return None}
  ctx.play_clip_blended(46,0,0.);
  Some(Self{ticket:t,wrapper,spawn:ctx.spawn(),controller:ctx.network_controller(),seen:false,previous:-1.,issued:0,occurrence:0})
 }
 pub fn tick(&mut self,ctx:&mut MonsterContext<'_>,execution:&mut Execution,generation:u32)->Result{
  if self.spawn!=ctx.spawn()||self.controller!=ctx.network_controller()||self.ticket.generation!=generation||self.wrapper!=ctx.current_action()||failed(ctx.actor_address(),self.ticket){return Result::Invalid}
  let ch=ctx.character();let f=ch.motion_frame();
  if ch.packed_motion()!=46{return if self.seen{Result::Invalid}else{Result::Playing}}
  self.seen=true;
  if ![f.frame,f.next,f.end,f.blend].iter().all(|x|x.is_finite())||f.frame<0.||f.frame>f.end||f.frame<self.previous||(f.end-162.).abs()>1.{return Result::Invalid}
  self.previous=f.frame;
  let crosses=|v:f32|f.blend==0.&&!f.ended&&f.frame<=v&&f.next>v;
  if self.issued&1==0&&crosses(76.){
   let Some(p)=ctx.character().joint_position(38)else{return Result::Invalid};
   let(s,c)=mhgu_sdk::geometry::Angle::from_units(ctx.yaw()).sin_cos();let q=[p[0]+100.*s,p[1],p[2]+100.*c];
   if !world_fx::launch(ctx,q,[0x444,ctx.yaw(),0]){return Result::Invalid}self.issued|=1;
  }
  if self.issued&2==0&&crosses(80.){
   let Some(origin)=ctx.character().joint_position(38)else{return Result::Invalid};
   self.occurrence+=1;
   let r=ObjectReceipt{request:self.ticket,occurrence:self.occurrence,source_motion:46,source_address:0x81ab1a84,source_guard:true,origin,source_state_pair:[3,8]};
   let Ok(a)=execution.admit_object(r,|id|id==41&&garuba_native_control::native_attached::world_row_ready(ctx,id))else{return Result::Invalid};
   let Some(projectile)=Projectile::start(ctx,a,None)else{return Result::Invalid};
   let Some(fx)=world_fx::ProjectileFx::start(ctx,projectile.handle(),41,projectile.yaw())else{projectile.cancel(ctx);return Result::Invalid};
   if !push(ctx,projectile,fx,self.ticket){projectile.cancel(ctx);return Result::Invalid}
   self.issued|=2;
  }
  if self.issued&4==0&&crosses(100.){
   let origin=ctx.world_offset([0.,0.,2000.]);let p=ctx.character().position();
   let (Some((floor,_)),Some((base,_)))=(ctx.character().ground_heights(origin),ctx.character().ground_heights(p))else{return Result::Invalid};
   if !floor.is_finite()||!base.is_finite(){return Result::Invalid}
   // Source 81AB1B7E explicitly checks destination floor > current floor-1000.
   // It does not replace the original generated world Y with floor height.
   if floor>base-1000.{
    self.occurrence+=1;
    let r=ObjectReceipt{request:self.ticket,occurrence:self.occurrence,source_motion:46,source_address:0x81ab1ba8,source_guard:true,origin,source_state_pair:[3,8]};
    let Ok(a)=execution.admit_object(r,|id|id==50&&garuba_native_control::native_attached::world_row_ready(ctx,id))else{return Result::Invalid};
    let Some(handle)=garuba_native_control::native_world::stationary50(ctx,a)else{return Result::Invalid};
    let Some(fx)=world_fx::ProjectileFx::start(ctx,handle,50,ctx.yaw())else{ctx.cancel_world_attack(handle);return Result::Invalid};
    if !push_stationary(ctx,handle,fx,self.ticket){ctx.cancel_world_attack(handle);return Result::Invalid}
   }
   self.issued|=4;
  }
  if f.ended&&f.blend==0.{return if self.issued==7{Result::Closed}else{Result::Invalid}}
  Result::Playing
 }
}

/// 81AABCD8 -> row42 body -> row82 retreat. Original terrain probe uses
/// 550 units along heading, heading+45°, heading+90°. On collision it restores
/// the previously accepted source position; not a teleport or guessed wall.
pub fn flank_qualifies(ctx:&MonsterContext<'_>)->bool{
 service::on_game_thread()&&ctx.rule_state().move_mode==0&&ctx.character().joint_position(38).is_some()&&ctx.terrain_blocks_path(ctx.simulation_position(),ctx.world_offset([0.,0.,550.])).is_some()&&
 garuba_native_control::native_attached::world_row_ready(ctx,9)&&garuba_native_control::native_attached::world_row_ready(ctx,10)&&world_fx::ready()
}
pub struct Flank{ticket:Ticket,wrapper:ActionId,spawn:MonsterSpawn,controller:Option<u8>,body:Option<Host>,issued:u8,occurrence:u32,retreat:bool,previous:f32,saved:[f32;3],seen:bool}
fn offset(p:[f32;3],yaw:u16,len:f32,y:f32)->[f32;3]{let(s,c)=mhgu_sdk::geometry::Angle::from_units(yaw).sin_cos();[p[0]+s*len,p[1]+y,p[2]+c*len]}
impl Flank{
 pub fn start(ctx:&mut MonsterContext<'_>,ticket:Ticket,wrapper:ActionId,quest:u32)->Option<Self>{
  if ticket.action!=Action(3,7)||!flank_qualifies(ctx){return None}
  let b=Binding{source:ticket.action,row:42,native:wrapper,quest,area:ctx.character().area()};
  let body=Host::attach(ctx,ticket,b)?;ctx.play_clip_blended(42,0,0.);
  Some(Self{ticket,wrapper,spawn:ctx.spawn(),controller:ctx.network_controller(),body:Some(body),issued:0,occurrence:0,retreat:false,previous:-1.,saved:ctx.simulation_position(),seen:false})
 }
 pub fn close(&mut self,ctx:&MonsterContext<'_>){if let Some(h)=self.body.as_mut(){h.close(ctx)}self.body=None;travel::forget(ctx.actor_address());}
 pub fn tick(&mut self,ctx:&mut MonsterContext<'_>,execution:&mut Execution,generation:u32)->Result{
  if self.spawn!=ctx.spawn()||self.controller!=ctx.network_controller()||self.ticket.generation!=generation||self.wrapper!=ctx.current_action()||failed(ctx.actor_address(),self.ticket){return Result::Invalid}
  let ch=ctx.character();let f=ch.motion_frame();let expected=if self.retreat{82}else{42};
  if ch.packed_motion()!=expected{return if self.seen{Result::Invalid}else{Result::Playing}}
  self.seen=true;
  if !self.retreat{
   let Some(h)=self.body.as_mut()else{return Result::Invalid};
   match h.tick(ctx,execution,generation,[3,7],42){
    Tick::Playing=>return Result::Playing,
    Tick::NativeMotionEnded=>{self.occurrence=h.occurrence();h.close(ctx);self.body=None;self.saved=ctx.simulation_position();ctx.play_clip_blended(82,0,0.);self.retreat=true;self.seen=false;return Result::Playing}
    _=>return Result::Invalid
   }
  }
  if ![f.frame,f.next,f.end,f.blend].iter().all(|x|x.is_finite())||f.frame<0.||f.frame>f.end||f.frame<self.previous||(f.end-276.).abs()>1.{return Result::Invalid}
  if self.previous<0.||(self.previous/2.) as u32!=(f.frame/2.) as u32{
   let p=ctx.simulation_position();
   // Source 81702950 checks three directional end points, no guessed geometry.
   let mut blocked=false;
   for a in [0u16,8192,16384]{
    let to=offset(p,ctx.yaw().wrapping_add(a),550.,0.);
    let Some(b)=ctx.terrain_blocks_path(p,to)else{return Result::Invalid};if b{blocked=true;break}
   }
   if blocked{ctx.set_simulation_position(self.saved);if ctx.simulation_position()!=self.saved{return Result::Invalid}}else{self.saved=p;}
  }
  self.previous=f.frame;
  if !ctx.set_flying(!f.ended&&f.frame>=82.&&f.frame<106.){return Result::Invalid}
  let crosses=|v:f32|f.blend==0.&&!f.ended&&f.frame<=v&&f.next>v;
  let yaw=ctx.yaw().wrapping_add(0x9555);
  if self.issued&1==0&&crosses(148.){
   let Some(p)=ctx.character().joint_position(38)else{return Result::Invalid};
   if !world_fx::launch(ctx,offset(p,yaw,200.,-50.),[0x444,yaw,0]){return Result::Invalid}
   self.issued|=1;
  }
  if self.issued&2==0&&crosses(156.){
   let Some(origin)=ctx.character().joint_position(38)else{return Result::Invalid};
   self.occurrence+=1;
   let r=ObjectReceipt{request:self.ticket,occurrence:self.occurrence,source_motion:82,source_address:0x81ab0a18,source_guard:true,origin,source_state_pair:[3,7]};
   let Ok(a)=execution.admit_object(r,|id|id==9&&garuba_native_control::native_attached::world_row_ready(ctx,id))else{return Result::Invalid};
   let Some(projectile)=Projectile::start(ctx,a,None)else{return Result::Invalid};
   let Some(fx)=world_fx::ProjectileFx::start(ctx,projectile.handle(),9,projectile.yaw())else{projectile.cancel(ctx);return Result::Invalid};
   if !push(ctx,projectile,fx,self.ticket){projectile.cancel(ctx);return Result::Invalid}
   self.issued|=2;
  }
  if self.issued&4==0&&crosses(185.){
   let p=ctx.simulation_position();let origin=offset(p,yaw,2000.,0.);
   let (Some((floor,_)),Some((base,_)))=(ctx.character().ground_heights(origin),ctx.character().ground_heights(p))else{return Result::Invalid};
   if !floor.is_finite()||!base.is_finite(){return Result::Invalid}
   if floor>base-1000.{
    self.occurrence+=1;
    let r=ObjectReceipt{request:self.ticket,occurrence:self.occurrence,source_motion:82,source_address:0x81ab0b44,source_guard:true,origin,source_state_pair:[3,7]};
    let Ok(a)=execution.admit_object(r,|id|id==10&&garuba_native_control::native_attached::world_row_ready(ctx,id))else{return Result::Invalid};
    let Some(handle)=garuba_native_control::native_world::stationary50(ctx,a)else{return Result::Invalid};
    let Some(fx)=world_fx::ProjectileFx::start(ctx,handle,10,yaw)else{ctx.cancel_world_attack(handle);return Result::Invalid};
    if !push_stationary(ctx,handle,fx,self.ticket){ctx.cancel_world_attack(handle);return Result::Invalid}
   }
   self.issued|=4;
  }
  if f.ended&&f.blend==0.{if self.issued!=7{return Result::Invalid}ctx.set_yaw(mhgu_sdk::geometry::Angle::from_units(yaw));return Result::Closed}
  Result::Playing
 }
}
