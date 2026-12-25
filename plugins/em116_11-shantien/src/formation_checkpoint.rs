//! Complete actual phase2 Path/Patrol/Sweep source controller state.
//! No active projectile/contact/particle handles, no pose-only continuation.
use crate::{party_route,body_network,quest_party,source_visual_clock};
use mhgu_sdk::{monster::{context::MonsterContext,network::{self,Words}},sync::Shared};
const TAG:u32=0xe60e0000;
const PARTS:usize=16;
#[derive(Clone,Copy)]pub(super) struct Resume{pub phase:u8,pub stage:[u32;23],pub weather:[u32;2],pub fx:[u32;3],pub voice:[u32;3],pub flight:[u32;2],pub visual:u16,pub hp:u32,pub max:u32,pub episode:u32,pub courage:i8,pub pending:bool,pub gong:[u32;2],pub gong_serial:u32,pub stock:[u16;4],pub last:[u32;4]}
#[derive(Clone,Copy)]struct Incoming{key:party_route::Key,actor:u32,seq:u16,parts:[Option<[u32;3]>;PARTS],tick:u16,generation:[u32;4],departed:u8}
static IN:Shared<Option<Incoming>>=Shared::new(None);
static OUT:Shared<(u16,Option<u16>,bool)>=Shared::new((0,None,false));
pub(super) fn tagged(w:&Words)->bool{w[0]&0xffff0000==TAG}
#[inline(never)]
pub(super) fn capture(ctx:&MonsterContext<'_>,lease:u32,pending:bool,phase:u8)->Option<Resume>{
 let actor=ctx.actor_address();
 if !crate::binder_pull::settled_peer()||!crate::deck_propeller::checkpoint_idle()||
    !crate::projectile::checkpoint_idle()||!crate::volcano_shell::checkpoint_idle()||!crate::terrain_column::checkpoint_idle()||
    !crate::world_special::checkpoint_idle()||!crate::world_child_fx::checkpoint_idle()||!crate::stationary_world_network::checkpoint_idle()||
    !crate::primary_contact_network::checkpoint_idle(){return None}
 let gong=crate::deck_gong::settled_checkpoint(actor,lease)?;let gong_serial=crate::gong_network::settled_checkpoint()?;let (stock,last)=crate::binder::settled_stock()?;
 let courage=crate::air_courage::checkpoint_count(actor,lease)?;let stage=if phase==2&&crate::runtime::formation_checkpoint_idle(actor,lease)&&crate::midphase_live::running(actor,lease){crate::midphase_live::checkpoint(ctx,lease)?}else if phase<=2{low_capture(ctx,lease,phase)?}else{return None};let weather=crate::deck_storm::checkpoint_for_phase(actor,lease,phase)?;
 let fx=crate::original_motion_fx::formation_checkpoint(ctx,lease)?;let voice=crate::volcano_voice::formation_checkpoint(ctx,lease)?;
 let (frames,cursor)=crate::flight_fx::checkpoint_for(actor,lease,1)?;let visual=source_visual_clock::checkpoint()?;
 let (hp,max)=ctx.health();let (entry,epoch)=body_network::accepted_entry(ctx)?;
 Some(Resume{phase,stage,weather,fx,voice,flight:[frames.to_bits(),u32::from(cursor)],visual,hp,max,episode:u32::from(entry)|(u32::from(epoch)<<16),courage,pending,gong,gong_serial,stock,last})
}
#[inline(never)]
pub(super) fn publish(ctx:&MonsterContext<'_>,resume:Option<Resume>){
 if !ctx.locally_owned()||!body_network::scope(ctx)||quest_party::network_hunt().is_none(){return}
 let Some((_,tick))=source_visual_clock::native_clock()else{return};
 let Some(seq)=OUT.with(|s|{
  if resume.is_none()&&!s.2{return None}
  // Bound high-volume multipart state; this is publication pacing, not source logic.
  if resume.is_some()&&s.1.is_some_and(|t|tick.wrapping_sub(t)<2){return None}
  s.0=s.0.wrapping_add(1)&0x7ff;s.1=Some(tick);s.2=resume.is_some();Some(s.0)
 })else{return};
 let header=TAG|(u32::from(seq)<<5);
 if let Some(r)=resume{
  let mut w=[0u32;PARTS*3];w[..23].copy_from_slice(&r.stage);w[23..25].copy_from_slice(&r.weather);w[25..28].copy_from_slice(&r.fx);
  w[28..31].copy_from_slice(&r.voice);w[31..33].copy_from_slice(&r.flight);w[33..39].copy_from_slice(&[u32::from(r.visual),r.hp,r.max,r.episode,u32::from(r.courage as u8),u32::from(r.pending)]);
  w[39..42].copy_from_slice(&[r.gong[0],r.gong[1],r.gong_serial]);w[42]=r.stock.into_iter().enumerate().fold(0u32,|v,(i,n)|v|(u32::from(n)<<(i*4)));
  w[43..47].copy_from_slice(&r.last);
  for (i,part) in w.as_chunks::<3>().0.iter().enumerate(){let _=network::send(ctx,&[header|i as u32,part[0],part[1],part[2]]);}
 }else{let _=network::send(ctx,&[header|31,0,0,0]);}
}
#[inline(never)]
pub(super) fn receive(ctx:&MonsterContext<'_>,w:Words){
 if ctx.locally_owned()||!body_network::scope(ctx)||ctx.character().area()!=1{return}
 let Some((key,p,room))=party_route::scope()else{return};
 if room!=1||ctx.spawn()!=key.spawn||ctx.network_controller()!=Some(key.controller)||key.controller==p.local_slot||
 p.departed&p.loaded&(1<<key.controller)==0||p.simulated&(1<<key.controller)!=0{return}
 let Some((_,tick))=source_visual_clock::native_clock()else{return};
 let seq=((w[0]&0xffff)>>5)as u16;let part=(w[0]&31)as usize;if part>=PARTS&&part!=31{return}
 IN.with(|state|{
  if let Some(old)=state{
   if old.key==key&&old.actor==ctx.actor_address(){
    let delta=seq.wrapping_sub(old.seq)&0x7ff;if delta>=0x400{return}
    if delta==0{
      if old.parts==[None;PARTS]&&part!=31{return}
      if part==31{old.parts=[None;PARTS];return}
      let data=[w[1],w[2],w[3]];
      if old.parts[part].is_some_and(|x|x!=data){old.parts=[None;PARTS];return}
      old.parts[part]=Some(data);return
    }
   }
  }
  let mut parts=[None;PARTS];if part!=31{parts[part]=Some([w[1],w[2],w[3]])}
  *state=Some(Incoming{key,actor:ctx.actor_address(),seq,parts,tick,generation:p.generation,departed:p.departed});
 });
}
#[inline(never)]
pub(super) fn admission(ctx:&MonsterContext<'_>,prior:u8)->Option<Resume>{
 let state=IN.with(|s|*s)?;let mut w=[0u32;PARTS*3];for (i,p) in state.parts.into_iter().enumerate(){w[i*3..i*3+3].copy_from_slice(&p?)}
 let (key,p,room)=party_route::scope()?;let (_,tick)=source_visual_clock::native_clock()?;
 if p.generation!=state.generation||p.departed!=state.departed||room!=1||state.actor!=ctx.actor_address()||key.spawn!=state.key.spawn||state.key.controller!=prior||
 (key.quest,key.descriptor,key.local_generation)!=(state.key.quest,state.key.descriptor,state.key.local_generation)||
 key.controller!=p.local_slot||ctx.network_controller()!=Some(p.local_slot)||!ctx.locally_owned()||tick.wrapping_sub(state.tick)>2||
 w[33]==0||w[33]>=0xff53||w[37]>255||w[38]>1||w[42]>>16!=0||w[47]!=0||ctx.health()!=(w[34],w[35]){return None}
 let phase=if w[0]&0x80000000!=0{((w[0]>>24)&3)as u8}else{2};
 let r=Resume{phase,stage:w[..23].try_into().ok()?,weather:w[23..25].try_into().ok()?,fx:w[25..28].try_into().ok()?,voice:w[28..31].try_into().ok()?,flight:w[31..33].try_into().ok()?,
 visual:w[33]as u16,hp:w[34],max:w[35],episode:w[36],courage:w[37]as u8 as i8,pending:w[38]==1,gong:[w[39],w[40]],gong_serial:w[41],stock:core::array::from_fn(|i|((w[42]>>(i*4))&15)as u16),last:w[43..47].try_into().ok()?};
 if r.stock.iter().enumerate().any(|(i,n)|*n>10||(*n!=0||r.last[i]!=0)&&p.departed&p.loaded&(1<<i)==0)||!(if r.phase==2&&r.stage[0]&0x80000000==0{crate::midphase_live::checkpoint_matches(ctx,&r.stage)}else{low_matches(ctx,&r.stage,r.phase)})||!(if r.phase<=2&&r.stage[0]&0x80000000!=0&&r.stage[0]&0x70000000!=0{body_network::ground_previous(ctx,prior,r.episode as u16,(r.episode>>16)as u16,r.phase)}else{body_network::previous_episode(ctx,prior,r.episode as u16,(r.episode>>16)as u16,r.phase)}){return None}
 Some(r)
}
#[inline(never)]
pub(super) fn resume(ctx:&MonsterContext<'_>,lease:u32,r:Resume)->bool{
 if ctx.health()!=(r.hp,r.max)||r.flight[1]>=4||!crate::binder::network::resume_stock(r.stock,r.last)||
    !crate::gong_network::settled_resume(r.gong_serial)||!crate::deck_gong::settled_resume(ctx.actor_address(),lease,r.gong,r.gong_serial)||!(if r.phase==2&&r.stage[0]&0x80000000==0{crate::midphase_live::resume_checkpoint(ctx,lease,r.stage)}else{low_resume(ctx,lease,r.phase,r.stage)})||
    !crate::deck_storm::resume_checkpoint_for_phase(ctx.actor_address(),lease,r.phase,r.weather)||
    !crate::original_motion_fx::formation_resume(ctx,lease,r.fx)||!crate::volcano_voice::formation_resume(ctx,lease,r.voice)||
    !crate::flight_fx::resume_checkpoint_for(ctx.actor_address(),lease,1,f32::from_bits(r.flight[0]),r.flight[1]as u8){return false}
 if r.phase<=2&&r.stage[0]&0x80000000!=0&&r.stage[0]&0x70000000!=0{
  let Some(prior)=IN.with(|s|s.map(|v|v.key.controller))else{return false};
  if !body_network::adopt_ground_episode(ctx,prior,r.episode as u16,(r.episode>>16)as u16,r.phase){return false}
 }
 true
}
pub(super) fn consumed(){IN.with(|s|*s=None);OUT.with(|s|*s=(s.0,None,false));}


// R105 low phase actual native boundary, augmented with the real source
// early physical seed if it has already been obtained. Never draw to serialize.
#[inline(never)]
fn low_capture(ctx:&MonsterContext<'_>,lease:u32,phase:u8)->Option<[u32;23]>{
 let ground=crate::native::low_deck_ground_boundary(ctx,lease,phase).then(||crate::runtime::ground_checkpoint(ctx,lease,phase)).flatten();
 let air=if ground.is_none()&&crate::native::low_deck_ground_boundary(ctx,lease,phase){crate::runtime::air_source_checkpoint(ctx,lease,phase)}else{None};
 let field=if ground.is_none()&&air.is_none()&&crate::native::low_deck_ground_boundary(ctx,lease,phase){crate::runtime::field_checkpoint(ctx,lease,phase)}else{None};
 let active=ground.is_some()||air.is_some()||field.is_some();let (clip,slot,emc)=if active{
    let clip=u8::try_from(ctx.character().packed_motion()).ok()?;
    if ctx.current_action().group!=0||ctx.emc_table()!=0||ctx.emc_state()>=4{return None}
    (clip,ctx.current_action().slot,ctx.emc_state()as u8)
 }else{
    if !crate::native::low_deck_resume_boundary(ctx,lease,phase){return None}
    let (clip,slot,emc,_)=crate::source_checkpoint::native_boundary(ctx)?;(clip,slot,emc)
 };
 let q=ctx.character().motion_frame();if !q.frame.is_finite()||q.frame<0.||!q.blend.is_finite()||q.blend>0.{return None}
 let seed=if phase==2{Some(crate::midphase_live::source_spawn_residue(ctx.actor_address(),lease)?)}else{crate::midphase_live::early_seed_snapshot(ctx.actor_address(),lease)};
 let mut w=[0;23];w[0]=0x80000000|u32::from(clip)|(u32::from(slot)<<8)|(u32::from(emc)<<16)|(u32::from(phase)<<24);
 w[1]=q.frame.to_bits();w[2]=u32::from(ctx.yaw());
 if let Some(g)=ground{w[0]|=0x40000000;w[5..].copy_from_slice(&g);}
 if let Some(a)=air{w[0]|=0x20000000;w[5..].copy_from_slice(&a);}
 if let Some(f)=field{w[0]|=0x10000000;w[5..].copy_from_slice(&f);}
 if let Some([a,b])=seed{w[3]=u32::from(a)|(u32::from(b)<<16);w[4]=1;}
 Some(w)
}
#[inline(never)]
fn low_matches(ctx:&MonsterContext<'_>,w:&[u32;23],phase:u8)->bool{
 let kind=w[0]&0x70000000;let active=kind!=0;
 if !matches!(kind,0|0x10000000|0x20000000|0x40000000)||phase==2&&w[4]!=1{return false}
 let (clip,slot,emc)=if active{
   if ctx.current_action().group!=0||ctx.emc_table()!=0||ctx.emc_state()>=4{return false}
   let Ok(clip)=u8::try_from(ctx.character().packed_motion())else{return false};
   if !(if kind==0x40000000{crate::runtime::ground_matches(ctx,phase,w[5..].try_into().unwrap())}else if kind==0x20000000{crate::runtime::air_source_matches(ctx,phase,w[5..].try_into().unwrap())}else{crate::runtime::field_matches(ctx,phase,w[5..].try_into().unwrap())}){return false}
   (clip,ctx.current_action().slot,ctx.emc_state()as u8)
 }else{
   let Some((clip,slot,emc,_))=crate::source_checkpoint::native_boundary(ctx)else{return false};
   if !w[5..].iter().all(|&v|v==0){return false}(clip,slot,emc)
 };
 let q=ctx.character().motion_frame();
 phase<=2&&w[0]==(0x80000000|kind|u32::from(clip)|(u32::from(slot)<<8)|(u32::from(emc)<<16)|(u32::from(phase)<<24))&&
 q.frame==f32::from_bits(w[1])&&q.frame.is_finite()&&q.blend<=0.&&w[2]==u32::from(ctx.yaw())&&w[4]<=1&&(w[4]!=0||w[3]==0)
}
#[inline(never)]
fn low_resume(ctx:&MonsterContext<'_>,lease:u32,phase:u8,w:[u32;23])->bool{
 if !low_matches(ctx,&w,phase){return false}
 let actor=ctx.actor_address();let st=unsafe{crate::rd::<u32>(actor+0x1428)};
 if st==0||crate::native::source_phase(actor,lease,st)!=Some(phase){return false}
 if w[0]&0x40000000!=0&&!crate::runtime::ground_resume(ctx,lease,phase,w[5..].try_into().unwrap()){return false}
 if w[0]&0x20000000!=0&&!crate::runtime::air_source_resume(ctx,lease,phase,w[5..].try_into().unwrap()){return false}
 if w[0]&0x10000000!=0&&!crate::runtime::field_resume(ctx,lease,phase,w[5..].try_into().unwrap()){return false}
 if phase==2{crate::midphase_live::restore_committed_residue(ctx,lease,[w[3]as u16,(w[3]>>16)as u16])}else{crate::midphase_live::restore_early_seed(actor,lease,(w[4]==1).then_some([w[3]as u16,(w[3]>>16)as u16]));true}
}
