//! Optional game-thread consumer. No GU pointers retained and no engine hooks.
#![allow(dead_code)]
#[derive(Clone,Copy,PartialEq,Eq)]
pub struct Instance { pub quest:u32, pub epoch:u32, pub address:u32 }
impl Instance {
    fn valid(self)->bool { self.quest!=0 && self.epoch!=0 && self.address!=0 }
}
#[derive(Clone,Copy,PartialEq,Eq)]
pub struct Pair { pub monster:Instance, pub hunter:Instance }
impl Pair {
    fn valid(self)->bool {
        self.monster.valid() && self.hunter.valid() && self.monster.quest==self.hunter.quest
    }
}
#[derive(Clone,Copy,PartialEq,Eq)]
pub enum Cause { NonFinalCart, Farcaster, CampDoor }
#[derive(Clone,Copy,PartialEq,Eq)]
pub enum Attack { Attached(u64), World{shell:u64, attack:u64, pending:u64} }
#[derive(Clone,Copy,PartialEq,Eq)]
pub enum Reaction { Three, TwentySix }
#[derive(Clone,Copy,PartialEq,Eq)]
pub struct Hit {
    pub actors:Pair, pub serial:u16, pub attack:Attack, pub yaw:u16,
    pub pose:u32, pub reaction:Reaction,
}
#[derive(Clone,Copy,PartialEq,Eq)]
pub struct Route {
    pub actors:Pair, pub quest_no:u32, pub map:u8, pub from:u8, pub to:u8,
    pub phase:u16, pub cause:Cause, pub request:u64,
}
#[derive(Clone,Copy,PartialEq,Eq)]
pub struct Control { pub actor:Instance, pub seq:u64, pub destination:u8 }
#[derive(Clone,Copy,PartialEq,Eq)]
pub enum State { Started, Pending, Committed, Invalidated, Ignored }
pub trait Ticket: Copy+Eq { fn valid(self)->bool; fn sequence(self)->u64; }
impl Ticket for Control {
    fn valid(self)->bool { self.actor.valid() && self.destination!=255 }
    fn sequence(self)->u64 { self.seq }
}
impl Ticket for Route {
    fn valid(self)->bool {
        self.actors.valid() && self.quest_no!=0 && self.from!=self.to &&
        self.from!=255 && self.to!=255
    }
    fn sequence(self)->u64 { self.request }
}
impl Ticket for Hit {
    fn valid(self)->bool {
        self.actors.valid() && match self.attack {
            Attack::Attached(a)=>a!=0,
            Attack::World{shell,attack,pending}=>shell!=0 && attack!=0 && pending!=0,
        }
    }
    fn sequence(self)->u64 {
        match self.attack { Attack::Attached(n)=>n, Attack::World{pending,..}=>pending }
    }
}
// One lane per producer, actor generation and ordered stream. Never share across hunters.
pub struct Lane<T> { open:Option<T>, last:u64 }
impl<T:Ticket> Lane<T> {
    pub const EMPTY:Self=Self{open:None,last:0};
    pub fn begin(&mut self,key:T,send:impl FnOnce()->bool)->State {
        if self.open.is_some() || !key.valid() || key.sequence()<=self.last{return State::Ignored}
        self.last=key.sequence();
        if !send(){return State::Invalidated}
        self.open=Some(key);
        State::Started
    }
    pub fn invalidate(&mut self)->State {
        if self.open.take().is_some(){State::Invalidated}else{State::Ignored}
    }
    fn resolve(&mut self,key:T,accepted:Option<bool>)->State {
        if self.open!=Some(key){return State::Ignored}
        match accepted {
            None=>State::Pending,
            Some(false)=>self.invalidate(),
            Some(true)=>{self.open=None; State::Committed}
        }
    }
}
impl Lane<Control> {
    pub fn controller(&mut self,k:Control,observed:Option<u8>,native_commit:Option<bool>)->State {
        let result=match native_commit {
            Some(true)=>observed.map(|v|v==k.destination),
            other=>other,
        };
        self.resolve(k,result)
    }
}
#[derive(Clone,Copy)]
pub struct Pose {pub area:u8,pub position:[f32;3],pub yaw:u16}
impl Lane<Route> {
    pub fn arrival(&mut self,k:Route,actual:Pose,stable:bool,accept:impl FnOnce(Pose)->bool)->State {
        if self.open!=Some(k){return State::Ignored}
        if !stable{return State::Pending}
        self.resolve(k,Some(actual.area==k.to && actual.position.iter().all(|x|x.is_finite()) && accept(actual)))
    }
}
pub enum Outcome { Pending, Guarded, Invulnerable, Refused, Executed(Reaction) }
impl Lane<Hit> {
    pub fn conclude(&mut self,k:Hit,outcome:Outcome)->State {
        self.resolve(k,match outcome {
            Outcome::Pending=>None,
            Outcome::Executed(r)=>Some(r==k.reaction),
            _=>Some(false),
        })
    }
}
#[derive(Clone,Copy)]
pub struct Damage {pub actor:Instance,pub settlement:u64,pub signed_input:i32,pub hp:u32,pub maximum:u32}
impl Damage {
    pub fn confirmed(self,actor:Instance,settlement:u64)->Option<(i32,u32,u32)> {
        (actor.valid() && self.actor==actor && self.settlement==settlement && settlement!=0 &&
         self.maximum!=0 && self.hp<=self.maximum).then_some((self.signed_input,self.hp,self.maximum))
    }
}
#[derive(Default)]
pub struct Binding(Option<(Pair,u64)>);
impl Binding {
    pub fn captured(&mut self,pair:Pair,token:u64,action_confirmed:bool)->bool {
        if !action_confirmed || !pair.valid() || token==0 || self.0.is_some(){return false}
        self.0=Some((pair,token)); true
    }
    pub fn held(&self,pair:Pair,token:u64)->bool { self.0==Some((pair,token)) }
    pub fn release(&mut self,pair:Pair,token:u64)->bool {
        if !self.held(pair,token){return false}
        self.0=None; true
    }
}
// Owned by the one registered stage plugin. All observers are game-thread callbacks.
pub struct StageHub<const N:usize> {
    map:u8,owner:u32,slots:[Option<(u32,extern "C" fn(u8,u8))>;N],
}
impl<const N:usize> StageHub<N> {
    pub const fn new(map:u8,owner:u32)->Self {Self{map,owner,slots:[None;N]}}
    pub fn owner(&self)->u32 {self.owner}
    pub fn subscribe(&mut self,id:u32,cb:extern "C" fn(u8,u8))->bool {
        if id==0 || self.slots.iter().flatten().any(|x|x.0==id){return false}
        let Some(slot)=self.slots.iter_mut().find(|x|x.is_none()) else{return false};
        *slot=Some((id,cb));true
    }
    pub fn remove(&mut self,id:u32){
        for s in &mut self.slots {if s.is_some_and(|x|x.0==id){*s=None}}
    }
    pub fn snapshot(&self)->impl FnOnce(u8)+use<N> {
        let map=self.map;let listeners=self.slots;
        move |area|for (_,cb) in listeners.into_iter().flatten(){cb(map,area)}
    }
}
