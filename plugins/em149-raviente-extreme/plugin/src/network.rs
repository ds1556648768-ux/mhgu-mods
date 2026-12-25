//! GU CommonLarge sends four little-endian words. Both packet kinds share one serial.
use super::{State,STATE,ai::Ai,encounter::{Fight,TOTAL,START}};
use mhgu_sdk::monster::{ActionId,context::MonsterContext,network::{self,CheckedCodec,Words,ActionSequence}};

pub static CODEC:CheckedCodec=CheckedCodec{pack,unpack,snapshot:Some(snapshot)};

// R11: 18061 damage states × 1501 durability states fit in 25 bits.
// Keep all 12 frame bits (MOT76 reaches 2400) and the full sequence.
const DURABILITY:u32=1501;
// Gauge 1000 means ready, 1001 means native rage actually started.
const ACTIVE:u16=1001;
// Phase zero is reserved. Preserve the complete f32 and the full 16-bit
// action serial. A clock alone never starts rage or advances the fight.
const CLOCK:u32=0x08000000;
#[derive(Clone,Copy)]
struct Sample{sender:u8,phase:u8,serial:u16,left:f32}
pub struct RageClock{
    main:Option<(u8,u8,u16,bool)>,
    ahead:Option<Sample>,
    left:Option<f32>,
    sampled:bool,
}
impl RageClock{
    pub const NEW:Self=Self{main:None,ahead:None,left:None,sampled:false};
    fn main(&mut self,ctx:&MonsterContext<'_>,phase:u8,serial:u16,active:bool){
        let Some(sender)=ctx.network_controller() else{return};
        if !active || !matches!(self.main,Some((s,p,_,true)) if s==sender && p==phase){
            self.left=None;
        }
        self.main=Some((sender,phase,serial,active));
        self.sampled=false;
        if let Some(x)=self.ahead.take(){
            if x.sender==sender && x.serial==serial && x.phase==phase && active{
                self.left=Some(x.left);
                self.sampled=true;
            }else if x.sender==sender && x.serial.wrapping_sub(serial) as i16>0{
                self.ahead=Some(x);
            }
        }
    }
    fn receive(&mut self,ctx:&MonsterContext<'_>,[tag,bits,p,magic]:Words){
        let Some(sender)=ctx.network_controller() else{return};
        let left=f32::from_bits(bits);
        let serial=tag as u16;
        if magic!=0x38315245 || !(1..=5).contains(&p) || !(0.0..=18000.).contains(&left){return}
        let phase=p as u8;
        if let Some((s,stage,n,active))=self.main && sender==s{
            if serial==n{
                if active && stage==phase && !self.sampled{
                    self.left=Some(left);
                    self.sampled=true;
                }
                return
            }
            if serial.wrapping_sub(n) as i16<=0{return}
        }
        if self.ahead.is_none_or(|x|x.sender!=sender || serial.wrapping_sub(x.serial) as i16>0){
            self.ahead=Some(Sample{sender,phase,serial,left});
        }
    }
    pub fn tick(&mut self,ctx:&MonsterContext<'_>){
        // C8DDC -> 72128 -> 53AA84 uses actor +28, not motion speed.
        let dt=unsafe{((ctx.actor_address()+28) as *const f32).read()}.max(0.);
        if let Some(t)=&mut self.left{*t=(*t-dt).max(0.);}
        if let Some(x)=&mut self.ahead{x.left=(x.left-dt).max(0.);}
    }
    pub fn take(&mut self)->Option<f32>{core::mem::replace(self,Self::NEW).left}
}
const _:()=assert!(18061*DURABILITY<=1<<25);

impl State {
    fn encode(&mut self,ctx:&MonsterContext<'_>)->Words{
        let f=&self.fight;
        // R04 uses the former broken and marker bits, plus spare script, timer
        // and flag bits for 10-bit rage.
        let r=u32::from(if !f.dead() && ctx.is_enraged(){ACTIVE}else{f.rage});
        let frame=if f.dead() && !self.terminal{0}else{self.frame};
        let first=u32::from(self.sequence.get_or_insert_default().issue()) | (u32::from(frame)<<16)
            | (u32::from(f.phase)<<28) | ((r&1)<<31);
        let progress=(f.spent-START[usize::from(f.phase-1)])*DURABILITY+u32::from(self.crystal);
        let second=progress | (u32::from(self.body_breaks)<<25)
            | (u32::from(self.groups>>7)<<28) | ((f.cracking as u32)<<30) | ((r&2)<<30);
        let [a,b,c,d,e,g,h]=f.ai.snapshot();
        // Mirror completed revives on every main packet, including death.
        let (levels,completed)=self.aid.totals();
        let flags=((f.broken as u8)<<1)|(completed<<2);
        let packed=(r>>2) as u8;
        if f.dead(){
            // The native slain action still packs even when the SDK refuses
            // standalone snapshots at HP zero. No live AI is needed here.
            return [first,second,u32::from_le_bytes([f.epoch,levels,0,0xd5]),
                u32::from_le_bytes([0,0,0,flags])]
        }
        [first,second,u32::from_le_bytes([f.epoch,a|(packed<<6),b,c]),
            u32::from_le_bytes([d|((packed&60)<<2),e,g,h|flags|(packed&192)])]
    }

    fn receive(&mut self,ctx:&MonsterContext<'_>,words:&Words)->bool{
        let [head,body,lo,hi]=*words;
        let phase=((head>>28)&7) as u8;
        if !(1..=5).contains(&phase){return false}
        let frame=((head>>16)&4095) as u16;
        let progress=body&0x1ffffff;
        let spent=START[usize::from(phase-1)]+progress/DURABILITY;
        let parts=((body>>25)&7) as u8;
        let crystal=(progress%DURABILITY) as u16;
        let cracking=body&(1<<30)!=0;
        if ctx.locally_owned() || self.owner!=ctx.actor_address() || parts&self.body_breaks!=self.body_breaks
            || !Fight::valid(phase,spent) || crystal>if phase==5{600}else{1500}
            || (spent==TOTAL && cracking){return false}
        let [epoch,a,b,c]=lo.to_le_bytes();
        let [d,e,g,h]=hi.to_le_bytes();
        let completed=(h>>2)&15;
        let broken=h&2!=0;
        let rage=if spent==TOTAL{0}else{((head>>31)|((body>>31)<<1)) as u16 |
            (u16::from((a>>6)|((d&240)>>2)|(h&192))<<2)};
        if (broken && cracking) || rage>ACTIVE{return false}
        if phase<self.fight.phase || spent<self.fight.spent ||
            (phase==self.fight.phase && self.fight.broken && !broken){return false}
        let ai=if spent==TOTAL{
            if c!=0xd5 || b!=0 || hi&0xc1ffffff!=0{return false}
            Ai::new(phase)
        }else{
            let Some(ai)=Ai::restore(phase,[a&63,b,c,d&15,e,g,h&1]) else{return false};
            ai
        };
        let clip=if spent==TOTAL{super::ai::DEATH.clip}else{ai.pose().clip};
        let Some(&end)=super::actor::LAST_FRAME.get(usize::from(clip)) else{return false};
        if end==0 || frame>end{return false}
        if !self.sequence.get_or_insert_default().accept(ctx,head as u16){return false}
        self.rage_clock.main(ctx,phase,head as u16,rage==ACTIVE);
        super::encounter::mirror(self.owner,rage==ACTIVE);
        super::encounter::defense(ctx);
        let rage=if rage==ACTIVE{0}else{rage};
        self.aid.merge_totals(if spent==TOTAL{a}else{0},completed);
        let new_clip=self.fight.epoch!=epoch || self.fight.phase!=phase
            || self.fight.pose().clip!=clip;
        if self.fight.phase!=phase{self.clear_phase=true;}
        self.body_breaks=parts;
        self.fight=Fight{phase,spent,broken,cracking,ai,epoch,pending:0,rage};
        self.groups=(((body>>28)&3)<<7) as u16;
        self.crystal=crystal;
        self.apply_balance=true;
        self.frame=frame;
        // Do not rewind a live attack and fire its contact a second time.
        if new_clip || self.seek.is_some() || frame.saturating_sub(ctx.character().motion_frame().frame as u16)>30{
            if new_clip{self.correcting=false;}
            else if self.seek.is_none(){self.correcting=true;}
            self.seek=Some(frame);
        }
        true
    }
}

extern "C" fn pack(ctx:&MonsterContext<'_>,_:ActionId,words:&mut Words){
    STATE.with(|s|if s.owner==ctx.actor_address(){*words=s.encode(ctx)});
}
extern "C" fn unpack(ctx:&MonsterContext<'_>,_:ActionId,words:&Words)->bool{
    STATE.with(|s|s.receive(ctx,words))
}
extern "C" fn snapshot(ctx:&MonsterContext<'_>,words:&Words){
    STATE.with(|s|{
        if super::attacks::is_world(words){
            if s.owner==ctx.actor_address() && !ctx.locally_owned(){s.attacks.receive_world(ctx,s.fight.phase,words);}
        }else if words[0]&0xffff0000==CLOCK{
            if s.owner==ctx.actor_address() && !ctx.locally_owned(){s.rage_clock.receive(ctx,*words);}
        }else if words[0]>>26==3{
            if s.owner==ctx.actor_address() && !ctx.locally_owned(){s.aid.receive(ctx,words);}
        }else{s.receive(ctx,words);}
    });
}
pub fn publish(ctx:&MonsterContext<'_>){
    if ctx.network_controller().is_none(){return}
    // Snapshot independent class62/98 world object identity, position,
    // stage and age. Do not hold STATE over native network sends.
    let (object,wave,end)=STATE.with(|s|if crate::visual_units::active(ctx){s.attacks.world_packets(s.fight.phase)}else{(None,None,None)});
    if let Some(pair)=object{
        if !network::send(ctx,&pair[0]) || !network::send(ctx,&pair[1]){
            STATE.with(|s|s.attacks.retry_world(pair[0][0] as u16));
        }
    }
    if let Some(words)=wave && !network::send(ctx,&words){STATE.with(|s|s.attacks.retry_wave(words));}
    if let Some(words)=end && !network::send(ctx,&words){
        STATE.with(|s|s.attacks.retry_end(words[0] as u16));
    }
    let packet=STATE.with(|s|{
        s.interval+=1;
        if !s.dirty && s.interval<if ctx.is_enraged(){6}else{30}{return None}
        s.interval=0;
        s.dirty=false;
        Some(s.encode(ctx))
    });
    if let Some(words)=packet{
        let sent=network::send(ctx,&words);
        if !sent || (ctx.is_enraged() && !network::send(ctx,&[
            CLOCK|(words[0]&65535),ctx.enrage_frames().to_bits(),(words[0]>>28)&7,0x38315245
        ])){
            STATE.with(|s|s.dirty=true);
        }
    }
}
pub type Sequence=ActionSequence;
