//! Source-present st343 rain and distant lightning; no attack or reaction API.
//! 10D1C5A0 -> 10D1B8E0 once per live em116 update; display-area match, +CC7 == 2.
//! Native world update 108FCEE0 increments a wrapping u16 independent of monster/motion/room.
use core::sync::atomic::{AtomicBool,AtomicU32,Ordering::{Acquire,AcqRel,Release}};
use mhgu_sdk::{archive,geometry::Angle,monster::context::MonsterContext,particle::{Bank,Anchor},sync::Shared};
use crate::source_visual_clock;
static RAIN:Bank=Bank::new(cr"effect\shtn_rain\particles",include_bytes!("storm_rain_route.bin"));
static BOLT:Bank=Bank::new(cr"effect\shtn_bolt\particles",include_bytes!("storm_bolt_route.bin"));
static READY:AtomicBool=AtomicBool::new(false);
static RAIN_UNITS:[AtomicU32;5]=[const{AtomicU32::new(0)};5];
static BOLT_UNITS:[AtomicU32;192]=[const{AtomicU32::new(0)};192];
extern "C" fn released(unit:u32){if unit==0{return}for item in RAIN_UNITS.iter().chain(&BOLT_UNITS){let _=item.compare_exchange(unit,0,AcqRel,Acquire);}}
fn retire_units(){for item in RAIN_UNITS.iter().chain(&BOLT_UNITS){let u=item.swap(0,AcqRel);if u!=0{unsafe{crate::ds_sdk::media::stop_unit(u)}}}}
fn prepare()->bool{
 if READY.load(Acquire){return true}
 let source=cr"effect\shantien_storm\shantien_storm";
 if !archive::bind(archive::Route{namespace:c"shtn_rain",archive:source,dependency:None}) ||
    !archive::bind(archive::Route{namespace:c"shtn_bolt",archive:source,dependency:None}) ||
    !crate::ds_sdk::media::observe_release(released){return false}
 unsafe{RAIN.preload();BOLT.preload();}READY.store(true,Release);true
}
#[derive(Clone,Copy)]
struct Scope{actor:u32,lease:u32,latch:bool,pending:u32,cool:u16,actor_residue:f32,last_sound:u8,voices:u8,last:Option<(u32,u16)>,gate:bool}
const EMPTY:Scope=Scope{actor:0,lease:0,latch:false,pending:0,cool:0,actor_residue:0.,last_sound:0,voices:0,last:None,gate:false};
static STATE:Shared<Scope>=Shared::new(EMPTY);
/// 3F83A8 updates the actual sGameControl logic serial at +64 and carries
/// normalized GU simulation frames at +56 into whole seconds at +52.
/// Both quest call sites (69F9FC/6BCB54) use this singleton; no render or wall clock.
/// Convert the native game timeline to the source's 30-Hz wrapping u16. Never
/// reset the base at a phase, transfer, motion, return to deck or monster spawn.
// Shared by all original Shantien visual stream1 consumers.
fn rain_loop(latch:&mut bool,pending:&mut u32){
 if !*latch{*latch=true;*pending=0x1f;}
 if *pending!=0 &&prepare(){
  // Native Bank returns only unaccepted layers; never restart already running loops.
  *pending=unsafe{RAIN.emit_layers(0,Anchor::RotatedWorld([7985.,0.,7000.],[0;3]),*pending,|i,u|{RAIN_UNITS[i].store(u,Release)})};
 }
}
fn rain(s:&mut Scope){rain_loop(&mut s.latch,&mut s.pending)}
fn burst(ctx:&MonsterContext<'_>,s:&mut Scope){
 // Original 1142EC60 takes low ten bits x 0.001, not division by 1023.
 let Some([r0,r1,r2])=source_visual_clock::draw::<3>()else{return};
 let r=9000.+2000.*(f32::from(r0&0x3ff)*0.001);
 let deg=r1%360;let a=(f32::from(deg)*65536.*(1./360.)+0.5)as u16;let (si,co)=Angle::from_units(a).sin_cos();
 let at=[7985.+r*si,3000.,7000.+r*co];let mut cue=29+(r2%3)as u8;
 render_bolt(at);
 if cue==s.last_sound{cue=if cue==31{29}else{cue+1};}
 let audible=s.cool==0;
 if audible{
  if crate::deck_scene_audio::storm_voice(u32::from(cue)){s.voices|=1<<(cue-29);}
  s.cool=210;
 }
 crate::storm_network::publish(ctx,at,if audible{Some(cue)}else{None});
 s.last_sound=cue; // source records this even when its sound cooldown is active
}
fn offdeck(s:&mut Scope){if s.latch||s.voices!=0{retire_units();crate::deck_scene_audio::stop_storm(s.voices);}
 s.latch=false;s.pending=0;s.gate=false;s.voices=0;}
/// Called by the area's lifecycle as well, since a monster outside the displayed
/// area may stop ticking altogether. Do not dereference the old actor here.
pub(super) fn room(area:u8){if area!=crate::formal_deck::DECK {crate::storm_network::leave_deck();let mut s=STATE.with(|q|*q);offdeck(&mut s);STATE.with(|q|*q=s);}}
pub(super) fn retire(actor:u32,lease:u32){let mut s=STATE.with(|q|*q);if (s.actor,s.lease)==(actor,lease){offdeck(&mut s);STATE.with(|q|*q=EMPTY);}}
pub(super) fn clear(){crate::storm_network::leave_deck();let mut s=STATE.with(|q|{let prev=*q;*q=EMPTY;prev});offdeck(&mut s);}
pub(super) fn tick(ctx:&MonsterContext<'_>,lease:u32,phase:u8){
 let actor=ctx.actor_address();let mut s=STATE.with(|q|*q);
 if (s.actor,s.lease)!=(actor,lease){offdeck(&mut s);s=Scope{actor,lease,..EMPTY};}
 let in_deck=ctx.character().area()==crate::formal_deck::DECK && ctx.in_active_area() && crate::formal_deck::actual_hunt(Some(crate::formal_deck::DECK));
 if !in_deck{offdeck(&mut s);}
 let active=in_deck&&phase==2;
 let delta=ctx.character().scene_frames();if !delta.is_finite()||delta<=0.{STATE.with(|q|*q=s);return}
 // +0x76 belongs to this living source actor, not the global modulo clock.
 // Only account for updates that were actually delivered to its GU equivalent.
 s.actor_residue+=delta*0.5;let elapsed=s.actor_residue as u16;s.actor_residue-=f32::from(elapsed);s.cool=s.cool.saturating_sub(elapsed);
 let stamp=source_visual_clock::native_clock();
 if let Some(t)=stamp{source_visual_clock::synchronise(t);}
 if active{rain(&mut s);}
 // A first visit or a newly qualified source phase checks the current source tick
 // only. Already elapsed lightning is not replayed on a return to the deck.
 if let Some((serial,now))=stamp{
  let prev=s.last;let fresh=prev!=Some((serial,now));
  if fresh{
   let n=prev.map_or(1,|(_,old)|now.wrapping_sub(old));let count=if n>16{1}else{n};
   for i in (0..count).rev(){let t=now.wrapping_sub(i);
    if active&&(s.gate||i==0)&&t%30==0{burst(ctx,&mut s);}
   }
   s.last=stamp;
  }
 }
 if active&&!s.gate{forge::log::prelude::info!("T156 R77 em116 source storm+CC7=2: NSO921 5034:0 / NSO922 5035:0 / actual scene logic / group7 29..31");}
 s.gate=active;STATE.with(|q|*q=s);
}


// Local presentation helpers. A peer has its own actual actor/session key,
// never a manufactured owner lease. No draw from source RNG here.
pub(super) fn render_bolt(at:[f32;3]){
 if prepare(){unsafe{BOLT.emit_tracked(0,Anchor::RotatedWorld(at,[0;3]),|u|{
  if u==0{return}for p in &BOLT_UNITS{if p.compare_exchange(0,u,AcqRel,Acquire).is_ok(){return}}
  crate::ds_sdk::media::stop_unit(u);
 })};}
}
pub(super) fn replica_rain(latch:&mut bool,pending:&mut u32){rain_loop(latch,pending)}
pub(super) fn replica_clear(voices:u8){retire_units();crate::deck_scene_audio::stop_storm(voices);}


pub(super) fn checkpoint_for_phase(actor:u32,lease:u32,phase:u8)->Option<[u32;2]>{
 let s=STATE.with(|s|*s);
 ((s.actor,s.lease)==(actor,lease)&&s.gate==(phase==2)&&s.cool<=210&&(0. ..1.).contains(&s.actor_residue)&&matches!(s.last_sound,0|29..=31)&&
 BOLT_UNITS.iter().all(|v|v.load(Acquire)==0)).then_some([u32::from(s.cool)|(u32::from(s.last_sound)<<16),s.actor_residue.to_bits()])
}
pub(super) fn resume_checkpoint_for_phase(actor:u32,lease:u32,phase:u8,w:[u32;2])->bool{
 let cool=w[0]as u16;let last_sound=(w[0]>>16)as u8;let residue=f32::from_bits(w[1]);
 let Some(stamp)=source_visual_clock::native_clock()else{return false};
 if w[0]>>24!=0||cool>210||!(0. ..1.).contains(&residue)||!matches!(last_sound,0|29..=31){return false}
 STATE.with(|s|{offdeck(s);*s=Scope{actor,lease,cool,actor_residue:residue,last_sound,last:Some(stamp),gate:phase==2,..EMPTY}});true
}


pub(super) fn checkpoint(actor:u32,lease:u32)->Option<[u32;2]>{checkpoint_for_phase(actor,lease,2)}
pub(super) fn resume_checkpoint(actor:u32,lease:u32,w:[u32;2])->bool{resume_checkpoint_for_phase(actor,lease,2,w)}
