// Original Frontier player pair 414/514; one live HCM1 owner only.
// 10A92CD0 sets both source layers. 109DCBBC starts sample 0 on entry;
// 109DD469 uses terminal pose 66, 109DD5E2 accepts the type5 discharge.
// No native uShellSt004 instance is fabricated on m71.
use super::*;
use mhgu_sdk::{archive::{self,Route},hunter::Hunter,weapon::{
 controller::{self,ControllerGroup,HunterController,ExitReason},
 style::{Input,action,movement,input::{Buttons,PadButton,commands_enabled,item_selector_active}}
}};
use core::sync::atomic::{AtomicBool,Ordering};
static GROUP:ControllerGroup=ControllerGroup{
 matches:Some(matches_owner),select:Some(select),..ControllerGroup::new(u32::from_le_bytes(*b"SBD1"),5)
};
pub(super) static MODE:HunterController=HunterController{
 slot:0x81de,packet_group:0x81de,enter:Some(enter),receive:Some(receive),suspend:Some(suspend),resume:Some(no_resume),
 camera_yaw:Some(camera_yaw),
..HunterController::new(&GROUP,1,update,exit)
};
pub(super) static BANK:action::MotionBanks<1>=action::MotionBanks::new([cr"player\mot\dongshu_shantien_binder\body"]);
static REGISTERED:AtomicBool=AtomicBool::new(false);
#[derive(Clone,Copy)]
struct ViewReceipt{yaw:u16,pitch:i8,origin:[f32;3],velocity:[f32;3],sight:sight::Sight}
#[derive(Clone,Copy)]
struct Mount {key:Key,slot:u8,packed:u16,ready:bool,held:bool,cooldown:f32,seen:bool,yaw:u16,pitch:i8,view:Option<ViewReceipt>,aim_clock:f32,align_from:[f32;3],align_elapsed:f32}
static MOUNT:Shared<Option<Mount>>=Shared::new(None);
pub(super) fn active(key:Key)->bool{MOUNT.with(|x|x.is_some_and(|v|v.key==key))}
pub(super) fn ready(hunter:u32)->bool{
 MOUNT.with(|x|x.is_some_and(|v|v.key.hunter==hunter&&v.ready&&valid(v).is_some_and(|h|receipt_for(v,&h).is_some())))
}
fn valid(v:Mount)->Option<Hunter<'static>>{
 if !crate::formal_deck::actual_hunt(Some(1))||native::binder_owner_scope(v.key.actor)!=Some((v.key.lease,v.key.hunter,1)){return None}
 let h=unsafe{Hunter::local()}?;
 if h.actor_address()!=v.key.hunter||!h.in_displayed_area()||!h.is_quest()||h.airborne()||
   unsafe{!h.is_alive()||h.is_restrained()||action::forced(v.key.hunter)}{return None}
 if !source_station(h.character().position(),SLOTS[(v.slot-6)as usize],180.){return None}
 Some(h)
}
pub(super) fn registered()->bool{REGISTERED.load(Ordering::Acquire)}
pub(super) fn prepare(){
 if REGISTERED.load(Ordering::Acquire){return}
 if !archive::bind(Route{namespace:c"dongshu_shantien_binder",archive:cr"arc\dongshu\shantien_binder_body",dependency:None})||
     !unsafe{MODE.register()}{return}
 REGISTERED.store(true,Ordering::Release);
 forge::log::prelude::info!("T156 R61 binder HCM1 before_dispatch registration");
}
fn candidate(actor:u32)->Option<(Mount,Hunter<'static>)>{
 let k=DEV.with(|s|if s.awaiting_pull.is_none()&&s.owner.hunter==actor{Some(s.owner)}else{None})?;
 if k.room!=1||crate::binder_pouch::in_use(k.actor){return None}
 let h=unsafe{Hunter::local()}?;
 if h.actor_address()!=actor{return None}
 let slot=SLOTS.iter().position(|p|source_station(h.character().position(),*p,180.))? as u8+6;
 let v=Mount{key:k,slot,packed:0,ready:false,held:true,cooldown:0.,seen:false,
   yaw:source_yaw(slot),pitch:0,view:None,aim_clock:0.,align_from:[0.;3],align_elapsed:0.};
 let h=valid(v)?;if !crate::binder_camera::ordinary_deck_view(&h){return None}Some((v,h))
}
unsafe extern "C" fn matches_owner(actor:u32)->bool{
 if let Some(result)=super::network::matches(actor){return result}
 if let Some(v)=MOUNT.with(|s|*s){
    return v.key.hunter==actor&&valid(v).is_some()
 }
 candidate(actor).is_some()
}
unsafe extern "C" fn select(actor:u32,value:&mut u16)->u32{
 if let Some(result)=super::network::select(actor,value){return result}
 if let Some(v)=MOUNT.with(|s|*s){
   if v.key.hunter==actor&&valid(v).is_some(){*value=u16::from(v.slot);return 1}
   return 0
 }
 let Some((v,h))=candidate(actor)else{return 0};
 let a=h.current_action();
 // The HCM1 selector is called by native before_dispatch. GU uses group2
 // for the normal sheathed movement route, so never filter only group1.
 if !(movement::ground_idle(a)||movement::sheathed_movement(a))
    ||unsafe{action::weapon_drawn(actor)||!commands_enabled(actor)||item_selector_active(actor)}{return 0}
 if unsafe{Buttons::native(actor)}.pressed&PadButton::A as u16==0{return 0}
 *value=u16::from(v.slot);
 1
}
fn clear(h:u32){
 let old=MOUNT.with(|s|s.filter(|v|v.key.hunter==h));
 crate::binder_hud::forget_sight(h);
 MOUNT.with(|s|if s.is_some_and(|v|v.key.hunter==h){*s=None;});
 DEV.with(|s|if s.owner.hunter==h{s.armed_slot=0;s.prompt=None;});
 if let Some(v)=old{crate::deck_cannon::release_mount(v.key.actor,v.key.lease);}
}
pub(super) fn release(lease:u32){
 let h=MOUNT.with(|s|s.filter(|v|v.key.lease==lease).map(|v|v.key.hunter));
 if let Some(h)=h {clear(h);if unsafe{Hunter::local()}.is_some_and(|a|a.actor_address()==h&&a.is_quest()){unsafe{MODE.release(h);}}}
}
unsafe extern "C" fn enter(h:u32,peer:bool,value:u16)->bool{
 if let Some(result)=super::network::enter(h,peer,value){return result}
 let Some((mut v,a))=candidate(h) else{return false};
 if peer||h!=v.key.hunter||u16::from(v.slot)!=value||MOUNT.with(|s|s.is_some()){return false}
 let from=a.character().position();
 if !from.into_iter().all(f32::is_finite){return false}
 let Some(p)= (unsafe{BANK.encode(h,0,0)}) else{return false};
 let request=u32::from(p>>8)*1000+u32::from(p&255);
 if unsafe{BANK.group(h,p)}!=Some(0)||unsafe{action::play_motion(h,request,0.,2.)}!=Some(p){return false}
 unsafe{movement::set_facing(h,source_yaw(v.slot));action::start_weapon_state(h);}
 forge::log::prelude::info!("T156 R61 binder mount request source=414/514 slot={}",v.slot);
 v.packed=p;v.align_from=from;
 MOUNT.with(|s|{if s.is_some(){false}else{*s=Some(v);true}})
}
pub(super) fn source_yaw(slot:u8)->u16{match slot{6=>32768,7=>49152,_=>16384}}
fn receipt_for(v:Mount,h:&Hunter)->Option<ViewReceipt>{
 let r=v.view?;
 if (r.yaw,r.pitch)!=(v.yaw,v.pitch){return None}
 let (origin,velocity)=launch_trajectory(h.character().position(),v.slot,v.yaw,v.pitch)?;
 // The camera's real projected line was accepted for this exact muzzle.
 // Never reuse a receipt after input or native hunter position has changed.
 (origin==r.origin&&velocity==r.velocity).then_some(r)
}
pub(super) fn shot_basis(k:Key,j:usize)->Option<(u16,i8,[f32;3],[f32;3],sight::Sight)>{
 if !crate::binder_hud::sight_shown(k.hunter){return None}
 let v=MOUNT.with(|s|s.filter(|v|v.key==k&&v.ready&&v.slot as usize==j+6))?;
 let h=valid(v)?;
 let r=receipt_for(v,&h)?;
 Some((r.yaw,r.pitch,r.origin,r.velocity,r.sight))
}
pub(super) fn view(hunter:u32)->Option<(u8,u16,i8,[f32;3],[f32;3])>{
 let v=MOUNT.with(|s|*s)?;
 if v.key.hunter!=hunter||!v.ready{return None}
 let a=valid(v)?;
 if a.current_action()!=(16,MODE.slot)||a.character().packed_motion()!=v.packed{return None}
 let (origin,vel)=launch_trajectory(a.character().position(),v.slot,v.yaw,v.pitch)?;
 Some((v.slot,v.yaw,v.pitch,origin,vel))
}
pub(super) fn view_accepted(hunter:u32,slot:u8,yaw:u16,pitch:i8,origin:[f32;3],velocity:[f32;3],sight:sight::Sight){
 let owner=MOUNT.with(|s|if let Some(v)=s.as_mut(){if v.key.hunter==hunter&&v.slot==slot&&v.yaw==yaw&&v.pitch==pitch&&v.ready{
  if v.view.is_none(){forge::log::prelude::info!("T156 R136 native source camera receipt slot={} yaw={} pitch={} eye={:?} center_axis={:?} fov=45 muzzle={:?} delta30={:?}",slot,yaw,pitch,sight.eye(),sight.axis(),origin,velocity);}
  v.view=Some(ViewReceipt{yaw,pitch,origin,velocity,sight});return Some(v.key)
 }None}else{None});
 if let Some(k)=owner{crate::deck_cannon::operator(k.actor,k.lease)}
}
pub(super) fn view_rejected(hunter:u32){
 MOUNT.with(|s|if let Some(v)=s.as_mut(){if v.key.hunter==hunter{v.view=None;}});
}
// GU 2A79CC copies the local left-stick polar pair to actor+5132/5136;
// Input uses that exact pair. GU raw angle zero is right, quarter turn is
// forward/up (native 27E638 uses 0x4000-angle). Map onto the source 0..255
// controller axes. HD 109DBB6F..BBAB yaw and 109DBC1D..48 pitch use these
// integer slopes and deadzone20, one update per 30Hz logical tick.
pub(super) fn aim_axes(slot:u8,yaw:&mut u16,pitch:&mut i8,input:&Input){
 let angle=f32::from(input.stick_angle)*core::f32::consts::TAU/65536.;
 let strength=f32::from(input.stick_strength.clamp(0,255));
 let x=libm::roundf(libm::cosf(angle)*strength) as i32;
 let y=libm::roundf(libm::sinf(angle)*strength) as i32;
 let horizontal=x.abs().min(240);
 let vertical=y.abs().min(240);
 let yaw_step=if horizontal<20{0}else{64+448*(horizontal-20)/220};
 let pitch_step=if vertical<20{0}else{1+7*(vertical-20)/220};
 // Camera right basis is (-forward.z,0,forward.x); right decreases yaw.
 let base=source_yaw(slot);
 let relative=(yaw.wrapping_sub(base) as i16 as i32-x.signum()*yaw_step).clamp(-0x271c,0x271c);
 *yaw=base.wrapping_add(relative as i16 as u16);
 *pitch=(i32::from(*pitch)+y.signum()*pitch_step).clamp(-100,100) as i8;
}
fn aim_tick(v:&mut Mount,input:&Input){aim_axes(v.slot,&mut v.yaw,&mut v.pitch,input)
}
// Read-only visual ownership for the actual mounted cannon. Both stock
// controller identity and live source hunter/quest lease must still match.
pub(super) fn pose(actor:u32,lease:u32)->Option<(u8,u16,i8)>{
 let v=MOUNT.with(|s|*s)?;
 if v.key.actor!=actor||v.key.lease!=lease||!v.ready{return None}
 let h=valid(v)?;
 (h.current_action()==(16,MODE.slot)&&h.character().packed_motion()==v.packed&&
    unsafe{BANK.group(v.key.hunter,v.packed)}==Some(0)).then_some((v.slot,v.yaw,v.pitch))
}
unsafe extern "C" fn camera_yaw(h:u32)->i32{
 if let Some(yaw)=super::network::camera_yaw(h){return i32::from(yaw)}
 MOUNT.with(|s|s.filter(|v|v.key.hunter==h&&v.ready)
     .map_or(-1,|v|i32::from(v.yaw)))
}
// 109B5959 writes the authored point and direction; 109B5993 calls
// 10A97A50 with DI=20. For distances <800 it sets delta/20 and advances
// with 10A97B00. Native GU displacement integrates only the current frame;
// no unowned position writes, forced landing or teleports.
pub(super) fn align_axes(slot:u8,elapsed:&mut f32,from:[f32;3],a:&Hunter)->bool{
 let dt=a.character().scene_frames();
 if !dt.is_finite()||dt<=0.||dt>4.{return true}
 let h=a.actor_address();let goal=SLOTS[(slot-6)as usize];
 *elapsed=(*elapsed+dt*0.5).min(20.);
 let t=*elapsed/20.;
 let target:[f32;3]=core::array::from_fn(|i|from[i]+(goal[i]-from[i])*t);
 let pos=a.character().position();
 if !pos.into_iter().all(f32::is_finite){return false}
 let [dx,dy,dz]=core::array::from_fn(|i|target[i]-pos[i]);
 let yaw=source_yaw(slot)as f32*core::f32::consts::TAU/65536.;
 let sn=libm::sinf(yaw);let cs=libm::cosf(yaw);
 unsafe{
  movement::set_facing(h,source_yaw(slot));
  movement::displace_horizontal(h,dx*cs-dz*sn,dx*sn+dz*cs);
  movement::displace_vertical(h,dy);
 }
 true
}
fn align(v:&mut Mount,a:&Hunter)->bool{align_axes(v.slot,&mut v.align_elapsed,v.align_from,a)}
unsafe extern "C" fn receive(h:u32,v:u16){super::network::receive(h,v)}
unsafe extern "C" fn no_resume(_h:u32,_peer:bool,_value:u16)->bool{false}
unsafe extern "C" fn suspend(h:u32){super::network::exit(h);clear(h);}
unsafe extern "C" fn exit(h:u32,_reason:ExitReason){super::network::exit(h);clear(h);}
unsafe extern "C" fn update(h:u32,input:&Input)->u32{
 if let Some(result)=super::network::update(h,input){return result}
 let Some(mut v)=MOUNT.with(|s|*s) else{return controller::FINISH};
 let Some(a)=valid(v) else{return controller::FINISH};
 if v.key.hunter!=h||a.current_action()!=(16,MODE.slot)||v.packed==0||
   a.character().packed_motion()!=v.packed||unsafe{BANK.group(h,v.packed)}!=Some(0)||
   DEV.with(|s|s.owner!=v.key||s.awaiting_pull.is_some()){return controller::FINISH}
 let frame=a.character().motion_sample();
 if !frame.is_finite(){return controller::FINISH}
 let buttons=unsafe{Buttons::native(h)};
 let held=buttons.held&PadButton::A as u16!=0;
 let fire=!v.held&&held&&buttons.pressed&PadButton::A as u16!=0;
 v.held=held;
 if buttons.pressed&PadButton::B as u16!=0{return controller::FINISH}
 if !v.ready {
   if !align(&mut v,&a){return controller::FINISH}
   v.seen|=frame>0.&&frame<66.;
   if v.seen&&a.character().motion_ended()&&v.align_elapsed>=20.{
      let delta=square(a.character().position(),SLOTS[(v.slot-6)as usize]);
      if !delta.is_finite()||delta>4.{forge::log::prelude::warn!("T156 R61 binder alignment rejected slot={} error={}",v.slot,delta);return controller::FINISH}
      // Stay at original terminal operating pose; stock clock never advances it.
      let request=u32::from(v.packed>>8)*1000+u32::from(v.packed&255);
      if unsafe{action::play_motion(h,request,66.,0.)}!=Some(v.packed){return controller::FINISH}
      unsafe{action::set_motion_rate(h,0.);}
      v.ready=true;
      forge::log::prelude::info!("T156 R61 binder mounted slot={} source=414/514 terminal=66",v.slot);
   }
   MOUNT.with(|s|*s=Some(v));
   DEV.with(|s|s.prompt=Some(c"正在操作拘束炮..."));
   return 0
 }
 unsafe{action::set_motion_rate(h,0.);}
 let dt=a.character().scene_frames();
 if dt.is_finite()&&dt>0.&&dt<=4.{
   v.cooldown=(v.cooldown-dt*0.5).max(0.);
   v.aim_clock+=dt*0.5;
   // Shoot at the last real rendered view, not the next unsampled stick angle.
   // A fresh A edge keeps the aim steady for this dispatch.
   while v.aim_clock>=1.{v.aim_clock-=1.;if !fire{aim_tick(&mut v,input)}}
 }
 let aim=(crate::binder_camera::ordinary_deck_view(&a)&&receipt_for(v,&a).is_some()&&crate::binder_hud::sight_shown(h)).then_some((v.yaw,i32::from(v.pitch)));
 unsafe{movement::set_facing(h,v.yaw);}
 if fire{forge::log::prelude::info!("T156 R135 mounted fire edge slot={} view_ready={} presentation={}",v.slot,aim.is_some(),crate::deck_cannon::presented(v.key.actor,v.key.lease,v.slot,v.yaw,v.pitch));}
 MOUNT.with(|s|*s=Some(v)); // shot_basis reads the actual accepted per-owner aim.
 DEV.with(|s|s.prompt=Some(if s.stock==0{c"没有拘束弹    B 退出"}
   else if aim.is_none(){c"调整瞄准方向    B 退出"}else{c"A 发射    B 退出"}));
 if fire&&v.cooldown==0.&&!unsafe{item_selector_active(h)}{
    let n=DEV.with(|s|s.stock);
    if n>0 {
       if let Some((_,aim))=aim{
          // 109DD469 requests 414/514 again at sample66 before direct
          // discharge 109DD5E2. No distinct fire motion/F marker.
          let request=u32::from(v.packed>>8)*1000+u32::from(v.packed&255);
          if unsafe{action::play_motion(h,request,66.,0.)}!=Some(v.packed){return controller::FINISH}
          unsafe{action::set_motion_rate(h,0.);}
          let serial=next_receipt(v.key.lease);
          if reserve(v.key.actor,SESSION_MAGIC,serial,AMMO,v.slot.into(),aim,n)==1&&
             commit(v.key.actor,SESSION_MAGIC,serial,AMMO,n-1)==2{
             v.cooldown=40.;
             forge::log::prelude::info!("T156 R62 mounted binder discharge slot={} yaw={} aim={} stock={}",v.slot,v.yaw,aim,n-1);
          }
       }
    }
 }
 MOUNT.with(|s|*s=Some(v));
 0
}
