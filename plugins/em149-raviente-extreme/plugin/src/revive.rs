//! Quest 11055596. GU dispatches paid faints on every participant (3A9BB8).
//! Restore the team budget after the cannon fires, keeping personal statistics,
//! insurance, the cart animation and the failure path entirely native.
use forge::log::prelude::info;

const QUEST:u32=11055596;
const TOTAL:u32=15000;
const COST:u32=5000;

#[derive(Default)]
pub struct Revive {
    // High nibble of support word 1. Only the controller advances it.
    pub completed:u8,
    applied:u8,
}
impl Revive{
    pub const NEW:Self=Self{completed:0,applied:0};

    // All accesses on the game thread, no quest pointer retained across frames.
    fn depleted()->Option<u32>{
        unsafe{
            let word=|a:u32| (a as *const u32).read_volatile();
            let byte=|a:u32| (a as *const u8).read_volatile();
            let q=word(forge::mem::text_addr()+0x188ad90);
            if q==0{return None}
            let desc=word(q+164);
            if desc==0 || word(desc+8)!=QUEST || byte(desc+16)!=73 ||
               word(desc+56)!=TOTAL || byte(q+85)!=0 || (3..=9).contains(&byte(q+80)) ||
               byte(q+5737)!=3 || byte(q+5738)!=2 ||
               word(q+196)!=COST || word(q+192)!=TOTAL-2*COST{return None}
            Some(q)
        }
    }

    pub fn ready(&self)->bool{
        self.applied==self.completed && Self::depleted().is_some()
    }
    // Commit to the native ledger first; do not publish a new completed
    // round on the wire before the actual local balance/count both read back.
    fn restore()->bool{
        let Some(q)=Self::depleted() else{return false};
        unsafe{
            let payout=(q+192) as *mut u32;
            let count=(q+5738) as *mut u8;
            payout.write_volatile(TOTAL);
            count.write_volatile(0);
            // Both writes refer to the same proven quest object, game thread,
            // and execute with no native call between them. Never acknowledge
            // a half-write as a completed cannon.
            let (p,c)=(payout.read_volatile(),count.read_volatile());
            if p!=TOTAL||c!=0{
                // Roll back only fields still equal to precisely our writes.
                if p==TOTAL{payout.write_volatile(TOTAL-2*COST);}
                if c==0{count.write_volatile(2);}
                return false
            }
        }
        true
    }
    pub fn fire(&mut self)->bool{
        if self.applied!=self.completed||!Self::restore(){return false}
        self.completed=(self.completed+1)&15;
        self.applied=self.completed;
        info!("em149 revive={} restored 2 carts, payout={TOTAL}",self.completed);
        true
    }
    // A snapshot may precede the second native faint notification. Wait for
    // both debits before committing. Repeated snapshots cannot pay twice.
    pub fn apply(&mut self)->bool{
        if self.completed==self.applied||!Self::restore(){return false}
        self.applied=self.completed;
        info!("em149 revive={} restored 2 carts, payout={TOTAL}",self.completed);
        true
    }
}
