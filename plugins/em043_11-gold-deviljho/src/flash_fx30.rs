use super::*;
use mhgu_sdk::{geometry::Angle,particle::{self,Anchor,Bank},sync::Shared};
static BANK:Bank=Bank::new(c"effect\\frontier_em155_flash\\particles",&[0,0,1,0]);
#[derive(Clone,Copy,PartialEq,Eq)]
struct Identity { actor:u32, attempt:NonZeroU64, area:u8, serial:u16 }
#[derive(Clone,Copy)]
struct Visual { id:Identity,units:[u32;5] }
static OWNERS:Shared<[Option<Visual>;2]>=Shared::new([None;2]);
static RELEASE_READY:Shared<bool>=Shared::new(false);
extern "C" fn released(unit:u32){
    OWNERS.with(|slots|for o in slots.iter_mut().flatten(){for u in &mut o.units {if *u==unit{*u=0}}});
}
pub(crate) fn retire_actor(actor:u32){
    let units=OWNERS.with(|slots|{
        let slot=slots.iter_mut().find(|o|o.is_some_and(|q|q.id.actor==actor))?;
        slot.take().map(|o|o.units)
    });
    if let Some(units)=units{for u in units{if u!=0{unsafe{particle::stop_unit(u)}}}}
}
pub(crate) fn retire(c:&MonsterContext<'_>){retire_actor(c.actor_address())}
// Confirmed scene teardown: GU owns release; do not dereference possibly retired handles.
pub(crate) fn forget_actor(actor:u32){OWNERS.with(|slots|for slot in slots{if slot.is_some_and(|o|o.id.actor==actor){*slot=None}})}
fn positions(matrix:&[f32;16],s:f32,phase:u16,age:u16)->Option<[[f32;3];5]>{
    if s<=0.||!s.is_finite()||matrix.iter().any(|v|!v.is_finite()){return None}
    let scale=2.5*s;
    let y=100.+20.*s;
    // 81B48116..30: X=30,Y=100+20*S,Z=15*S; 81FB49FA multiplies Z by visual scale.
    let z=15.*s*scale;
    let positions=core::array::from_fn(|n|{
        // 81FB4C44 +=2048, 81FB4C94 unsigned 65536/5, 81006034 rotates around Y.
        let theta=phase.wrapping_add(age.wrapping_mul(2048)).wrapping_add((n as u16)*13107);
        let(sin,cos)=Angle::from_units(theta).sin_cos();
        particle::transform_offset(matrix,[cos*30.+sin*z,y,cos*z-sin*30.])
    });
    positions.iter().flatten().all(|v|v.is_finite()).then_some(positions)
}
pub(crate) fn step(c:&MonsterContext<'_>){
    let actor=c.actor_address();
    let Some((serial,phase,remaining))=super::flash_visual_inputs30(c)else{retire_actor(actor);return};
    let Some(attempt)=admitted_attempt(c)else{retire_actor(actor);return};
    let id=Identity{actor,attempt,area:c.character().area(),serial};
    let s=c.character().scale()[2];
    let Some(m)=c.character().joint_transform(crate::species::joint(19))else{retire_actor(actor);return};
    let Some(pos)=positions(&m,s,phase,150-remaining)else{retire_actor(actor);return};
    if !RELEASE_READY.with(|r|*r){
        if !particle::observe_release(released){return}
        RELEASE_READY.with(|r|*r=true);
    }
    let old=OWNERS.with(|slots|slots.iter().flatten().find(|o|o.id.actor==actor).copied());
    if let Some(o)=old.filter(|o|o.id==id){
        if !source_clock_advanced(c){return}
        for (i,u) in o.units.into_iter().enumerate(){if u!=0{unsafe{particle::move_world_unit(u,pos[i])}}}
        return
    }
    retire_actor(actor);
    let admitted=OWNERS.with(|slots|{
        let Some(slot)=slots.iter_mut().find(|o|o.is_none())else{return false};
        *slot=Some(Visual{id,units:[0;5]});true
    });
    if !admitted{return}
    // Recovery of released/failed individual draw objects is not retried: original creation has five one-shot allocations.
    unsafe{BANK.preload()}
    for (i,position) in pos.into_iter().enumerate(){
        unsafe{BANK.emit_tracked(0,Anchor::ScaledWorld{position,angles:[0;3],scale:2.5*s},|unit|{
            OWNERS.with(|slots|if let Some(o)=slots.iter_mut().flatten().find(|o|o.id==id){o.units[i]=unit;})
        })}
    }
}
