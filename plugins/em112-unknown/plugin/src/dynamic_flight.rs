use mhgu_sdk::{geometry::Angle,monster::{context::MonsterContext,network::{self,ActionSequence,Words}}};
use crate::{with_state,world_ledger::{self,SourceKey}};
pub const TAG:u32=0x4900_0000;
pub const CHARGE:u8=1;
pub const LAND15:u8=2;
pub const LAND11:u8=3;
pub const FINAL162:u8=4;
pub const FINAL164:u8=5;

#[derive(Clone,Copy)]
pub struct Motion{
    pub origin:[f32;3],pub heading:u16,pub pose:[f32;3],pub yaw:u16,
    pub data:[f32;3],pub extra:[f32;3],
}
#[derive(Clone,Copy)]
struct Snapshot{key:SourceKey,sender:u8,mode:u8,phase:u8,sample:f32,motion:Motion,terminal:Option<bool>}
#[derive(Default)]
struct Partial{serial:u16,mask:u8,parts:[[u32;3];6],age:f32,poisoned:bool}
#[derive(Default)]
pub struct State{
    order:ActionSequence,controller:Option<(u8,bool)>,displayed:Option<bool>,proof:Option<SourceKey>,
    sent:Option<(SourceKey,Option<bool>)>,elapsed:f32,
    pending:Option<Partial>,latest:Option<(Snapshot,f32)>,
    peer:Option<(SourceKey,u8,Option<bool>)>,motion_key:Option<SourceKey>,applied:bool,ready:bool,
    terminals:[Option<(Snapshot,f32)>;4],closing:[Option<(Snapshot,mhgu_sdk::monster::ActionId,u8,f32)>;3],
}
impl State{
    fn authority(&mut self,controller:u8,owner:bool){
        let now=(controller,owner);
        if self.controller.replace(now)!=Some(now){self.pending=None;self.latest=None;self.sent=None;self.peer=None;self.motion_key=None;self.terminals=[None;4];self.closing=[None;3];self.elapsed=0.;self.applied=false;self.ready=false;self.displayed=None;}
    }
    pub fn clear(&mut self){if let Some(p)=self.pending.as_mut(){p.poisoned=true;}self.latest=None;self.sent=None;self.peer=None;self.motion_key=None;self.terminals=[None;4];self.closing=[None;3];self.applied=false;self.ready=false;self.proof=None;}
}
fn same_segment(a:SourceKey,b:SourceKey)->bool{
    a.0[0]==b.0[0]&&a.0[2]==b.0[2]&&a.0[1]>>24==b.0[1]>>24
}
pub(super) fn admitted(ctx:&MonsterContext<'_>,clip:u16){
    if !ctx.locally_owned()||crate::flight::dynamic_mode(ctx,clip).is_none(){return;}
    let Some(key)=world_ledger::motion_key(ctx,clip)else{return;};
    with_state(ctx,|s|s.dynamic_flight.proof=Some(key));
}
fn packet(serial:u16,part:u8,data:[u32;3])->Words{
    [TAG|(u32::from(part)<<16)|u32::from(serial),data[0],data[1],data[2]]
}
fn supports(mode:u8,clip:u16)->bool{matches!((mode,clip),(CHARGE,17)|(LAND15,15)|(LAND11,11)|(FINAL162,162)|(FINAL164,164))}
fn handoff_mode(mode:u8)->bool{matches!(mode,CHARGE|LAND15|LAND11|FINAL164)}
impl Snapshot{
    fn parts(self)->[[u32;3];6]{
        let h=u32::from(self.motion.heading)|(u32::from(self.motion.yaw)<<16);
        let term=match self.terminal{None=>0,Some(false)=>1,Some(true)=>2};
        [self.key.0,self.motion.origin.map(f32::to_bits),self.motion.pose.map(f32::to_bits),
         [h,u32::from(self.phase)|(u32::from(self.mode)<<8)|(term<<16)|(u32::from(self.sender)<<18),self.sample.to_bits()],
         self.motion.data.map(f32::to_bits),self.motion.extra.map(f32::to_bits)]
    }
    fn decode(controller:u8,parts:[[u32;3];6])->Option<Self>{
        let [key,origin,pose,[h,flags,sample],data,extra]=parts;
        let mode=(flags>>8) as u8;let phase=flags as u8;
        let terminal=match (flags>>16)&3{0=>None,1=>Some(false),2=>Some(true),_=>return None};
        let clip=(key[2]&0xff) as u16;
        let sample=f32::from_bits(sample);
        let motion=Motion{origin:origin.map(f32::from_bits),pose:pose.map(f32::from_bits),heading:h as u16,yaw:(h>>16) as u16,
            data:data.map(f32::from_bits),extra:extra.map(f32::from_bits)};
        if flags>>26!=0||((flags>>18)&255) as u8!=controller||!supports(mode,clip)||!matches!(phase,1..=8)||key[1]&0xffff!=0
            ||!sample.is_finite()||sample<0.||!motion.origin.iter().chain(motion.pose.iter()).all(|v|v.is_finite())
            ||!motion.extra.iter().all(|v|v.is_finite()){return None;}
        let [a,b,c]=motion.data;
        if !b.is_finite()||!c.is_finite()||!(0. ..2.).contains(&c){return None;}
        if mode==CHARGE{
            if !(a.is_finite()||a==f32::INFINITY){return None;}
        }else if !a.is_finite()||b<0.{return None;}
        if matches!(mode,LAND15|LAND11)&&(!(-201.0..=-10.0).contains(&a)||!(-201.0..=-10.0).contains(&motion.extra[0])||motion.extra[1]<0.){return None;}
        if mode==FINAL162&&terminal.is_some(){return None;}
        Some(Self{key:SourceKey(key),sender:controller,mode,phase,sample,motion,terminal})
    }
}
pub fn prepare(ctx:&mut MonsterContext<'_>,clip:Option<u16>,sample:f32,frames:f32){
    let Some(controller)=ctx.network_controller()else{return;};
    let owned=ctx.locally_owned();
    with_state(ctx,|s|{
        let st=&mut s.dynamic_flight;st.authority(controller,owned);st.applied=false;st.ready=false;
        let shown=crate::battle_visible(ctx);
        if !owned&&st.displayed.replace(shown).is_some_and(|old|old!=shown){st.clear();}
        if frames.is_finite()&&frames>0.{st.elapsed+=frames;if let Some(p)=st.pending.as_mut(){p.age+=frames;}if let Some((_,age))=st.latest.as_mut(){*age+=frames;}
            for slot in &mut st.terminals{if let Some((_,age))=slot.as_mut(){*age+=frames;if *age>90.{*slot=None;}}}
            for slot in &mut st.closing{if let Some((_,_,_,delay))=slot.as_mut(){*delay+=frames;}}}
    });
    if owned{retry_closing(ctx);}
    let Some(clip)=clip else{return;};
    let Some(mode)=crate::flight::dynamic_mode(ctx,clip)else{return;};
    if owned||!crate::battle_visible(ctx)||ctx.health().0==0||!sample.is_finite(){return;}
    let Some(key)=world_ledger::motion_key(ctx,clip)else{return;};
    let actual_position=ctx.simulation_position();
    let applied=with_state(ctx,|s|{
        let state=&mut s.dynamic_flight;
        if state.peer.is_some_and(|(k,m,_)|k!=key||m!=mode){state.peer=None;}
        if state.motion_key!=Some(key){state.motion_key=None;}
        // Retain actual closed-segment snapshots independently from newer
        // active-segment packets, and never let an old earlier pose rewind.
        let terminal=state.terminals.iter().position(|entry|entry.is_some_and(|(v,age)|{
            age<=90.&&v.mode==mode&&v.phase==s.phase&&v.key.0[0]==key.0[0]&&v.key.0[2]==key.0[2]
            &&v.key.0[1]>>24==key.0[1]>>24&&(((v.key.0[1]>>16)&255)<((key.0[1]>>16)&255)||v.key==key&&sample+1.>=v.sample)
        }));
        let terminal_ready=terminal.is_some();
        let chosen=if let Some(i)=terminal{state.terminals[i].take()}else{state.latest};
        let Some((v,age))=chosen else{
            return None;
        };
        if (!terminal_ready&&age>30.)||v.mode!=mode||v.phase!=s.phase{return None;}
        if v.key!=key{
            // Terminal belongs to this accepted authored segment, not an
            // individual repeated stride. A later observed local loop may
            // consume the confirmed terminal, never its earlier pose.
            if v.terminal==Some(true)&&v.key.0[0]==key.0[0]&&v.key.0[2]==key.0[2]
                &&v.key.0[1]>>24==key.0[1]>>24&&((v.key.0[1]>>16)&255)<((key.0[1]>>16)&255){
                state.peer=Some((key,mode,Some(true)));
            }
            return None;
        }
        // Terminal observations are used only after the peer's actual native
        // motion reaches the owner's observed sample of this same segment.
        if sample+1.<v.sample{return None;}
        let prior=state.peer;
        let terminal=if prior.is_some_and(|(k,m,t)|k==key&&m==mode&&t==Some(true)){Some(true)}else{v.terminal};
        state.peer=Some((key,mode,terminal));if !terminal_ready{state.latest=None;}
        state.motion_key=Some(key);state.proof=Some(key);
        state.applied=true;state.ready=true;
        // Do not seek or replay. Restore source clocks/inputs and advance
        // subsequent locally observed motion. The accepted owner pose is used
        // only in the narrow matching sample window by the existing approach.
        let rebase=(sample-v.sample).abs()<=4.&&(mode!=FINAL164||sample>=42.&&v.sample>=42.);
        s.flight.apply_dynamic(mode,v.motion,actual_position,rebase);
        Some((v.motion.yaw,prior.is_none()))
    });
    with_state(ctx,|s|{
        let state=&mut s.dynamic_flight;
        state.ready|=state.motion_key==Some(key);
        // With no actual checkpoint ready stays false; an unobserved key is not authority.
    });
    if let Some((yaw,first))=applied{
        // Actual accepted controller yaw. No peer target search/turn decision.
        if mode==CHARGE||mode==FINAL164{ctx.set_yaw(Angle::from_units(yaw));}
        if first{forge::log::prelude::info!("23605 R48 dynamic admitted source restored mode={mode} clip={clip} sample={sample} key={key:?}");}
    }
}
/// For same acknowledged network segment only. Solo and unproven entries retain
/// their existing source execution; don't substitute a guessed receipt.
fn retry_closing(ctx:&MonsterContext<'_>){
    let Some(controller)=ctx.network_controller()else{return;};
    let action=ctx.current_action();let seed=ctx.action_seed();
    let todo=with_state(ctx,|s|{
        let state=&mut s.dynamic_flight;
        for slot in &mut state.closing{
            if slot.is_some_and(|(v,a,_,_)|a!=action||v.key.0[0] as u16!=seed||v.sender!=controller){*slot=None;}
        }
        let i=state.closing.iter().position(|v|v.is_some_and(|(_,_,n,delay)|n>0&&delay>=2.))?;
        let (v,a,n,_)=state.closing[i]?;
        state.closing[i]=if n>1{Some((v,a,n-1,0.))}else{None};
        Some((state.order.issue(),v))
    });
    if let Some((serial,v))=todo{let _=v.parts().into_iter().enumerate().all(|(i,p)|network::send(ctx,&packet(serial,i as u8,p)));}
}
pub fn peer_step(ctx:&MonsterContext<'_>,clip:u16,frames:f32)->Option<(bool,f32,Option<bool>)>{
    if ctx.locally_owned()||ctx.network_controller().is_none(){return None;}
    let mode=crate::flight::dynamic_mode(ctx,clip)?;
    let key=world_ledger::motion_key(ctx,clip)?;
    with_state(ctx,|s|{
        let state=&s.dynamic_flight;
        let terminal=state.peer.filter(|(k,m,_)|*k==key&&*m==mode).and_then(|(_,_,t)|t);
        let ready=state.ready&&state.motion_key==Some(key);
        Some((ready,if state.applied{0.}else{frames},terminal))
    })
}
pub fn gate(ctx:&MonsterContext<'_>,clip:u16,observed:Option<bool>)->Option<bool>{
    let Some(mode)=crate::flight::dynamic_mode(ctx,clip)else{return observed;};
    if ctx.network_controller().is_none()||ctx.locally_owned(){return observed;}
    let Some(key)=world_ledger::motion_key(ctx,clip)else{return observed;};
    if handoff_mode(mode){
        return Some(with_state(ctx,|s|s.dynamic_flight.peer.is_some_and(|(k,m,t)|k==key&&m==mode&&t==Some(true))));
    }
    observed
}
pub struct OwnerStep{snapshot:Snapshot,action:mhgu_sdk::monster::ActionId,segment:usize}
pub fn before_playback(ctx:&MonsterContext<'_>,clip:Option<u16>,sample:f32)->Option<OwnerStep>{
    let clip=clip?;
    let mode=crate::flight::dynamic_mode(ctx,clip)?;
    let controller=ctx.network_controller()?;
    if !ctx.locally_owned()||ctx.health().0==0||!crate::battle_actor(ctx)||!sample.is_finite(){return None;}
    let key=world_ledger::motion_key(ctx,clip)?;
    let (phase,motion,segment)=with_state(ctx,|s|{
        s.dynamic_flight.proof.filter(|p|same_segment(*p,key))?;
        Some((s.phase,s.flight.dynamic_motion(mode,ctx.simulation_position(),ctx.yaw()),s.playback.current_segment()))
    })?;
    let snapshot=Snapshot{key,sender:controller,mode,phase,sample,motion,terminal:None};
    Snapshot::decode(controller,snapshot.parts())?;
    Some(OwnerStep{snapshot,action:ctx.current_action(),segment})
}
pub fn after_playback(ctx:&MonsterContext<'_>,step:Option<OwnerStep>,finished:bool){
    let Some(step)=step else{return;};
    let Some(controller)=ctx.network_controller()else{return;};
    if !ctx.locally_owned()||ctx.current_action()!=step.action{return;}
    let mut snapshot=step.snapshot;
    let advanced=with_state(ctx,|s|s.playback.current_segment()!=step.segment);
    // publish terminal only after real Playback::tick accepted the end or
    // consumed the completed segment; no premature floor/distance prediction.
    snapshot.terminal=handoff_mode(snapshot.mode).then_some(finished||advanced);
    let key=snapshot.key;
    let terminal=snapshot.terminal;
    let todo=with_state(ctx,|s|{
        let state=&mut s.dynamic_flight;state.authority(controller,true);
        if state.sent==Some((key,terminal))&&state.elapsed<15.{return None;}
        if terminal==Some(true)&&!state.closing.iter().any(|x|x.is_some_and(|(v,_,_,_)|v.key==key)){
            if let Some(i)=state.closing.iter().position(Option::is_none){state.closing[i]=Some((snapshot,step.action,2,0.));}
        }
        Snapshot::decode(controller,snapshot.parts())?;
        Some(state.order.issue())
    });
    let Some(serial)=todo else{return;};
    if snapshot.parts().into_iter().enumerate().all(|(i,p)|network::send(ctx,&packet(serial,i as u8,p))){
        let changed=with_state(ctx,|state|{
            let changed=state.dynamic_flight.sent!=Some((key,terminal));
            state.dynamic_flight.sent=Some((key,terminal));state.dynamic_flight.elapsed=0.;changed
        });
        if changed{forge::log::prelude::info!("23605 R48 dynamic owner admitted checkpoint mode={} sample={} terminal={terminal:?} key={key:?}",snapshot.mode,snapshot.sample);}
    }
}
pub fn receive(ctx:&MonsterContext<'_>,words:&Words){
    if words[0]&0xff000000!=TAG||ctx.locally_owned()||ctx.health().0==0{return;}
    let Some(controller)=ctx.network_controller()else{return;};
    let serial=words[0] as u16;let part=(words[0]>>16) as u8;if part>5{return;}
    let data=[words[1],words[2],words[3]];
    with_state(ctx,|s|{
        let st=&mut s.dynamic_flight;st.authority(controller,false);
        if st.pending.as_ref().is_some_and(|p|p.serial!=serial&&serial.wrapping_sub(p.serial) as i16<=0){return;}
        if st.pending.as_ref().is_none_or(|p|p.serial!=serial){st.pending=Some(Partial{serial,..Default::default()});}
        let p=st.pending.as_mut().unwrap();if p.poisoned||p.age>15.{return;}
        let bit=1<<part;if p.mask&bit!=0&&p.parts[part as usize]!=data{p.poisoned=true;return;}
        p.parts[part as usize]=data;p.mask|=bit;if p.mask!=63{return;}
        let p=st.pending.take().unwrap();
        let Some(snapshot)=Snapshot::decode(controller,p.parts)else{return;};
        if st.order.accept(ctx,serial){
            if snapshot.terminal==Some(true){
                let i=st.terminals.iter().position(|v|v.is_some_and(|(v,_)|v.key==snapshot.key)).or_else(||st.terminals.iter().position(Option::is_none)).unwrap_or(0);
                st.terminals[i]=Some((snapshot,p.age));
            }else{st.latest=Some((snapshot,p.age));}
        }
    });
}
