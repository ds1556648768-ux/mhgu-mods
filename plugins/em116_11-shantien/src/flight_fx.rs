//! Exact PC HD em116 0x411 routes for the independent eight-tick
//! flight effect. GU uses the authenticated actor's unscaled scene
//! clock; cadence is 8, its absolute original FZ phase is not portable.
use core::sync::atomic::{AtomicBool,AtomicU32,Ordering::{Acquire,Release,AcqRel}};
use mhgu_sdk::{archive,monster::context::MonsterContext,particle::{Anchor,Bank},sync::Shared};
use crate::{landing,midphase_core,rd};
const DATA:&[u8;20]=include_bytes!("flight_fx_routes.bin");
static BANK:Bank=Bank::new(cr"effect\shantien_flight_fz\particles",DATA);
static ENABLED:AtomicBool=AtomicBool::new(false);
static LIVE:[AtomicU32;160]=[const{AtomicU32::new(0)};160];
#[derive(Clone,Copy)]
struct Clock{actor:u32,lease:u32,area:u8,frames:f32,edge:bool,claimed:bool,bolts:[u32;4],cursor:usize}
const EMPTY:Clock=Clock{actor:0,lease:0,area:255,frames:0.,edge:false,claimed:false,bolts:[0;4],cursor:0};
static TICK:Shared<Clock>=Shared::new(EMPTY);
extern "C" fn release(handle:u32){
 for h in &LIVE{let _=h.compare_exchange(handle,0,AcqRel,Acquire);}
}
pub(super) fn prepare(){
 let bank=archive::bind(archive::Route{namespace:c"shantien_flight_fz",
    archive:cr"effect\shantien_flight_fz\shantien_flight_fz",dependency:None});
 if bank&&!ENABLED.load(Acquire)&&crate::ds_sdk::media::observe_release(release){
  ENABLED.store(true,Release);unsafe{BANK.preload()}
 }
}
fn clear_world(){
 for cell in &LIVE{
  let h=cell.swap(0,AcqRel);
  if h!=0{unsafe{crate::ds_sdk::media::stop_unit(h)}}
 }
}
#[cfg(feature="formal-original-deck")]
pub(super) fn checkpoint_for(actor:u32,lease:u32,room:u8)->Option<(f32,u8)>{
 TICK.with(|s|((s.actor,s.lease,s.area)==(actor,lease,room)&&s.frames.is_finite()&&s.frames>=0.&&s.bolts==[0;4]&&
 LIVE.iter().all(|u|u.load(Acquire)==0)).then_some((s.frames,(s.cursor%4)as u8)))
}
#[cfg(feature="formal-original-deck")]
pub(super) fn resume_checkpoint_for(actor:u32,lease:u32,room:u8,frames:f32,cursor:u8)->bool{
 if !frames.is_finite()||frames<0.||cursor>=4||LIVE.iter().any(|u|u.load(Acquire)!=0){return false}
 TICK.with(|s|*s=Clock{actor,lease,area:room,frames,cursor:usize::from(cursor),..EMPTY});true
}
pub(super) fn reset(){clear_world();TICK.with(|x|*x=EMPTY);}
pub(super) fn step(ctx:&MonsterContext<'_>,lease:u32){
 if lease==0||!ctx.in_active_area(){return}
 let actor=ctx.actor_address();let c=ctx.character();let area=c.area();let dt=c.scene_frames();
 if !dt.is_finite()||dt<0.{return}
 let departed=TICK.with(|s|{
  let a=s.actor!=actor||s.lease!=lease;
  let left=s.area!=area;
  if a {*s=Clock{actor,lease,area,..EMPTY}}
  else if left{s.area=area;s.bolts=[0;4];}
  #[cfg(feature="formal-original-deck")]
  for id in &mut s.bolts{
    if *id!=0&&let Some(contact)=ctx.world_attack_contact(*id)&&contact!=255{
      forge::log::prelude::info!("T156 R47 bolt contact attack={} result={}",*id,contact);
      *id=0;
    }else if *id!=0&&crate::stationary_world_network::approved_stationary_retired(ctx,*id){
      // True native release after a missed/expired bolt. Not a hit receipt.
      forge::log::prelude::info!("T156 R130 bolt native retired attack={} no contact claimed",*id);
      *id=0;
    }
  }
  let last=s.frames;s.frames+=dt*0.5; // Frontier 30 Hz, GU scene clock 60 Hz.
  // Use elapsed logic, not accumulated animation frames. A 2x animation
  // and an authentic loop both leave the eight-beat world clock alone.
  s.edge=dt>0.&&(last/8.)as u32!=(s.frames/8.)as u32;
  s.claimed=false;
  a||left
 });
 if departed{clear_world();}
}
fn spawn(route:usize,at:[f32;3])->bool{
 if !ENABLED.load(Acquire)||!at.into_iter().all(f32::is_finite){return false}
 let mut spawned=false;
 unsafe{BANK.emit_tracked(route,Anchor::World(at,0),|h|{
   if h==0{return}
   if LIVE.iter().any(|cell|cell.compare_exchange(0,h,AcqRel,Acquire).is_ok()){
    spawned=true;
   }else{crate::ds_sdk::media::stop_unit(h);}
 })}
 #[cfg(feature="formal-original-deck")] if spawned{crate::volcano_fx::peer::birth(4,route,at,[0;3],0);}
 spawned
}
fn jitter(state:&mut u16,span:f32)->f32{
 (f32::from(midphase_core::selection_step(state)&1023)-512.)*0.0020000000949949026*span
}
pub(super) fn burst(ctx:&mut MonsterContext<'_>,lease:u32,hunter:u32,at:[f32;3],span:f32,state:&mut u16){
 if hunter==0||!at.into_iter().all(f32::is_finite){return}
 let actor=ctx.actor_address();let area=ctx.character().area();
 if !TICK.with(|s|{
   if (s.actor,s.lease,s.area)!=(actor,lease,area)||!s.edge||s.claimed{return false}
   s.claimed=true;true
 }){return}
 // 112EBCD0 receives the actor-height point first; 10D0DE60
 // independently resolves the ground point and advances its rumble
 // branch. Formal deck contact uses the actual ground trace below.
 let x=at[0]+jitter(state,span);let z=at[2]+jitter(state,span);
 let _rumble_selector=if midphase_core::selection_step(state)&1!=0 {41}else{7};
 let variant=usize::from(midphase_core::selection_step(state)%3);
 spawn(variant,[x,at[1],z]);
 #[cfg(feature="formal-original-deck")]
 if area==1{
   // m71 adaptation: use one unscaled deck lightning sphere per visible
   // floor strike. Never scale it to the M139 arena-wide impact.
   if !landing::in_box([x,0.,z])||!ENABLED.load(Acquire){return}
   let Some(y)=landing::floor(ctx,[x,at[1],z])else{return};
   let position=[x,y,z];
   if !spawn(3,position){return}
   let hit=crate::stationary_world_network::spawn(ctx,&mhgu_sdk::monster::world::WorldAttack{
     row:61,yaw:0,position,scale:1.,delay:0.,elapsed:0.,damage_flags:0
   });
   if let Some(id)=hit{
     TICK.with(|s|{
       let i=s.cursor;s.bolts[i]=id;s.cursor=(i+1)%s.bolts.len();
     });
   }
   forge::log::prelude::info!("T156 R47 deck bolt at={:?} attack={:?}",position,hit);
   return
 }
 let floor=if area==1&&landing::in_box(at){
   Some(unsafe{rd::<[f32;3]>(hunter+0x40)}[1])
 }else{landing::floor(ctx,[x,at[1],z])};
 if let Some(y)=floor{spawn(3,[x,y,z]);}
}

#[cfg(feature="formal-original-deck")]
pub(super) fn checkpoint(actor:u32,lease:u32)->Option<(f32,u8)>{checkpoint_for(actor,lease,2)}
#[cfg(feature="formal-original-deck")]
pub(super) fn resume_checkpoint(actor:u32,lease:u32,frames:f32,cursor:u8)->bool{resume_checkpoint_for(actor,lease,2,frames,cursor)}

#[cfg(feature="formal-original-deck")]
pub(super) fn peer_ready()->bool{if !ENABLED.load(Acquire){prepare();}ENABLED.load(Acquire)}
#[cfg(feature="formal-original-deck")]
pub(super) unsafe fn peer_emit(route:usize,anchor:Anchor,cb:impl FnMut(u32)){if ENABLED.load(Acquire){unsafe{BANK.emit_tracked(route,anchor,cb)}}}
