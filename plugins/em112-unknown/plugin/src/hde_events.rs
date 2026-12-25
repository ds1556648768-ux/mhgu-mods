//! Same class1 receiver for every placed/impact native HDE. Host values only;
//! no speculative target or collision, no recreation of spent contacts.
use alloc::{collections::BTreeMap,vec::Vec};
use mhgu_sdk::{entity::MonsterSpawn,monster::{context::MonsterContext,network::{self,ActionSequence,Words},world::WorldAttack},sync::Shared};
use crate::{hde_local as hlr,fhr::Life,world_ledger::SourceKey};
pub const TAG:u32=0x4c000000;
type Key=(SourceKey,u32);
#[derive(Clone,Copy)]struct Birth{key:Key,row:u16,yaw:u16,scale:f32,flags:u32,elapsed:f32}
#[derive(Clone,Copy)]struct Record{birth:Birth,group:u16,serial:u16,point:[f32;3],delay:f32,duration:f32,epoch:u32,closed:bool}
impl Record{
 fn words(self)->[[u32;3];5]{let b=self.birth;
 [b.key.0.0,[b.key.1,u32::from(b.row)|(u32::from(self.group)<<16),u32::from(self.serial)|(u32::from(b.yaw)<<16)],self.point.map(f32::to_bits),
 [b.scale.to_bits(),b.flags,b.elapsed.to_bits()],[self.delay.to_bits(),self.duration.to_bits(),self.epoch|(u32::from(self.closed)<<31)]]}
 fn decode(p:[[u32;3];5],controller:u8)->Option<Self>{let [event,meta,point,config,life]=p;
 let b=Birth{key:(SourceKey(event),meta[0]),row:meta[1]as u16,yaw:(meta[2]>>16)as u16,scale:f32::from_bits(config[0]),flags:config[1],elapsed:f32::from_bits(config[2])};
 let r=Self{birth:b,group:(meta[1]>>16)as u16,serial:meta[2]as u16,point:point.map(f32::from_bits),delay:f32::from_bits(life[0]),duration:f32::from_bits(life[1]),epoch:life[2]&0x7fffffff,closed:life[2]>>31!=0};
 (event!=[0;3]&&((event[2]>>8)&255)==u32::from(controller)&&r.epoch!=0&&r.serial!=u16::MAX&&b.scale.is_finite()&&b.scale>0.&&b.scale<=16.&&b.elapsed.is_finite()&&b.elapsed>=0.&&r.delay.is_finite()&&r.delay>=0.&&r.duration.is_finite()&&r.duration>0.&&r.point.iter().all(|v|v.is_finite())).then_some(r)
 }
}
struct Active{id:u32,birth:Birth,last:Record,age:f32,wait:f32,closed:bool,dirty:bool}
#[derive(Clone,Copy)]struct Candidate{birth:Birth,life:Life,wait:f32}
struct Remote{r:Record,fresh:f32}
struct Replica{id:u32,r:Record,life:Life}
#[derive(Default)]struct Pending{seq:u16,mask:u8,parts:[[u32;3];5],age:f32,poison:bool}
#[derive(Default)]struct State{authority:Option<(MonsterSpawn,u8,bool,bool)>,last_spawn:Option<MonsterSpawn>,order:ActionSequence,host:BTreeMap<Key,Active>,remote:BTreeMap<Key,Remote>,pending:Option<Pending>,candidates:BTreeMap<Key,Candidate>,seen:BTreeMap<Key,()>,replicas:BTreeMap<Key,Replica>,epoch:Option<u32>}
static STATES:Shared<BTreeMap<u32,State>>=Shared::new(BTreeMap::new());
fn authority(ctx:&MonsterContext)->Option<(MonsterSpawn,u8,bool,bool)>{Some((ctx.spawn(),ctx.network_controller()?,ctx.locally_owned(),crate::battle_execute(ctx)&&ctx.health().0>0))}
fn packet(seq:u16,part:u8,v:[u32;3])->Words{[TAG|(u32::from(part)<<16)|u32::from(seq),v[0],v[1],v[2]]}
fn send(ctx:&MonsterContext,r:Record,seq:u16)->bool{r.words().into_iter().enumerate().all(|(i,v)|network::send(ctx,&packet(seq,i as u8,v)))}
fn refresh(ctx:&MonsterContext){
 let a=authority(ctx);let who=ctx.actor_address();
 let (old,host)=STATES.with(|m|{let s=m.entry(who).or_default();if s.authority==a{return (BTreeMap::new(),BTreeMap::new())}
 let reps=core::mem::take(&mut s.replicas);let host=core::mem::take(&mut s.host);
 // Native spawn/revision change retires the entire old ledger; controller and
 // local-area changes alone must not allow the same event to hit twice.
 if let Some(now)=a.map(|info|info.0){if s.last_spawn.replace(now).is_some_and(|old|old!=now){s.seen.clear();}}
 s.remote.clear();s.pending=None;s.candidates.clear();s.epoch=None;s.authority=a;(reps,host)});
 for x in old.values(){hlr::retire(ctx,x.id)}for x in host.values(){hlr::retire(ctx,x.id)}
}
pub fn maintenance(ctx:&MonsterContext){
 refresh(ctx);
 if !ctx.locally_owned(){
  let life=hlr::life(ctx);let who=ctx.actor_address();
  let stale=STATES.with(|m|{let s=m.entry(who).or_default();let ids=s.replicas.iter().filter(|(_,r)|Some(r.life)!=life).map(|(k,r)|(*k,r.id)).collect::<Vec<_>>();
   for (k,_) in &ids{s.replicas.remove(k);}s.candidates.retain(|_,c|Some(c.life)==life);ids});
  for (_,id) in stale{hlr::retire(ctx,id)}
 }
}
pub fn destroy(owner:u32){STATES.with(|m|{m.remove(&owner);});}
pub(super) fn exit_scope(ctx:&MonsterContext){
 let old=STATES.with(|m|m.remove(&ctx.actor_address()));
 if let Some(old)=old{for r in old.replicas.values(){hlr::retire(ctx,r.id)}for h in old.host.values(){hlr::retire(ctx,h.id)}}
}
pub fn spawn(ctx:&mut MonsterContext,a:&WorldAttack,key:Option<SourceKey>,window:u32)->Option<u32>{
 refresh(ctx);if !crate::battle_execute(ctx)||ctx.health().0==0{return None}let Some(key)=key else{return if ctx.locally_owned()&&!hlr::multiplayer(){ctx.spawn_world_attack(a)}else{None}};
 if ((key.0[2]>>8)&255)!=u32::from(ctx.network_controller().unwrap_or(255)){return None}
 let birth=Birth{key:(key,window),row:a.row,yaw:a.yaw,scale:a.scale,flags:a.damage_flags,elapsed:a.elapsed};
 if !ctx.locally_owned(){
  let Some(life)=hlr::eligible_origin(ctx,key)else{return None};if !a.elapsed.is_finite()||!(0. ..=12.).contains(&a.elapsed){return None}
  STATES.with(|m|{let s=m.entry(ctx.actor_address()).or_default();if s.candidates.len()<128&&!s.seen.contains_key(&birth.key){s.candidates.entry(birth.key).or_insert(Candidate{birth,life,wait:0.});}});return None
 }
 // A previously committed source event may not create a second native root,
 // even if the old handle was closed. Check before native spawn, not after.
 if STATES.with(|m|m.get(&ctx.actor_address()).is_some_and(|s|s.host.contains_key(&birth.key)||s.seen.contains_key(&birth.key)||s.host.len()>=128)){return None}
 let id=ctx.spawn_world_attack(a)?;
 if !hlr::admit_native(ctx,id,Some(key),window,a.row){
  if hlr::native_uncertain_or_committed(ctx,id){STATES.with(|m|{m.entry(ctx.actor_address()).or_default().seen.insert(birth.key,());});}
  hlr::retire(ctx,id);return None
 }
 STATES.with(|m|{m.entry(ctx.actor_address()).or_default().seen.insert(birth.key,());});
 let Some((serial,group,m))=hlr::native_world(ctx,id,key,window,a.row)else{return Some(id)}; // old solo provider unavailable
 let Some(epoch)=crate::world_receipt::owner_epoch(ctx.actor_address())else{return Some(id)};if epoch>0x7fffffff{return Some(id)}
 let r=Record{birth,group,serial,point:m.position,delay:m.delay.max(0.),duration:m.duration,epoch,closed:false};
 let added=STATES.with(|m|{let s=m.entry(ctx.actor_address()).or_default();if s.host.len()>=128||s.host.contains_key(&birth.key){return false}s.host.insert(birth.key,Active{id,birth,last:r,age:0.,wait:0.,closed:false,dirty:true});true});
 if !added{hlr::retire(ctx,id);return None}Some(id)
}
pub fn cancelled(ctx:&MonsterContext,id:u32){
 STATES.with(|m|if let Some(s)=m.get_mut(&ctx.actor_address()){for a in s.host.values_mut().filter(|a|a.id==id){a.closed=true;a.dirty=true;}});
}
pub fn receive(ctx:&MonsterContext,w:&Words){
 if ctx.locally_owned()||ctx.health().0==0||!crate::battle_visible(ctx){return}
 refresh(ctx);let Some(controller)=ctx.network_controller()else{return};let seq=w[0]as u16;let part=((w[0]>>16)&255)as usize;if part>=5{return}let data=[w[1],w[2],w[3]];
 STATES.with(|m|{let s=m.entry(ctx.actor_address()).or_default();
 if s.pending.as_ref().is_some_and(|p|p.seq!=seq&&seq.wrapping_sub(p.seq)as i16<=0){return}
 if s.pending.as_ref().is_none_or(|p|p.seq!=seq){s.pending=Some(Pending{seq,..Default::default()})}
 let p=s.pending.as_mut().unwrap();if p.poison||p.age>8.{return}let bit=1<<part;if p.mask&bit!=0&&p.parts[part]!=data{p.poison=true;return}p.parts[part]=data;p.mask|=bit;if p.mask!=31{return}
 let p=s.pending.take().unwrap();let Some(r)=Record::decode(p.parts,controller)else{return};
 if s.epoch.is_some_and(|e|e!=r.epoch)||!s.order.accept(ctx,seq){return}s.epoch=Some(r.epoch);
 let key=r.birth.key;
 if r.closed{s.remote.remove(&key);s.candidates.remove(&key);s.seen.insert(key,());return}
 if let Some(old)=s.remote.get(&key){if old.r.serial!=r.serial||old.r.group!=r.group||old.r.birth.row!=r.birth.row||old.r.birth.flags!=r.birth.flags||old.r.birth.scale!=r.birth.scale||r.birth.elapsed<old.r.birth.elapsed{return}}
 if s.remote.len()<128||s.remote.contains_key(&key){s.remote.insert(key,Remote{r,fresh:p.age});}
 });
}
pub fn tick(ctx:&mut MonsterContext,dt:f32){
 refresh(ctx);if !dt.is_finite()||dt<=0.||!crate::battle_execute(ctx)||ctx.health().0==0{return}let who=ctx.actor_address();
 if ctx.locally_owned(){
  let handles=STATES.with(|m|m.get(&who).map(|s|s.host.iter().map(|(k,a)|(*k,a.id,a.birth)).collect::<Vec<_>>()).unwrap_or_default());
  for (k,id,b) in handles{
   let now=hlr::native_world(ctx,id,k.0,k.1,b.row);
   STATES.with(|m|{let Some(a)=m.get_mut(&who).and_then(|s|s.host.get_mut(&k))else{return};a.age+=dt;a.wait+=dt;
   if a.closed{return}if let Some((_serial,_group,n))=now.filter(|(serial,group,_)|*serial==a.last.serial&&*group==a.last.group){
    let moved=n.position!=a.last.point;let refreshed=n.duration> (a.last.duration-a.wait).max(0.)+0.01;
    a.last.point=n.position;a.last.delay=n.delay.max(0.);a.last.duration=n.duration;a.last.birth.elapsed=b.elapsed+a.age;
    if moved||refreshed&&a.wait>=4.||a.wait>=12.{a.dirty=true}
   }else{a.closed=true;a.dirty=true}
   });
  }
  // Original 36-point ring generates a batch. Budget bounded records per tick,
  // never regenerate because a packet was refused.
  for _ in 0..8{
   let x=STATES.with(|m|{let s=m.get_mut(&who)?;let (k,a)=s.host.iter().find(|(_,a)|a.dirty)?;let mut r=a.last;r.closed=a.closed;Some((*k,r,s.order.issue()))});
   let Some((k,r,seq))=x else{break};if !send(ctx,r,seq){break}
   if r.closed{hlr::close_event(ctx,k.0,k.1);}
   STATES.with(|m|if let Some(s)=m.get_mut(&who){if r.closed{s.host.remove(&k);}else if let Some(a)=s.host.get_mut(&k){a.dirty=false;a.wait=0.;}});
  }
  return
 }
 let l=hlr::life(ctx);
 let (mut reps,auth,candidates)=STATES.with(|m|{let s=m.entry(who).or_default();if let Some(p)=&mut s.pending{p.age+=dt;}
  for x in s.remote.values_mut(){x.fresh+=dt;}s.remote.retain(|_,x|x.fresh<x.r.delay+x.r.duration);
  for c in s.candidates.values_mut(){c.wait+=dt;}s.candidates.retain(|_,x|x.wait<=12.);
  (core::mem::take(&mut s.replicas),s.remote.iter().map(|(k,v)|(*k,(v.r,v.fresh))).collect::<BTreeMap<_,_>>(),s.candidates.keys().copied().collect::<Vec<_>>())});
 reps.retain(|key,rep|{if Some(rep.life)==l&&let Some((r,fresh))=auth.get(key)&&*fresh<r.delay+r.duration{
  if let Some(native)=hlr::motion(ctx,rep.id,None){
   let change=rep.r.point!=r.point||r.birth.elapsed>rep.r.birth.elapsed&&r.duration-*fresh>native.duration+0.01;
   if !change||hlr::motion(ctx,rep.id,Some(r.point)).is_some(){rep.r=*r;return true}
  }}
  hlr::retire(ctx,rep.id);false});
 for key in candidates{
  let Some((r,fresh))=auth.get(&key).copied()else{continue};
  let candidate=STATES.with(|m|{let s=m.get_mut(&who)?;if s.seen.contains_key(&key){return None}s.candidates.get(&key).copied()});
  let Some(c)=candidate.filter(|c|Some(c.life)==l&&c.birth.row==r.birth.row&&c.birth.flags==r.birth.flags&&c.birth.scale==r.birth.scale)else{continue};
  let elapsed=r.birth.elapsed+fresh;
  if !elapsed.is_finite()||elapsed>12.||elapsed+4.<c.birth.elapsed+c.wait||fresh>=r.delay+r.duration{continue}
  let a=WorldAttack{row:r.birth.row,yaw:r.birth.yaw,position:r.point,scale:r.birth.scale,delay:0.,elapsed,damage_flags:r.birth.flags};
  let Some(id)=ctx.spawn_world_attack(&a)else{continue};
  if !hlr::bind(ctx,id,key.0,key.1,a.row){
    if hlr::native_uncertain_or_committed(ctx,id){STATES.with(|m|{let s=m.entry(who).or_default();s.candidates.remove(&key);s.seen.insert(key,());});}
    hlr::retire(ctx,id);continue
  }
  STATES.with(|m|{let s=m.entry(who).or_default();s.candidates.remove(&key);s.seen.insert(key,());});
  if !hlr::native_world(ctx,id,key.0,key.1,a.row).is_some_and(|(_,g,_)|g==r.group){hlr::retire(ctx,id);continue}
  reps.insert(key,Replica{id,r,life:c.life});forge::log::prelude::info!("23605 R50 HLR1 placed/impact local source={:?} window={} row={}",key.0,key.1,a.row);
 }
 STATES.with(|m|{m.entry(who).or_default().replicas=reps;});
}
