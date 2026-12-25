use alloc::collections::BTreeMap;
use mhgu_sdk::{hunter::party::Roster,monster::{context::MonsterContext,hit::HunterHit,world::WorldAttack},sync::Shared};
use crate::{fhr::{self,Life},native_hit_receipt as native,with_state};

/// Exact identity of an actually admitted action and its scheduled shell.
/// Controller is authenticated by native MRS1 sender; never guessed as hunter slot.
#[derive(Clone,Copy,Debug,PartialEq,Eq,PartialOrd,Ord)]
pub struct SourceKey(pub [u32;3]);
impl SourceKey {
    pub fn child(self,child:u8)->Self{let mut x=self.0;x[1]=(x[1]&!0xff)|u32::from(child);Self(x)}
}
pub fn key(ctx:&MonsterContext<'_>,clip:u16,ordinal:usize)->Option<SourceKey>{
    build_key(ctx,clip,ordinal,true)
}
// Motion checkpoints keep the actual originally admitted action receipt even
// after native controller changes. World launch identities stay strict.
pub fn marker_key(ctx:&MonsterContext<'_>,clip:u16,row:u16)->Option<SourceKey>{
    let mut k=build_key(ctx,clip,255,true)?;
    k.0[1]=(k.0[1]&!255)|u32::from(u8::try_from(row).ok()?);Some(k)
}
pub fn motion_key(ctx:&MonsterContext<'_>,clip:u16)->Option<SourceKey>{
    build_key(ctx,clip,0,false)
}
fn build_key(ctx:&MonsterContext<'_>,clip:u16,ordinal:usize,strict:bool)->Option<SourceKey>{
    let ordinal=u8::try_from(ordinal).ok()?;
    let controller=ctx.network_controller()?;
    let (receipt,origin,segment,loop_index)=with_state(ctx,|s|{
        let (receipt,origin)=s.stream.motion_receipt(ctx.current_action())?;
        if strict&&origin!=controller{return None;}
        let (segment,loop_index)=s.playback.source_segment(clip)?;
        Some((receipt,origin,segment,loop_index))
    })?;
    let a=ctx.current_action();let clip=u8::try_from(clip).ok()?;
    Some(SourceKey([u32::from(receipt)<<16|u32::from(ctx.action_seed()),
        u32::from(segment)<<24|u32::from(loop_index)<<16|u32::from(ordinal)<<8,
        u32::from(clip)|u32::from(origin)<<8|u32::from(a.group)<<16|u32::from(a.slot)<<24]))
}
#[derive(Clone,Copy)]
struct Native {raw:u32,serial:u16,row:u16,key:SourceKey,handle:u32,generation:Option<u32>,active:bool}
struct Pending{row:u16,hde:u32,key:SourceKey,seen:Option<(u32,u16)>,ambiguous:bool}
#[derive(Default)]
struct Owner{
    pending:Option<Pending>,live:BTreeMap<u32,Native>,
    aliases:BTreeMap<SourceKey,(u32,u32,u16)>,
    // Keep real outcomes scoped to the actual local hunter Life, not slot.
    settled:BTreeMap<(SourceKey,u32,u32,u32),Settlement>,
}
#[derive(Clone,Copy)]
struct Settlement{serial:u16,generation:u32,result:u32,flags:u32,hp_before:i16,hp_after:i16}
static LEDGER:Shared<BTreeMap<u32,Owner>>=Shared::new(BTreeMap::new());
pub fn initialize(owner:u32){
    LEDGER.with(|m|{m.entry(owner).or_default();});
    if let Some(api)=fhr::api(){(api.subscribe)(init);}
}
pub fn retire(owner:u32){LEDGER.with(|m|{m.remove(&owner);});}
extern "C" fn init(e:&fhr::Event){
    if e.phase!=fhr::INIT||e.raw==0{return;}
    LEDGER.with(|m|{
        // Engine pointers are identity tokens only; never dereference later.
        for s in m.values_mut(){s.live.remove(&e.raw);}
        let Some(p)=m.get_mut(&e.owner).and_then(|o|o.pending.as_mut())else{return;};
        if e.hde!=p.hde||e.hts==0{return;}
        let Ok(serial)=u16::try_from(e.serial)else{return;};
        if p.seen.is_some(){p.ambiguous=true;}else{p.seen=Some((e.raw,serial));}
    });
}
fn life_for(ctx:&MonsterContext<'_>,hunter:Option<u32>)->Option<Life>{
    let bus=crate::world_receipt::world_life()?;
    let roster=unsafe{Roster::current()}?;
    roster.iter().filter(|m|m.role.controlled()&&m.generation!=0&&m.current()
        &&hunter.is_none_or(|wanted|wanted==m.actor)).find_map(|m|{
        let h=unsafe{m.hunter()}.filter(|h|h.is_quest()&&unsafe{h.is_alive()}&&h.area()==ctx.character().area())?;
        let l=(bus.current)(h.actor_address());
        (l.hunter==m.actor&&l.quest!=0&&l.actor!=0).then_some(l)
    })
}
/// Only wrap original class1 create calls. No new damage creation or hook.
pub fn spawn(ctx:&mut MonsterContext<'_>,attack:&WorldAttack,pitch:u16,key:Option<SourceKey>)->Option<u32>{
    if !ctx.locally_owned(){crate::hde_local::pending_world(ctx,attack.row,pitch,attack.elapsed,key);return None;}
    let owner=ctx.actor_address();
    let watch=key.and_then(|key|{
        let life=life_for(ctx,None)?;
        let epoch=crate::world_receipt::owner_epoch(owner)?;
        let lookup:unsafe extern "C" fn(u32,u32)->u32=unsafe{core::mem::transmute((forge::mem::text_addr()+0x70ffc) as usize)};
        let hde=unsafe{lookup(owner,u32::from(attack.row))};
        if hde==0||!(native::api()?.watch)(life.quest,owner,epoch,u32::from(attack.row),report){return None;}
        initialize(owner);
        Some(Pending{row:attack.row,hde,key,seen:None,ambiguous:false})
    });
    let scoped=watch.is_some();
    if scoped{LEDGER.with(|m|{if let Some(o)=m.get_mut(&owner){o.pending=watch;}});}
    let id=ctx.spawn_world_attack_with_pitch(attack,pitch).filter(|id|{
        if crate::hde_local::admit_native(ctx,*id,key,0,attack.row){true}else{crate::hde_local::retire(ctx,*id);false}
    });
    if scoped{
        LEDGER.with(|m|{
            let Some(o)=m.get_mut(&owner)else{return;};
            let Some(p)=o.pending.take()else{return;};
            let Some(handle)=id else{return;};
            let Some((raw,serial))=p.seen.filter(|_|!p.ambiguous)else{return;};
            o.live.insert(raw,Native{raw,serial,row:p.row,key:p.key,handle,generation:None,active:true});
            forge::log::prelude::info!("23605 R47 class1 native INIT bound owner={owner:x} row={} serial={serial} raw={raw:x} handle={handle} source={:?}",p.row,p.key);
        });
    }
    id
}
pub fn release(ctx:&MonsterContext<'_>,handle:u32){
    LEDGER.with(|m|if let Some(o)=m.get_mut(&ctx.actor_address()){for v in o.live.values_mut().filter(|v|v.handle==handle){v.active=false;}});
}
pub fn capture(ctx:&MonsterContext<'_>,hit:&HunterHit<'_>)->bool{
    let serial=hit.hit_serial();
    let valid=LEDGER.with(|m|{
        let Some(o)=m.get(&ctx.actor_address())else{return false;};
        o.live.values().filter(|v|v.serial==serial).take(2).count()==1
    });
    if !valid{return false;}
    let Some(life)=life_for(ctx,Some(hit.hunter().actor_address()))else{return false;};
    native::capture(life,ctx,hit)
}
pub fn native_contact(owner:u32,key:SourceKey,row:u16)->Option<(u16,u32)>{
    LEDGER.with(|m|{
        let mut matches=m.get(&owner)?.live.values().filter(|n|n.active&&n.key==key&&n.row==row);
        let n=matches.next()?;
        matches.next().is_none().then_some((n.serial,n.generation.unwrap_or(0)))
    })
}
pub fn associate(owner:u32,key:SourceKey,event:u32,epoch:u32,row:u16,source_native:Option<(u16,u32)>){
    LEDGER.with(|m|if let Some(o)=m.get_mut(&owner){
        if o.aliases.get(&key).is_some_and(|v|*v!=(event,epoch,row)){return;}
        if o.aliases.insert(key,(event,epoch,row)).is_none(){
            if let Some(n)=o.live.values().find(|n|n.key==key&&n.row==row){
                forge::log::prelude::info!("23605 R47 owner event={event} epoch={epoch} matched local class1 row={row} source_native={source_native:?} local_native_serial={}",n.serial);
            }
        }
    });
}
extern "C" fn report(r:&native::Report){
    if r.attack_generation==0||r.life.actor==0||r.life.quest==0{return;}
    LEDGER.with(|m|{
        let Some(o)=m.get_mut(&r.owner)else{return;};
        let mut hits=o.live.values_mut().filter(|v|u32::from(v.serial)==r.serial&&u32::from(v.row)==r.row);
        let Some(n)=hits.next()else{return;};if hits.next().is_some(){return;}
        if n.generation.is_some_and(|g|g!=r.attack_generation)||crate::world_receipt::owner_epoch(r.owner)!=Some(r.owner_epoch){return;}
        n.generation=Some(r.attack_generation);
        let id=(n.key,r.life.quest,r.life.actor,r.life.hunter);
        let evidence=Settlement{serial:n.serial,generation:r.attack_generation,result:r.native_result,flags:r.flags,hp_before:r.hp_before,hp_after:r.hp_after};
        if let Some(prior)=o.settled.get(&id){
            if prior.serial!=evidence.serial||prior.generation!=evidence.generation{
                forge::log::prelude::info!("23605 R47 different native settlement on same observed source/life; no late contact authorized prior={} now={}",prior.serial,evidence.serial);
            }
            return;
        }
        o.settled.insert(id,evidence);
        let alias=o.aliases.get(&n.key).copied();
        forge::log::prelude::info!("23605 R47 FNH1 real class1 settlement source={:?} alias={alias:?} row={} serial={} attack_gen={} life={}:{} hunter={:x} flags={} result={} hp={}->{}",
            n.key,r.row,evidence.serial,evidence.generation,r.life.quest,r.life.actor,r.life.hunter,evidence.flags,evidence.result,evidence.hp_before,evidence.hp_after);
    });
}
