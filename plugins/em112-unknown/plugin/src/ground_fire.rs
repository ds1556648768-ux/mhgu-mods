//! World-owned children of the original class66 row 8 floor contact.
use crate::{particle, port, with_state};
use alloc::vec::Vec;
use mhgu_sdk::{geometry::Angle,monster::{context::MonsterContext,world::WorldAttack},particle::Anchor};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode { Normal, Radial, Steep }

const fn turn(degrees: u32) -> u16 { ((degrees * 65536 + 180)/360) as u16 }
// Original class66 is updated at 30 Hz, while GU submits 60 Hz frames.
const fn frames(ticks: u32) -> f32 { (2*ticks) as f32 }
const PULSE: f32 = frames(12);

#[derive(Default)]
pub struct Fires {
    centers:Vec<Center>,
    patches:Vec<Patch>,
    last_pose:Option<(u16,f32)>,
}
struct Center { point:[f32;3], yaw:u16, age:f32, source:Option<crate::world_ledger::SourceKey> }
struct Patch {
    point:[f32;3], yaw:u16, id:Option<u32>, left:f32, next_fx:f32, special:bool,
    network_id:Option<crate::world_objects::Identity>, pulse:u16,source:Option<crate::world_ledger::SourceKey>,
}

fn emit(route:usize, p:[f32;3], yaw:u16) {
    unsafe { particle::burst(route,Anchor::World(p,yaw)); }
}
fn world(ctx:&mut MonsterContext<'_>, row:u16, position:[f32;3], yaw:u16, scale:f32,key:Option<crate::world_ledger::SourceKey>,window:u32)->Option<u32> {
    crate::hde_events::spawn(ctx,&WorldAttack{row,position,yaw,scale,delay:0.,elapsed:0.,damage_flags:0},key,window)
}
fn offset(point:[f32;3], yaw:u16, d:f32)->[f32;3] {
    let (s,c)=Angle::from_units(yaw).sin_cos();
    [point[0]+d*s,point[1],point[2]+d*c]
}
fn patch(ctx:&mut MonsterContext<'_>,point:[f32;3],yaw:u16,ticks:u32,special:bool,source:Option<crate::world_ledger::SourceKey>)->Patch {
    // One native contact/serial for the full fire object. The period only
    // spawns particles; the engine handles accepted contacts and blocking.
    let id=crate::world_ledger::spawn(ctx,&WorldAttack{row:port::ATTACK_CLASS66_ROW17.0,position:point,yaw,scale:1.,delay:0.,elapsed:0.,damage_flags:0},0,source);
    emit(port::FX_132_9,point,yaw);
    let network_id=if id.is_some(){crate::world_objects::born(ctx)}else{None};
    Patch{point,yaw,id,left:frames(ticks),next_fx:PULSE,special,network_id,pulse:1,source}
}
pub fn ignite(ctx:&mut MonsterContext<'_>,point:[f32;3],yaw:u16,mode:Mode,source:Option<crate::world_ledger::SourceKey>) {
    let late=with_state(ctx,|s|s.phase>=5);
    let id=world(ctx,port::ATTACK_CLASS66_ROW9.0,point,yaw,if late{1.25}else{1.},source,9);
    emit(if late{port::FX_132_13}else{port::FX_132_0},point,yaw);
    crate::play_visible_monster_at(ctx,61,point);
    // Source 81DCB05C scales UNKNOWN's own class7 row1 sphere after
    // source phase >= 4 (GU stage >= 5), independently of row9.
    let shock_scale = if late { 1.25 } else { 1. };
    world(ctx,port::ATTACK_CLASS7_ROW1.0,point,ctx.yaw(),shock_scale,source,7);
    let mut pending=Vec::new();
    match mode {
        Mode::Normal=>{},
        Mode::Radial=>for n in 0..5 {
            let heading=turn(36+72*n);
            pending.push(patch(ctx,offset(point,heading,600.),heading,150,false,source.map(|k|k.child((n+1) as u8))));
        },
        Mode::Steep=>{
            pending.push(patch(ctx,point,yaw,150,true,source.map(|k|k.child(1))));
            for n in 0..3 {
                let heading=turn(120*n);
                pending.push(patch(ctx,offset(point,heading,300.),heading,150,false,source.map(|k|k.child((n+2) as u8))));
            }
        },
    }
    forge::log::prelude::info!("23605 R12 floor impact row9={id:?} mode={mode:?} point={point:?} early_patches={}",pending.len());
    with_state(ctx,|s|{
        if mode!=Mode::Steep {s.fires.centers.push(Center{point,yaw,age:0.,source});}
        s.fires.patches.append(&mut pending);
    });
}

pub fn clear(ctx:&MonsterContext<'_>) {
    let fires=with_state(ctx,|s|core::mem::take(&mut s.fires));
    for patch in fires.patches {
        if let Some(id)=patch.id {crate::world_ledger::release(ctx,id);crate::hde_local::retire(ctx,id);}
    }
}
pub fn tick(ctx:&mut MonsterContext<'_>,clip:Option<u16>,sample:f32,dt:f32) {
    let mut fires=with_state(ctx,|s|core::mem::take(&mut s.fires));
    let prior=fires.last_pose;
    if let Some(c)=clip && sample.is_finite(){fires.last_pose=Some((c,sample));}
    else {fires.last_pose=None;}
    let crosses=|expected, at|{
        if clip!=Some(expected)|| !sample.is_finite() || sample<at {return false;}
        prior.is_none_or(|(c,t)|c!=expected||t<at||t>sample)
    };
    let stop156=crosses(156,60.);
    let stop92=crosses(92,114.);
    let dt=dt.max(0.);
    fires.patches.retain_mut(|p|{
        if stop156 || stop92 {
            if stop92 && p.special {
                let yaw=ctx.yaw();
                let at=offset(p.point,yaw,300.);
                let _=world(ctx,port::ATTACK_CLASS66_ROW18.0,at,yaw,1.,p.source,18);
                emit(port::FX_132_10,p.point,yaw);
                crate::play_visible_monster_at(ctx,37,p.point);
                crate::play_visible_monster_at(ctx,60,at);
            }
            if let Some(id)=p.id {crate::world_ledger::release(ctx,id);crate::hde_local::retire(ctx,id);}
            return false;
        }
        let advance=dt.min(p.left);
        p.next_fx-=advance;
        p.left-=dt;
        if p.left<=0. {
            if let Some(id)=p.id {crate::world_ledger::release(ctx,id);crate::hde_local::retire(ctx,id);}
            return false;
        }
        while p.next_fx<=0. {
            emit(port::FX_132_9,p.point,p.yaw);
            p.next_fx+=PULSE;
            p.pulse=p.pulse.saturating_add(1);
        }
        true
    });
    let patches=&mut fires.patches;
    fires.centers.retain_mut(|c|{
        c.age+=dt;
        if c.age<frames(12) {return true;}
        patches.push(patch(ctx,c.point,c.yaw,60,false,c.source.map(|k|k.child(6))));
        false
    });
    with_state(ctx,|s|s.fires=fires);
}


impl Fires {
    pub fn no_local_patches(&self)->bool{self.patches.is_empty()}
    pub fn network_records(&self,ctx:&MonsterContext,controller:u8,out:&mut Vec<crate::world_objects::Record>){
        for p in &self.patches{
            let Some(id)=p.network_id.filter(|i|i.controller==controller)else{continue;};
            let Some(handle)=p.id else{continue};
            let receipt=p.source.and_then(|k|crate::hde_local::host_sample(ctx,k,port::ATTACK_CLASS66_ROW17.0,handle)).filter(|(_,pnt,_)|*pnt==p.point);
            out.push(crate::world_objects::Record{identity:id,ground:true,route:port::FX_132_9,row:port::ATTACK_CLASS66_ROW17.0,source:p.source,native_serial:receipt.map(|(s,_,_)|(s,p.source.and_then(|k|crate::world_ledger::native_contact(ctx.actor_address(),k,port::ATTACK_CLASS66_ROW17.0)).filter(|(n,_)|*n==s).map_or(0,|(_,g)|g))),
                origin:p.point,position:p.point,native_left:receipt.map_or(0.,|(_,_,l)|l),angles:[0,p.yaw,0],left:p.left,aux:p.next_fx,pulse:p.pulse});
        }
    }
}

pub(super) fn retire_collision(ctx:&MonsterContext){
 let mut fires=with_state(ctx,|s|core::mem::take(&mut s.fires));
 for patch in &mut fires.patches{if let Some(id)=patch.id.take(){crate::world_ledger::release(ctx,id);crate::hde_local::retire(ctx,id);}patch.network_id=None;}
 with_state(ctx,|s|s.fires=fires);
}
