//! R99 authority-local native binder firing boundary, separate from the
//! multiplayer uplink. Committed shots use the same original 30-Hz carrier
//! clock, real GU certified diamond, transformed BDD and terrain. A recorded
//! contact is NOT a completed pull. Multiplayer formal admission remains held.
use super::*;
use super::super::{Shot,visual,in_window,sphere_center,separation_squared};
#[derive(Clone,Copy)]
struct Intent { run:Run, view:View, count:u16, generation:u32 }
#[derive(Clone,Copy)]
struct Contact {serial:u32,station:u8,member:Member,row:u8,part:u8,point:[f32;3]}
struct Fire {scope:Option<Scope>,actor:u32,lease:u32,serial:u32,pending:Option<Intent>,shots:[Option<(Member,Shot)>;3],
 contact:Option<Contact>,clock:f32}
const EMPTY:Fire=Fire{scope:None,actor:0,lease:0,serial:0,pending:None,shots:[None;3],contact:None,clock:0.};
static FIRE:Shared<Fire>=Shared::new(EMPTY);
pub(in crate::binder) fn pull_receipt(lease:u32)->Option<(u32,u32)>{FIRE.with(|f|if f.lease==lease{f.contact.map(|c|(u32::from(c.station),c.serial))}else{None})}
pub(in crate::binder) fn finish_pull(lease:u32,serial:u32){FIRE.with(|f|if f.lease==lease&&f.contact.is_some_and(|c|c.serial==serial){f.contact=None})}
pub(super) fn clear(){FIRE.with(|f|{if f.lease!=0{visual::retire(f.lease)}*f=EMPTY});}
pub(super) fn cancel_intent(actor:u32){FIRE.with(|f|if f.pending.is_some_and(|i|i.run.member.actor==actor){f.pending=None});}
fn aim_valid(r:Run,h:&Hunter<'_>,v:View)->bool{
 let len=libm::sqrtf(v.velocity.into_iter().map(|x|x*x).sum::<f32>());
 if !len.is_finite()||len<=0.{return false}
 (v.yaw,v.pitch)==(r.yaw,r.pitch)&&
 launch_trajectory(h.character().position(),r.slot,v.yaw,v.pitch)==Some((v.origin,v.velocity))&&
 crate::binder_camera::ordinary_deck_view(h)&&crate::binder_hud::sight_shown(r.member.actor)
}
pub(super) fn request(r:Run,h:Hunter<'_>){
 // True source controller's local player only. The native reverse typed
 // source transport is required for guest requests; never reinterpret HCM
 // visual axes as an accepted shot or remote ammunition.
 if r.member.role!=Role::Player||!granted(r)||r.cooldown!=0.||
    !phase_allowed(r.scope)||unsafe{item_selector_active(r.member.actor)}{return}
 let Some(v)=r.view.filter(|v|aim_valid(r,&h,*v))else{return};
 let j=usize::from(r.slot-6);
 let Some(k)=stock_key(r.scope,r.member)else{return};
 let Some(count)=STOCK.with(|s|(stock_matches(*s,k)&&s.count>0).then_some(s.count))else{return};
 if r.member.slot!=r.scope.controller{super::remote::fire(r,v,k.2,count);return}
 let available=FIRE.with(|f|f.scope==Some(r.scope)&&f.actor!=0&&f.lease!=0&&f.pending.is_none()&&f.contact.is_none()&&f.shots[j].is_none());
 if !available{return}
 let request=u32::from(r.packed>>8)*1000+u32::from(r.packed&255);
 // Original 109DD469/109DD5E2: play terminal F66 again, then discharge.
 // Failed native action never spends ammunition and never creates intent.
 if unsafe{action::play_motion(r.member.actor,request,66.,0.)}!=Some(r.packed){return}
 unsafe{action::set_motion_rate(r.member.actor,0.);}
 FIRE.with(|f|if f.scope==Some(r.scope)&&f.pending.is_none()&&f.shots[j].is_none()&&f.contact.is_none(){
   f.pending=Some(Intent{run:r,view:v,count,generation:k.2});
 });
}
pub(super) fn accept_remote(ctx:&MonsterContext<'_>,lease:u32,s:Scope,m:Member,slot:u8,view:View)->Option<u32>{
 if m.role!=Role::Remote||m.slot==s.controller||!m.current()||!native::facility_authority(ctx,lease,s.quest,s.descriptor){return None}
 let j=usize::from(slot.checked_sub(6)?);if j>=3{return None}
 FIRE.with(|f|{
  if f.actor!=ctx.actor_address()||f.lease!=lease||f.scope!=Some(s)||f.contact.is_some()||f.shots[j].is_some(){return None}
  let serial=f.serial.checked_add(1)?;f.serial=serial;
  f.shots[j]=Some((m,Shot{serial,slot:slot.into(),tick:0,position:view.origin,velocity:view.velocity,last_head:None,nearest:f32::INFINITY,checks:0,gated:0,sight:Some(view.sight),visibility:sight::Gate::default()}));
  Some(serial)
 })
}
fn commit(f:&mut Fire){
 let Some(i)=f.pending.take()else{return};let r=i.run;let j=usize::from(r.slot-6);
 if f.scope!=Some(r.scope)||f.contact.is_some()||f.shots[j].is_some()||r.member.slot!=r.scope.controller{return}
 let Some(now)=current(r.member.actor).filter(|v|v.member==r.member&&v.scope==r.scope&&v.slot==r.slot&&v.episode==r.episode&&v.ready&&v.cooldown==0.&&granted(*v)&&live(*v).is_some())else{return};
 let Some(k)=stock_key(r.scope,r.member).filter(|k|k.2==i.generation)else{return};
 let Some(serial)=f.serial.checked_add(1)else{return};
 // Both the stock change and shot admission are owned by the same actual
 // game-thread authority tick, after exact local F66 and source grant.
 let debited=STOCK.with(|s|{if !stock_matches(*s,k)||s.count!=i.count||s.count==0{return false}s.count-=1;true});
 if !debited{return}
 f.serial=serial;
 f.shots[j]=Some((r.member,Shot{serial,slot:r.slot.into(),tick:0,position:i.view.origin,velocity:i.view.velocity,last_head:None,
 nearest:f32::INFINITY,checks:0,gated:0,sight:Some(i.view.sight),visibility:sight::Gate::default()}));
 RUNS.with(|rs|if let Some(v)=rs[now.member.index()].as_mut().filter(|v|v.member==now.member&&v.episode==now.episode){v.cooldown=40.;});
 forge::log::prelude::info!("T156 R99 source-local shot serial={} player={} slot={} stock_after={}",serial,r.member.slot,r.slot,i.count-1);
}
pub(super) fn tick(ctx:&MonsterContext<'_>,lease:u32,s:Scope){
 let actor=ctx.actor_address();let dt=ctx.character().scene_frames();
 if !dt.is_finite()||dt<=0.||dt>4.{return}
 let st=unsafe{crate::rd::<u32>(actor+0x1428)};let hp=ctx.health();
 let eligible=st!=0&&in_window(hp.0,hp.1)&&unsafe{crate::rd::<u8>(st+442)==1}&&
   native::source_phase(actor,lease,st).is_some_and(|p|p!=0);
 let sphere=if eligible{sphere_center(ctx)}else{None};
 let shots=FIRE.with(|f|{
  if f.scope!=Some(s)||f.actor!=actor||f.lease!=lease{if f.lease!=0{visual::retire(f.lease)}*f=Fire{scope:Some(s),actor,lease,..EMPTY};}
  if f.contact.is_some(){return [None;3]}
  commit(f);f.clock+=dt*0.5;
  while f.clock>=1.{
   f.clock-=1.;
   for cell in &mut f.shots{
    let Some((m,mut q))=*cell else{continue};
    q.tick+=1;if q.tick==1{q.last_head=sphere.map(|x|x.0);*cell=Some((m,q));continue}
    let prior=q.position;
    for (x,v) in q.position.iter_mut().zip(q.velocity){*x+=v}
    if q.tick>=32{*cell=None;continue}
    // Shooter identity remains valid throughout flight, independently of
    // leaving its station. Do not ask the authority's other camera on a
    // remotely fired shell; that route is still gated separately.
    let ordinary=m.current()&&(if m.role==Role::Remote{super::hunter(m).is_some()}else{unsafe{Hunter::local()}.is_some_and(|h|h.actor_address()==m.actor&&crate::binder_camera::ordinary_deck_view(&h))});
    if eligible&&ordinary{
      q.checks+=1;
      if let Some((center,_))=sphere{let before=q.last_head.unwrap_or(center);
        q.nearest=q.nearest.min(separation_squared(core::array::from_fn(|i|prior[i]-before[i]),core::array::from_fn(|i|q.position[i]-center[i]),[0.;3]));q.last_head=Some(center);}
      if let Some(v)=q.sight.and_then(|view|sight::contact(ctx,view,prior,q.position,&mut q.visibility)){
        f.contact=Some(Contact{serial:q.serial,station:q.slot as u8,member:m,row:v.row,part:v.part,point:v.point});
        break
      }
    }else{q.last_head=None;if !eligible{q.gated+=1;}if !ordinary{q.visibility.cinema+=1;}}
    *cell=Some((m,q));
   }
   if let Some(c)=f.contact{f.shots=[None;3];forge::log::prelude::info!("T156 R99 source contact pending multiplayer pull serial={} station={} player={} row={} part={} point={:?}",c.serial,c.station,c.member.slot,c.row,c.part,c.point);f.clock=0.;break}
  }
  f.shots.map(|x|x.map(|(_,q)|q))
 });
 visual::sync(actor,lease,shots);super::visualnet::owner_tick(ctx,s,shots);
}

pub(in crate::binder) fn checkpoint_idle()->bool{FIRE.with(|f|f.serial==0&&f.pending.is_none()&&f.contact.is_none()&&f.shots.iter().all(Option::is_none))}


pub(super) fn settled_idle()->bool{FIRE.with(|f|f.pending.is_none()&&f.contact.is_none()&&f.shots.iter().all(Option::is_none))}
