//! Optional exact Shantien particle routes, independent of HDE/HTS and AI.
use core::sync::atomic::{AtomicBool,AtomicU32,Ordering::{Acquire,AcqRel,Release}};
use mhgu_sdk::{archive,particle::{self,Anchor,Bank}};
const DATA:&[u8;52]=include_bytes!("volcano_fx_routes.bin");
static BANK:Bank=Bank::new(cr"effect\shantien_volcano_fz\particles",DATA);
// Scene-owned source bank. Offset and layer counts are read back from
// converted st344/31/5, not em116's incompatible similarly numbered bank.
static STAGE:Bank=Bank::new(cr"effect\shantien_st344_fz\particles",include_bytes!("volcano_stage_fx_route.bin"));
static STAGE_AVAILABLE:AtomicBool=AtomicBool::new(false);
static DECK:Bank=Bank::new(cr"effect\shantien_deck_fz\particles",include_bytes!("deck_fx_routes.bin"));
static DECK_AVAILABLE:AtomicBool=AtomicBool::new(false);
static AVAILABLE:AtomicBool=AtomicBool::new(false);
static TOKEN:AtomicU32=AtomicU32::new(1);
// Team full em116 conversion yielded exact 1042:3, child 1042:4, and
// 1043:3. R80 preserves their index positions and appends audited motion-event routes.
static RECOVERED:Bank=Bank::new(cr"effect\frontier_em116_11\particles",include_bytes!("recovered_fx_routes.bin"));
static RECOVERED_AVAILABLE:AtomicBool=AtomicBool::new(false);
use mhfz_sdk::effects::{ChildClock,ChildEmitter};
use mhgu_sdk::sync::Shared;
#[cfg(feature="formal-original-deck")]
#[path="world_visual_peer.rs"] pub(super) mod peer;
static RECOVERED_CHILD:Shared<Option<(u32,ChildClock)>>=Shared::new(None);
const RECOVERED_TRACK:[ChildEmitter;1]=[ChildEmitter{route:1,delay:0,interval:2,life:3000,offset:[0.;3]}];
pub(super) fn prepare_recovered()->bool{
 if RECOVERED_AVAILABLE.load(Acquire){return true}
 if !archive::bind(archive::Route{namespace:c"frontier_em116_11",archive:cr"effect\frontier_em116_11\shantien_recovered_fx",dependency:None})||!crate::ds_sdk::media::observe_release(release){return false}
 RECOVERED_AVAILABLE.store(true,Release);unsafe{RECOVERED.preload()};true
}
pub(super) fn recovered_ready()->bool{RECOVERED_AVAILABLE.load(Acquire)}
pub(super) fn stage_ready()->bool{STAGE_AVAILABLE.load(Acquire)}
pub(super) unsafe fn emit_motion(route:usize,anchor:Anchor,accepted:impl FnMut(u32)){
 if RECOVERED_AVAILABLE.load(Acquire){unsafe{RECOVERED.emit_tracked(route,anchor,accepted)}}
}
pub(super) unsafe fn emit_m103(anchor:Anchor,accepted:impl FnMut(u32)){
 if RECOVERED_AVAILABLE.load(Acquire){unsafe{RECOVERED.emit_tracked(2,anchor,accepted)}}
}
pub(super) fn start_recovered_beam(at:[f32;3])->u32{
 if !RECOVERED_AVAILABLE.load(Acquire)||!at.into_iter().all(f32::is_finite){return 0}
 let id=allocate();
 if let Some(prior)=RECOVERED_CHILD.with(|s|s.replace((id,ChildClock::default())).map(|x|x.0)){clear(Some(prior));}
 emit_from(&RECOVERED,0,at,[0;3],id);id
}
pub(super) fn pulse_recovered_beam(id:u32,at:[f32;3],bank_delta:f32){
 if id==0||!at.into_iter().all(f32::is_finite){return}
 RECOVERED_CHILD.with(|s|{
  let Some((owner,clock))=s.as_mut()else{return};if *owner!=id{return}
  clock.advance(bank_delta,&RECOVERED_TRACK,f32::INFINITY,|child|emit_from(&RECOVERED,child.route,child.world_position(at),[0;3],id));
 });
}

struct Slot{unit:AtomicU32,owner:AtomicU32}
impl Slot{const EMPTY:Self=Self{unit:AtomicU32::new(0),owner:AtomicU32::new(0)};}
static LIVE:[Slot;384]=[const{Slot::EMPTY};384];
extern "C" fn release(unit:u32){
 for slot in &LIVE{let _=slot.unit.compare_exchange(unit,0,AcqRel,Acquire);}
}
pub(super) fn prepare(){
 let registered=archive::bind(archive::Route{namespace:c"shantien_volcano_fz",
    archive:cr"effect\shantien_volcano_fz\shantien_volcano_fz",dependency:None});
 if registered&&!AVAILABLE.load(Acquire)&&crate::ds_sdk::media::observe_release(release){
   AVAILABLE.store(true,Release);unsafe{BANK.preload()}
 }
 let stage=archive::bind(archive::Route{namespace:c"shantien_st344_fz",
    archive:cr"effect\shantien_st344_fz\shantien_st344_fz",dependency:None});
 if stage&&!STAGE_AVAILABLE.load(Acquire)&&crate::ds_sdk::media::observe_release(release){
   STAGE_AVAILABLE.store(true,Release);unsafe{STAGE.preload()}
 }
}
pub(super) fn prepare_deck(){
 let registered=archive::bind(archive::Route{namespace:c"shantien_deck_fz",
    archive:cr"effect\shantien_deck_fz\shantien_deck_fz",dependency:None});
 if registered&&!DECK_AVAILABLE.load(Acquire)&&crate::ds_sdk::media::observe_release(release){
   DECK_AVAILABLE.store(true,Release);unsafe{DECK.preload()}
 }
}
/// st343 actor origin, no yaw. This pair does not open a hit/reaction volume.
pub(super) fn deck_pair(at:[f32;3])->u32{
 if !DECK_AVAILABLE.load(Acquire){return 0}
 let id=allocate();
 emit_from(&DECK,0,at,[0;3],id);emit_from(&DECK,1,at,[0;3],id);id
}
fn allocate()->u32{ TOKEN.try_update(AcqRel,Acquire,|n|Some(n.wrapping_add(1).max(1))).unwrap_or(1) }
fn emit(i:usize,at:[f32;3],angles:[u16;3],owner:u32){
 if AVAILABLE.load(Acquire){emit_from(&BANK,i,at,angles,owner);}
}
fn emit_from(bank:&Bank,i:usize,at:[f32;3],angles:[u16;3],owner:u32){
 if !at.into_iter().all(f32::is_finite){return}
 let mut accepted=false;
 unsafe{ bank.emit_tracked(i,Anchor::RotatedWorld(at,angles),|h|{
   if h==0{return}
   for slot in &LIVE{
    if slot.unit.compare_exchange(0,h,AcqRel,Acquire).is_ok(){slot.owner.store(owner,Release);accepted=true;return}
   }
   crate::ds_sdk::media::stop_unit(h);
 }); }
 #[cfg(feature="formal-original-deck")] if accepted{
  let code=if core::ptr::eq(bank,&BANK){0}else if core::ptr::eq(bank,&RECOVERED){1}else if core::ptr::eq(bank,&STAGE){2}else if core::ptr::eq(bank,&DECK){3}else{return};
  peer::birth(code,i,at,angles,owner);
 }
}
/// The original 113D6500 call emits at the unrotated actor world
/// origin, independently of the F170 hit and the F300 terrain switch.
pub(super) fn storm_46(at:[f32;3]){
 if STAGE_AVAILABLE.load(Acquire){emit_from(&STAGE,0,at,[0;3],0);}
}
/// Original st344 Class77 81 impact visual at measured terrain Y;
/// do not fall back to the deck's 0x411:8 or spawn another hit.
pub(super) fn impact_35(at:[f32;3]){
 if STAGE_AVAILABLE.load(Acquire){emit_from(&STAGE,1,at,[0;3],0);}
}
pub(super) fn at(i:usize,p:[f32;3],yaw:u16){
 #[cfg(feature="formal-original-deck")]
 if crate::world_child_fx::has_tracks(i){
   let id=allocate();emit(i,p,[0,yaw,0],id);
   if LIVE.iter().any(|s|s.owner.load(Acquire)==id&&s.unit.load(Acquire)!=0){
      crate::world_child_fx::birth(i,id,p);
   }
   return
 }
 emit(i,p,[0,yaw,0],0);
}
pub(super) fn moving(i:usize,p:[f32;3],pitch:u16,yaw:u16)->u32{
 if !AVAILABLE.load(Acquire){return 0}
 let id=allocate();emit(i,p,[pitch,yaw,0],id);
 #[cfg(feature="formal-original-deck")]
 if crate::world_child_fx::has_tracks(i)&&LIVE.iter().any(|s|s.owner.load(Acquire)==id&&s.unit.load(Acquire)!=0){
    crate::world_child_fx::birth(i,id,p);
 }
 id
}
// Recovered bank excludes the older volcano bank's independent ChildClock IDs.
#[inline(never)]
pub(super) fn moving_recovered(i:usize,p:[f32;3],pitch:u16,yaw:u16)->u32{
 if !RECOVERED_AVAILABLE.load(Acquire){return 0}
 let id=allocate();emit_from(&RECOVERED,i,p,[pitch,yaw,0],id);id
}
#[inline(never)]
pub(super) fn at_recovered(i:usize,p:[f32;3]){
 if RECOVERED_AVAILABLE.load(Acquire){emit_from(&RECOVERED,i,p,[0;3],0)}
}
pub(super) unsafe fn emit_stage_motion(route:usize,anchor:Anchor,accepted:impl FnMut(u32)){
 if STAGE_AVAILABLE.load(Acquire){unsafe{STAGE.emit_tracked(route,anchor,accepted)}}
}
#[inline(never)]
pub(super) fn moving_stage(route:usize,p:[f32;3],pitch:u16,yaw:u16)->u32{
 if !STAGE_AVAILABLE.load(Acquire){return 0}
 let id=allocate();emit_from(&STAGE,route,p,[pitch,yaw,0],id);id
}
#[inline(never)]
pub(super) fn at_stage(route:usize,p:[f32;3]){
 if STAGE_AVAILABLE.load(Acquire){emit_from(&STAGE,route,p,[0;3],0)}
}
pub(super) fn follow(id:u32,at:[f32;3]){
 if id==0||!at.into_iter().all(f32::is_finite){return}
 #[cfg(feature="formal-original-deck")]
 crate::world_child_fx::follow(id,at);
 let mut moved=false;
 for slot in &LIVE{if slot.owner.load(Acquire)==id{
   let u=slot.unit.load(Acquire);if u!=0{unsafe{particle::move_world_unit(u,at);}moved=true;}
 }}
 #[cfg(feature="formal-original-deck")] if moved{peer::moved(id,at);}
}
fn clear(owner:Option<u32>){
 for slot in &LIVE{if owner.is_none_or(|id|id==slot.owner.load(Acquire)){
   let unit=slot.unit.swap(0,AcqRel);if unit!=0{unsafe{crate::ds_sdk::media::stop_unit(unit)}}
 }}
}
pub(super) fn stop(id:u32){if id!=0{#[cfg(feature="formal-original-deck")] {peer::closed(id);crate::world_child_fx::stop(id);}RECOVERED_CHILD.with(|s|if s.as_ref().is_some_and(|v|v.0==id){*s=None});clear(Some(id));}}
pub(super) fn reset(){#[cfg(feature="formal-original-deck")] crate::world_child_fx::reset();RECOVERED_CHILD.with(|s|*s=None);clear(None);}

#[cfg(feature="formal-original-deck")]
pub(super) fn checkpoint_idle()->bool{LIVE.iter().all(|v|v.unit.load(Acquire)==0)&&RECOVERED_CHILD.with(|s|s.is_none())}

#[cfg(feature="formal-original-deck")]
pub(super) fn peer_prepare()->bool{
 if !prepare_recovered(){return false}
 if !AVAILABLE.load(Acquire)||!STAGE_AVAILABLE.load(Acquire){prepare()}
 if !DECK_AVAILABLE.load(Acquire){prepare_deck()}
 AVAILABLE.load(Acquire)&&RECOVERED_AVAILABLE.load(Acquire)&&STAGE_AVAILABLE.load(Acquire)&&DECK_AVAILABLE.load(Acquire)&&crate::flight_fx::peer_ready()
}
#[cfg(feature="formal-original-deck")]
pub(super) unsafe fn peer_emit(bank:u8,route:usize,anchor:Anchor,cb:impl FnMut(u32)){
 if bank==4{unsafe{crate::flight_fx::peer_emit(route,anchor,cb)};return}
 let (bank,ready)=match bank{0=>(&BANK,AVAILABLE.load(Acquire)),1=>(&RECOVERED,RECOVERED_AVAILABLE.load(Acquire)),2=>(&STAGE,STAGE_AVAILABLE.load(Acquire)),3=>(&DECK,DECK_AVAILABLE.load(Acquire)),_=>return};
 if ready{unsafe{bank.emit_tracked(route,anchor,cb)}}
}
