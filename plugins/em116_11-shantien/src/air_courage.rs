//! Source st343 regular ballista 667, projectile kind 0x12, accepted hit
//! template row 19 -> source class 0x5e. Observe the equivalent native GU
//! normal shot; never change its damage or count firing/misses/binders.
use core::sync::atomic::{AtomicBool,Ordering};
use mhgu_sdk::{combat::damage::{self,HunterDamage},service::on_game_thread,sync::Shared};
use crate::{native,rd,runtime::entry};

const BALLISTA_SHELL:u32=0x175ff80;
const BALLISTA_MOUNT:u32=0x1764e10;
#[derive(Clone,Copy,PartialEq,Eq)]
struct Shot{shell:u32,hit:u32,request:u32,actor:u32,hunter:u32,lease:u32}
const NONE:Shot=Shot{shell:0,hit:0,request:0,actor:0,hunter:0,lease:0};
#[derive(Clone,Copy)]
struct Contact{shot:Shot,accepted:bool}
struct Count{actor:u32,lease:u32,value:i8,write:usize,live:[Shot;16],current:Option<Contact>}
const CLEAN:Count=Count{actor:0,lease:0,value:0,write:0,live:[NONE;16],current:None};
static TRACK:Shared<Count>=Shared::new(CLEAN);
static ACTIVE:AtomicBool=AtomicBool::new(false);
fn read<T:Copy>(x:u32)->T{unsafe{rd(x)}}
pub(super) fn bind(actor:u32,lease:u32){
 if !on_game_thread()||actor==0||lease==0{return}
 if !ACTIVE.load(Ordering::Acquire){
  let base=entry(0);
  #[cfg(not(feature="formal-original-deck"))]
  if read::<[u32;2]>(base+0x2b7520)!=[0xe92d41f0,0xe24dd010]||
     read::<[u32;2]>(base+0x16c0c0)!=[0xe92d4ff0,0xe28db01c]{return}
  if !damage::observe_hunter_damage(accepted){return}
  if !ACTIVE.swap(true,Ordering::AcqRel){
   forge::install_hook!(base,prepare_ballista);
   forge::install_hook!(base,scan_enemy_contact);
  }
 }
 TRACK.with(|s|*s=Count{actor,lease,..CLEAN});
}
pub(super) fn reset(actor:u32,lease:u32){TRACK.with(|s|if (s.actor,s.lease)==(actor,lease){*s=CLEAN;});}
pub(super) fn value(actor:u32,lease:u32)->i8{
 TRACK.with(|s|if (s.actor,s.lease)==(actor,lease){s.value}else{0})
}
pub(super) fn consume(actor:u32,lease:u32){
 TRACK.with(|s|if (s.actor,s.lease)==(actor,lease){s.value=0;});
}
fn capture(hunter:u32,shell:u32,hit:u32)->Option<Shot>{
 if !on_game_thread()||hunter==0||shell==0||hit!=shell+0x13a8||
     read::<u32>(shell)!=entry(BALLISTA_SHELL){return None}
 let (actor,lease,expected,room)=native::air_damage_scope()?;
 if hunter!=expected||room!=1||read::<u16>(hunter+0x2520)!=1730{return None}
 let request=read::<u32>(shell+0x136c);
 // GU stock fire 2D9D88..2D9DC4 sends request 0x1c, ordinary
 // subclass0. Request 0x1d (binder) and subclass1 do NOT count.
 if request==0||read::<[u32;3]>(request+4)!=[0x1c,0,hunter]{return None}
 let mount=read::<u32>(hunter+0x32d0);let stage=read::<u32>(entry(0x18977a0));
 if stage==0||mount==0||read::<u32>(mount)!=entry(BALLISTA_MOUNT)||read::<u8>(mount+0x1054)!=1{return None}
 let slot=read::<u32>(mount+0x15a8);
 if slot>=8{return None}
 let nth:extern "C" fn(u32,u32)->u32=unsafe{core::mem::transmute(entry(0x5041a8))};
 if nth(stage,slot)!=mount{return None}
 Some(Shot{actor,hunter,shell,hit,request,lease})
}
#[forge::hook(offset=0x2b7520)]
unsafe fn prepare_ballista(hunter:u32,shell:u32,hit:u32,side:u32,force:u32,mode:u32)->u32{
 let candidate=capture(hunter,shell,hit);
 let result=original!(hunter,shell,hit,side,force,mode);
 if let Some(q)=candidate.filter(|q|read::<u32>(q.hit+0xc)==q.shell&&
     read::<u32>(q.hit+0x70)==q.hunter&&read::<u8>(q.hit+0x6d)==1){
  TRACK.with(|s|{
   if (s.actor,s.lease)!=(q.actor,q.lease){return}
   if let Some(old)=s.live.iter_mut().find(|p|p.shell==q.shell){*old=q;return}
   s.live[s.write]=q;s.write=(s.write+1)%s.live.len();
  });
 }
 result
}
fn candidate(hit:u32,actor:u32)->Option<Shot>{
 if hit==0||actor==0||!on_game_thread(){return None}
 let (own,lease,hunter,room)=native::air_damage_scope()?;
 if actor!=own||room!=1{return None}
 let q=TRACK.with(|s|s.live.iter().copied().find(|q|(q.actor,q.lease,q.hunter,q.hit)==(own,lease,hunter,hit)))?;
 if q.shell==0||read::<u32>(q.shell)!=entry(BALLISTA_SHELL)||
    read::<u32>(q.shell+0x136c)!=q.request||
    read::<u32>(q.hit+0xc)!=q.shell||read::<u32>(q.hit+0x70)!=hunter||
    read::<u8>(q.hit+0x6d)!=1{return None}
 Some(q)
}
#[forge::hook(offset=0x16c0c0)]
unsafe fn scan_enemy_contact(manager:u32,hit:u32,actor:u32)->u32{
 if !on_game_thread(){return original!(manager,hit,actor)}
 let candidate=candidate(hit,actor);
 let previous=TRACK.with(|s|core::mem::replace(&mut s.current,candidate.map(|shot|Contact{shot,accepted:false})));
 let result=original!(manager,hit,actor);
 TRACK.with(|s|{
  if let Some(Contact{shot,accepted:true})=core::mem::replace(&mut s.current,previous) {
   if (s.actor,s.lease)==(shot.actor,shot.lease){
    if let Some(q)=s.live.iter_mut().find(|q|**q==shot){
     *q=NONE;s.value=s.value.wrapping_add(1);
    }
   }
  }
 });
 result
}
extern "C" fn accepted(hit:&HunterDamage){
 if !hit.local||hit.amount==0||!hit.source.is_none(){return}
 TRACK.with(|s|{
  if let Some(q)=s.current.as_mut(){
   if (s.actor,s.lease)==(q.shot.actor,q.shot.lease){
    // SDK emits only after the genuine stock damage queue accepts
    // this native target and contact. This requires no extra hit write.
    q.accepted=true;
   }
  }
 });
}

#[cfg(feature="formal-original-deck")]
pub(super) fn checkpoint_idle(actor:u32,lease:u32)->bool{
 TRACK.with(|s|(s.actor,s.lease)==(actor,lease)&&s.value==0&&s.current.is_none()&&s.live.iter().all(|q|q.shell==0))
}

#[cfg(feature="formal-original-deck")]
pub(super) fn checkpoint_count(actor:u32,lease:u32)->Option<i8>{TRACK.with(|s|((s.actor,s.lease)==(actor,lease)&&s.current.is_none()&&s.live.iter().all(|q|q.shell==0)).then_some(s.value))}
#[cfg(feature="formal-original-deck")]
pub(super) fn resume_count(actor:u32,lease:u32,value:i8)->bool{TRACK.with(|s|if (s.actor,s.lease)==(actor,lease)&&s.current.is_none()&&s.live.iter().all(|q|q.shell==0){s.value=value;true}else{false})}
