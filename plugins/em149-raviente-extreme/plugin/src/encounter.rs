//! Four hunters, one actor. See P0补查 §4. Only GU's simulation owner books damage.
use super::{STATE, ai::{Ai,Pose,DEATH}};
use mhgu_sdk::monster::context::MonsterContext;
use core::sync::atomic::{AtomicU32,Ordering};

pub const TOTAL:u32=5*4300*4;
pub(super) const START:[u32;6]=[0,14620,32680,50740,68800,TOTAL];
const LIMIT:[u32;4]=[83,62,41,20];
const _:()=assert!(18060+1<=20000 && 18060<i16::MAX as u32);

#[derive(Clone,Copy)]
pub struct Fight {
    pub phase:u8,
    pub spent:u32,
    pub broken:bool,
    pub cracking:bool,
    pub ai:Ai,
    pub epoch:u8,
    pub pending:u32,
    pub rage:u16,
}

impl Fight {
    pub const NEW:Self=Self{phase:1,spent:0,broken:false,cracking:false,
        ai:Ai::new(1),epoch:0,pending:0,rage:0};

    pub fn dead(&self)->bool{self.spent==TOTAL}
    pub fn valid(phase:u8,spent:u32)->bool{
        let i=phase as usize;
        (START[i-1]..=START[i]).contains(&spent)
    }
    pub fn hp(&self)->u32{TOTAL-self.spent}
    // DTT base HP is 20000. Each phase fits independently even without quest scaling.
    pub fn actor_hp(&self)->u32{
        (START[self.phase as usize]-self.spent).max(u32::from(!self.dead()))
    }
    pub fn pose(&self)->Pose{if self.dead(){DEATH}else{self.ai.pose()}}
    pub fn crossed(&self)->bool{
        self.phase<5 && (self.hp() as f32/TOTAL as f32*100.) as u32<=LIMIT[self.phase as usize-1]
    }
    fn local_percent(&self)->u8{
        let i=self.phase as usize;
        ((START[i]-self.spent)*100/(START[i]-START[i-1])) as u8
    }

    // Do not fold overkill or subsequent hits in the same drain into the next phase.
    fn queue(&mut self,amount:u32)->u32{
        self.pending=self.pending.saturating_add(amount);
        self.spent+=amount;
        if self.dead() || self.crossed(){self.cracking=false;}
        self.actor_hp().saturating_add(self.pending)
    }

    pub fn threshold(&mut self){
        if !self.dead() && !self.broken && !self.crossed() && self.pose().action.0!=5{
            self.cracking=true;
        }
    }

    // Admit a chosen pose only after native playback has reached its requested
    // sample. Continuous live damage/rage remain owned by their real producers.
    pub fn admit(&mut self, proposed:Self) {
        if proposed.phase != self.phase {
            self.phase=proposed.phase;
            self.spent=proposed.spent;
            self.rage=0;
            self.broken=false;
            self.cracking=false;
        } else if proposed.broken && !self.broken {
            self.broken=true;
            self.cracking=false;
        }
        self.ai=proposed.ai;
        self.epoch=proposed.epoch;
    }

    // Return true for each new pose, including repeated MOT 61 loops.
    pub fn advance(&mut self,ended:bool,steps:u32,roll:u32,enraged:bool)->bool{
        if self.dead(){return false}
        if self.crossed(){
            if !ended{return false}
            if self.ai.transition(){
                self.epoch=self.epoch.wrapping_add(1);
                return true
            }
            self.spent=START[self.phase as usize];
            self.phase+=1;
            self.ai=Ai::new(self.phase);
            self.rage=0;
            self.broken=false;
            self.cracking=false;
        }else if self.cracking{
            self.broken=true;
            self.cracking=false;
            self.ai.broken();
        }else{
            self.ai.tick(steps,self.broken);
            if !ended{return false}
            self.ai.next(roll,self.local_percent(),enraged);
        }
        self.epoch=self.epoch.wrapping_add(1);
        true
    }
}

// em149 rank 11, EMD 0x21d780. Per-hit truncation follows 81699694 -> 81699828.
const GAINS:[f32;11]=[5.,1.,3.,1.,1.,1.,1.5,3.,5.,10.,10.];
// The rate callback can run inside a native state change with STATE borrowed.
// Store the last accepted remote flag separately, bound to this live actor.
static REMOTE:AtomicU32=AtomicU32::new(0);
pub(super) fn mirror(actor:u32,active:bool){
    REMOTE.store(actor | u32::from(active),Ordering::Relaxed);
}
pub(super) fn angry(ctx:&MonsterContext<'_>)->bool{
    let remote=REMOTE.load(Ordering::Relaxed);
    if !ctx.locally_owned() && remote&!1==ctx.actor_address(){remote&1!=0}
    else{ctx.is_enraged()}
}
pub(super) fn take_mirror(ctx:&MonsterContext<'_>)->Option<bool>{
    let remote=REMOTE.swap(0,Ordering::Relaxed);
    (remote&!1==ctx.actor_address()).then_some(remote&1!=0)
}
fn status(ctx:&MonsterContext<'_>)->u32{
    // Live em149 context, same status pointer as MonsterContext::from_raw.
    unsafe{((ctx.actor_address()+5160) as *const u32).read()}
}
// Same terminal phase read by SDK finish_slain_motion; 0 can reject.
pub(super) fn slain_finished(ctx:&MonsterContext<'_>)->bool {
    (unsafe{((status(ctx)+417) as *const u8).read()})==255
}
pub(super) fn restore_rage(ctx:&mut MonsterContext<'_>,left:f32){
    if left>0. && left<=18000.{
        // extend_enrage cannot shorten a stale longer timer on the new owner.
        if unsafe{((status(ctx)+1285) as *const u8).read()}==2{
            unsafe{((status(ctx)+1292) as *mut f32).write(left);}
        }else{ctx.start_enrage(left);}
    }else if ctx.is_enraged(){ctx.end_enrage();}
    defense(ctx);
}
// GU C0528 refreshes both status+900 and +904. Override the final defense
// before native hit rounding on every peer. The damage queue stays unscaled.
pub(super) fn defense(ctx:&MonsterContext<'_>){
    let rate=if angry(ctx){0.08_f32}else{0.10_f32};
    unsafe{((status(ctx)+904) as *mut f32).write(rate);}
}
pub extern "C" fn bonus(ctx:&MonsterContext<'_>)->f32{
    defense(ctx);
    if angry(ctx){ctx.attack_rate()*0.1}else{0.}
}
pub extern "C" fn damage(ctx:&MonsterContext<'_>,part:u8,amount:i32){
    if amount<=0 || part>=8 || !ctx.locally_owned(){return}
    let buffer=STATE.with(|s|{
        if s.owner!=ctx.actor_address(){return None}
        let f=&s.fight;
        let room=if f.crossed(){0}else{START[f.phase as usize]-f.spent};
        let credited=(amount as u32).min(room);
        if credited<amount as u32{
            // SDK callback follows GU 9D6F8's wrapping halfword add. Undo
            // only this hit's excess before 97DDC sums the eight signed slots.
            let slot=(status(ctx)+1160+2*u32::from(part)) as *mut u16;
            unsafe{slot.write(slot.read().wrapping_sub((amount as u32-credited) as u16));}
        }
        if credited==0{return None}
        if !ctx.is_enraged(){
            let band=10-usize::from(s.fight.local_percent()/10);
            s.fight.rage=s.fight.rage.saturating_add((credited as f32*GAINS[band]) as u16).min(1000);
        }
        s.dirty=true;
        s.aid.hit(part,credited);
        Some(s.fight.queue(credited))
    });
    // Same pre-drain buffering as em090/common/encounter.rs. GU clamps to quest max HP.
    if let Some(hp)=buffer && let Some(mut actor)=unsafe{MonsterContext::from_raw(ctx.actor_address())}{
        actor.set_health(hp);
    }
}
