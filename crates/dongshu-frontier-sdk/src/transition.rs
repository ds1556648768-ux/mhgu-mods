// One transition per encounter lease. Submission is not arrival.
#[derive(Clone,Copy,PartialEq,Eq)]
pub struct Identity {pub actor:u32,pub lease:u32,pub hunter:u32,pub epoch:u32}
#[derive(Clone,Copy)]
pub struct Rule {
    pub phase:u8,pub percent:u8,pub from:u8,pub to:u8,pub terminal:u16,
    pub hunter:[f32;3],pub yaw:u16,pub actor:[f32;3],pub next_phase:u8,
}
impl Rule {
    pub fn eligible(&self,phase:u8,hp:u32,max:u32,area:u8)->bool {
        phase==self.phase && area==self.from && hp>0 && max>=hp &&
            u64::from(hp)*100/u64::from(max)<=u64::from(self.percent)
    }
}
#[derive(Clone,Copy,PartialEq,Eq)]
pub enum Receipt {Idle,Waiting,Arrived,Rejected}
#[derive(Clone,Copy)]
pub struct Transfer {owner:Option<Identity>,hp:(u32,u32),pub receipt:Receipt}
impl Transfer {
    pub const EMPTY:Self=Self{owner:None,hp:(0,0),receipt:Receipt::Idle};
    pub fn submit(&mut self,rule:&Rule,id:Identity,hp:(u32,u32),area:u8,clip:u16,
                  ended:bool,send:impl FnOnce()->bool)->bool {
        if self.receipt!=Receipt::Idle || !ended || clip!=rule.terminal || area!=rule.from ||
            id.actor==0 || id.hunter==0 || hp.0==0 || hp.0>hp.1{return false}
        self.owner=Some(id);self.hp=hp;
        self.receipt=Receipt::Rejected;
        if !send(){return false}
        self.receipt=Receipt::Waiting;
        true
    }
    pub fn commit(&mut self,rule:&Rule,id:Identity,hp:(u32,u32),phase:u8,
                  actor_area:u8,hunter_area:u8,settled:bool)->bool {
        if self.receipt!=Receipt::Waiting{return false}
        if self.owner!=Some(id) || self.hp!=hp || phase!=rule.next_phase {
            self.receipt=Receipt::Rejected;
            return false
        }
        if !settled||actor_area!=rule.to||hunter_area!=rule.to{return false}
        self.receipt=Receipt::Arrived;
        true
    }
}
