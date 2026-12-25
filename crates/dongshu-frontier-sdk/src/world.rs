//! Actor-owned shots and a union exposure clock for persistent hazards.
use mhgu_sdk::monster::{context::MonsterContext,world::WorldAttack};
use super::runtime::{get,Shot};
pub fn spawn_world_attack(ctx:&mut MonsterContext,a:&WorldAttack)->Option<u32>{
    spawn_world_attack_with_pitch(ctx,a,0)
}
pub fn spawn_world_attack_with_pitch(ctx:&mut MonsterContext,a:&WorldAttack,pitch:u16)->Option<u32>{
    let id=(get()?.spawn)(super::runtime::Actor::new(ctx),a,pitch);
    (id!=0).then_some(id)
}
pub fn cancel_world_attack(ctx:&MonsterContext,id:u32){if let Some(a)=get(){(a.cancel)(super::runtime::Actor::new(ctx),id)}}
pub fn sustain_world_attack(ctx:&MonsterContext,id:u32,p:[f32;3]){if let Some(a)=get(){(a.keep)(super::runtime::Actor::new(ctx),id,&p,false);}}
pub fn sustain_world_attack_swept(ctx:&MonsterContext,id:u32,p:[f32;3])->bool{
    get().is_some_and(|a|(a.keep)(super::runtime::Actor::new(ctx),id,&p,true))
}
pub struct Shots<const N:usize> { live:[Option<Shot>;N], elapsed:f32 }
impl<const N:usize> Shots<N>{
    pub const fn new()->Self{Self{live:[None;N],elapsed:0.}}
    pub fn launch(&mut self,ctx:&mut MonsterContext<'_>,row:&WorldAttack,life:u32,speed:f32,multiplier:f32)->bool{
        if life==0 || !speed.is_finite() || !multiplier.is_finite(){return false}
        let Some(slot)=self.live.iter_mut().find(|s|s.is_none()) else{return false};
        let Some(id)=spawn_world_attack(ctx,row) else{return false};
        *slot=Some(Shot{id,at:row.position,yaw:row.yaw,life,speed,multiplier});true
    }
    /// One source step per two GU frames. Individual shot lifetime is in source steps.
    pub fn tick(&mut self,ctx:&MonsterContext<'_>,dt:f32){
        let Some(api)=get() else{return};
        let steps=(api.steps)(&mut self.elapsed,dt);
        if steps==0{return}
        for slot in &mut self.live{
            if let Some(s)=slot{
                (api.step)(super::runtime::Actor::new(ctx),s,steps);
                if s.id==0{*slot=None}
            }
        }
    }
    pub fn close(&mut self,ctx:&MonsterContext<'_>){
        for slot in &mut self.live{if let Some(s)=slot.take(){cancel_world_attack(ctx,s.id)}}
        self.elapsed=0.;
    }
}
pub fn linear_distance(ticks:f32,speed:f32,acceleration:f32)->f32{
    get().map_or(0.,|a|(a.distance)(ticks,speed,acceleration))
}
pub fn cylinder(at:[f32;3],p:[f32;3],radius:f32,height:f32)->bool{
    get().is_some_and(|a|(a.inside)(&at,&p,radius,height))
}
#[derive(Default)]
pub struct Exposure(f32);
impl Exposure{
    /// Sample coverage before aging. The longest overlap is billed once per hunter.
    pub fn advance<T>(&mut self,patches:&mut alloc::vec::Vec<T>,dt:f32,period:f32,
        mut covered:impl FnMut(&T)->f32,mut age:impl FnMut(&mut T,f32)->bool)->i32{
        if !dt.is_finite() || dt<=0. || !period.is_finite() || period<=0.{return 0}
        let mut span=0_f32;
        patches.retain_mut(|p|{span=span.max(covered(p).min(dt));age(p,dt)});
        get().map_or(0,|a|(a.exposure)(&mut self.0,span,period,patches.is_empty()))
    }
}
extern crate alloc;
