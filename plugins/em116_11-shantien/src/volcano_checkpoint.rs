//! Full clean final source movement/attack checkpoint.
//! Active independent damage, beam, particle and native world objects remain gated.
use crate::{body_network,party_route,quest_party,source_visual_clock};
use mhgu_sdk::{monster::{context::MonsterContext,network::{self,Words}},sync::Shared};
const TAG:u32=0xe60f0000;
const PARTS:usize=13;
#[derive(Clone,Copy)]pub(super) struct Resume{pub frame:f32,pub voice:f32,pub seed:u16,pub fx:u16,pub visual:u16,pub level:u16,pub percent:u8,pub storm:bool,pub leg:u8,pub mode:u8,pub clip:u16,pub flight_frames:f32,pub flight_cursor:u8,pub hp:u32,pub max:u32,pub episode:u32,pub state:[u32;18],pub motion_fx:[u32;3],pub primary_voice:[u32;3]}
#[derive(Clone,Copy)]struct Incoming{key:party_route::Key,actor:u32,seq:u16,parts:[Option<[u32;3]>;PARTS],tick:u16}
static IN:Shared<Option<Incoming>>=Shared::new(None);
static OUT:Shared<(u16,Option<u16>,bool)>=Shared::new((0,None,false));
pub(super) fn tagged(w:&Words)->bool{w[0]&0xffff0000==TAG}
fn validate(r:Resume)->bool{
 r.frame.is_finite()&&r.frame>=0.&&r.voice.is_finite()&&r.voice>=0.&&r.visual>0&&r.visual<0xff53&&
 matches!(r.level,1|500)&&(100..=125).contains(&r.percent)&&r.leg<=19&&r.clip<=255&&r.flight_frames.is_finite()&&r.flight_frames>=0.&&r.flight_cursor<4&&r.mode<=1&&r.hp>0&&r.hp<=r.max
}
pub(super) fn publish(ctx:&MonsterContext<'_>,resume:Option<Resume>){
 if !ctx.locally_owned()||ctx.character().area()!=2||!body_network::scope(ctx)||quest_party::network_hunt().is_none(){return}
 let Some((_,tick))=source_visual_clock::native_clock()else{return};
 let resume=resume.filter(|r|validate(*r));
 let Some(seq)=OUT.with(|s|{
   if resume.is_none()&&!s.2{return None}
   if resume.is_some()&&s.1.is_some_and(|t|tick.wrapping_sub(t)<2){return None}
   s.0=(s.0.wrapping_add(1))&0xfff;s.1=Some(tick);s.2=resume.is_some();Some(s.0)
 })else{return};
 let header=TAG|u32::from(seq)<<4;
 if let Some(r)=resume{
  let flags=u32::from(r.percent)|(u32::from(r.storm)<<8)|(u32::from(r.leg)<<9)|(u32::from(r.mode)<<14)|(u32::from(r.level)<<16);
  let mut w=[0u32;PARTS*3];w[..12].copy_from_slice(&[r.episode,r.hp,r.frame.to_bits(),u32::from(r.seed)|(u32::from(r.fx)<<16),
    u32::from(r.visual),flags,r.max,r.voice.to_bits(),u32::from(ctx.yaw()),r.flight_frames.to_bits(),u32::from(r.flight_cursor),u32::from(r.clip)]);
  w[12..30].copy_from_slice(&r.state);w[30..33].copy_from_slice(&r.motion_fx);w[33..36].copy_from_slice(&r.primary_voice);
  for (i,part) in w.as_chunks::<3>().0.iter().enumerate(){let _=network::send(ctx,&[header|i as u32,part[0],part[1],part[2]]);}
 }else{let _=network::send(ctx,&[header|15,0,0,0]);}
}
pub(super) fn receive(ctx:&MonsterContext<'_>,w:Words){
 if ctx.locally_owned()||!body_network::scope(ctx)||ctx.character().area()!=2{return}
 let Some((key,p,room))=party_route::scope()else{return};
 if room!=2||ctx.spawn()!=key.spawn||ctx.network_controller()!=Some(key.controller)||key.controller==p.local_slot||p.departed&p.loaded&(1<<key.controller)==0||p.simulated&(1<<key.controller)!=0{return}
 let Some((_,tick))=source_visual_clock::native_clock()else{return};
 let seq=((w[0]&0xffff)>>4)as u16;let part=(w[0]&15)as usize;if part>=PARTS&&part!=15{return}
 IN.with(|state|{
  if let Some(old)=state{
   if old.key==key&&old.actor==ctx.actor_address(){
    let delta=seq.wrapping_sub(old.seq)&0xfff;if delta>=0x800{return}
    if delta==0{
      if old.parts==[None;PARTS]&&part!=15{return}
      if part==15{old.parts=[None;PARTS];return}
      let data=[w[1],w[2],w[3]];
      if old.parts[part].is_some_and(|x|x!=data){old.parts=[None;PARTS];return}
      old.parts[part]=Some(data);return
    }
   }
  }
  let mut parts=[None;PARTS];if part!=15{parts[part]=Some([w[1],w[2],w[3]])}
  *state=Some(Incoming{key,actor:ctx.actor_address(),seq,parts,tick});
 });
}
pub(super) fn admission(ctx:&MonsterContext<'_>,prior:u8)->Option<Resume>{
 let state=IN.with(|s|*s)?;let mut w=[0u32;PARTS*3];for(i,p)in state.parts.into_iter().enumerate(){w[i*3..i*3+3].copy_from_slice(&p?)}
 let (key,p,room)=party_route::scope()?;let (_,tick)=source_visual_clock::native_clock()?;
 if room!=2||state.actor!=ctx.actor_address()||key.spawn!=state.key.spawn||state.key.controller!=prior||
    (key.quest,key.descriptor,key.local_generation)!=(state.key.quest,state.key.descriptor,state.key.local_generation)||
    key.controller!=p.local_slot||ctx.network_controller()!=Some(p.local_slot)||!ctx.locally_owned()||tick.wrapping_sub(state.tick)>2||
    w[4]>>16!=0||w[5]&0x8000!=0||w[8]>>16!=0||ctx.yaw()!=w[8]as u16||w[10]>=4||w[11]>255||w[36..]!=[0;3]{return None}
 let r=Resume{frame:f32::from_bits(w[2]),voice:f32::from_bits(w[7]),seed:w[3]as u16,fx:(w[3]>>16)as u16,visual:w[4]as u16,
 level:(w[5]>>16)as u16,percent:w[5]as u8,storm:w[5]&0x100!=0,leg:((w[5]>>9)&31)as u8,mode:((w[5]>>14)&1)as u8,clip:w[11]as u16,
 flight_frames:f32::from_bits(w[9]),flight_cursor:w[10]as u8,hp:w[1],max:w[6],episode:w[0],state:w[12..30].try_into().ok()?,motion_fx:w[30..33].try_into().ok()?,primary_voice:w[33..36].try_into().ok()?};
 if !validate(r)||!native_matches(ctx,r)||!body_network::previous_episode(ctx,prior,r.episode as u16,(r.episode>>16)as u16,3){return None}
 Some(r)
}
pub(super) fn native_matches(ctx:&MonsterContext<'_>,r:Resume)->bool{
 let c=ctx.character();let q=c.motion_frame();let st=unsafe{crate::rd::<u32>(ctx.actor_address()+0x1428)};
 c.area()==2&&ctx.in_active_area()&&ctx.locally_owned()&&ctx.health()==(r.hp,r.max)&&ctx.current_action().group==0&&ctx.current_action().slot<=1&&
 c.packed_motion()==r.clip&&q.frame==r.frame&&q.blend<=0.&&(r.leg!=2||(q.ended&&q.frame==294.))&&st!=0&&crate::flight_contact::Contact::owned_serial(ctx.actor_address(),st).is_none()&&unsafe{crate::rd::<u8>(st+442)}==r.mode
}
pub(super) fn consumed(){IN.with(|s|*s=None);OUT.with(|s|*s=(s.0,None,false));}
