//! One static registration per definition. No additional hooks or service publisher.
use super::{hunter,contact,skills};
use core::sync::atomic::{AtomicU8,Ordering};
use mhgu_sdk::monster::{MonsterDefinition,context::MonsterContext,hit::HunterHit};
#[path="receipt.rs"] mod receipt;

pub const HUNTER:u8=1;
pub const CONTACT:u8=2;
pub const SKILLS:u8=4;

pub struct Registration { requested:u8, tag:&'static [u8], active:AtomicU8 }
impl Registration {
    pub const fn new(requested:u8)->Self {
        assert!(requested & !(HUNTER|CONTACT|SKILLS)==0);
        let tag:&[u8]=match requested {
            HUNTER=>b"dongshu::MonsterRegistrationV1/HUNTER",
            CONTACT=>b"dongshu::MonsterRegistrationV1/CONTACT",
            _=>b"dongshu::MonsterRegistrationV1/CUSTOM",
        };
        Self{requested,tag,active:AtomicU8::new(0)}
    }
    /// Forward the exact definition, including selectors, hooks and the destruction callback.
    /// The original backend keeps ownership of duplicate checks and FZ model effects.
    pub fn register<E>(&'static self,def:&MonsterDefinition,
        backend:fn(&MonsterDefinition)->Result<(),E>)->Result<(),E>{
        core::hint::black_box(self.tag);
        if let Some(key)=option_env!("DS_VARIANT_KEY"){core::hint::black_box(key.as_bytes());}
        backend(def)?;
        self.active.store(self.requested,Ordering::Release);
        Ok(())
    }
    /// One live callback receipt per successful registration, independent of service bits.
    pub fn first_tick(&self)->bool{
        self.active.load(Ordering::Acquire)&128==0 && self.active.fetch_or(128,Ordering::AcqRel)&128==0
    }
    fn enabled(&self,flag:u8)->bool{self.active.load(Ordering::Acquire)&flag!=0}
    pub fn hunter(&self)->Option<&'static hunter::Api>{
        self.enabled(HUNTER).then(hunter::api).flatten()
    }
    pub fn contacts(&self)->Option<&'static contact::Api>{
        self.enabled(CONTACT).then(super::contacts).flatten()
    }
    pub fn coordinator(&self)->Option<&'static contact::Coordinator>{
        self.enabled(CONTACT).then(super::coordinator).flatten()
    }
    pub fn skills(&self)->Option<&'static skills::Api>{
        self.enabled(SKILLS).then(super::skill_api).flatten()
    }
    pub fn observe(&self,ctx:&MonsterContext<'_>,hit:&mut HunterHit<'_>){
        if self.enabled(HUNTER){receipt::accepted(ctx,hit)}
    }
    pub fn retire_observer(&self,actor:u32)->(u32,u32){receipt::retire(actor)}
}

/// Build-bound packed species IDs, including companions. Unmanaged builds retain
/// upstream admission. The team backend remains the final duplicate-ID authority.
pub fn accepts_variant(entities:&[mhgu_sdk::monster::MonsterEntity])->bool{
    let Some(ids)=option_env!("DS_VARIANT_KINDS") else{return true};
    if ids.is_empty(){return true}
    let mut expected=ids.split(',');
    if expected.clone().count()!=entities.len(){return false}
    expected.all(|id|id.parse::<u16>().is_ok_and(|k|
        entities.iter().filter(|e|e.species.id.get()==k).count()==1))
}
