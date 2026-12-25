//! em155/v150-v151. A scoped source fact, not a part-threshold event.
use mhgu_sdk::monster::{ActionId,context::MonsterContext};
use core::num::NonZeroU64;
use crate::directional::HunterPointReceipt;
#[inline(never)]
pub(crate) fn source_tail_detached(c:&MonsterContext<'_>)->bool{
    // Frontier 81B49914 case29: set B5C.0 and enter the actual native detached-part controller.
    // GU SDK exposes the independent detached-child flag, not e.g. a head break or tail stagger.
    c.tail_detached()
}
pub(crate) fn profile(s:(u8,u8))->Option<(u8,f32,i8,Option<f32>)>{
    // Original motion bank 12-byte row (incoming=4) and original em155 EMD +12 (1.0).
    Some(match s{(3,0)=>(130,1.,4,None),(3,1)=>(131,1.,4,None),_=>return None})
}
#[derive(Clone,Copy)]
pub(crate) struct Transfer {
    pub(crate) area:u8,pub(crate) attempt:NonZeroU64,pub(crate) pc:(u8,u8,u32),
    pub(crate) seed:u16,pub(crate) child:ActionId,pub(crate) point:HunterPointReceipt,
}
impl Transfer{
    pub(crate) fn point(self,c:&MonsterContext<'_>,child:ActionId)->Option<HunterPointReceipt>{
       (self.attempt==crate::pair_spawn_host::admitted_attempt(c)? && self.area==c.character().area() &&
         Some(self.pc)==c.emc_position() && self.child==child && c.current_action()==child &&
         c.entering_action()&&self.seed==c.action_seed() &&
         crate::directional::committed_bearing(c,self.point).is_some()).then_some(self.point)
    }
}
