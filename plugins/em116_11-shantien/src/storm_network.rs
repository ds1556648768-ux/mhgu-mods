//! Source phase2 rain and actual authority-selected lightning presentation.
//! Direct team codec snapshot tag; never samples RNG, damage, or stage
//! advancement on a peer. This is separate from NSO546 sky event programs.
use mhgu_sdk::{entity::MonsterSpawn,monster::{context::MonsterContext,network::{self,ActionSequence,Words}},sync::Shared};
use crate::{body_network,deck_storm};
const TAG:u32=0xd1600000;
#[derive(Clone,Copy,PartialEq)]
struct Key{actor:u32,spawn:MonsterSpawn,controller:u8,owned:bool}
#[derive(Clone,Copy)] struct Event{at:[f32;3],cue:Option<u8>}
struct State{key:Option<Key>,seq:Option<ActionSequence>,event:Option<Event>,latch:bool,pending:u32,voices:u8}
const EMPTY:State=State{key:None,seq:None,event:None,latch:false,pending:0,voices:0};
static STATE:Shared<State>=Shared::new(EMPTY);
fn key(ctx:&MonsterContext<'_>)->Option<Key>{
 let spawn=ctx.spawn();let controller=ctx.network_controller()?;
 if spawn.kind!=crate::private_host::KIND||ctx.roster_slot().is_none()||controller>=4{return None}
 Some(Key{actor:ctx.actor_address(),spawn,controller,owned:ctx.locally_owned()})
}
fn valid(at:[f32;3])->bool{
 if at[1]!=3000.||!at.into_iter().all(f32::is_finite){return false}
 let x=at[0]-7985.;let z=at[2]-7000.;let rr=x*x+z*z;
 // Exact source 9000+2000*(0..1023)/1000, with just fp rounding tolerance.
 rr>=8999.*8999.&&rr<=11047.*11047.
}
fn retire(s:&mut State){
 if s.latch||s.voices!=0{deck_storm::replica_clear(s.voices);}
 s.event=None;s.latch=false;s.pending=0;s.voices=0;
}
fn bind(s:&mut State,k:Key){
 if s.key!=Some(k){retire(s);*s=State{key:Some(k),..EMPTY};}
}
pub(super) fn tagged(w:&Words)->bool{w[0]&0xfff00000==TAG&&w[2]==3000f32.to_bits()}
pub(super) fn publish(ctx:&MonsterContext<'_>,at:[f32;3],cue:Option<u8>){
 let Some(k)=key(ctx).filter(|k|k.owned)else{return};
 if !body_network::scope(ctx)||ctx.character().area()!=1||!valid(at){return}
 let code=match cue{None=>0,Some(c@29..=31)=>c-28,_=>return};
 let seq=STATE.with(|s|{bind(s,k);s.seq.get_or_insert_with(ActionSequence::default).issue()});
 // The actual original already spent its RNG and selected the cue/cooldown.
 // No historical event is resent; fresh current phase rain is a state.
 let _=network::send(ctx,&[TAG|(u32::from(code)<<16)|u32::from(seq),at[0].to_bits(),at[1].to_bits(),at[2].to_bits()]);
}
pub(super) fn receive(ctx:&MonsterContext<'_>,w:Words){
 let Some(k)=key(ctx).filter(|k|!k.owned)else{return};
 if !tagged(&w)||ctx.character().area()!=1||body_network::replica_phase(ctx)!=Some(2){return}
 let code=((w[0]>>16)&15)as u8;let at=[w[1],w[2],w[3]].map(f32::from_bits);
 if code>3||!valid(at){return}
 let cue=(code!=0).then(||code+28);
 STATE.with(|s|{bind(s,k);
  if s.seq.get_or_insert_with(ActionSequence::default).accept(ctx,w[0]as u16){
   s.event=Some(Event{at,cue}); // only latest fresh burst, not a replay queue
  }
 });
}
pub(super) fn replica_tick(ctx:&MonsterContext<'_>){
 let Some(k)=key(ctx).filter(|k|!k.owned)else{leave_deck();return};
 let phase=body_network::replica_phase(ctx);
 STATE.with(|s|{
   bind(s,k);
   if ctx.character().area()!=1||phase!=Some(2){retire(s);return}
   deck_storm::replica_rain(&mut s.latch,&mut s.pending);
   if let Some(e)=s.event.take(){
    deck_storm::render_bolt(e.at);
    if let Some(cue)=e.cue{
     if crate::deck_scene_audio::storm_voice(cue.into()){s.voices|=1<<(cue-29);}
    }
   }
 });
}
pub(super) fn leave_deck(){STATE.with(retire)}
pub(super) fn retire_replica(ctx:&MonsterContext<'_>){
 let Some(k)=key(ctx).filter(|k|k.owned)else{return};
 STATE.with(|s|bind(s,k));
}
pub(super) fn destroy(actor:u32){STATE.with(|s|if s.key.is_some_and(|k|k.actor==actor){retire(s);*s=EMPTY;});}
