//! Consume real FHR events. No tick manufactures a hit, escape or hunter action.
use super::hunter::{AFTER,Event,Life,LifeApi};
use mhgu_sdk::hunter::Hunter;

pub fn current_life(bus:&LifeApi,quest:u32)->Option<(Life,u8)>{
    if quest==0{return None}
    let h=unsafe{Hunter::local()}.filter(|h| h.is_quest() && unsafe{h.is_alive()})?;
    let actor=h.actor_address();
    let mut id=(bus.current)(quest,actor);
    if id.actor==0{id=(bus.born)(quest,actor)}
    (id.actor!=0 && id.quest==quest && id.hunter==actor).then_some((id,h.area()))
}

pub fn reconcile(previous:Option<(Life,u8)>,now:Option<(Life,u8)>,
                 leave:impl FnOnce(Life),changed_area:impl FnOnce(Life)){
    if let Some((old,area))=previous{
        match now{
            Some((id,a)) if id==old=>{if a!=area{changed_area(id)}},
            _=>leave(old),
        }
    }
}

#[derive(Clone,Copy)]
pub struct PendingAction {
    pub owner:u32,pub hunter:u32,pub serial:u16,pub until:f64,pub settled:bool,
}
impl PendingAction {
    /// An unnamed owner is accepted only for a uniquely paired native candidate.
    pub fn settle(slot:&mut Option<Self>,e:&Event,unique_candidate:bool,allowed:impl FnOnce(u32,u32)->bool){
        if e.phase!=AFTER{return}
        let Some(r)=slot.as_mut() else{return};
        if e.hunter!=r.hunter || e.serial!=u32::from(r.serial){return}
        let Some(api)=super::runtime::get() else{*slot=None;return};
        match (api.settle)(r.owner,r.hunter,r.serial,e,unique_candidate,allowed(e.group,e.slot)){
            1=>*slot=None,2=>r.settled=true,_=>{}
        }
    }
    pub fn ready(self,now:f64,current:(u16,u16),allowed:impl FnOnce(u16,u16)->bool)->bool{
        self.settled && now<=self.until && allowed(current.0,current.1)
    }
}
