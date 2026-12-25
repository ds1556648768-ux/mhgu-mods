//! Reuse the team's transport, controller selection and per-spawn sequence tracker.
#[allow(unused_imports)]
pub use mhgu_sdk::monster::network::{Codec,CheckedCodec,Words};
use super::runtime::get;
/// A sequence belongs to one spawn. The resident runtime owns the team tracker.
#[derive(Default)]
pub struct ActionSequence(u32);
impl ActionSequence{
    fn acquire(&mut self)->Option<&'static super::runtime::Api>{
        let a=get()?;
        if self.0==0{self.0=(a.sequence)()}
        Some(a)
    }
    pub fn issue(&mut self)->u16{self.acquire().map_or(0,|a|(a.issue)(self.0))}
    pub fn accept(&mut self,c:&MonsterContext,serial:u16)->bool{
        self.acquire().is_some_and(|a|(a.accept)(self.0,super::runtime::Actor::new(c),serial))
    }
}
impl Drop for ActionSequence{
    fn drop(&mut self){if self.0!=0 && let Some(a)=get(){(a.forget)(self.0)}}
}
pub fn send(c:&MonsterContext,w:&Words)->bool{get().is_some_and(|a|(a.send)(super::runtime::Actor::new(c),w))}
use mhgu_sdk::{entity::MonsterSpawn,monster::context::MonsterContext};
pub fn credit(ctx:&MonsterContext<'_>,slot:u8,apply:impl FnOnce(u8)){
    if get().is_some_and(|a|(a.credit)(super::runtime::Actor::new(ctx),slot)){apply(slot)}
}
pub fn owned(ctx:&MonsterContext<'_>,spawn:MonsterSpawn)->bool{
    ctx.locally_owned() && ctx.spawn()==spawn && ctx.health().0!=0
}
/// Optional snapshots use a dedicated sequence word. Native action codecs keep their original ABI.
pub fn send_snapshot(ctx:&MonsterContext<'_>,spawn:MonsterSpawn,order:&mut ActionSequence,data:[u32;3])->bool{
    if !owned(ctx,spawn) || ctx.network_controller().is_none(){return false}
    send(ctx,&[u32::from(order.issue()),data[0],data[1],data[2]])
}
pub fn receive_snapshot<T>(ctx:&MonsterContext<'_>,spawn:MonsterSpawn,order:&mut ActionSequence,words:&Words,
    validate:impl FnOnce([u32;3])->Option<T>)->Option<T>{
    if ctx.locally_owned() || ctx.spawn()!=spawn || ctx.health().0==0{return None}
    let serial=u16::try_from(words[0]).ok()?;
    let value=validate([words[1],words[2],words[3]])?;
    order.accept(ctx,serial).then_some(value)
}
pub struct PhaseAction {pub phase:u8,pub yaw:u16,pub source:u32,pub target:bool}
impl PhaseAction{
    pub fn encode(self)->Words{[self.phase.into(),self.yaw.into(),self.source,self.target.into()]}
    pub fn decode(w:&Words,range:core::ops::RangeInclusive<u8>)->Option<Self>{
        let phase=u8::try_from(w[0]).ok()?;
        if !range.contains(&phase)||w[3]>1{return None}
        Some(Self{phase,yaw:u16::try_from(w[1]).ok()?,source:w[2],target:w[3]!=0})
    }
}
/// Native four-word shape packet. Preserve all source fields and the original bit positions.
pub struct FormAction {
    pub form:u8,pub previous:u8,pub visited:u8,pub overlay:u8,pub broken:u8,
    pub threshold:u32,pub action:u32,pub heading:u16,pub cooldown:u16,
}
impl FormAction {
    pub fn encode(self)->Words {
        [self.form as u32 | ((self.previous as u32)<<3) | ((self.visited as u32)<<8)
            | ((self.overlay as u32)<<16) | ((self.broken as u32)<<24),
         self.threshold,self.action,self.heading as u32 | ((self.cooldown as u32)<<16)]
    }
    pub fn decode(w:&Words,last:u8)->Option<Self>{
        let form=(w[0]&7) as u8;
        let previous=((w[0]>>3)&7) as u8;
        if last>7 || form>last || previous>last{return None}
        let mask=((1u16<<(last+1))-1) as u8;
        Some(Self{form,previous,visited:((w[0]>>8) as u8 & mask)|(1<<form),
            overlay:(w[0]>>16) as u8,broken:(w[0]>>24) as u8,threshold:w[1],action:w[2],
            heading:w[3] as u16,cooldown:(w[3]>>16) as u16})
    }
}

/// One local coordinator per quest. Count distinct live actors, including repeated spawn notifications.
pub struct Roster<const N:usize>{pub epoch:u32,actors:[u32;N]}
impl<const N:usize> Roster<N>{
    pub const fn new()->Self{Self{epoch:0,actors:[0;N]}}
    pub fn add(&mut self,epoch:u32,actor:u32)->bool{
        if epoch==0 || actor==0 || self.epoch!=0 && self.epoch!=epoch{return false}
        if self.actors.contains(&actor){return true}
        let Some(x)=self.actors.iter_mut().find(|x|**x==0) else{return false};
        *x=actor;self.epoch=epoch;true
    }
    pub fn remove(&mut self,actor:u32)->Option<u32>{
        if actor==0{return None}
        *self.actors.iter_mut().find(|x|**x==actor)?=0;
        if self.actors.iter().any(|x|*x!=0){return None}
        Some(core::mem::take(&mut self.epoch))
    }
}

// Independent checkpoint channel. The high half of word 0 stays available to the species.
pub const RECEIVE:u32=1;
pub const PREPARE:u32=2;
pub const RETRY:u32=3;
pub const PEEK:u32=4;
pub const CONSUME:u32=5;
pub const RESET:u32=6;
#[repr(C)]
#[derive(Default)]
pub struct Transfer{
    pub words:Words,pub mask:Words,pub epoch:u32,pub dt:f32,pub interval:f32,
    pub generation:u32,pub remote:u32,pub changed:u32,
}
fn transfer(ctx:&MonsterContext,op:u32,t:&mut Transfer)->bool{
    get().is_some_and(|a|(a.transfer)(super::lifecycle::client(),super::runtime::Actor::new(ctx),op,t))
}
#[derive(Clone,Copy)]
pub struct Channel(pub u32);
impl Channel{
    pub fn reset(self,c:&MonsterContext){transfer(c,RESET,&mut Transfer{epoch:self.0,..Default::default()});}
    pub fn receive<T>(self,c:&MonsterContext,w:&Words,validate:impl FnOnce(Words)->Option<T>)->Option<T>{
        if c.locally_owned() || c.health().0==0{return None}
        let value=validate(*w)?;
        transfer(c,RECEIVE,&mut Transfer{epoch:self.0,words:*w,..Default::default()}).then_some(value)
    }
    pub fn latest(self,c:&MonsterContext)->Option<(Words,bool)>{
        let mut t=Transfer{epoch:self.0,..Default::default()};
        transfer(c,PEEK,&mut t).then_some((t.words,t.remote!=0))
    }
    pub fn consumed(self,c:&MonsterContext){transfer(c,CONSUME,&mut Transfer{epoch:self.0,..Default::default()});}
    /// Return None if not due, otherwise (submitted, significant change).
    pub fn publish(self,c:&MonsterContext,words:Words,mask:Words,dt:f32,period:f32,retry:f32)->Option<(bool,bool)>{
        if words[0]&65535!=0 || !retry.is_finite() || retry<0.{return None}
        let mut t=Transfer{epoch:self.0,words,mask,dt,interval:period,..Default::default()};
        if !transfer(c,PREPARE,&mut t){return None}
        let ok=send(c,&t.words);
        if !ok{t.interval=retry;transfer(c,RETRY,&mut t);}
        Some((ok,t.changed!=0))
    }
}
