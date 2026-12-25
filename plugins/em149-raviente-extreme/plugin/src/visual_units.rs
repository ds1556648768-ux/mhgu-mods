//! Actual FRT1 ownership for motion layers and persistent rock trails.
use alloc::vec::Vec;
use mhgu_sdk::{monster::context::MonsterContext,particle::{Anchor,Bank},scene::Scene,sync::Shared};
use crate::{ds_sdk::media::Units,fx};
struct Travel{origin:[f32;3],velocity:[f32;3],elapsed:f32,born:bool}
struct Live{owner:u32,units:Units,travel:Option<Travel>}
static LIVE:Shared<Vec<Live>>=Shared::new(Vec::new());
static WARNING:Bank=Bank::new(cr"effect\frontier_em149_warn\particles",&[0,0,1,0,1,0,1,0]);
pub unsafe fn preload(){unsafe{WARNING.preload();}}


pub fn active(ctx:&MonsterContext<'_>)->bool{
    matches!(Scene::current(),Some(Scene::Quest(q)) if q.number()==11055596)
        && Scene::active_area()==Some(ctx.character().area())
}
pub fn emit(owner:u32,route:usize,anchor:Anchor){
    if owner==0{return}
    // Never emit untracked when the release observer is unavailable.
    if let Some(units)=unsafe{Units::track_for(owner,|claim|
        fx::EFFECTS.emit_tracked(route,anchor,claim))}{
        LIVE.with(|live|live.push(Live{owner,units,travel:None}));
    }
}
pub fn prune(owner:u32){
    let dt=mhgu_sdk::combat::collision::scene_frames();
    LIVE.with(|live|live.retain_mut(|item|{
        if item.owner!=owner{return true}
        if !item.units.live(){return false}
        if let Some(t)=&mut item.travel{
            // Native 81FFAD3C advances once per source update and integrates
            // the velocity accumulated at construction. No animation seek.
            if core::mem::replace(&mut t.born,false){return true}
            if dt.is_finite()&&dt>0.{t.elapsed+=dt*0.5;}
            if t.elapsed>=100.{return false}
            let age=libm::floorf(t.elapsed);
            item.units.move_to(core::array::from_fn(|i|t.origin[i]+age*t.velocity[i]),[0;3]);
        }
        true
    }));
}
pub fn retire(owner:u32){
    if owner==0{return}
    // Same plugin namespace as rock/camera tracked emitters; id-checked and
    // idempotent even when Attacks subsequently drops its own handles.
    crate::ds_sdk::media::retire(owner);
    LIVE.with(|live|live.retain(|item|item.owner!=owner));
}

/// 81FE8E8E case13: exact two procedural source models. Model49 moves
/// toward the monster root, model18 stays at the same world anchor.
pub fn preview(ctx:&MonsterContext<'_>,position:[f32;3],factor:f32){
    if !active(ctx)||!position.iter().all(|v|v.is_finite())||!factor.is_finite(){return}
    let owner=ctx.actor_address(); let root=ctx.character().position();
    let d:[f32;3]=core::array::from_fn(|i|root[i]-position[i]);
    let len=libm::sqrtf(d.iter().map(|v|v*v).sum::<f32>());
    let mut velocity=if len>0.&&len.is_finite(){d.map(|v|v*18.75*factor/len)}else{[0.;3]};
    velocity[1]=0.;
    for (route,travel) in [(0,Some(Travel{origin:position,velocity,elapsed:0.,born:true})),(1,None)]{
        if let Some(units)=unsafe{Units::track_for(owner,|claim|
            WARNING.emit_tracked(route,Anchor::World(position,0),claim))}{
            LIVE.with(|live|live.push(Live{owner,units,travel}));
        }
    }
}
/// Source 81B6CA5E / 81B6CDE0 / 81B6D154. Projected and elevated
/// origins are independent from the later hit coordinate. Bone sampling
/// takes place only at each original marker's event frame.
pub fn preview_burst(ctx:&MonsterContext<'_>,mot:u16,joint_a:u16,joint_b:u16,dist_a:f32,dist_b:f32){
    let ch=ctx.character();
    // GU 181D94 raises its own ray origin by 10000. Query the actual bone, as native floor_at does, not the FZ ray-origin sentinel.
    let ground=|p:[f32;3]|ch.floor_at(p).filter(|y|y.is_finite()).map(|y|[p[0],y,p[2]]);
    let above=|mut p:[f32;3]|{p[1]+=1000.;p};
    let a=ch.joint_position(joint_a);let b=ch.joint_position(joint_b);
    if mot==76{
        if let Some(p)=a{preview(ctx,above(p),dist_a/1500.);if let Some(p)=ground(above(p)){preview(ctx,p,dist_a/1500.);}}
        if let Some(p)=b.and_then(ground){preview(ctx,p,dist_b/1500.);}
    }else{
        if let Some(p)=a.and_then(ground){preview(ctx,p,dist_a/1500.);if mot!=25{preview(ctx,above(p),dist_a/3000.);}}
        if let Some(p)=b.and_then(ground){preview(ctx,p,dist_b/1500.);if mot==25{preview(ctx,above(p),dist_b/3000.);}}
    }
}
