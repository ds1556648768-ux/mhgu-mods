//! Native checked controller snapshot, separate from pose and world streams.
extern crate alloc;
use alloc::collections::BTreeMap;
use mhgu_sdk::monster::{context::MonsterContext,network::{self,ActionSequence,Words}};
use em043_11_source_bindings::pair_spawn_host::{self as pair,CHECKPOINT48_WORDS as N};
const BASE:u32=0x47500000;const LAST:u32=0x47730000;const VERSION:u32=0x43503835;
pub type State=[u32;N];
#[derive(Clone,Copy)]pub struct Saved{pub words:State,pub sender:u8,pub members:Option<pair::Roster49>}
struct Parts{v:[Option<Words>;36]}
impl Default for Parts{fn default()->Self{Self{v:[None;36]}}}
#[derive(Default)]pub struct Rx{parts:BTreeMap<u16,Parts>,order:ActionSequence,pub latest:Option<Saved>}
fn crc(w:&State)->u32{let mut c=crc32fast::Hasher::new();for a in w{c.update(&a.to_le_bytes())}c.finalize()}
fn check(c:&MonsterContext<'_>,w:&State,sender:u8)->bool{
 let s=c.spawn();let area=c.character().area();
 w[0]==u32::from(s.kind)|(u32::from(s.set_id)<<16)&&w[1]as u8==s.revision&&(w[1]>>8)as u8==area&&((w[1]>>16)&255)<=1&&(w[1]>>24)as u8==sender&&w[2]!=0&&
 matches!(mhgu_sdk::scene::Scene::current(),Some(mhgu_sdk::scene::Scene::Quest(q))if q.number()==w[3])&&
 w[9]<=w[10]&&w[9]!=0&&w[10]!=0&&f32::from_bits(w[8]).is_finite()&&f32::from_bits(w[8])>=0.&&
 (0. ..16_777_216.).contains(&f32::from_bits(w[12]))&&w[14]!=0&&w[17]<=1&&w[33]==0
}
impl Rx{
 #[inline(never)]pub fn receive(&mut self,c:&MonsterContext<'_>,w:&Words)->bool{
  let t=w[0]&0xffff0000;if !(BASE..=LAST).contains(&t){return false}
  if c.locally_owned(){return true}let Some(sender)=c.network_controller()else{return true};let tx=w[0]as u16;let ix=((t-BASE)>>16)as usize;
  if self.parts.len()>=4&&!self.parts.contains_key(&tx){if let Some(k)=self.parts.keys().next().copied(){self.parts.remove(&k);}}
  let p=self.parts.entry(tx).or_default();if p.v[ix].is_some_and(|a|a!=*w){self.parts.remove(&tx);return true}p.v[ix]=Some(*w);
  if p.v.iter().any(Option::is_none){return true}
  let p=self.parts.remove(&tx).unwrap();let mut data=[0u32;N];
  for(i,part)in p.v[..35].iter().enumerate(){data[i*3..i*3+3].copy_from_slice(&part.unwrap()[1..4])}
  let trailer=p.v[35].unwrap();if trailer[1]!=crc(&data)||trailer[2]!=N as u32||trailer[3]!=VERSION||!check(c,&data,sender)||!self.order.accept(c,tx){return true}
  // The full controller-authenticated transaction is cached, never used as a
  // local controller commit merely because its source owner changes.
  let members=pair::roster49().filter(|r|pair::roster_compatible60(c,r,&data));if matches!(data[50],1|2|3|4|5|6|7|8|9|10)&&members.is_none(){return true}
  self.latest=Some(Saved{words:data,sender,members});true
 }
}
#[derive(Default)]pub struct Tx{order:ActionSequence,last:Option<State>}
impl Tx{
 #[inline(never)]pub fn publish(&mut self,c:&MonsterContext<'_>){
  let Some(w)=pair::source_checkpoint48(c)else{return};
  if self.last.is_some_and(|s|s[2]==w[2]&&s[4..8]==w[4..8]&&s[17]==w[17]&&s[26..31]==w[26..31]&&s[50]==w[50]&&s[59]==w[59]&&s[70]==w[70]&&s[103]==w[103]&&(!matches!(w[50],6|7)||s[75..77]==w[75..77])&&w[11].saturating_sub(s[11])<15){return}
  let tx=u32::from(self.order.issue());for i in 0..35 {let x=[BASE|((i as u32)<<16)|tx,w[i*3],w[i*3+1],w[i*3+2]];if !network::send(c,&x){return}}
  if network::send(c,&[LAST|tx,crc(&w),N as u32,VERSION]){self.last=Some(w)}
 }
}
/// A candidate is considered only after a real native controller edge. Even
/// exact native pose/cursor/HP does not prove every original source lane can
/// be resumed; the source takeover consumer remains separately gated.
pub fn matches_native(c:&MonsterContext<'_>,candidate:&Saved)->bool{
 let w=&candidate.words;let f=c.character().motion_frame();let a=c.current_action();
 if !c.locally_owned()||c.network_controller()==Some(candidate.sender)||!check(c,w,candidate.sender)||matches!(w[50],1|2|3|4|5|6|7|8|9|10)&&pair::roster49()!=candidate.members{return false}
 let (g,s,pc)=match c.emc_position(){Some(x)=>x,None=>return false};
 w[4]==u32::from(a.group)|(u32::from(a.slot)<<8)|(u32::from(c.action_seed())<<16)&&w[5]==u32::from(g)|(u32::from(s)<<8)|(u32::from(c.emc_table())<<16)&&w[6]==pc&&
 w[7]==u32::from(c.character().packed_motion())|(u32::from(f.ended)<<16)&&w[8]==f.frame.to_bits()&&(w[9],w[10])==c.health()
}
