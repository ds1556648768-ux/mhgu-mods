//! Native active/terminal M160 source ownership migration BEFORE source scene submission.
//! Real settled scene, actual prior accepted collapse episode, no synthetic movie or arrival.
use crate::{body_network,party_route,quest_party,source_visual_clock};
use mhgu_sdk::{monster::{context::MonsterContext,network::{self,Words}},sync::Shared};
const TAG:u32=0xe6150000;
#[derive(Clone,Copy)]pub(super) struct Resume{pub residue:[u16;2],pub visual:u16,pub wait:f32,pub attempts:u8,pub episode:u32,pub required:u8,pub arrived:u8,pub hp:u32,pub max:u32,pub prior:u8,pub fx_seen:bool,pub voice:f32,pub film:f32,pub pose:f32,pub next:f32,pub active:bool,pub visual_age:Option<f32>}
#[derive(Clone,Copy)]struct Incoming{key:party_route::Key,actor:u32,seq:u16,parts:[Option<[u32;3]>;5],tick:u16,generation:[u32;4]}
static IN:Shared<Option<Incoming>>=Shared::new(None);
static OUT:Shared<(u16,Option<u16>,bool)>=Shared::new((0,None,false));
pub(super) fn tagged(w:&Words)->bool{w[0]&0xffff0000==TAG}
#[inline(never)]
pub(super) fn capture(ctx:&MonsterContext<'_>,lease:u32)->Option<Resume>{
 if !crate::projectile::checkpoint_idle()||!crate::volcano_shell::checkpoint_idle()||!crate::terrain_column::checkpoint_idle()||!crate::world_special::checkpoint_idle()||
    !crate::world_child_fx::checkpoint_idle()||!crate::original_motion_fx::checkpoint_idle()||!crate::primary_contact_network::checkpoint_idle()||
    !crate::stationary_world_network::checkpoint_idle()||!crate::volcano_fx::checkpoint_idle()||!crate::binder::settled_peer()||!crate::binder_pull::settled_peer(){return None}
 let _=crate::deck_gong::settled_checkpoint(ctx.actor_address(),lease)?;let _=crate::gong_network::settled_checkpoint()?;
 if !crate::world_child_fx::collapse_net::checkpoint_ready(ctx){return None}
 let visual_age=crate::world_child_fx::collapse_net::checkpoint(ctx);
 let (hp,max)=ctx.health();let visual=source_visual_clock::checkpoint()?;let prior=ctx.network_controller()?;
 if let Some((residue,film,pose,next,fx_seen,voice))=crate::final_live::active_collapse_checkpoint(ctx,lease){
  let (entry,epoch)=body_network::accepted_entry(ctx)?;
  let episode=u32::from(entry)|(u32::from(epoch)<<16);
  return Some(Resume{residue,visual,wait:0.,attempts:0,episode,required:0,arrived:0,hp,max,prior,fx_seen,voice,film,pose,next,active:true,visual_age})
 }
 let (residue,wait,attempts,fx_seen,voice)=crate::final_live::terminal_checkpoint(ctx,lease)?;
 let (episode,required,arrived,_)=crate::collapse_network::terminal_checkpoint(ctx)?;
 Some(Resume{residue,visual,wait,attempts,episode,required,arrived,hp,max,prior,fx_seen,voice,film:501.,pose:1001.,next:1001.,active:false,visual_age})
}
pub(super) fn publish(ctx:&MonsterContext<'_>,r:Option<Resume>){
 if !ctx.locally_owned()||!body_network::scope(ctx)||quest_party::network_hunt().is_none(){return}
 let Some((_,tick))=source_visual_clock::native_clock()else{return};
 let Some(seq)=OUT.with(|s|{
  if r.is_none()&&!s.2{return None}
  if r.is_some()&&s.1==Some(tick){return None}
  s.0=s.0.wrapping_add(1)&0x1fff;s.1=Some(tick);s.2=r.is_some();Some(s.0)
 })else{return};
 let base=TAG|u32::from(seq)<<3;
 if let Some(r)=r{
  let [a,b]=r.residue;let flags=u32::from(r.required)|(u32::from(r.arrived)<<4)|(u32::from(r.attempts)<<8)|(u32::from(r.prior)<<16);
  for w in [[base,r.episode,r.hp,r.max],[base|1,u32::from(a)|(u32::from(b)<<16),u32::from(r.visual),r.wait.to_bits()],[base|2,flags,u32::from(r.fx_seen)|(u32::from(r.active)<<1),r.voice.to_bits()],[base|3,r.film.to_bits(),r.pose.to_bits(),r.next.to_bits()],[base|4,r.visual_age.map(f32::to_bits).unwrap_or(u32::MAX),0,0]]{let _=network::send(ctx,&w);}
 }else{let _=network::send(ctx,&[base|7,0,0,0]);}
}
pub(super) fn receive(ctx:&MonsterContext<'_>,w:Words){
 if ctx.locally_owned()||!body_network::scope(ctx)||ctx.character().area()!=1{return}
 let Some((key,p,room))=party_route::scope()else{return};
 if room!=1||ctx.spawn()!=key.spawn||ctx.network_controller()!=Some(key.controller)||p.local_slot==key.controller{return}
 let Some((_,tick))=source_visual_clock::native_clock()else{return};
 let seq=((w[0]&0xffff)>>3)as u16;let part=(w[0]&7)as usize;
 if part>=5&&part!=7{return}
 IN.with(|state|{
  if let Some(old)=state{
   if old.key==key&&old.actor==ctx.actor_address(){
    let delta=seq.wrapping_sub(old.seq)&0x1fff;if delta>=0x1000{return}
    if delta==0{
      if old.parts==[None;5]&&part!=7{return}
      if part==7{old.parts=[None;5];return}
      let data=[w[1],w[2],w[3]];if old.parts[part].is_some_and(|x|x!=data){old.parts=[None;5];return}
      old.parts[part]=Some(data);return
    }
   }
  }
  let mut parts=[None;5];if part!=7{parts[part]=Some([w[1],w[2],w[3]])}
  *state=Some(Incoming{key,actor:ctx.actor_address(),seq,parts,tick,generation:p.generation});
 });
}
pub(super) fn admission(ctx:&MonsterContext<'_>,prior:u8)->Option<Resume>{
 let s=IN.with(|s|*s)?;let [Some(a),Some(b),Some(c),Some(d),Some(e)]=s.parts else{return None};
 let (key,p,room)=party_route::scope()?;let (_,tick)=source_visual_clock::native_clock()?;
 if room!=1||s.actor!=ctx.actor_address()||key.spawn!=s.key.spawn||s.key.controller!=prior||
    (key.quest,key.descriptor,key.local_generation)!=(s.key.quest,s.key.descriptor,s.key.local_generation)||p.generation!=s.generation||
    key.controller!=p.local_slot||ctx.network_controller()!=Some(p.local_slot)||!ctx.locally_owned()||tick.wrapping_sub(s.tick)>2||c[1]>3||c[0]&0xfffcf000!=0{return None}
 // The previous actual controller must still be on native deck; a
 // source already in physical scene transfer is not this checkpoint.
 let roster=unsafe{mhgu_sdk::hunter::party::Roster::current()}?;
 let peer=roster.get(prior as usize).filter(|m|p.member(*m,false))?;
 if !unsafe{peer.hunter()}.is_some_and(|h|h.area()==1){return None}
 let r=Resume{residue:[b[0]as u16,(b[0]>>16)as u16],visual:b[1]as u16,wait:f32::from_bits(b[2]),attempts:(c[0]>>8)as u8,
 episode:a[0],required:(c[0]&15)as u8,arrived:((c[0]>>4)&15)as u8,hp:a[1],max:a[2],prior:((c[0]>>16)&3)as u8,fx_seen:c[1]&1!=0,voice:f32::from_bits(c[2]),film:f32::from_bits(d[0]),pose:f32::from_bits(d[1]),next:f32::from_bits(d[2]),active:c[1]&2!=0,visual_age:(e[0]!=u32::MAX).then_some(f32::from_bits(e[0]))};
 if e[1]!=0||e[2]!=0||r.visual_age.is_some()&&!r.fx_seen||!crate::world_child_fx::collapse_net::previous(ctx,prior,r.episode,r.visual_age){return None}
 let q=ctx.character().motion_frame();
 if b[1]==0||b[1]>=0xff53||r.prior!=prior||r.attempts>6||!(0. ..=120.).contains(&r.wait)||!(0. ..=1002.).contains(&r.voice)||r.arrived&!r.required!=0||r.required&!p.departed!=0||r.required&!p.loaded!=0||
 ctx.health()!=(r.hp,r.max)||ctx.character().packed_motion()!=160||q.frame!=r.pose||q.next!=r.next||
 !body_network::terminal_previous(ctx,prior,r.episode as u16,(r.episode>>16)as u16){return None}
 if r.active {
  if r.required!=0||r.arrived!=0||r.attempts!=0||r.wait!=0.||q.ended||q.blend!=0.||
     !(0. ..501.).contains(&r.film)||!(0. ..1001.).contains(&r.pose)||!(r.pose..=1001.).contains(&r.next){return None}
 }else if r.film!=501.||r.pose!=1001.||r.next!=1001.||!q.ended{return None}
 Some(r)
}
#[inline(never)]
pub(super) fn resume(ctx:&mut MonsterContext<'_>,lease:u32,r:Resume)->bool{
 if !body_network::adopt_terminal_episode(ctx,r.prior,r.episode as u16,(r.episode>>16)as u16){return false}
 if !crate::world_child_fx::collapse_net::resume(ctx,r.prior,r.episode,r.visual_age){return false}
 if r.active {return crate::final_live::resume_active_collapse(ctx,lease,r)}
 if !crate::final_live::resume_terminal(ctx,lease,r.residue,r.wait,r.attempts,r.fx_seen,r.voice)||
    !crate::collapse_network::resume_terminal(ctx,r.prior,r.episode,r.required,r.arrived){return false}
 true
}
pub(super) fn consumed(){IN.with(|s|*s=None);OUT.with(|s|*s=(s.0,None,false));}
