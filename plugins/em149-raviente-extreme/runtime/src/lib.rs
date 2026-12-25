#![no_std]
use mhgu_sdk::monster::{context::MonsterContext,world::{CollisionResource,DynamicCollisionHandle,DynamicCollisionKind}};
pub mod actor { include!("../../R01/actor/em149_00.bindings.rs"); }
include!("../../R01/actor/back.rs");

pub const BODY_ORIGIN:[f32;3]=[105.,0.,-238.];
pub const END_ORIGIN:[f32;3]=[0.,300.,0.];

fn standing(mot:u16,frame:f32,bone:u8,running:bool)->bool {
    let reached=|limit| running && frame>=limit;
    match mot {
        30|31=>true,
        1..=11|24|25|32..=34|48|49|60|61|64|67|74|77|79=>!(7..=10).contains(&bone),
        71=>reached(1344.),
        72=>reached(856.),
        76=>!reached(1310.),
        20 if !reached(200.)=>!(7..=10).contains(&bone),
        20 if !reached(410.)=>matches!(bone,4|5)||bone>25,
        20 if !reached(820.)=>bone>25+(((frame-410.)/10.) as u8).min(40),
        _=>false
    }
}

/// One instance per actor generation, including on replicas.
pub struct Back {
    owner:u32,
    handles:[Option<DynamicCollisionHandle>;34],
}
impl Back {
    pub const EMPTY:Self=Self{owner:0,handles:[None;34]};
    /// # Safety
    /// Call on GU's game thread after mounting the actor archive.
    pub unsafe fn preload(){
        for (_,res) in &BACK {unsafe{res.preload()};}
    }
    pub fn teardown(&mut self){
        for slot in &mut self.handles {if let Some(h)=slot.take(){h.unregister()}}
        self.owner=0;
    }
    /// Call after the pose update. Supply the source action and mode from the synced encounter.
    /// Returns (requested, active) for in-game capacity checks.
    pub fn update(&mut self,ctx:&MonsterContext<'_>,mode:u8,action:(u8,u8),running:bool,finished:bool)->(u8,u8){
        if self.owner!=ctx.actor_address() || finished {self.teardown();}
        if finished {return (0,0)}
        self.owner=ctx.actor_address();
        let ch=ctx.character();
        let frame=ch.motion_frame().frame;
        let mot=ch.packed_motion();
        let open=mode==1 || (action==(4,21) && !(running && frame>=24.));
        let mut requested=0;
        let mut active=0;
        for ((bone,res),slot) in BACK.iter().zip(&mut self.handles){
            if let Some(h)=*slot && !h.is_live_in(ch.area()){h.unregister();*slot=None;}
            if open && standing(mot,frame,*bone,running) {
                requested+=1;
                if let Some(matrix)=ch.joint_transform(u16::from(*bone)){
                    if slot.is_none(){*slot=res.register(ctx,DynamicCollisionKind::Ground);}
                    if let Some(h)=*slot{
                        h.set_enabled(true);
                        if h.set_matrix(&matrix,0){active+=1;continue}
                    }
                }
            }
            if let Some(h)=*slot {h.set_enabled(false);}
        }
        (requested,active)
    }
}
