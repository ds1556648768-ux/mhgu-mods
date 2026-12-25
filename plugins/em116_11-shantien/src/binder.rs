//! Private develop-only receipt and projectile bridge for original st343 binder.
//! Formal m71 uses lease-local ammunition, separate from the optional GU pouch fixture.
use mhgu_sdk::{monster::context::MonsterContext,service::on_game_thread,sync::Shared};
use crate::{native,rd,SESSION_MAGIC};
#[cfg(feature="formal-original-deck")]
#[path="binder_mount.rs"]
mod mount;
#[cfg(feature="formal-original-deck")]
#[path="binder_network.rs"] pub(super) mod network;
#[path="binder_projectile.rs"]
mod visual;
#[path="binder_sight.rs"] pub(crate) mod sight;
include!("binder_shots.rs");
const AMMO:u32=6638;
const STAGE:u32=343;
const PICKUP:[f32;3]=[8396.,20.,10434.];
const SLOTS:[[f32;3];3]=[[7975.60009765625,49.,7111.],[6469.,49.,9145.],[9481.,49.,9145.]];
const ORIGINS:[[f32;3];3]=[[7975.6,149.,6940.1],[6298.1,149.,9145.],[9651.9,149.,9145.]];
const PROJECTILE_RADIUS:f32=50.;
const ORIGINAL_HEAD_RADIUS:f32=120.;
const TARGET_JOINT:u16=54;
#[repr(C)]
#[derive(Clone,Copy,PartialEq)]
struct Key{actor:u32,hunter:u32,room:u32,lease:u32}
const ZERO_KEY:Key=Key{actor:0,hunter:0,room:255,lease:0};
#[derive(Clone,Copy)]
struct Ticket {nonce:u32,kind:u32,before:u32,delta:[f32;3],origin:[f32;3],sight:Option<sight::Sight>}
#[derive(Clone,Copy)]
struct Shot {serial:u32,slot:u32,tick:u32,position:[f32;3],velocity:[f32;3],last_head:Option<[f32;3]>,nearest:f32,checks:u32,gated:u32,sight:Option<sight::Sight>,visibility:sight::Gate}
#[derive(Clone,Copy)]
struct State {
 prompt:Option<&'static core::ffi::CStr>,held:bool,armed_slot:u8,owner:Key,last:u32,stock:u32,pending:Option<Ticket>,shots:[Option<Shot>;3],elapsed:f32,
 awaiting_pull:Option<(u32,u32)>,samples:u32,expired:u32,contact_checks:u32,
}
const EMPTY:State=State{prompt:None,held:false,armed_slot:0,owner:ZERO_KEY,last:0,stock:0,pending:None,shots:[None;3],elapsed:0.,
    awaiting_pull:None,samples:0,expired:0,contact_checks:0};
static DEV:Shared<State>=Shared::new(EMPTY);
pub(super) fn drop_lease(lease:u32){visual::retire(lease);#[cfg(feature="formal-original-deck")] mount::release(lease);crate::binder_facility::release(lease);crate::binder_pull::clear(lease);crate::binder_pouch::release(lease);DEV.with(|s|if lease==s.owner.lease{*s=EMPTY;});}
pub(super) fn next_receipt(lease:u32)->u32{DEV.with(|s|if s.owner.lease==lease{s.last.checked_add(1).unwrap_or(0)}else{0})}
pub(super) fn pull_receipt(lease:u32)->Option<(u32,u32)>{#[cfg(feature="formal-original-deck")] if let Some(r)=network::fire::pull_receipt(lease){return Some(r)} DEV.with(|s|if s.owner.lease==lease{s.awaiting_pull}else{None})}
pub(super) fn finish_pull(lease:u32,serial:u32){#[cfg(feature="formal-original-deck")] network::fire::finish_pull(lease,serial);DEV.with(|s|if s.owner.lease==lease&&s.awaiting_pull.is_some_and(|(_,n)|n==serial){s.awaiting_pull=None;});}
fn owned(actor:u32)->Option<Key>{
 #[cfg(feature="formal-original-deck")]
 let (lease,hunter,room)=native::binder_owner_scope(actor)?;
 #[cfg(not(feature="formal-original-deck"))]
 let (lease,hunter,room)=native::binder_scope(actor)?;
 Some(Key{actor,hunter,room,lease})
}
fn square(a:[f32;3],b:[f32;3])->f32{let d=[a[0]-b[0],a[1]-b[1],a[2]-b[2]];dot(d,d)}
fn dot(a:[f32;3],b:[f32;3])->f32{a[0]*b[0]+a[1]*b[1]+a[2]*b[2]}
// One source-axis launch used by the projectile and the mounted view. Original
// HD 11260CD8/11260D77: actual yaw, rotated [0,100,170.9] muzzle offset.
// The verified VELOCITY_BITS tables contain the exact source 500u/tick vector.
#[cfg(feature="formal-original-deck")]
fn launch_trajectory(hp:[f32;3],kind:u8,yaw:u16,aim:i8)->Option<([f32;3],[f32;3])>{
 if !(6..=8).contains(&kind)||!(-100..=100).contains(&aim)||!hp.into_iter().all(f32::is_finite){return None}
 let j=usize::from(kind-6);
 let v=VELOCITY_BITS[j][(i32::from(aim)+128) as usize].map(f32::from_bits);
 let delta=yaw.wrapping_sub(mount::source_yaw(kind)) as i16 as f32*core::f32::consts::TAU/65536.;
 let (sn,cs)=(libm::sinf(delta),libm::cosf(delta));
 let az=yaw as f32*core::f32::consts::TAU/65536.;
 Some(([hp[0]+170.9*libm::sinf(az),hp[1]+100.,hp[2]+170.9*libm::cosf(az)],
       [v[0]*cs+v[2]*sn,v[1],v[2]*cs-v[0]*sn]))
}
#[cfg(feature="formal-original-deck")]
pub(super) fn mount_view(hunter:u32)->Option<(u8,u16,i8,[f32;3],[f32;3])>{network::view(hunter).or_else(||mount::view(hunter))}
#[cfg(feature="formal-original-deck")]
pub(super) fn view_accepted(hunter:u32,slot:u8,yaw:u16,pitch:i8,origin:[f32;3],velocity:[f32;3],sight:sight::Sight){if !network::view_accepted(hunter,slot,yaw,pitch,origin,velocity,sight){mount::view_accepted(hunter,slot,yaw,pitch,origin,velocity,sight);}}
#[cfg(feature="formal-original-deck")]
pub(super) fn view_rejected(hunter:u32){network::view_rejected(hunter);mount::view_rejected(hunter);}
fn source_station(pos:[f32;3],goal:[f32;3],radius:f32)->bool{
 // 23585d0/n0 clear task rows6..9, original HD 10A95650:
 // horizontal radius inclusive, vertical interval [y-50,y+50).
 let x=pos[0]-goal[0];let z=pos[2]-goal[2];
 pos[1]>=goal[1]-50.&&pos[1]<goal[1]+50.&&x*x+z*z<=radius*radius
}
/// Sandbox entry: *only* builds a local receipt broker with zero ammo. There
/// is no caller from normal game flow/no production item definition registered.
#[unsafe(no_mangle)]
pub extern "C" fn shantien_binder_dev_bind(actor:u32,abi:u32,source_stage:u32)->u32{
 if !on_game_thread()||abi!=SESSION_MAGIC||source_stage!=STAGE{return 0}
 let Some(k)=owned(actor)else{return 0};
 DEV.with(|s|{
  if s.owner==k {return 0}
  *s=State{owner:k,..EMPTY};
  1
 })
}
/// Reserve transaction before any external pouch write. kind=0 is the
/// authored deck collection point; kind=6..8 is the authored special cannon.
/// aim is the original signed controller sample, not guessed GU button mapping.
/// Returns 0 on any mismatch, including wrong room, actor and empty stock.
#[unsafe(no_mangle)]
pub extern "C" fn shantien_binder_dev_reserve(actor:u32,abi:u32,receipt_serial:u32,item:u32,kind:u32,aim:i32,before:u32)->u32{
 if crate::binder_pouch::in_use(actor){return 0}
 reserve(actor,abi,receipt_serial,item,kind,aim,before)
}
pub(super) fn reserve(actor:u32,abi:u32,receipt_serial:u32,item:u32,kind:u32,aim:i32,before:u32)->u32{

 if !on_game_thread()||abi!=SESSION_MAGIC||item!=AMMO||receipt_serial==0||before>10{return 0}
 let Some(k)=owned(actor)else{return 0};
 let hp=unsafe{rd::<[f32;3]>(k.hunter+64)};
 if !hp.into_iter().all(f32::is_finite){return 0}
 let (delta,origin,sight)=if kind==0{
   if square(hp,PICKUP)>200.*200.||aim!=0{return 0}
   ([0.;3],[0.;3],None)
 }else{
   if !(6..=8).contains(&kind)||before==0||!(-128..=127).contains(&aim){return 0}
   let j=(kind-6)as usize;
   if !source_station(hp,SLOTS[j],180.){return 0}
   #[cfg(feature="formal-original-deck")]
   {
     let Some((_yaw,pitch,origin,velocity,sight))=mount::shot_basis(k,j) else{return 0};
     if aim!=i32::from(pitch){return 0}
     // Use the same real native projection-accepted line, not a second
     // recalculation from an unacknowledged camera or a drifted hunter.
     (velocity,origin,Some(sight))
   }
   #[cfg(not(feature="formal-original-deck"))]
   {(VELOCITY_BITS[j][(aim+128)as usize].map(f32::from_bits),ORIGINS[j],None)}
 };
 DEV.with(|s|{
   if s.owner!=k||s.pending.is_some()||s.awaiting_pull.is_some()||before!=s.stock||receipt_serial<=s.last||
      (kind>=6&&s.shots[(kind-6)as usize].is_some()) {return 0}
   s.last=receipt_serial;
   s.pending=Some(Ticket{nonce:receipt_serial,kind,before,delta,origin,sight});
   1
 })
}
/// Commit an observed positive pickup delta or an exact one-ammo debit.
/// Source pickup quantity/carry cap are not inferred. The caller must be an
/// authoritative inventory adapter; none is installed by this dev probe.
/// A failed wallet write (after==before) is consumed and creates no shot.
#[unsafe(no_mangle)]
pub extern "C" fn shantien_binder_dev_commit(actor:u32,abi:u32,receipt_serial:u32,item:u32,observed_after:u32)->u32{
 if crate::binder_pouch::in_use(actor){return 0}
 commit(actor,abi,receipt_serial,item,observed_after)
}
pub(super) fn commit(actor:u32,abi:u32,receipt_serial:u32,item:u32,observed_after:u32)->u32{
 if !on_game_thread()||abi!=SESSION_MAGIC||item!=AMMO||observed_after>10{return 0}
 let Some(k)=owned(actor)else{return 0};
 DEV.with(|s|{
   if s.owner!=k{return 0}
   let Some(p)=s.pending else{return 0};
   if p.nonce!=receipt_serial{return 0}
   s.pending=None;
   if p.kind==0{
      if observed_after<=p.before{return 0}
      s.stock=observed_after;
      return 1
   }
   if observed_after+1!=p.before||s.awaiting_pull.is_some(){return 0}
   let j=(p.kind-6)as usize;
   if s.shots[j].is_some(){return 0}
   s.stock=observed_after;
   s.shots[j]=Some(Shot{serial:p.nonce,slot:p.kind,tick:0,position:p.origin,velocity:p.delta,last_head:None,nearest:f32::INFINITY,checks:0,gated:0,sight:p.sight,visibility:sight::Gate::default()});
   forge::log::prelude::info!("T156 R62 shot serial={} slot={} muzzle={:?} delta30={:?}",p.nonce,p.kind,p.origin,p.delta);
   2
 })
}
#[cfg(feature="formal-original-deck")]
pub(super) fn aiming(hunter:u32)->bool{
 network::aiming(hunter)||mount::ready(hunter)
}
#[cfg(feature="formal-original-deck")]
pub(super) fn mount_pose(actor:u32,lease:u32)->Option<(u8,u16,i8)>{mount::pose(actor,lease)}
#[cfg(feature="formal-original-deck")]
pub(super) fn stock(hunter:u32)->u16{if let Some(n)=network::stock(hunter){return n}DEV.with(|s|if s.owner.hunter==hunter{s.stock as u16}else{0})}
#[cfg(feature="formal-original-deck")]
fn available(h:&mhgu_sdk::hunter::Hunter<'_>,k:Key)->bool{
 use mhgu_sdk::weapon::style::{movement,action,input::{commands_enabled,item_selector_active}};
 if !crate::formal_deck::actual_hunt(Some(1))||k.room!=1||k.hunter!=h.actor_address()||!h.is_quest()||!h.in_displayed_area()||h.airborne()||
    !crate::binder_camera::ordinary_deck_view(h)||unsafe{!h.is_alive()||h.is_restrained()||action::forced(k.hunter)||
    action::weapon_drawn(k.hunter)||!commands_enabled(k.hunter)||item_selector_active(k.hunter)}{return false}
 let a=h.current_action();movement::ground_idle(a)||movement::sheathed_movement(a)
}
#[cfg(feature="formal-original-deck")]
pub(super) fn prompt(hunter:u32)->Option<&'static core::ffi::CStr>{
 if let Some(p)=network::prompt(hunter){return Some(p)}
 let s=DEV.with(|s|*s);
 if s.owner.hunter!=hunter||owned(s.owner.actor)!=Some(s.owner){return None}
 if s.awaiting_pull.is_some(){return None}
 if mount::active(s.owner){return s.prompt.filter(|p|[c"正在操作拘束炮...",c"没有拘束弹    B 退出",c"调整瞄准方向    B 退出",c"A 发射    B 退出"].contains(p))}
 let h=unsafe{mhgu_sdk::hunter::Hunter::local()}?;
 if !available(&h,s.owner){return None}
 let p=h.character().position();
 if square(p,PICKUP)<=200.*200.&&s.stock<10{return s.prompt.filter(|v|*v==c"A  采集拘束弹")}
 if SLOTS.iter().any(|g|source_station(p,*g,180.)){return s.prompt.filter(|v|*v==c"A  操作拘束炮")}
 None
}
#[cfg(feature="formal-original-deck")]
pub(super) fn interact(ctx:&MonsterContext<'_>,lease:u32,phase:u8){
 if crate::gong_network::scope().is_some(){return} // Multiplayer pickup uses real local member ledger, never solo DEV.
 use mhgu_sdk::weapon::style::input::{Buttons,PadButton,item_selector_active};
 let actor=ctx.actor_address();
 let Some(k)=owned(actor)else{return};
 if k.lease!=lease||k.room!=1||phase>2||crate::binder_pouch::in_use(actor){DEV.with(|s|if s.owner==k{s.prompt=None});return}
 let Some(h)=(unsafe{mhgu_sdk::hunter::Hunter::local()})else{return};
 if mount::active(k){return}
 let mask=PadButton::A as u16;
 let pad=unsafe{Buttons::native(k.hunter)};
 let held=pad.held&mask!=0;
 let (edge,n,busy,_armed)=DEV.with(|s|{
   if s.owner!=k{
     *s=State{owner:k,held,..EMPTY};
     forge::log::prelude::info!("T156 R47 deck binder active lease={}",lease);
   }
   s.prompt=None;
   let edge=!s.held&&held&&pad.pressed&mask!=0;
   s.held=held;
   let armed=core::mem::take(&mut s.armed_slot);
   (edge,s.stock,s.awaiting_pull.is_some(),armed)
 });
 mount::prepare();
 if busy||!available(&h,k)||h.actor_address()!=k.hunter||!h.in_displayed_area()||h.airborne()||
    unsafe{!h.is_alive()||h.is_restrained()||item_selector_active(k.hunter)}||
    ctx.character().scene_frames()<=0.{return}
 let pos=unsafe{rd::<[f32;3]>(k.hunter+64)};
 let show=|label:&'static core::ffi::CStr|DEV.with(|s|s.prompt=Some(label));
 let serial=next_receipt(lease);
 if square(pos,PICKUP)<=200.*200.{
   if n<10{show(c"A  采集拘束弹");}
   if edge&&n<10&&reserve(actor,SESSION_MAGIC,serial,AMMO,0,0,n)==1&&
       commit(actor,SESSION_MAGIC,serial,AMMO,n+1)==1{
     forge::log::prelude::info!("T156 R47 gather stock={}",n+1);
   }
   return
 }
 let Some(_j)=SLOTS.iter().position(|p|source_station(pos,*p,180.))else{

   return
 };
 show(c"A  操作拘束炮");

}
fn in_window(hp:u32,max:u32)->bool{
 max!=0&&hp<=max&&u64::from(hp)*100>=u64::from(max)*41
}
fn sphere_center(ctx:&MonsterContext<'_>)->Option<([f32;3],f32)>{
 let m=ctx.character().joint_transform(TARGET_JOINT)?;
 if !m.into_iter().all(f32::is_finite){return None}
 let scale=ctx.character().scale();
 if !scale.into_iter().all(|v|v.is_finite()&&v>0.)|| (scale[0]-scale[1]).abs()>0.01||(scale[0]-scale[2]).abs()>0.01{return None}
 let center=core::array::from_fn(|j|m[12+j]+15.*m[4+j]-20.*m[8+j]);
 Some((center,ORIGINAL_HEAD_RADIUS*scale[0]))
}
fn separation_squared(start:[f32;3],end:[f32;3],p:[f32;3])->f32{
 let a: [f32;3]=core::array::from_fn(|j|p[j]-start[j]);
 let b:[f32;3]=core::array::from_fn(|j|end[j]-start[j]);
 let d=dot(b,b);
 if !d.is_finite(){return f32::INFINITY}
 if d<=0.{return square(start,p)}
 let t=(dot(a,b)/d).clamp(0.,1.);
 square(p,core::array::from_fn(|j|start[j]+t*b[j]))
}
pub(super) fn step(ctx:&MonsterContext<'_>,lease:u32){
 #[cfg(feature="formal-original-deck")]
 if crate::gong_network::scope().is_some(){return} // multiplayer owner has a separate visual and source clock.
 let actor=ctx.actor_address();
 step_inner(ctx,lease);
 let shots=DEV.with(|s|if s.owner.actor==actor&&s.owner.lease==lease{s.shots}else{[None;3]});
 visual::sync(actor,lease,shots);
}
fn step_inner(ctx:&MonsterContext<'_>,lease:u32){
 if crate::binder_pouch::should_purge(ctx.actor_address(),lease){drop_lease(lease);return}
 let has=DEV.with(|s| s.owner.actor==ctx.actor_address()&&s.owner.lease==lease
 && s.pending.is_none() && s.awaiting_pull.is_none() && s.shots.iter().any(Option::is_some));
 if !has{return}
 let Some(k)=owned(ctx.actor_address())else{
   // Losing the firing window expires shots, not the hunter's remaining ammunition.
   DEV.with(|s|{s.shots=[None;3];s.elapsed=0.;});return
 };
 let st=unsafe{rd::<u32>(ctx.actor_address()+0x1428)};
 let hp=ctx.health();
 // Source caster need not be nearby the hit by the time the shot arrives,
 // but the intended monster must still meet source class-95 deck gates.
 let eligible=st!=0&&in_window(hp.0,hp.1)&&
   unsafe{rd::<u8>(st+442)==1}&&
   crate::native::source_phase(ctx.actor_address(),lease,st).is_some_and(|p|p!=0);
 let sphere=if eligible{sphere_center(ctx)}else{None};
 #[cfg(feature="formal-original-deck")]
 let ordinary=unsafe{mhgu_sdk::hunter::Hunter::local()}.is_some_and(|h|h.actor_address()==k.hunter&&crate::binder_camera::ordinary_deck_view(&h));
 let dt=ctx.character().scene_frames();
 if !dt.is_finite()||dt<=0.||dt>4.{return}
 DEV.with(|s|{
   if s.owner!=k{return}
   // Original class22 age and movement use 30Hz; GU scene_frames is 60Hz.
   s.elapsed+=dt*0.5;
   while s.elapsed>=1. {
     s.elapsed-=1.;
     for cell in &mut s.shots {
       let Some(mut q)=*cell else{continue};
       q.tick+=1;
       if q.tick==1{q.last_head=sphere.map(|x|x.0);*cell=Some(q);continue} // authored first update is zero displacement
       let prior=q.position;
       for (x,v) in q.position.iter_mut().zip(q.velocity){*x+=v}
       s.samples=s.samples.saturating_add(1);
       if q.tick>=32 {
         forge::log::prelude::info!("T156 R78 missed serial={} slot={} qualified_frames={} phase_gated={} head_nearest={} in_diamond_points={} hidden={} no_scene={} non_gameplay_camera={} end={:?}",q.serial,q.slot,q.checks,q.gated,libm::sqrtf(q.nearest),q.visibility.seen,q.visibility.behind,q.visibility.gated,q.visibility.cinema,q.position);
         *cell=None;s.expired+=1;continue
       } // source flag deactivates on this update
       #[cfg(feature="formal-original-deck")]
       if eligible&&ordinary{
         q.checks+=1;s.contact_checks=s.contact_checks.saturating_add(1);
         if let Some((center,_))=sphere{let before=q.last_head.unwrap_or(center);
           q.nearest=q.nearest.min(separation_squared(core::array::from_fn(|i|prior[i]-before[i]),core::array::from_fn(|i|q.position[i]-center[i]),[0.;3]));q.last_head=Some(center);}
         if let Some(v)=q.sight.and_then(|view|sight::contact(ctx,view,prior,q.position,&mut q.visibility)){
           forge::log::prelude::info!("T156 R78 visible diamond body CONTACT pending pull only serial={} slot={} age={} bdd_row={} part={} point={:?}",q.serial,q.slot,q.tick,v.row,v.part,v.point);
           s.awaiting_pull=Some((q.slot,q.serial));s.shots=[None;3];return
         }
       }else{q.last_head=None;if !eligible{q.gated+=1;}if !ordinary{q.visibility.cinema+=1;}}
       #[cfg(not(feature="formal-original-deck"))]
       if let Some((center,r))=sphere{
         s.contact_checks=s.contact_checks.saturating_add(1);
         q.checks=q.checks.saturating_add(1);
         // A moving head must be tested in the same source-tick reference
         // frame as the moving shot. Sweep the relative segment, not a
         // static head at the end of both motions; preserve the original radii.
         let head_before=q.last_head.unwrap_or(center);
         let start=core::array::from_fn(|j|prior[j]-head_before[j]);
         let end=core::array::from_fn(|j|q.position[j]-center[j]);
         let near=separation_squared(start,end,[0.;3]);
         q.last_head=Some(center);q.nearest=q.nearest.min(near);
         if near<=(r+PROJECTILE_RADIUS)*(r+PROJECTILE_RADIUS){
           forge::log::prelude::info!("T156 R64 binder geometry contact serial={} slot={} tick={} distance={} combined_radius={} head={:?}",q.serial,q.slot,q.tick,libm::sqrtf(near),r+PROJECTILE_RADIUS,center);
           s.awaiting_pull=Some((q.slot,q.serial));
           s.shots=[None;3];return
         }
       }else{q.last_head=None;q.gated=q.gated.saturating_add(1);}
       *cell=Some(q);
     }
   }
 })
}
/// Independent readback, never starts a cutscene, changes monster posture,
/// HP, source phase, player's controls, save state or creates a public action.
#[unsafe(no_mangle)]
pub extern "C" fn shantien_binder_dev_read(actor:u32,abi:u32,what:u32)->u32{
 read(actor,abi,what)
}
pub(super) fn read(actor:u32,abi:u32,what:u32)->u32{
 if !on_game_thread()||abi!=SESSION_MAGIC{return 0}
 let Some(k)=owned(actor)else{return 0};
 DEV.with(|s|{
   if s.owner!=k{return 0}
   match what {
    0=>1,1=>s.stock,2=>s.pending.map_or(0,|t|t.nonce),
    3=>s.awaiting_pull.map_or(0,|(slot,_)|slot),4=>s.awaiting_pull.map_or(0,|(_,serial)|serial),
    5=>s.shots.iter().flatten().count() as u32,6=>s.samples,7=>s.expired,
    8=>0, // original evcam duration is absent; pull meter intentionally locked
    9=>s.contact_checks,
    16..=30=>{
     // Pure inspectable projectile time/position for cloud evidence.
     let i=what-16;let j=(i/5)as usize;
     s.shots[j].map_or(0,|q|match i%5{0=>q.serial,1=>q.tick,axis=>q.position[(axis-2)as usize].to_bits()})
    }
    _=>0
   }
 })
}

#[cfg(feature="formal-original-deck")]
pub(super) fn checkpoint_idle()->bool{DEV.with(|s|s.stock==0&&s.last==0&&s.pending.is_none()&&s.awaiting_pull.is_none()&&s.shots.iter().all(Option::is_none))&&network::checkpoint_idle()}


pub(super) fn settled_peer()->bool{DEV.with(|s|s.pending.is_none()&&s.awaiting_pull.is_none()&&s.shots.iter().all(Option::is_none))&&network::settled_peer()}
pub(super) fn settled_stock()->Option<([u16;4],[u32;4])>{if !settled_peer(){return None}network::settled_stock()}
