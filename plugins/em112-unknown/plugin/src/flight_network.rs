use mhgu_sdk::monster::{context::MonsterContext,network::{self,ActionSequence,Words}};
use crate::{with_state,world_ledger::{self,SourceKey}};
pub const TAG:u32=0x4800_0000;

#[derive(Clone,Copy)]
struct Snapshot{key:SourceKey,origin:[f32;3],heading:u16,phase:u8,sample:f32}
#[derive(Default)]
struct Partial{serial:u16,mask:u8,parts:[[u32;3];3],age:f32,poisoned:bool}
#[derive(Default)]
pub struct State{
    order:ActionSequence,controller:Option<(u8,bool)>,
    sent:Option<SourceKey>,elapsed:f32,pending:Option<Partial>,latest:Option<(Snapshot,f32)>
}
impl State{
    fn authority(&mut self,controller:u8,owner:bool){
        let now=(controller,owner);
        if self.controller.replace(now)!=Some(now){self.sent=None;self.pending=None;self.latest=None;self.elapsed=0.;}
    }
    pub fn clear(&mut self){if let Some(p)=self.pending.as_mut(){p.poisoned=true;}self.latest=None;self.sent=None;}
}
fn supported(clip:u16)->bool{matches!(clip,52|92|93|100|116|190|77)}
fn packet(serial:u16,part:u8,data:[u32;3])->Words{
    [TAG|(u32::from(part)<<16)|u32::from(serial),data[0],data[1],data[2]]
}
pub fn tick(ctx:&MonsterContext<'_>,clip:Option<u16>,sample:f32,frames:f32){
    let Some(controller)=ctx.network_controller()else{return;};
    let owner=ctx.locally_owned();
    with_state(ctx,|s|{
        let state=&mut s.flight_network;
        state.authority(controller,owner);
        if frames.is_finite()&&frames>0.{
            state.elapsed+=frames;
            if let Some(p)=state.pending.as_mut(){p.age+=frames;}
            if let Some((_,age))=state.latest.as_mut(){*age+=frames;}
        }
    });
    let Some(clip)=clip.filter(|c|supported(*c))else{return;};
    if !crate::battle_execute(ctx)||ctx.health().0==0||!sample.is_finite(){return;}
    let Some(key)=world_ledger::key(ctx,clip,0)else{return;};
    if owner{
        let todo=with_state(ctx,|s|{
            if s.flight_network.sent==Some(key)&&s.flight_network.elapsed<15.{return None;}
            let (origin,heading)=s.flight.authored_origin();
            if !origin.iter().all(|v|v.is_finite()){return None;}
            Some((s.flight_network.order.issue(),Snapshot{key,origin,heading,phase:s.phase,sample}))
        });
        let Some((serial,s))=todo else{return;};
        let parts=[s.key.0,s.origin.map(f32::to_bits),[u32::from(s.heading)|(u32::from(s.phase)<<16),s.sample.to_bits(),0]];
        if parts.into_iter().enumerate().all(|(i,p)|network::send(ctx,&packet(serial,i as u8,p))){
            let first=with_state(ctx,|state|{
                let first=state.flight_network.sent!=Some(key);
                state.flight_network.sent=Some(key);state.flight_network.elapsed=0.;first
            });
            if first{forge::log::prelude::info!("23605 R47 flight admitted origin publish source={:?} clip={clip} origin={:?} heading={}",key,s.origin,s.heading);}
        }
        return;
    }
    let applied=with_state(ctx,|s|{
        let Some((v,age))=s.flight_network.latest else{return false;};
        if age>30.||v.key!=key||v.phase!=s.phase{return false;}
        // Exact same admitted native action receipt, seed, segment and clip.
        // Restore only the static curve origin/heading; the existing native
        // step consumes its current sampled motion and floor query. No seek,
        // no past marker dispatch, no guessed motion/airborne state.
        s.flight.apply_authored_origin(v.origin,v.heading);
        s.flight_network.latest=None;
        true
    });
    if applied{forge::log::prelude::info!("23605 R47 flight admitted origin restored source={key:?} clip={clip} sample={sample}");}
}
pub fn receive(ctx:&MonsterContext<'_>,words:&Words){
    if words[0]&0xff000000!=TAG||ctx.locally_owned()||ctx.health().0==0{return;}
    let Some(controller)=ctx.network_controller()else{return;};
    let serial=words[0] as u16;let part=(words[0]>>16) as u8;
    if part>2{return;}
    let data=[words[1],words[2],words[3]];
    with_state(ctx,|s|{
        let state=&mut s.flight_network;state.authority(controller,false);
        if state.pending.as_ref().is_some_and(|p|p.serial!=serial&&serial.wrapping_sub(p.serial) as i16<=0){return;}
        if state.pending.as_ref().is_none_or(|p|p.serial!=serial){state.pending=Some(Partial{serial,..Default::default()});}
        let p=state.pending.as_mut().unwrap();
        if p.poisoned||p.age>15.{return;}
        let bit=1<<part;
        if p.mask&bit!=0&&p.parts[part as usize]!=data{p.poisoned=true;return;}
        p.parts[part as usize]=data;p.mask|=bit;
        if p.mask!=7{return;}
        let p=state.pending.take().unwrap();
        let [key,origin,[heading,sample,reserved]]=p.parts;
        let clip=(key[2]&0xff) as u16;
        let phase=(heading>>16) as u8;
        let origin=origin.map(f32::from_bits);let sample=f32::from_bits(sample);
        if !supported(clip)||(key[2]>>8) as u8!=controller||key[1]&0xffff!=0
            ||reserved!=0||heading>>24!=0||!(1..=8).contains(&phase)
            ||!sample.is_finite()||sample<0.||!origin.iter().all(|v|v.is_finite()){return;}
        if state.order.accept(ctx,serial){
            state.latest=Some((Snapshot{key:SourceKey(key),origin,heading:heading as u16,phase,sample},p.age));
        }
    });
}
