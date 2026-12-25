//! Class 58 row 52 drawing only. Source 81E58522 and 81E58B04.
//! CRM1 is supplied by the installed shared renderer. No second drawing hook.
use crate::ds_sdk::media::Units;
use core::sync::atomic::{AtomicU32,Ordering};
static NEXT:AtomicU32=AtomicU32::new(1);
fn epoch()->u32{loop{let id=NEXT.fetch_add(1,Ordering::Relaxed);if id!=0{return id}}}
use mhgu_sdk::{hunter::Hunter,monster::context::MonsterContext,particle::{Anchor,Bank},service};

static BANK:Bank=Bank::new(cr"effect\frontier_camabs_em149\particles",&[0,0,1,0]);
const MODEL:&[u8]=br"effect\frontier_camabs_em149\m84";
pub fn preload(){unsafe{BANK.preload();}}

// camera_relative.rs (T156 SDK). The build SDK predates this optional service.
#[repr(C)]
struct Sample {path:[u8;40],owner:u32,epoch:u32,rgba:u32,uv:[f32;2]}
#[repr(C)]
struct Api {set:extern "C" fn(&Sample)->bool,clear:extern "C" fn(&Sample)}
fn api()->Option<&'static Api>{
    unsafe {service::find_on_game_thread(c"mhfz::CameraRelativeModelV1",u32::from_le_bytes(*b"CRM1"))}
}

pub struct Overlay {
    sample:Sample,
    age:u16,
    opacity:f32,
    units:Option<Units>,
}
impl Overlay {
    pub fn start(ctx:&MonsterContext<'_>)->Option<Self>{
        if !crate::visual_units::active(ctx){return None}
        // CRM1 compares (path, owner, epoch); a fresh controller must never
        // share a previous controller's clear token, even on the same em149.
        let epoch=epoch();
        let mut path=[0;40];
        path[..MODEL.len()].copy_from_slice(MODEL);
        Some(Self{sample:Sample{path,owner:ctx.actor_address(),epoch,rgba:0,uv:[0.;2]},
            age:0,opacity:0.,units:None})
    }

    pub fn advance(&mut self,ctx:&MonsterContext<'_>,steps:u32)->bool {
        if self.sample.owner!=ctx.actor_address() || !crate::visual_units::active(ctx){return false}
        let Some(h)= (unsafe{Hunter::local()}) else{return false};
        if h.area()!=ctx.character().area() || !h.in_displayed_area(){return false}
        let p=h.character().position();
        let origin=ctx.character().position();
        let dx=p[0]-origin[0];
        let dz=p[2]-origin[2];
        let ratio=(libm::sqrtf(dx*dx+dz*dz)/4000.).min(1.);
        let target=if ratio<0.4 {0.2}else{ratio};
        for _ in 0..steps {
            self.age+=1;
            if self.age<=256 {self.opacity=(self.opacity+0.1).min(target);}
            else {self.opacity-=0.05;if self.opacity<0.{return false}}
        }
        if self.age==0 {return true}
        let Some(api)=api() else{return true};
        // 827645DC: FFFF5E1E -> FFFF1E1E -> FFFF5E1E, source ARGB to GU RGBA.
        let t=self.age;
        let green=if t%120<60 {94-64*(t%60)/60}else{30+64*(t%60)/60};
        self.sample.rgba=u32::from_le_bytes([255,green as u8,30,(255.*self.opacity) as u8]);
        self.sample.uv=[f32::from(t%1000)*0.001,f32::from(t%800)*0.001];
        // A renderer declining this sample must not end the row 52 timer.
        if !(api.set)(&self.sample){self.units=None;return true}
        if !self.units.as_ref().is_some_and(Units::live) && self.opacity>0. {
            let anchor=Anchor::World(p,0);
            // 81E58CE2 and 81E58CEA submit the same object twice.
            self.units=unsafe{Units::track_for(self.sample.owner,|claim|{
                for _ in 0..2 {BANK.emit_tracked(0,anchor,&mut *claim);}
            })};
        }
        true
    }
}
impl Drop for Overlay {
    fn drop(&mut self){
        // Stop the child first, then retire only our exact renderer token.
        self.units=None;
        if let Some(api)=api(){(api.clear)(&self.sample);}
    }
}
