//! Original 81699694/81699828 damage credit, observed only on the actual native MSB1 stream.
//! This is deliberately not a rage activation; exact original admission/expiry remain separate.
use alloc::collections::BTreeMap;
use mhgu_sdk::{entity::MonsterSpawn,monster::{context::MonsterContext,settled_batch::{self,Event,Scope}},sync::Shared};
#[derive(Clone,Copy)]struct Ledger{scope:Scope,spawn:MonsterSpawn,control:Option<u8>,hp:(u32,u32),seq:u64,contribution:u64,lo:u16,hi:u16,watch:bool,uncertain:bool,reported:bool}
static LEDGERS:Shared<BTreeMap<u32,Ledger>>=Shared::new(BTreeMap::new());
const HALF_GAIN:[u64;11]=[2,3,4,2,2,6,4,2,6,4,2];
fn band(hp:u32,max:u32)->usize{(10-(10*u64::from(hp)/u64::from(max)))as usize}
fn apply(l:&mut Ledger,e:&Event)->bool{
 if e.scope!=l.scope||e.sequence<=l.seq||e.count==0||e.count>32||e.maximum!=l.hp.1||e.before!=l.hp.0||e.hp==0||e.before<=e.hp||e.before-e.hp!=e.total{return false}
 let mut total=0u32;let mut small=0u64;let mut cseq=l.contribution;
 let gains=&HALF_GAIN[band(e.before,e.maximum)..=band(e.hp+1,e.maximum)];
 let min=*gains.iter().min().unwrap();let max=*gains.iter().max().unwrap();
 for c in &e.contributions[..e.count as usize]{
  if c.actor!=e.scope.actor||c.sequence<=cseq||c.part>=8||c.mode==2||c.admitted<=0||i16::try_from(c.admitted).is_err(){return false}
  cseq=c.sequence;let Some(sum)=total.checked_add(c.admitted as u32)else{return false};total=sum;
  small+=u64::from(c.admitted as u32)*min/2;
 }
 if total!=e.total{return false}
 // A single contribution is exact; a batched HP commit must not invent per-hit HP.
 let (lower,upper)=if e.count==1{let v=u64::from(total)*HALF_GAIN[band(e.before,e.maximum)]/2;(v,v)}
 else{(small,u64::from(total)*max/2)};
 l.lo=(u64::from(l.lo)+lower).min(1000)as u16;l.hi=(u64::from(l.hi)+upper).min(1000)as u16;
 l.hp=(e.hp,e.maximum);l.seq=e.sequence;l.contribution=cseq;true
}
pub fn forget(actor:u32){
 let x=LEDGERS.with(|v|v.remove(&actor));
 if let Some(x)=x.filter(|v|v.watch){if let Some(api)=settled_batch::get(){(api.forget)(&x.scope);}}
}
#[inline(never)]
pub fn birth(ctx:&MonsterContext<'_>,life:u32){
 if life==0||ctx.spawn().set_id==u16::MAX||ctx.is_enraged(){return}
 let hp=ctx.health();if hp.0!=hp.1||hp.1==0{return}
 let actor=ctx.actor_address();
 let scope=Scope{actor,quest:life,generation:life,quest_id:super::QUEST,attempt:u64::from(life)};
 let admitted=settled_batch::get().is_some_and(|api|(api.watch)(ctx,&scope));
 LEDGERS.with(|v|{if !v.contains_key(&actor){v.insert(actor,Ledger{scope,spawn:ctx.spawn(),control:ctx.network_controller(),hp,seq:0,contribution:0,lo:0,hi:0,watch:admitted,uncertain:!admitted,reported:false});}});
}
#[inline(never)]
pub fn drain(ctx:&MonsterContext<'_>){
 let actor=ctx.actor_address();
 let Some(mut l)=LEDGERS.with(|v|v.get(&actor).copied())else{return};
 if !l.watch||l.uncertain{return}
 if !ctx.locally_owned()||ctx.spawn()!=l.spawn||ctx.network_controller()!=l.control||ctx.is_enraged(){l.uncertain=true;}
 else if let Some(api)=settled_batch::get(){
  let health=ctx.health();let mut gap=0;
  if !(api.gaps)(ctx,&l.scope,&mut gap)||gap!=0{l.uncertain=true;}
  else{
   for _ in 0..32{let mut e=Event::default();if !(api.pop)(ctx,&l.scope,&mut e){break}if !apply(&mut l,&e){l.uncertain=true;break}}
   if !(api.gaps)(ctx,&l.scope,&mut gap)||gap!=0||l.hp!=health||ctx.health()!=health{l.uncertain=true;}
  }
 }else{l.uncertain=true;}
 if !l.reported&&!l.uncertain&&l.lo==1000{l.reported=true;forge::log::prelude::info!("garuba source anger threshold confirmed (observation only)");}
 LEDGERS.with(|v|{if v.get(&actor).is_some_and(|old|old.scope==l.scope){v.insert(actor,l);}});
}
