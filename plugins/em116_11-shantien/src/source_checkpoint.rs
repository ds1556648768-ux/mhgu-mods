//! FRT1 source checkpoint, independent of ordinary MRC pose and world streams.
use crate::ds_sdk::{lifecycle::{self,Event,Sample},network::Channel};
use mhgu_sdk::{monster::{context::MonsterContext,network::Words},sync::Shared};
const CHANNEL:Channel=Channel(u32::from_le_bytes(*b"SHCP"));
const TAG:u32=0xe5f20000;
#[derive(Clone,Copy,Default)]
struct Life{now:Sample,first:bool,prior:Option<u8>,attached:bool,received:Option<(u8,u32,u16)>,peer_clean:bool,peer_formation:bool}
static LIFE:Shared<Life>=Shared::new(Life{now:Sample{actor:0,generation:0,kind:0,set_id:0,revision:0,group:0,slot:0,area:0,controller:0,local:0,dead:0,ended:0},first:false,prior:None,attached:false,received:None,peer_clean:false,peer_formation:false});
pub(super) fn listen(){lifecycle::subscribe(observe);}
pub(super) fn reset_hub(){LIFE.with(|s|*s=Life::default());}
fn same(l:Sample,c:Sample)->bool{(l.actor,l.generation,l.kind,l.set_id,l.revision)==(c.actor,c.generation,c.kind,c.set_id,c.revision)}
fn observe(e:&Event){
 let n=e.current;if n.kind!=crate::private_host::KIND||n.generation==0{return}
 LIFE.with(|s|{
  if !same(s.now,n){
    *s=Life{now:n,first:e.has(lifecycle::SPAWN)&&!e.has(lifecycle::INITIAL)&&n.local==1&&n.controller<4,prior:None,attached:false,received:None,peer_clean:false,peer_formation:false};
  }
  if e.has(lifecycle::CONTROL){
   if e.previous.controller<4&&same(e.previous,n){if let Some(ctx)=unsafe{MonsterContext::from_raw(n.actor)}{crate::body_network::observe_terminal_control(&ctx,e.previous.controller as u8);crate::body_network::observe_ground_control(&ctx,e.previous.controller as u8);}}
   crate::binder::network::stock_control_changed();
   s.first=false;s.attached=false;
   s.prior=(n.local==1&&e.previous.local==0&&e.previous.controller<4&&e.previous.controller!=n.controller&&same(e.previous,n)).then_some(e.previous.controller as u8);
   s.peer_clean=s.prior.is_some()&&crate::primary_contact_network::checkpoint_idle()&&crate::stationary_world_network::checkpoint_idle()&&
        crate::world_special::checkpoint_idle()&&(n.area==2&&e.previous.area==2||
        crate::binder::checkpoint_idle()&&crate::binder_pull::checkpoint_idle());
   s.peer_formation=s.prior.is_some()&&crate::primary_contact_network::checkpoint_idle()&&crate::stationary_world_network::checkpoint_idle()&&crate::world_special::checkpoint_idle()&&crate::binder::settled_peer()&&crate::binder_pull::settled_peer()&&crate::gong_network::settled_checkpoint().is_some();
   if s.prior.is_none(){s.received=None;}
  }
  if e.has(lifecycle::DEATH|lifecycle::DESTROY){s.first=false;s.prior=None;s.attached=false;s.received=None;s.peer_clean=false;s.peer_formation=false;}
  s.now=n;
 })
}
pub(super) fn tagged(w:&Words)->bool{w[0]&0xffff0000==TAG}
#[derive(Clone,Copy)]
pub(super) struct Clean{pub phase:u8,pub pending:bool,pub seed:u16,entry:u16,epoch:u16,clip:u8,slot:u8,emc:u8,hp:u32}
pub(super) enum Admission{Initial,Resume(Clean),Volcano(crate::collapse_network::Arrival),FinalReturn(crate::volcano_checkpoint::Resume),Formation(crate::formation_checkpoint::Resume),Terminal(crate::collapse_checkpoint::Resume),Unavailable}
fn identity(ctx:&MonsterContext<'_>,p:crate::quest_party::Party)->bool{
 let s=ctx.spawn();let Some(c)=ctx.network_controller()else{return false};
 s.kind==crate::private_host::KIND&&c<4&&p.departed&p.loaded&(1<<c)!=0&&p.simulated&(1<<c)==0&&ctx.roster_slot().is_some()&&ctx.health().0>0
}
fn current(ctx:&MonsterContext<'_>)->Option<Life>{
 let p=crate::quest_party::network_hunt()?;if !identity(ctx,p){return None}
 let l=LIFE.with(|s|*s);let spawn=ctx.spawn();
 (l.now.actor==ctx.actor_address()&&l.now.generation!=0&&l.now.kind==spawn.kind&&l.now.set_id==spawn.set_id&&l.now.revision==spawn.revision&&l.now.local==u8::from(ctx.locally_owned())&&
 l.now.dead==0&&l.now.controller<4&&Some(l.now.controller as u8)==ctx.network_controller()).then_some(l)
}
fn clean_words(w:Words)->Option<Clean>{
 if !tagged(&w)||w[2]&0x8000==0{return None}
 let bits=w[2];let phase=((bits>>8)&3)as u8;let slot=((bits>>11)&1)as u8;let emc=((bits>>12)&3)as u8;
 let clip=bits as u8;let hp=w[3];let seed=(w[2]>>16)as u16;
 if phase>1||!matches!(clip,1|11)||hp==0||seed==0||seed>=0xff53||bits&0x4000!=0{return None}
 Some(Clean{phase,pending:bits&0x400!=0,seed,entry:w[1]as u16,epoch:(w[1]>>16)as u16,clip,slot,emc,hp})
}
pub(super) fn native_boundary(ctx:&MonsterContext<'_>)->Option<(u8,u8,u8,u32)>{
 if ctx.character().area()!=1||!ctx.in_active_area()||ctx.current_action().group!=0||ctx.current_action().slot>1||ctx.emc_table()!=0||ctx.emc_state()>=4||
    !crate::native::selector_ready(ctx){return None}
 let clip=u8::try_from(ctx.character().packed_motion()).ok()?;let st=unsafe{crate::rd::<u32>(ctx.actor_address()+0x1428)};
 if st==0||!matches!((clip,unsafe{crate::rd::<u8>(st+442)}),(1,0)|(11,1)){return None}
 let (hp,_)=ctx.health();if hp==0{return None}
 Some((clip,ctx.current_action().slot,ctx.emc_state() as u8,hp))
}
fn native_matches(ctx:&MonsterContext<'_>,c:Clean)->bool{
 native_boundary(ctx)==Some((c.clip,c.slot,c.emc,c.hp))
}
#[inline(never)]
pub(super) fn receive(ctx:&MonsterContext<'_>,w:Words){
 if ctx.locally_owned()||!crate::body_network::scope(ctx)||current(ctx).is_none(){return}
 // Invalidating record is explicit, same sequence stream; never keep a
 // stale safe snapshot after the actual source has entered a busy branch.
 if CHANNEL.receive(ctx,&w,|w|if w[1..]==[0,0,0]{Some(())}else{clean_words(w).map(|_|())}).is_some(){
  let stamp=clean_words(w).and_then(|_|crate::source_visual_clock::native_clock());
  LIFE.with(|s|s.received=stamp.map(|(_,tick)|(s.now.controller as u8,w[0],tick)));
 }
}
pub(super) fn publish(ctx:&MonsterContext<'_>,clean:Option<(u8,bool)>){
 if !ctx.locally_owned()||!crate::body_network::scope(ctx)||current(ctx).is_none(){return}
 let clean=clean.and_then(|(phase,pending)|{
  if phase>1{return None}
  let (clip,slot,emc,hp)=native_boundary(ctx)?;
  let (entry,epoch)=crate::body_network::accepted_entry(ctx)?;
  let seed=crate::source_visual_clock::checkpoint()?;
  Some([TAG,u32::from(entry)|(u32::from(epoch)<<16),0x8000|u32::from(clip)|(u32::from(phase)<<8)|((pending as u32)<<10)|(u32::from(slot)<<11)|(u32::from(emc)<<12)|(u32::from(seed)<<16),hp])
 }).unwrap_or([TAG,0,0,0]);
 // HP/episode/phase/selector and invalidation are significant, RNG seed
 // is transferred with each 1-frame periodic refresh, not a second stream.
 let _=CHANNEL.publish(ctx,clean,[0xffff0000,u32::MAX,0xffff,u32::MAX],ctx.character().scene_frames(),1.,1.);
}
pub(super) fn admission(ctx:&MonsterContext<'_>)->Admission{
 let Some(l)=current(ctx)else{return Admission::Unavailable};
 if !ctx.locally_owned()||l.attached{return Admission::Unavailable}
 if let Some(a)=crate::collapse_network::arrival_admission(ctx){return Admission::Volcano(a)}
 if l.first&&l.prior.is_none()&&ctx.health().0==ctx.health().1&&native_boundary(ctx).is_some_and(|(clip,_,_,_)|clip==1){return Admission::Initial}
 let Some(prior)=l.prior else{return Admission::Unavailable};
 if l.peer_clean{if let Some(r)=crate::volcano_checkpoint::admission(ctx,prior){return Admission::FinalReturn(r)}}
 if l.peer_formation{if let Some(r)=crate::formation_checkpoint::admission(ctx,prior){return Admission::Formation(r)}
 if let Some(r)=crate::collapse_checkpoint::admission(ctx,prior){if !r.active||l.peer_formation{return Admission::Terminal(r)}}}
 let Some((w,true))=CHANNEL.latest(ctx)else{return Admission::Unavailable};
 let Some(c)=clean_words(w)else{return Admission::Unavailable};
 let Some((_,tick))=crate::source_visual_clock::native_clock()else{return Admission::Unavailable};
 if !l.peer_clean||!l.received.is_some_and(|(source,seq,t)|source==prior&&seq==w[0]&&tick.wrapping_sub(t)<=2){return Admission::Unavailable}
 if !native_matches(ctx,c)||!crate::body_network::previous_episode(ctx,prior,c.entry,c.epoch,c.phase)||crate::source_visual_clock::native_clock().is_none(){return Admission::Unavailable}
 Admission::Resume(c)
}
pub(super) fn attached(ctx:&MonsterContext<'_>,a:Admission)->bool{
 if matches!(a,Admission::Unavailable){return false}
 match a{
 Admission::Resume(c)=>{if !native_matches(ctx,c)||!crate::source_visual_clock::resume_checkpoint(c.seed){return false} CHANNEL.consumed(ctx);}
 Admission::Terminal(c)=>{if !crate::source_visual_clock::resume_checkpoint(c.visual){return false}crate::collapse_checkpoint::consumed();}
 Admission::Formation(c)=>{if !crate::source_visual_clock::resume_checkpoint(c.visual){return false}crate::formation_checkpoint::consumed();}
 Admission::FinalReturn(c)=>{if !crate::source_visual_clock::resume_checkpoint(c.visual){return false}crate::volcano_checkpoint::consumed();}
 Admission::Volcano(c)=>{if !crate::source_visual_clock::resume_checkpoint(c.visual){return false}}
 _=>{}
 }
 LIFE.with(|s|{s.attached=true;s.first=false;s.prior=None;s.received=None;s.peer_clean=false;s.peer_formation=false});
 true
}
