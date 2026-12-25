use alloc::{collections::BTreeMap,vec::Vec};
use mhgu_sdk::{monster::{context::MonsterContext,network::{self,ActionSequence,Words}},particle::Anchor};
use crate::{with_state,port,particle};

pub const TAG:u32=0x4a00_0000;
const PULSE:f32=24.;
const INTERVAL:f32=4.;
const MAX_REMOTE:usize=64;

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct Identity{pub id:u32,pub generation:u32,pub controller:u8}
pub fn born(ctx:&MonsterContext<'_>)->Option<Identity>{
    if !ctx.locally_owned(){return None;}
    let controller=ctx.network_controller()?;
    let generation=crate::world_receipt::owner_epoch(ctx.actor_address())?;
    if generation==0{return None;}
    with_state(ctx,|s|{
        // Never reuse an event number in one live owner epoch.
        let id=s.world_objects.next.checked_add(1)?;
        s.world_objects.next=id;
        Some(Identity{id,generation,controller})
    })
}
#[derive(Clone,Copy)]
pub struct Record{
    pub identity:Identity,pub ground:bool,pub route:usize,pub row:u16,pub source:Option<crate::world_ledger::SourceKey>,pub native_serial:Option<(u16,u32)>,
    pub origin:[f32;3],pub position:[f32;3],pub angles:[u16;3],pub native_left:f32,
    pub left:f32,pub aux:f32,pub pulse:u16,
}
impl Record{
    fn fragments(self)->[[u32;3];6]{
        [[self.identity.id,self.identity.generation,(self.route as u32)|(u32::from(self.row)<<8)|(u32::from(self.ground)<<16)|(u32::from(self.pulse)<<17)],
         self.origin.map(f32::to_bits),self.position.map(f32::to_bits),
         [u32::from(self.angles[0])|(u32::from(self.angles[1])<<16),self.left.to_bits(),self.aux.to_bits()],self.source.map_or([0;3],|k|k.0),self.native_serial.map_or([u32::MAX,0,0],|(n,g)|[u32::from(n),g,self.native_left.to_bits()])]
    }
    fn decode(controller:u8,parts:[[u32;3];6])->Option<Self>{
        let [[id,generation,desc],origin,position,[angles,left,aux],source,[serial,native_generation,reserved]]=parts;
        if serial==u32::MAX&&reserved!=0 || serial>u32::from(u16::MAX)&&serial!=u32::MAX || serial==u32::MAX&&native_generation!=0 || source==[0;3]&&serial!=u32::MAX{return None;}
        let r=Self{
            identity:Identity{id,generation,controller},native_left:f32::from_bits(reserved),native_serial:(serial!=u32::MAX).then_some((serial as u16,native_generation)),source:(source!=[0;3]).then_some(crate::world_ledger::SourceKey(source)),
            route:(desc&0xff) as usize,row:((desc>>8)&0xff) as u16,ground:desc&(1<<16)!=0,pulse:(desc>>17) as u16,
            origin:origin.map(f32::from_bits),position:position.map(f32::from_bits),
            angles:[angles as u16,(angles>>16) as u16,0],left:f32::from_bits(left),aux:f32::from_bits(aux)
        };
        r.valid().then_some(r)
    }
    fn valid(self)->bool{
        self.identity.id!=0&&self.identity.generation!=0&&self.route<crate::banks::ROUTES.len()&&self.route<=255&&self.row<=255
        && self.angles[2]==0&&self.pulse<32768
        &&self.native_left.is_finite()&&if self.native_serial.is_some(){self.native_left>0.}else{self.native_left==0.}
        && self.origin.iter().chain(self.position.iter()).all(|v|v.is_finite())
        && self.left.is_finite()&&self.left>0.&&self.aux.is_finite()&&self.aux>=0.
        && if self.ground {
            self.route==port::FX_132_9 && self.row==port::ATTACK_CLASS66_ROW17.0 && self.origin==self.position && self.angles[0]==0
            && self.left<=300.&&self.aux<=PULSE&&self.pulse<=13
        } else {self.pulse==0&&self.left+self.aux<=150.01}
    }
}
#[derive(Default)]
struct Pending{serial:u16,mask:u8,parts:[[u32;3];6],age:f32,poisoned:bool}
struct Remote{record:Record,left:f32,next:f32,pulse:u16,last_emitted:u16,fresh:f32}
#[derive(Default)]
pub struct State{
    next:u32,
    order:ActionSequence,
    controller:Option<(u8,bool)>,
    displayed:Option<bool>,
    generation:Option<u32>,
    pending:Option<Pending>,
    remote:BTreeMap<u32,Remote>,
    sent:BTreeMap<u32,(Identity,u8,Option<crate::world_ledger::SourceKey>)>,
    cursor:usize,
    elapsed:f32,
}
impl State{
    pub fn clear_visuals(&mut self){if let Some(p)=self.pending.as_mut(){p.poisoned=true;}self.remote.clear();}
    fn authority(&mut self,controller:u8,owner:bool){
        let now=(controller,owner);
        if self.controller.replace(now)!=Some(now){
            self.pending=None;self.remote.clear();self.sent.clear();self.generation=None;
            self.elapsed=INTERVAL;self.cursor=0;self.displayed=None;
        }
    }
}
fn quest(ctx:&MonsterContext<'_>)->bool{
    ctx.health().0>0&&crate::battle_actor(ctx)
}
fn packet(serial:u16,part:u8,data:[u32;3])->Words{
    [TAG|(u32::from(part)<<16)|u32::from(serial),data[0],data[1],data[2]]
}
pub fn tick(ctx:&mut MonsterContext<'_>,frames:f32){
    let Some(controller)=ctx.network_controller()else{return;};
    if !quest(ctx){with_state(ctx,|s|s.world_objects.clear_visuals());return;}
    if !frames.is_finite()||frames<=0.{return;}
    let owner=ctx.locally_owned();
    with_state(ctx,|s|{
        let state=&mut s.world_objects;
        state.authority(controller,owner);
        let shown=crate::battle_visible(ctx);
        if state.displayed.replace(shown).is_some_and(|old|old!=shown){state.clear_visuals();}
    });
    if !owner{
        // Original local objects already emit this route. Restore only while
        // no local patch owner exists; never repeat a local attack or its FX.
        let displayed=crate::battle_visible(ctx);
        let pulses=with_state(ctx,|s|{
            if let Some(p)=s.world_objects.pending.as_mut(){p.age+=frames;}
            let allow=displayed&&s.fires.no_local_patches();
            let mut pulses=Vec::new();
            s.world_objects.remote.retain(|_,r| {
                r.left-=frames;r.fresh+=frames;
                if r.left<=0.{return false;}
                if r.record.ground {
                    r.next-=frames;
                    if r.next<=0. {
                        let skipped=(((-r.next)/PULSE) as u16).saturating_add(1);
                        r.next+=f32::from(skipped)*PULSE;
                        r.pulse=r.pulse.saturating_add(skipped);
                        // After a lag spike skip older pulses, do not replay.
                        if allow&&skipped==1&&r.pulse>r.last_emitted&&r.pulse==r.record.pulse.saturating_add(1)&&r.fresh<=PULSE{
                            pulses.push((r.record.position,r.record.angles[1]));
                        }
                        r.last_emitted=r.last_emitted.max(r.pulse);
                    }
                }
                true
            });
            pulses
        });
        let current=with_state(ctx,|s|s.world_objects.remote.values().map(|r|(r.record,r.left,r.fresh)).collect::<Vec<_>>());
        crate::hde_local::remote_tick(ctx,&current);
        for (p,yaw) in pulses{
            unsafe{particle::burst(port::FX_132_9,Anchor::World(p,yaw));}
            forge::log::prelude::info!("23605 R46 late ground visual-only pulse controller={controller} point={p:?}");
        }
        return;
    }
    let records=with_state(ctx,|s|{
        let mut r=Vec::new();
        r.extend(s.projectiles.iter().filter_map(|p|p.network_record(ctx,controller)));
        s.fires.network_records(ctx,controller,&mut r);
        r.retain(|r|r.valid());
        r
    });
    let todo=with_state(ctx,|s|{
        let state=&mut s.world_objects;
        state.elapsed+=frames;
        if state.elapsed<INTERVAL{return None;}
        state.elapsed=0.;
        // Retire prior accepted wire IDs before new poses; repeat once to
        // tolerate a missed message without pretending a remote ACK.
        if let Some((_,(id,_,_)))=state.sent.iter().find(|(k,_)|!records.iter().any(|r|r.identity.id==**k)){
            return Some((state.order.issue(),None,Some(*id)));
        }
        if records.is_empty(){return None;}
        state.cursor%=records.len();
        let r=records[state.cursor];state.cursor=state.cursor.wrapping_add(1);
        Some((state.order.issue(),Some(r),None))
    });
    let Some((serial,record,retire))=todo else{return;};
    if let Some(r)=record{
        let accepted=r.fragments().into_iter().enumerate().all(|(i,words)|network::send(ctx,&packet(serial,i as u8,words)));
        if accepted{
            if let Some(key)=r.source{crate::world_ledger::associate(ctx.actor_address(),key,r.identity.id,r.identity.generation,r.row,r.native_serial);}
            if with_state(ctx,|s|s.world_objects.sent.insert(r.identity.id,(r.identity,0,r.source)).is_none()){
                forge::log::prelude::info!("23605 R46 live object published controller={controller} id={} generation={} ground={} left={}",r.identity.id,r.identity.generation,r.ground,r.left);
            }
        }
    }else if let Some(id)=retire{
        if network::send(ctx,&packet(serial,6,[id.id,id.generation,0])){
            let closed=with_state(ctx,|s|{
                let state=&mut s.world_objects;
                if let Some((_,repeat,source))=state.sent.get_mut(&id.id){
                    *repeat=repeat.saturating_add(1);
                    if *repeat>=2{let source=*source;state.sent.remove(&id.id);return source;}
                }
                None
            });
            if let Some(key)=closed{crate::hde_local::close_event(ctx,key,0);}
        }
    }
}
pub fn receive(ctx:&MonsterContext<'_>,words:&Words){
    if words[0]&0xff00_0000!=TAG||ctx.locally_owned()||!quest(ctx){return;}
    let Some(controller)=ctx.network_controller()else{return;};
    let serial=words[0] as u16;let part=(words[0]>>16) as u8;
    let data=[words[1],words[2],words[3]];
    with_state(ctx,|s|{
        let state=&mut s.world_objects;
        state.authority(controller,false);
        if part==6{
            if data[0]==0||data[1]==0||data[2]!=0||state.generation.is_some_and(|g|g!=data[1]){return;}
            if state.order.accept(ctx,serial){
                // Drop superseded partial checkpoint; old fragments cannot
                // recreate an object after its authoritative retirement.
                if state.pending.as_ref().is_some_and(|p|serial.wrapping_sub(p.serial) as i16>=0){state.pending=None;}
                state.generation=Some(data[1]);
                if state.remote.remove(&data[0]).is_some(){forge::log::prelude::info!("23605 R46 object retired controller={controller} event={}",data[0]);}
            }
            return;
        }
        if part>5{return;}
        if let Some(p)=state.pending.as_ref(){
            if p.serial!=serial && serial.wrapping_sub(p.serial) as i16<=0{return;}
        }
        if state.pending.as_ref().is_none_or(|p|p.serial!=serial){
            state.pending=Some(Pending{serial,..Default::default()});
        }
        let p=state.pending.as_mut().unwrap();
        // Six fragments are emitted in the same game-thread call. A partial
        // object older than one normal pulse is no longer eligible. Retain
        // its serial as a tombstone until a genuinely newer batch arrives.
        if p.age>PULSE||p.poisoned{return;}
        let bit=1<<part;
        if p.mask&bit!=0&&p.parts[part as usize]!=data {p.poisoned=true;return;}
        p.parts[part as usize]=data;p.mask|=bit;
        if p.mask!=63{return;}
        let p=state.pending.take().unwrap();
        let Some(r)=Record::decode(controller,p.parts)else{return;};
        if state.generation.is_some_and(|g|g!=r.identity.generation){return;}
        if !state.order.accept(ctx,serial){return;}
        state.generation=Some(r.identity.generation);
        if state.remote.len()>=MAX_REMOTE&&!state.remote.contains_key(&r.identity.id){return;}
        if let Some(old)=state.remote.get(&r.identity.id){
            if old.record.ground!=r.ground||old.record.route!=r.route||old.record.row!=r.row||old.record.source!=r.source||old.record.native_serial.is_some_and(|old|r.native_serial.is_none_or(|new|old.0!=new.0||old.1!=0&&old.1!=new.1))||old.record.origin!=r.origin
                ||old.record.angles!=r.angles||r.pulse<old.record.pulse{return;}
        }
        // New checkpoint describes only currently alive state. Old pulses
        // are consumed; future pulses are visual-only and never open attacks.
        if !state.remote.contains_key(&r.identity.id){forge::log::prelude::info!("23605 R46 object checkpoint accepted controller={controller} id={} generation={} ground={} remaining={}",r.identity.id,r.identity.generation,r.ground,r.left);}
        if let Some(key)=r.source{crate::world_ledger::associate(ctx.actor_address(),key,r.identity.id,r.identity.generation,r.row,r.native_serial);}
        let emitted=state.remote.get(&r.identity.id).map_or(r.pulse,|old|old.last_emitted.max(r.pulse));
        let next=if r.ground{r.aux}else{0.};
        // Subtract known receiver assembly delay; do not reintroduce spent time.
        let left=r.left-p.age;
        let mut next=next-p.age;
        let mut pulse=r.pulse;
        if r.ground&&next<=0.{let skipped=(((-next)/PULSE) as u16).saturating_add(1);next+=f32::from(skipped)*PULSE;pulse=pulse.saturating_add(skipped);}
        if left>0.{state.remote.insert(r.identity.id,Remote{record:r,left,next,pulse,last_emitted:emitted.max(pulse),fresh:p.age});}else{state.remote.remove(&r.identity.id);}
    });
}
