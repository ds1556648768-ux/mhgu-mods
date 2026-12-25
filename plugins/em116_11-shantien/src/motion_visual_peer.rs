//! Read-only visual mirror of actual original source emissions. A source
//! row, accepted body episode, actual world anchor and ownership are mandatory.
//! No hunter hit, AI selection or random state is consumed on a replica.
use super::*;
use mhgu_sdk::monster::network::{self,Words};
use crate::{party_route,body_network,source_visual_clock};
const TAG:u32=0xe6170000;
#[derive(Clone,Copy)]struct Birth{lease:u32,actor:u32,clip:u16,phase:u8,area:u8,code:u16,route:u8,frame:f32,anchor:Anchor}
#[derive(Clone,Copy)]struct Fragment{seq:u16,tick:u16,parts:[Option<[u32;3]>;3]}
struct Peer{key:Option<party_route::Key>,area:u8,actor:u32,seq:u16,newest:Option<u16>,pending:Vec<Fragment>,done:Vec<u16>,units:Vec<Units>,source:Vec<Birth>}
static PEER:Shared<Peer>=Shared::new(Peer{key:None,area:255,actor:0,seq:0,newest:None,pending:Vec::new(),done:Vec::new(),units:Vec::new(),source:Vec::new()});
fn physical(ctx:&MonsterContext<'_>)->Option<party_route::Key>{
 let (key,p,room)=party_route::scope()?;let area=ctx.character().area();
 if !matches!(area,1|2)||room!=area||p.local_area!=area||ctx.spawn()!=key.spawn||ctx.network_controller()!=Some(key.controller)||
    ctx.health().0==0||!ctx.in_active_area()||!body_network::scope(ctx){return None}Some(key)
}
fn same_life(a:party_route::Key,b:party_route::Key)->bool{
 (a.quest,a.descriptor,a.spawn,a.local_generation)==(b.quest,b.descriptor,b.spawn,b.local_generation)
}
fn scope(s:&mut Peer,ctx:&MonsterContext<'_>,key:party_route::Key){
 let area=ctx.character().area();let actor=ctx.actor_address();
 if s.actor!=actor||s.area!=area||s.key.is_none_or(|old|!same_life(old,key)){s.units.clear();s.pending.clear();s.done.clear();s.newest=None;s.seq=0;}
 if s.key!=Some(key){s.pending.clear();s.done.clear();s.newest=None;s.seq=0;}
 s.key=Some(key);s.area=area;s.actor=actor;s.units.retain(Units::live);
}
pub(crate) fn clear_source(){PEER.with(|s|s.source.clear());}
pub(crate) fn source(ctx:&MonsterContext<'_>,lease:u32,phase:u8,code:u16,route:u8,frame:f32,anchor:Anchor){
 if lease==0||phase>3||!frame.is_finite()||frame<0.||!ctx.locally_owned()||crate::quest_party::network_hunt().is_none(){return}
 let clip=ctx.character().packed_motion();if clip>255{return}
 PEER.with(|s|if s.source.len()<128{s.source.push(Birth{lease,actor:ctx.actor_address(),clip,phase,area:ctx.character().area(),code,route,frame,anchor})});
}
pub(crate) fn tagged(w:&Words)->bool{w[0]&0xffff0000==TAG}
fn meta(b:Birth)->u32{u32::from(b.code)|(u32::from(b.route)<<12)|(u32::from(b.phase)<<20)|(u32::from(b.area)<<22)|(u32::from(b.clip)<<24)}
#[inline(never)]
pub(crate) fn owner_tick(ctx:&MonsterContext<'_>,lease:u32,phase:u8){
 let Some(key)=physical(ctx).filter(|_|ctx.locally_owned())else{clear_source();return};
 let Some((entry,epoch))=body_network::accepted_entry(ctx)else{clear_source();return};
 let events=PEER.with(|s|{scope(s,ctx,key);core::mem::take(&mut s.source)});
 for b in events{
  if b.lease!=lease||b.actor!=ctx.actor_address()||b.clip!=ctx.character().packed_motion()||b.phase!=phase||b.area!=ctx.character().area(){continue}
  let (pos,angles)=match b.anchor{
   Anchor::Joint{..}|Anchor::JointPose{..}=>(None,None),Anchor::JointAngles{angles,..}=>(None,Some(angles)),Anchor::World(p,y) if y==0=>(Some(p),None),
   Anchor::RotatedWorld(p,a)=>(Some(p),Some(a)),_=>continue};
  if pos.is_some_and(|p|!p.into_iter().all(f32::is_finite)){continue}
  let seq=PEER.with(|s|{let x=s.seq;s.seq=(s.seq+1)&0x3fff;x});
  let tag=TAG|(u32::from(seq)<<2);
  let _=network::send(ctx,&[tag,u32::from(entry)|(u32::from(epoch)<<16),meta(b),b.frame.to_bits()]);
  if let Some(p)=pos{let [a,b,c]=p.map(f32::to_bits);let _=network::send(ctx,&[tag|1,a,b,c]);}
  if let Some(a)=angles{let _=network::send(ctx,&[tag|2,u32::from(a[0])|(u32::from(a[1])<<16),u32::from(a[2]),0]);}
 }
}
#[inline(never)]
pub(crate) fn receive(ctx:&MonsterContext<'_>,w:Words){
 if ctx.locally_owned(){return}
 let Some(key)=physical(ctx)else{return};let Some((_,tick))=source_visual_clock::native_clock()else{return};
 let seq=((w[0]>>2)&0x3fff)as u16;let part=(w[0]&3)as usize;if part>=3{return}
 PEER.with(|s|{
  scope(s,ctx,key);
  if let Some(last)=s.newest{let d=seq.wrapping_sub(last)&0x3fff;if d!=0&&d<0x2000{s.newest=Some(seq);}else if (last.wrapping_sub(seq)&0x3fff)>128||d!=0&&!s.pending.iter().any(|p|p.seq==seq){return}}else{s.newest=Some(seq)}
  let last=s.newest.unwrap_or(seq);s.done.retain(|&n|(last.wrapping_sub(n)&0x3fff)<=128);
  s.pending.retain(|p|tick.wrapping_sub(p.tick)<=3&&(last.wrapping_sub(p.seq)&0x3fff)<=128);
  if s.done.contains(&seq){return}
  let j=if let Some(i)=s.pending.iter().position(|x|x.seq==seq){i}else{
   if s.pending.len()>=128{return}
   s.pending.push(Fragment{seq,tick,parts:[None;3]});s.pending.len()-1
  };
  let data=[w[1],w[2],w[3]];
  if s.pending[j].parts[part].is_some_and(|v|v!=data){s.pending.swap_remove(j);s.done.push(seq);return}
  s.pending[j].parts[part]=Some(data);
 });
}
enum AnchorProof{Joint(u16,u16,[f32;3]),World,Rotated}
fn source_row(code:u16,route:u8,clip:u16,phase:u8,area:u8,frame:f32)->Option<(bool,AnchorProof)>{
 let row=usize::from(code&0x3ff);
 match code>>10{
  0=>{let r=ROWS.get(row)?;let flags=u16at(r,8);let stage=u16at(r,10)==1;
   if u16at(r,0)!=clip||u16at(r,6)!=u16::from(route)||f32::from(u16at(r,2))!=frame||stage&&area!=2{return None}
   Some((stage,if flags&2!=0{AnchorProof::Joint(u16at(r,4),flags,[f32at(r,12),f32at(r,16),f32at(r,20)])}
         else if flags&0x20!=0{AnchorProof::Rotated}else{AnchorProof::World}))
  },
  1=>{let r=DYNAMIC.get(row)?;if u16at(r,0)!=clip||!(f32::from(u16at(r,2))..f32::from(u16at(r,4))).contains(&frame)||
    !(if phase==2{matches!(route,8|9)}else{route==27}){return None}Some((false,AnchorProof::World))},
  2 if row==usize::from(route)&&(route==23||phase==2&&matches!(route,71..=73))=>Some((false,AnchorProof::World)),
  3 if row==usize::from(route)&&clip==134&&area==2&&(route==15&&(0. ..234.).contains(&frame)||route==16&&(240. ..402.).contains(&frame))=>Some((true,AnchorProof::World)),
  _=>None
 }
}
enum Ready{Wait,Drop,Emit(bool,u8,Anchor)}
fn ready(ctx:&MonsterContext<'_>,p:Fragment)->Ready{
 let Some([episode,m,f])=p.parts[0]else{return Ready::Wait};let frame=f32::from_bits(f);
 let clip=(m>>24)as u16;let area=((m>>22)&3)as u8;let phase=((m>>20)&3)as u8;let route=(m>>12)as u8;
 if !frame.is_finite()||frame<0.||area!=ctx.character().area(){return Ready::Drop}
 let Some((entry,epoch))=body_network::accepted_entry(ctx)else{return Ready::Wait};
 if episode!=(u32::from(entry)|(u32::from(epoch)<<16))||clip!=ctx.character().packed_motion()||body_network::replica_phase(ctx)!=Some(phase){return Ready::Wait}
 let q=ctx.character().motion_frame();
 // Do not replay prior loops, earlier actions or late loading. A current
 // source event is mirrored within the same real accepted pose only.
 if !q.frame.is_finite()||q.ended||!q.blend.is_finite()||q.blend>0.||frame<q.frame-4.{return Ready::Drop}
 if frame>q.frame+2.{return Ready::Wait}
 let Some((stage,proof))=source_row((m&0xfff)as u16,route,clip,phase,area,frame)else{return Ready::Drop};
 let anchor=match proof{
  AnchorProof::Joint(joint,flags,offset)=>{if p.parts[1].is_some(){return Ready::Drop}
    let Some(parent)=ctx.character().particle_parent()else{return Ready::Wait};
    if ctx.character().joint_transform(joint).is_none()||!offset.into_iter().all(f32::is_finite){return Ready::Drop}
    if flags&0x20!=0{
      let Some([a,b,zero])=p.parts[2]else{return Ready::Wait};if b!=0||zero!=0{return Ready::Drop}
      Anchor::JointAngles{parent,joint:joint as i16,offset:Some(offset),angles:[a as u16,(a>>16)as u16,0]}
    }else{
      if p.parts[2].is_some(){return Ready::Drop}
      if flags&0x10!=0{Anchor::JointPose{parent,joint:joint as i16,offset:Some(offset)}}else{Anchor::Joint{parent,joint:joint as i16,offset:Some(offset)}}
    }
  },
  AnchorProof::World|AnchorProof::Rotated=>{
    let Some(pos)=p.parts[1].map(|v|v.map(f32::from_bits))else{return Ready::Wait};
    if !pos.into_iter().all(f32::is_finite){return Ready::Drop}
    if matches!(proof,AnchorProof::Rotated){let Some([a,b,zero])=p.parts[2]else{return Ready::Wait};if b>>16!=0||zero!=0{return Ready::Drop}
      Anchor::RotatedWorld(pos,[a as u16,(a>>16)as u16,b as u16])
    }else{if p.parts[2].is_some(){return Ready::Drop}Anchor::World(pos,0)}
  }
 };
 Ready::Emit(stage,route,anchor)
}
#[inline(never)]
pub(crate) fn replica_tick(ctx:&MonsterContext<'_>){
 let Some(key)=physical(ctx)else{destroy(ctx.actor_address());return};
 let Some((_,tick))=source_visual_clock::native_clock()else{return};
 // A guest never executes private actor arm(). Prepare the actual native
 // bank here under the same real hunt/area scope, not a synthetic object.
 if !crate::volcano_fx::prepare_recovered(){return}
 if ctx.character().area()==2&&!crate::volcano_fx::stage_ready(){crate::volcano_fx::prepare();if !crate::volcano_fx::stage_ready(){return}}
 let rows=PEER.with(|s|{scope(s,ctx,key);let mut out=Vec::new();
   if ctx.locally_owned(){s.pending.clear();return out}
   s.pending.retain(|p|tick.wrapping_sub(p.tick)<=3);
   let mut i=0;while i<s.pending.len(){let p=s.pending[i];
    match ready(ctx,p){Ready::Wait=>{i+=1;continue},Ready::Drop=>{},Ready::Emit(stage,route,anchor)=>{out.push((stage,route,anchor));}}
    s.pending.swap_remove(i);s.done.push(p.seq);
   }out
 });
 for (stage,route,anchor) in rows{
  if let Some(unit)=unsafe{Units::track_for(ctx.actor_address(),|cb|if stage{crate::volcano_fx::emit_stage_motion(usize::from(route),anchor,cb)}else{crate::volcano_fx::emit_motion(usize::from(route),anchor,cb)})}{
   PEER.with(|s|if s.key==Some(key){s.units.push(unit);});
  }
 }
}
pub(crate) fn destroy(actor:u32){PEER.with(|s|if s.actor==actor{s.units.clear();s.pending.clear();s.done.clear();s.key=None;s.actor=0;s.area=255;s.seq=0;s.newest=None;s.source.clear();});}
