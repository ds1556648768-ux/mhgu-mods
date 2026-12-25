//! Exact shared QPV1 read-only native departure roster. No local seat guessing.
use mhgu_sdk::{hunter::party::{Member,Role},scene::Scene,service};
#[derive(Clone,Copy,Default)]
#[repr(C)] pub(super) struct Party{pub quest:u32,pub generation:[u32;4],pub departed:u8,pub loaded:u8,pub same_area:u8,pub simulated:u8,pub native_count:u8,pub local_slot:u8,pub local_area:u8,pub scene_mode:u8}
#[repr(C)] struct Api{read:extern "C" fn(&mut Party)->bool}
const _:()=assert!(core::mem::size_of::<Party>()==28);
pub(super) fn network_hunt()->Option<Party>{
 let Scene::Quest(q)=Scene::current()?else{return None};
 if !crate::formal_deck::quest_id(q.number()) {return None}
 let api=unsafe{service::find_on_game_thread::<Api>(c"mhgu::QuestPartyV1",u32::from_le_bytes(*b"QPV1"))}?;
 let mut p=Party::default();if !(api.read)(&mut p)||p.quest!=q.number()||p.local_slot>=4||p.departed&!15!=0||
    p.loaded&!p.departed!=0||p.learned_invalid()||p.departed.count_ones()<2{return None}
 Some(p)
}
impl Party{
 fn learned_invalid(&self)->bool{self.departed&(1<<self.local_slot)==0||self.native_count!=self.departed.count_ones()as u8}
 pub(super) fn member(&self,m:Member,same_area:bool)->bool{
  m.slot<4&&m.generation!=0&&self.generation[m.slot as usize]==m.generation&&
      self.departed&self.loaded&(1<<m.slot)!=0&&self.simulated&(1<<m.slot)==0&&(!same_area||self.same_area&(1<<m.slot)!=0)&&
      matches!(m.role,Role::Player|Role::Remote)&&m.current()
 }
}
pub(super) fn active_member(m:Member)->bool{network_hunt().is_some_and(|p|p.member(m,true))}
