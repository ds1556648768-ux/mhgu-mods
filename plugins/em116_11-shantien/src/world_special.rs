// Shared world HDS routes. Only complete independently verified native
// reaction/qualification mappings may arm a real contact.
use mhgu_sdk::{monster::{context::MonsterContext,world::{WorldShellAttack,WorldCapsuleSweep}},hunter::Hunter,sync::Shared};
use crate::{shared_world_api as api,deck_ground_identity_for_world};
#[cfg(feature="formal-original-deck")]
#[path="world_non_damage_net.rs"] pub(super) mod net;
#[derive(Clone,Copy)]
struct Spec{clip:u16,area:u8,marker:f32,row:u16,group:u8,radius:f32,duration:u16,tracking:bool,power:u16,fixed:bool}
const SPECS:[Spec;4]=[
 Spec{clip:26,area:1,marker:108.,row:27,group:25,radius:2000.,duration:65,tracking:false,power:0,fixed:false},
 Spec{clip:188,area:2,marker:380.,row:93,group:4,radius:600.,duration:99,tracking:true,power:0,fixed:false},
 Spec{clip:81,area:1,marker:192.,row:83,group:26,radius:100.,duration:6,tracking:false,power:6,fixed:true},
 Spec{clip:146,area:1,marker:360.,row:83,group:26,radius:100.,duration:6,tracking:false,power:6,fixed:true},
];
// A complete mapped HDS record and real per-life qualification reader are a
// single admission fact. No ordinary reaction number or protection guess.
struct Resolved{hds:[u8;56],targets:u8,non_damage_reason:u16,qualify:fn(&api::Life)->bool}
include!("world_roar_row.rs");
include!("world_tremor_row.rs");
// The shared WNR1 capability owns the real no-damage acceptance; the native
// GU high-roar handler owns hearing protection and native action selection.
fn native_high_roar_ready(_life:&api::Life)->bool{api::world_non_damage().is_some_and(|p|(p.supports)(api::WORLD_REASON_HIGH_ROAR))}
fn native_heavy_tremor_ready(_life:&api::Life)->bool{api::world_non_damage().is_some_and(|p|(p.supports)(api::WORLD_REASON_HEAVY_TREMOR))}
const TREMOR:Resolved=Resolved{hds:NATIVE_HEAVY_TREMOR,targets:23,non_damage_reason:api::WORLD_REASON_HEAVY_TREMOR,qualify:native_heavy_tremor_ready};
static MAPPING:[Option<Resolved>;4]=[Some(Resolved{hds:NATIVE_HIGH_ROAR,targets:23,non_damage_reason:api::WORLD_REASON_HIGH_ROAR,qualify:native_high_roar_ready}),None,Some(TREMOR),Some(TREMOR)];
#[derive(Clone,Copy)]
struct Live{owner:u32,lease:u32,clip:u16,seen:bool,handle:u32,wire_serial:Option<u16>,age:u16,sub:f32,center:Option<[f32;3]>}
const EMPTY:Live=Live{owner:0,lease:0,clip:0,seen:false,handle:0,wire_serial:None,age:0,sub:0.,center:None};
static LIVE:Shared<Live>=Shared::new(EMPTY);
static HOST:Shared<u8>=Shared::new(0);

pub(super) fn register_host(){
 for (number,bit) in [(crate::formal_deck::QUEST,1),(crate::formal_deck::HIGH_QUEST,2)]{
   if HOST.with(|s|*s&bit!=0)||crate::formal_deck::quest_level(number).is_none(){continue}
   if api::world_lifecycle_host().is_some_and(|host|(host.register)(number)){
     HOST.with(|s|*s|=bit);
     forge::log::prelude::info!("T156 R67 shared world lifecycle registered {}",number);
   }
 }
}
fn retire(ctx:&MonsterContext<'_>,s:&mut Live){
 if s.handle!=0 {
   #[cfg(feature="formal-original-deck")]
   if let Some(serial)=s.wire_serial.take(){net::publish_close(ctx,s.clip,s.handle,serial);}
   ctx.cancel_world_attack(s.handle);if let Some(bind)=api::world_shell_binding(){(bind.unbind)(s.owner,s.handle)}s.handle=0;
 }
}
pub(super) fn clear(actor:u32,lease:u32){
 let mut s=LIVE.with(|s|*s);
 if (s.owner,s.lease)!=(actor,lease){return}
 if let Some(ctx)=unsafe{MonsterContext::from_raw(actor)}{retire(&ctx,&mut s)}
 LIVE.with(|s|*s=EMPTY);
}
fn local_life_for(ctx:&MonsterContext<'_>,owner:bool)->Option<api::Life>{
 let Some(mhgu_sdk::scene::Scene::Quest(q))=mhgu_sdk::scene::Scene::current()else{return None};
 let bit=match q.number(){crate::formal_deck::QUEST=>1,crate::formal_deck::HIGH_QUEST=>2,_=>return None};
 if !HOST.with(|s|*s&bit!=0)||ctx.locally_owned()!=owner||!ctx.in_active_area(){return None}
 let h=unsafe{Hunter::local()}?;
 if h.character().area()!=ctx.character().area(){return None}
 let hpos=ctx.hunters_in_area();
 if hpos.iter().flatten().count()!=1{
  #[cfg(feature="formal-original-deck")] {if !net::ready(ctx){return None}}
  #[cfg(not(feature="formal-original-deck"))] {return None}
 }
 #[cfg(feature="formal-original-deck")]
 if (!owner||net::party())&&!net::ready(ctx){return None}
 let life=(api::world_life()?.current)(h.actor_address());
 (life.quest!=0&&life.actor!=0&&life.hunter==h.actor_address()).then_some(life)
}
fn local_life(ctx:&MonsterContext<'_>)->Option<api::Life>{local_life_for(ctx,true)}
pub(super) fn ready(ctx:&MonsterContext<'_>,clip:u16)->bool{
 let Some(i)=SPECS.iter().position(|x|x.clip==clip)else{return false};
 let Some(map)=MAPPING[i].as_ref()else{return false};
 local_life(ctx).is_some_and(|life| (map.qualify)(&life))&&api::world_settlement_ready()&&api::world_shell_binding().is_some()&&api::world_action_receipt().is_some()&&deck_ground_identity_for_world(ctx.actor_address()).is_some()
}
fn position(ctx:&MonsterContext<'_>,spec:Spec,s:Live)->Option<[f32;3]>{
 if spec.fixed{return s.center.filter(|at|at.iter().all(|x|x.is_finite()))}
 if !spec.tracking {
   let m=ctx.character().joint_transform(54)?;
   let at=[m[12],m[13],m[14]];
   return at.iter().all(|v|v.is_finite()).then_some(at)
 }
 // Original 81EA4C58 row 93: replace BOTH current and previous centre
 // with actor + normalized current designated hunter direction * 1350.
 // This quest is single-player: never substitute nearest of multiple hunters.
 let points=ctx.hunters_in_area();
 if points.iter().flatten().count()!=1{return None}
 let h=points.into_iter().flatten().next()?;
 let origin=ctx.simulation_position();
 let d=core::array::from_fn::<_,3,_>(|i|h[i]-origin[i]);
 let len=libm::sqrtf(d.iter().map(|v|v*v).sum());
 if !len.is_finite(){return None}
 let at=if len==0.{origin}else{core::array::from_fn(|i|origin[i]+d[i]*(1350./len))};
 at.iter().all(|v|v.is_finite()).then_some(at)
}
extern "C" fn receipt(r:&api::WorldReceipt){
 let mut a=api::WorldActionReceipt::default();
 let action=api::world_action_receipt().is_some_and(|v|(v.view)(&r.result.ticket,&mut a));
 forge::log::prelude::info!("T156 R67 world receipt row={} outcome={} native={} hp={}..{} action={} recoil_kind={} recoil_count={} before={}:{} after={}:{}",r.result.ticket.source_row,r.result.outcome,r.native_result,r.hp_before,r.hp_after,action,a.recoil_kind,a.recoil_count,a.before.group,a.before.slot,a.after.group,a.after.slot);
}
fn native_source(ctx:&MonsterContext<'_>,spec:Spec,id:u32)->Option<api::NativeWorldSource>{
 let mut n=api::NativeWorldSource::default();
 if !(api::native_world_commit()?.describe)(ctx.actor_address(),id,&mut n)||n.owner!=ctx.actor_address()||n.id!=id||n.shell==0||n.group!=u16::from(spec.group)||n.serial==u16::MAX||n.area!=spec.area{return None}
 Some(n)
}
fn start(ctx:&MonsterContext<'_>,s:Live,spec:Spec,map:&Resolved,life:api::Life)->Option<(u32,Option<u16>)>{
 if !api::world_settlement_ready()||api::world_action_receipt().is_none()|| !(map.qualify)(&life) ||map.non_damage_reason==0{return None}
 let bind=api::world_shell_binding()?;
 let mut owner_epoch=s.lease;let mut targets=map.targets;
 #[cfg(not(feature="formal-original-deck"))] let multiplayer=false;
 #[cfg(feature="formal-original-deck")] let multiplayer;
 #[cfg(feature="formal-original-deck")] {
   multiplayer=net::party();
   if multiplayer{if !net::ready(ctx){return None}owner_epoch=crate::stationary_world_network::network_generation(ctx)?;if !ctx.locally_owned(){targets=1;}}
 }
 let rule=api::WorldSourceRule{quest:life.quest,owner:s.owner,owner_epoch,family:77,row:spec.row,hts_group:u16::from(spec.group),non_damage_reason:map.non_damage_reason,effect:0,mask:0,source_parameter:0};
 if !(api::world_settlement()?.bind)(&rule,Some(receipt)){return None}
 let hts=deck_ground_identity_for_world(s.owner)?;
 let attack=WorldShellAttack{row:map.hds,hts,group:spec.group,targets,monster_reaction:255};
 let id=unsafe{ctx.spawn_world_shell_attack(&attack)}?;
 if !(bind.bind)(&rule,id){ctx.cancel_world_attack(id);return None}
 if multiplayer{
  let accepted=(||{let source=native_source(ctx,spec,id)?;if !(api::world_local_receiver()?.bind)(&rule,id,source.serial){return None}
   (native_source(ctx,spec,id)==Some(source)).then_some(source.serial)})();
  if let Some(serial)=accepted{return Some((id,Some(serial)))}
  ctx.cancel_world_attack(id);(bind.unbind)(s.owner,id);return None
 }
 Some((id,None))
}
pub(super) fn tick(ctx:&MonsterContext<'_>,lease:u32){
 let owner=ctx.actor_address();let clip=ctx.character().packed_motion();
 let mut s=LIVE.with(|s|*s);
 if s.owner!=0&&(s.owner,s.lease)!=(owner,lease){return}
 if s.clip!=clip {retire(ctx,&mut s);s=Live{owner,lease,clip,..EMPTY}}
 let Some((i,spec))=SPECS.iter().copied().enumerate().find(|(_,x)|x.clip==clip&&x.area==ctx.character().area())else{retire(ctx,&mut s);LIVE.with(|p|*p=s);return};
 let m=ctx.character().motion_frame();
 // Source action replacement or loss of real life immediately retires owner.
 // Class77 row93 is refreshed by the source's real action 1188, not
 // by an animation terminal at its loop seam. The owning M188 driver
 // synchronously clears it before actual M189/interruption.
 if ctx.current_action().group!=0||(!spec.tracking&&m.ended)||!m.blend.is_finite()||
    (!spec.tracking&&m.blend>0.)||!m.frame.is_finite()||!m.next.is_finite() {
   retire(ctx,&mut s);LIVE.with(|p|*p=s);return
 }
 if !s.seen&&m.frame<=spec.marker&&m.next>spec.marker {
   s.seen=true;
   if spec.fixed{s.center=Some(ctx.simulation_position());}
   if let (Some(map),Some(life))=(&MAPPING[i],local_life(ctx)){
     if let Some((id,serial))=start(ctx,s,spec,map,life){s.handle=id;s.wire_serial=serial;forge::log::prelude::info!("T156 R74 native special shell row={} real MWS1 id={}",spec.row,id)}
   }else{
     forge::log::prelude::info!("T156 R68 source world row {} unavailable without real native receipt capability",spec.row);
   }
 }
 if s.handle!=0 {
   let dt=ctx.character().scene_frames()*0.5;
   let eligible=local_life(ctx).is_some_and(|l|MAPPING[i].as_ref().is_some_and(|x|(x.qualify)(&l)));
   if !eligible||!dt.is_finite()||dt<0.||dt>2. {retire(ctx,&mut s)}
   else {
     s.sub+=dt;let ticks=libm::floorf(s.sub) as u16;s.sub-=f32::from(ticks);
     if !spec.tracking{s.age=s.age.saturating_add(ticks)}
     if s.age>=spec.duration {retire(ctx,&mut s)}
     else if let Some(p)=if spec.tracking&&ticks==0&&s.center.is_some(){s.center}else{position(ctx,spec,s)}{
       s.center=Some(p);
       // Each native scene submits the same current-point sphere rather than
       // an invented swept segment; the source's logical age is separate.
       if !ctx.sweep_world_attack(s.handle,&WorldCapsuleSweep{previous:p,current:p,radius:spec.radius,duration:1.,power:spec.power,amount:0,status_flags:0}){retire(ctx,&mut s)}
       else{
        #[cfg(feature="formal-original-deck")]
        if let Some(serial)=s.wire_serial{let remaining=(f32::from(spec.duration-s.age)-s.sub)*2.;if native_source(ctx,spec,s.handle).is_some_and(|n|n.serial==serial){net::publish(ctx,spec,s.handle,serial,p,remaining)}else{retire(ctx,&mut s)}}
       }
     }else{retire(ctx,&mut s)}
   }
 }
 LIVE.with(|p|*p=s);
}

#[cfg(feature="formal-original-deck")]
pub(super) fn checkpoint_idle()->bool{LIVE.with(|s|s.handle==0&&s.wire_serial.is_none())&&net::checkpoint_idle()}
