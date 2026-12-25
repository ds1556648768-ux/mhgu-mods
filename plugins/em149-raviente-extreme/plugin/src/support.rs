//! Four-player automatic support. Only the simulation owner fires the cannon.
use super::{State,STATE,network::Sequence,encounter::START};
use crate::ds_sdk::runtime;
use mhgu_sdk::{hunter::Hunter,monster::{ailments::{AilmentRules,HitAilment},
    context::MonsterContext,network::{self,Words}}};
use forge::log::prelude::info;

pub static RULES:AilmentRules=AilmentRules{
    buildup:Some(dose),base_thresholds:false,allow_ground_hold:true,allow_capture:true,
    first_poison_tick:0,hold_poison_threshold:false,on_reaction_enter:None,
};
extern "C" fn dose(kind:HitAilment,n:i16)->i16{
    if kind!=HitAilment::Poison || n<=0{return n}
    STATE.with(|s|{
        if s.owner!=0 && s.authority && !s.fight.dead(){
            s.aid.poison=s.aid.poison.saturating_add(n as u16).min(323);
        }
    });
    // em149 has no normal poison DT row. The cannon consumes this channel.
    0
}

const COST:[&[u16];6]=[&[300,300,300],&[600,900,1200],&[1200],&[1200],&[3600],&[300]];
const STEP:[u8;6]=[1,4,16,32,64,128];
const WIDTH:[u8;6]=[10,12,11,11,12,9];
const CALM:u8=1;
const POISON:u8=2;
const BREAK:u8=3;
// On the wire kind zero with a nonzero countdown is the original type 0.
const REVIVE:u8=4;

pub struct Aid{
    revive:super::revive::Revive,
    damage:[u16;6],levels:u8,poison:u16,cool:u16,kind:u8,delay:u8,
    serial:Option<Sequence>,interval:u8,clock:f32,send_clock:f32,heal:u32,
}
impl Aid{
    pub const NEW:Self=Self{damage:[0;6],levels:0,poison:0,cool:0,kind:0,delay:0,
        revive:super::revive::Revive::NEW,
        serial:None,interval:0,clock:0.,send_clock:0.,heal:0};
    fn level(&self,i:usize)->usize{
        usize::from(self.levels/STEP[i]) & if i<2{3}else{1}
    }
    pub fn totals(&self)->(u8,u8){(self.levels,self.revive.completed)}
    pub fn resend(&mut self){self.interval=30;}
    pub fn settle(&mut self){self.revive.apply();}
    pub fn merge_totals(&mut self,levels:u8,completed:u8){
        // Do not regress if a newer auxiliary packet arrived before the kill.
        let old=self.levels;
        self.levels=(old&3).max(levels&3)|(old&12).max(levels&12)|((old|levels)&240);
        if (completed.wrapping_sub(self.revive.completed)&15)<8{
            self.revive.completed=completed;
        }
    }
    fn cap(levels:u8,i:usize)->u16{
        let n=usize::from(levels/STEP[i]) & if i<2{3}else{1};
        COST[i].get(n).copied().unwrap_or(0)
    }
    pub fn flags(&self)->u16{
        [0,2,6,14][self.level(0)] | [0,0x100,0x1c0,0x1e0][self.level(1)]
            | (u16::from(self.levels&0x10)<<5) | (u16::from(self.levels&0x60)<<6)
            | (u16::from(self.levels&0x80)<<7)
    }
    pub fn hit(&mut self,part:u8,n:u32){
        let routes:&[usize]=match part{0=>&[0],1=>&[1],2=>&[2],4=>&[3,4],6=>&[5],_=>return};
        for &i in routes{
            self.damage[i]=u32::from(self.damage[i]).saturating_add(n).min(u32::from(Self::cap(self.levels,i))) as u16;
        }
    }
    fn ready(&self)->Option<usize>{
        (0..6).find(|&i|COST[i].get(self.level(i)).is_some_and(|&c|self.damage[i]>=c))
    }
    // Auxiliary CommonLarge snapshot, phase nibble zero. Damage uses 65 bits,
    // the last bit is in the header alongside the capped poison balance.
    fn encode(&mut self)->Words{
        let serial=self.serial.get_or_insert_default().issue();
        let mut d=0u64;
        for i in (0..5).rev(){d=(d<<WIDTH[i])|u64::from(self.damage[i]);}
        d|=u64::from(self.damage[5]&255)<<56;
        [0x0c000000|u32::from(serial)|(u32::from(self.poison)<<16)|(u32::from(self.damage[5]>>8)<<25),
         u32::from(self.levels)|(u32::from(self.kind&3)<<8)|(u32::from(self.delay)<<10)
            |(u32::from(self.cool)<<17)|(u32::from(self.revive.completed)<<28),
         d as u32,(d>>32) as u32]
    }
    pub fn receive(&mut self,ctx:&MonsterContext<'_>,w:&Words){
        let [tag,v,lo,hi]=*w;
        let mut d=u64::from(lo)|(u64::from(hi)<<32);
        let mut next=[0;6];
        for i in 0..6{next[i]=(d&((1<<WIDTH[i])-1)) as u16;d>>=WIDTH[i];}
        next[5]|=(((tag>>25)&1) as u16)<<8;
        let levels=v as u8;
        let poison=((tag>>16)&511) as u16;
        let kind=((v>>8)&3) as u8;
        let delay=((v>>10)&127) as u8;
        let cool=((v>>17)&2047) as u16;
        let completed=(v>>28) as u8;
        if tag>>26!=3 || poison>323 || delay>91 || (kind!=0 && delay==0) || cool>1801 ||
           next.iter().enumerate().any(|(i,&n)|n>Self::cap(levels,i)) ||
           (completed.wrapping_sub(self.revive.completed)&15)>=8 ||
           levels&3<self.levels&3 || levels&12<self.levels&12 || levels&self.levels&240!=self.levels&240 ||
           !self.serial.get_or_insert_default().accept(ctx,tag as u16){return}
        self.levels=levels;self.damage=next;self.poison=poison;
        self.revive.completed=completed;
        self.kind=if kind==0 && delay!=0{REVIVE}else{kind};
        self.delay=delay;self.cool=cool;
    }
}

impl State{
    fn cannon(&mut self,angry:bool)->bool{
        let a=&mut self.aid;
        let toxic=a.poison>=323 && a.cool==0;
        if a.kind!=REVIVE && a.revive.ready(){
            // Preempt a lower-priority load. It has not consumed its balance.
            a.kind=REVIVE;
            a.delay=91;
            a.interval=30;
        }
        if a.kind==0{
            a.kind=if angry{CALM}else if toxic{POISON}else if a.ready().is_some(){BREAK}else{return false};
            a.delay=91;
        }
        a.delay-=1;
        if a.delay!=0{return false}
        let shot=core::mem::take(&mut a.kind);
        match shot{
            REVIVE if a.revive.fire()=>{},
            CALM if angry=>self.fight.rage=0,
            POISON if toxic=>{
                a.poison=0;a.cool=1801;
                let f=&mut self.fight;
                f.spent=(f.spent+80).min(START[f.phase as usize]);
                if f.crossed() || f.dead(){f.cracking=false;}
            }
            BREAK=>{
                let Some(i)=a.ready() else{return false};
                // 820B098C: the next level owns a distinct empty slot.
                a.damage[i]=0;
                a.levels+=STEP[i];
                self.flinch=true;
            }
            _=>return false,
        }
        self.dirty=true;a.interval=30;
        info!("em149 auto support={} levels={} phase={}",shot,a.levels,self.fight.phase);
        shot==CALM
    }
}

pub fn tick(ctx:&mut MonsterContext<'_>){
    let local=ctx.locally_owned();
    let dt=mhgu_sdk::combat::collision::scene_frames();
    let angry=ctx.is_enraged();
    let (heal,calm,packet)=STATE.with(|s|{
        if local && !s.authority{s.aid.interval=30;s.dirty=true;}
        s.authority=local;
        s.aid.settle();
        if !dt.is_finite()||dt<=0.{return (false,false,None)}
        // FRT1 owns the native 60Hz scene-frame -> 30Hz Frontier updates
        // including fractional remainder. Use this on every peer, even before
        // a controller change, but only the owner may fire/consume a balance.
        let steps=runtime::get().map_or(0,|api|(api.steps)(&mut s.aid.clock,dt));
        s.aid.heal=s.aid.heal.saturating_add(steps);
        let heal=s.aid.heal>=900;
        if heal{s.aid.heal%=900;} // once per local update, never stack missed heals
        if !local{return (heal,false,None)}
        // Wire cadence remains 30 GU scene frames. Delay/cool are stored in
        // original 30Hz ticks, so controller transfer cannot reinterpret units.
        s.aid.send_clock+=dt;
        if s.aid.send_clock>=30.{s.aid.send_clock%=30.;s.aid.interval=30;}
        let mut calm=false;
        for _ in 0..steps{
            if s.fight.dead(){break}
            // Original support cooldown is based on elapsed time, not on
            // whether the currently crossed phase can admit a cannon.
            s.aid.cool=s.aid.cool.saturating_sub(1);
            if !s.fight.crossed() || s.aid.kind==REVIVE || s.aid.revive.ready(){
                calm|=s.cannon(angry && !calm);
            }
        }
        let packet=(s.aid.interval>=30).then(||{s.aid.interval=0;s.aid.encode()});
        (heal,calm,packet)
    });
    if calm{ctx.end_enrage();}
    if let Some(words)=packet && ctx.network_controller().is_some() && !network::send(ctx,&words){
        STATE.with(|s|s.aid.interval=30);
    }
    if heal && ctx.in_active_area() && let Some(h)=unsafe{Hunter::local()}
        && h.is_quest() && h.area()==ctx.character().area() && unsafe{h.is_alive()}{
        unsafe{
            let actor=h.actor_address();
            if *((actor+5078) as *const i16)>0{
                let recover:unsafe extern "C" fn(u32,u32,u32)->u32=
                    core::mem::transmute((forge::mem::text_addr()+0x2a451c) as usize);
                recover(actor,20,0);
            }
        }
    }
}
