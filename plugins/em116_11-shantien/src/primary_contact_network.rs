//! Scheduled primary HDE replication only from accepted native source contacts.
//! Team direct snapshot tag, not a second FRT1 channel; no damage application.
use mhgu_sdk::{entity::MonsterSpawn,monster::{ActionId,context::{AttackChannel,MonsterContext},network::{self,Words,ActionSequence}},sync::Shared};
use crate::{body_network,flight_contact::Contact,runtime,rd};
const TAG:u32=0xc1000000;
#[derive(Clone,Copy,PartialEq)] struct Key{actor:u32,spawn:MonsterSpawn,controller:u8,owned:bool}
#[derive(Clone,Copy)] struct Birth{id:u32,status:u32,serial:u16,row:u16,clip:u16,area:u8,action:ActionId,total:f32,stamp:Option<(u16,u16)>,stage:u8}
#[derive(Clone,Copy,PartialEq)] struct Id{entry:u16,epoch:u16,serial:u16,clip:u16,area:u8}
#[derive(Clone,Copy)] struct Packet{id:Id,row:u8,stage:u8,age:f32,seq:u16}
struct Stream{
 key:Option<Key>,order:Option<ActionSequence>,birth:Option<Birth>,pending:Option<Packet>,
 consumed:Option<Id>,local:Option<(u32,u32,u16,Id,u8)>,stale:Option<(Key,u32,u32,u16)>,
 sent:Option<(Id,u8)>,elapsed:f32,waited:f32,
}
const EMPTY:Stream=Stream{key:None,order:None,birth:None,pending:None,consumed:None,local:None,stale:None,sent:None,elapsed:0.,waited:0.};
static STATE:Shared<Stream>=Shared::new(EMPTY);
pub(super) fn tagged(w:&Words)->bool{w[2]&0xff000000==TAG}
fn key(ctx:&MonsterContext<'_>)->Option<Key>{
 let spawn=ctx.spawn();let controller=ctx.network_controller()?;
 if spawn.kind!=crate::private_host::KIND||ctx.roster_slot().is_none()||controller>=4{return None}
 Some(Key{actor:ctx.actor_address(),spawn,controller,owned:ctx.locally_owned()})
}
fn with<R>(k:Key,f:impl FnOnce(&mut Stream)->R)->R{
 STATE.with(|s|{
   if s.key!=Some(k){
    let stale=s.local.and_then(|(id,st,serial,_,_)|s.key.map(|old|(old,id,st,serial))).or_else(||s.birth.and_then(|b|s.key.map(|old|(old,b.id,b.status,b.serial)))).or(s.stale);
    *s=Stream{key:Some(k),stale,..EMPTY};
   }
   f(s)
 })
}
pub(super) fn destroy(actor:u32){
 let id=STATE.with(|s|if s.key.is_some_and(|k|k.actor==actor){
   let id=s.local.map(|v|v.0).or(s.birth.map(|b|b.id));*s=EMPTY;id
 }else{None});
 if let Some(id)=id{crate::stationary_world_network::scheduled_primary_close(actor,id);}
}
pub(super) fn retire_identity(ctx:&mut MonsterContext<'_>){
 let now=key(ctx);
 let old=STATE.with(|s|{
  if s.key!=now{
   let stale=s.local.and_then(|(id,st,serial,_,_)|s.key.map(|k|(k,id,st,serial))).or_else(||s.birth.and_then(|b|s.key.map(|old|(old,b.id,b.status,b.serial)))).or(s.stale.take());
   *s=Stream{key:now,..EMPTY};stale
  }else{s.stale.take()}
 });
 if let Some((prior,id,_,_))=old{if prior.actor==ctx.actor_address()&&prior.spawn==ctx.spawn(){crate::stationary_world_network::scheduled_primary_close(prior.actor,id);}}
}
fn source_asset(actor:u32,clip:u16,row:u16)->bool{if row==52{clip==82&&runtime::m82_primary_asset(actor)}else{runtime::flight_hit_asset(actor,row)}}
fn live(actor:u32,st:u32,serial:u16)->Option<f32>{
 if Contact::owned_serial(actor,st)!=Some(serial){return None}
 let (delay,dur)=unsafe{(rd::<f32>(st+2456+92),rd::<f32>(st+2456+96))};
 (delay.is_finite()&&dur.is_finite()&&delay>=0.&&dur>0.&&(delay+dur).is_finite()).then_some(delay+dur)
}
/// This opens the exact original native source; never registers after it
/// has entered the queue. Solo uses the original path unchanged.
pub(super) fn open(ctx:&mut MonsterContext<'_>,row:u16,age:f32){
 if crate::native::solo().is_some(){
   ctx.open_attack_channel_scene_clock(AttackChannel::Primary,row,0,age);return
 }
 if crate::quest_party::network_hunt().is_none(){return}
 let Some(k)=key(ctx).filter(|k|k.owned)else{return};
 let c=ctx.character();let clip=c.packed_motion();let area=c.area();
 if !body_network::scope(ctx)||clip>255||!source_asset(k.actor,clip,row)||!age.is_finite()||age<0.{return}
 let st=unsafe{rd::<u32>(k.actor+0x1428)};
 let Some((id,serial))=crate::stationary_world_network::scheduled_primary_begin(ctx,row,age,None)else{return};
 let Some(remain)=live(k.actor,st,serial)else{crate::stationary_world_network::scheduled_primary_close(k.actor,id);return};
 let total=remain+age;if !total.is_finite(){crate::stationary_world_network::scheduled_primary_close(k.actor,id);return}
 let previous=with(k,|s|{let old=s.birth.take();
   s.birth=Some(Birth{id,status:st,serial,row,clip,area,action:ctx.current_action(),total,stamp:body_network::accepted_entry(ctx),stage:0});
   s.sent=None;old
 });
 if let Some(old)=previous{crate::stationary_world_network::scheduled_primary_close(k.actor,old.id);}
}
/// Original macro18 M103 F62..190 uses native sustained channel mode
/// 0x802, not a fabricated scheduled duration.
pub(super) fn sustained_open(ctx:&mut MonsterContext<'_>){
 if crate::native::solo().is_some(){ctx.open_sustained_attack_channel(AttackChannel::Primary,0);return}
 if crate::quest_party::network_hunt().is_none(){return}
 let Some(k)=key(ctx).filter(|k|k.owned)else{return};let c=ctx.character();let clip=c.packed_motion();let area=c.area();let f=c.motion_frame().frame;
 if clip!=103||!(62. ..190.).contains(&f)||!body_network::scope(ctx)||!source_asset(k.actor,clip,0){return}
 let st=unsafe{rd::<u32>(k.actor+0x1428)};
 let Some((id,serial))=crate::stationary_world_network::sustained_primary_begin(ctx,None)else{return};
 if Contact::owned_serial(k.actor,st)!=Some(serial){crate::stationary_world_network::scheduled_primary_close(k.actor,id);return}
 let old=with(k,|s|{let old=s.birth.take();s.birth=Some(Birth{id,status:st,serial,row:0,clip,area,action:ctx.current_action(),total:0.,stamp:body_network::accepted_entry(ctx),stage:3});s.sent=None;old});
 if let Some(old)=old{crate::stationary_world_network::scheduled_primary_close(k.actor,old.id);}
}
/// F140/F174 source events mutate exactly the existing registered native
/// lease; a refusal stops that source, never allocates a replacement.
pub(super) fn m82_change(ctx:&MonsterContext<'_>,stage:u8)->bool{
 let Some(k)=key(ctx).filter(|k|k.owned)else{return false};
 let Some(b)=with(k,|s|s.birth).filter(|b|b.row==52&&b.clip==82&&b.stage+1==stage&&b.action==ctx.current_action())else{return false};
 if !crate::stationary_world_network::scheduled_m82_change(ctx,b.id,b.serial,b.stage,stage){
   crate::stationary_world_network::scheduled_primary_close(k.actor,b.id);return false
 }
 with(k,|s|if let Some(b)=s.birth.as_mut().filter(|current|current.id==b.id){b.stage=stage;s.sent=None;});
 true
}
pub(super) fn owner_tick(ctx:&MonsterContext<'_>){
 let Some(k)=key(ctx).filter(|k|k.owned)else{return};
 let c=ctx.character();let dt=c.scene_frames();if !dt.is_finite()||dt<=0.{return}
 let stamp=body_network::accepted_entry(ctx);
 let mut retire=None;
 let Some((words,sig,closed))=with(k,|s|{
   let mut b=s.birth?;
   let same=body_network::scope(ctx)&&b.clip==c.packed_motion()&&b.area==c.area()&&b.action==ctx.current_action();
   let remaining=if same&&b.stage==3{
       let f=c.motion_frame().frame;
       (Contact::owned_serial(k.actor,b.status)==Some(b.serial)&&f.is_finite()&&f>62.&&f<190.).then_some(f)
   }else if same{live(k.actor,b.status,b.serial)}else{None};
   if let Some(stamp)=stamp.filter(|_|same){if b.stamp.is_none(){b.stamp=Some(stamp);s.birth=Some(b);}}
   let Some((entry,epoch))=b.stamp else{if remaining.is_none(){retire=Some(b.id);s.birth=None}return None};
   let id=Id{entry,epoch,serial:b.serial,clip:b.clip,area:b.area};
   let closed=remaining.is_none()||stamp!=Some((entry,epoch));
   let (row,age)=if closed{(255u8,0.)}else{((b.row as u8)|(b.stage<<6),if b.stage==3{remaining?}else{(b.total-remaining?).max(0.)})};
   if closed{retire=Some(b.id);}
   if !age.is_finite(){return None}
   let sig=(id,row);s.elapsed+=dt;
   // Transport cadence, not original HDE time: send accepted live state and
   // close immediately, periodic active recovery for existing late observers.
   if s.sent==Some(sig)&&s.elapsed<6.{return None}
   let seq=s.order.get_or_insert_with(ActionSequence::default).issue();
   Some(([u32::from(seq)|(u32::from(entry)<<16),u32::from(b.serial)|(u32::from(b.clip)<<16)|(u32::from(b.area)<<24),
          TAG|(u32::from(epoch)<<8)|u32::from(row),age.to_bits()],sig,closed))
 })else{if let Some(id)=retire{crate::stationary_world_network::scheduled_primary_close(k.actor,id);}return};
 if let Some(id)=retire{crate::stationary_world_network::scheduled_primary_close(k.actor,id);}
 if network::send(ctx,&words){with(k,|s|{s.sent=Some(sig);s.elapsed=0.;if closed{s.birth=None;}});}
}
fn decode(w:Words)->Option<Packet>{
 if !tagged(&w){return None}
 let [seq,contact,meta,age]=w;let age=f32::from_bits(age);
 let packed=meta as u8;let (row,stage)=if packed==255{(255,0)}else{(packed&63,packed>>6)};let area=(contact>>24)as u8;let clip=((contact>>16)&255)as u16;
 if !matches!(area,1|2)||!age.is_finite()||age<0.||row!=255&&(row>=64||stage<3&&stage!=0&&row!=52||stage==3&&(row!=0||clip!=103||age<=62.||age>=190.)){return None}
 Some(Packet{id:Id{entry:(seq>>16)as u16,epoch:((meta>>8)&65535)as u16,serial:contact as u16,clip,area},row,stage,age,seq:seq as u16})
}
pub(super) fn receive(ctx:&MonsterContext<'_>,w:Words){
 let Some(k)=key(ctx).filter(|k|!k.owned)else{return};
 let Some(p)=decode(w)else{return};
 if p.row!=255&&(!body_network::scope(ctx)||!source_asset(k.actor,p.id.clip,p.row.into())){return}
 with(k,|s|{if s.order.get_or_insert_with(ActionSequence::default).accept(ctx,p.seq){s.pending=Some(p);s.waited=0.;}});
}
fn release(_ctx:&MonsterContext<'_>,k:Key){
 let old=with(k,|s|s.local.take());
 if let Some((id,_,_,_,_))=old{crate::stationary_world_network::scheduled_primary_close(k.actor,id);}
}
pub(super) fn replica_tick(ctx:&mut MonsterContext<'_>){
 let Some(k)=key(ctx).filter(|k|!k.owned)else{return};
 let c=ctx.character();let sc=body_network::scope(ctx);let stamp=body_network::accepted_entry(ctx);let clip=c.packed_motion();let area=c.area();let dt=c.scene_frames();
 if !sc||stamp.is_none(){
   release(ctx,k);
   if !sc{with(k,|s|{s.pending=None;s.waited=0.});}
   else if dt.is_finite()&&dt>0.{with(k,|s|s.waited+=dt);}
   return
 }
 let q=c.motion_frame();let f=q.frame;
 let expired=with(k,|s|s.local.is_some_and(|(_,st,serial,_,stage)|if stage==3{
   Contact::owned_serial(k.actor,st)!=Some(serial)||!f.is_finite()||f>=190.
 }else{live(k.actor,st,serial).is_none()}));
 if expired{release(ctx,k);}
 let old=with(k,|s|s.local.map(|x|x.3));
 if old.is_some_and(|id|stamp!=Some((id.entry,id.epoch))||id.clip!=clip||id.area!=area){release(ctx,k);}
 let expected_stage=if clip==82{let q=c.motion_frame();if q.frame>=174.{2}else if q.frame>=140.{1}else{0}}else{0};
 let current=with(k,|s|s.local);
 if current.is_some_and(|(_,_,_,id,stage)|id.clip==82&&stage<expected_stage)&&
    !with(k,|s|s.pending.is_some_and(|p|p.row==52&&p.id==current.unwrap().3&&p.stage>=expected_stage)){
   release(ctx,k);
 }
 let Some((p,age))=with(k,|s|{
   if dt.is_finite()&&dt>0.{s.waited+=dt;}
   let p=s.pending?;
   if p.row==255{return Some((p,0.))}
   if stamp!=Some((p.id.entry,p.id.epoch))||p.id.clip!=clip||p.id.area!=area||s.consumed==Some(p.id)&&!s.local.is_some_and(|x|x.3==p.id&&x.4<p.stage){return None}
   Some((p,p.age+s.waited))
 })else{return};
 if p.row==255{
   if with(k,|s|s.local.is_some_and(|x|x.3==p.id)){release(ctx,k);}
   with(k,|s|{s.pending=None;s.consumed=Some(p.id);});
   return
 }
 if !age.is_finite()||!source_asset(k.actor,p.id.clip,p.row.into()){return}
 if p.stage==3{
   if !f.is_finite()||f>=190.{with(k,|s|{s.pending=None;s.consumed=Some(p.id);});return}
   if f<=62.{return}
   if with(k,|s|s.local.is_some_and(|x|x.3!=p.id)){release(ctx,k);}
   let st=unsafe{rd::<u32>(k.actor+0x1428)};if st==0||unsafe{rd::<u8>(st+2461)}!=0{return}
   with(k,|s|s.consumed=Some(p.id));
   if let Some((id,serial))=crate::stationary_world_network::sustained_primary_begin(ctx,Some(p.id.serial)){
     if Contact::owned_serial(k.actor,st)==Some(serial){with(k,|s|s.local=Some((id,st,serial,p.id,3)));}else{crate::stationary_world_network::scheduled_primary_close(k.actor,id);}
   }
   return
 }
 if p.row==52{
   if let Some((id,_,_,_,old))=with(k,|s|s.local.filter(|x|x.3==p.id)){
     if old<p.stage{
       if crate::stationary_world_network::scheduled_m82_change(ctx,id,p.id.serial,old,p.stage){
         with(k,|s|{if let Some(x)=s.local.as_mut().filter(|x|x.0==id){x.4=p.stage;}s.pending=None;});
       }else{release(ctx,k);with(k,|s|{s.pending=None;s.consumed=Some(p.id);});}
     }return
   }
   if p.stage<expected_stage{with(k,|s|{s.pending=None;s.consumed=Some(p.id);});return}
 }
 if with(k,|s|s.local.is_some_and(|x|x.3!=p.id)){release(ctx,k);}
 let st=unsafe{rd::<u32>(k.actor+0x1428)};if st==0{return}
 // Never replace another stock/native contact; one accepted source serial.
 with(k,|s|s.consumed=Some(p.id));
 if unsafe{rd::<u8>(st+2461)}!=0{return}
 if let Some((id,serial))=crate::stationary_world_network::scheduled_primary_begin(ctx,p.row.into(),age,Some((p.id.serial,p.id.clip))){
   let changed=p.stage==0||p.row==52&&crate::stationary_world_network::scheduled_m82_change(ctx,id,p.id.serial,0,p.stage);
   if changed&&live(k.actor,st,serial).is_some(){with(k,|s|s.local=Some((id,st,serial,p.id,p.stage)));}else{crate::stationary_world_network::scheduled_primary_close(k.actor,id);}
 }
}

pub(super) fn checkpoint_idle()->bool{STATE.with(|s|s.birth.is_none()&&s.pending.is_none()&&s.local.is_none()&&s.stale.is_none())}
