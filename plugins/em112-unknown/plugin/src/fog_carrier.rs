//! Original 999:6 controller owns a real, decoded FMOD carrier. No extra draw hook.
use core::sync::atomic::{AtomicBool,Ordering};
use mhgu_sdk::{monster::context::MonsterContext,particle::{self,Bank,Anchor},sync::Shared};
use mhfz_sdk::effects::camera_relative::{self,Sample};
static BANK:Bank=Bank::new(c"effect\\frontier_camabs_em112\\particles",&[0,0,1,0]);
const MODEL:&[u8]=b"effect\\frontier_camabs_em112\\m113";
#[derive(Clone,Copy)]
struct Carrier {sample:Sample,unit:u32}
static CURRENT:Shared<Option<Carrier>>=Shared::new(None);
static OBSERVER:AtomicBool=AtomicBool::new(false);
extern "C" fn released(unit:u32){
    CURRENT.with(|slot|if let Some(c)=slot.as_mut(){if c.unit==unit {c.unit=0;}});
}
pub fn preload(){unsafe{BANK.preload();}}
pub fn retire(owner:u32){
    let old=CURRENT.with(|slot|if slot.is_some_and(|c|c.sample.owner==owner){slot.take()}else{None});
    if let Some(old)=old {
        camera_relative::retire(&old.sample);
        // Remove ownership first: native stop can synchronously release.
        if old.unit!=0 { unsafe{particle::stop_unit(old.unit);} }
    }
}
pub fn advance(ctx:&MonsterContext<'_>){
    let owner=ctx.actor_address();
    let Some(epoch)=crate::world_receipt::owner_epoch(owner) else{retire(owner);return;};
    let Some(tick)=camera_relative::source_tick() else{retire(owner);return;};
    let Some(draw)=crate::dark_glide::fog_draw_state(ctx,tick) else{retire(owner);return;};
    if !crate::battle_visible(ctx)||ctx.health().0==0||draw.model_record!=113||draw.camera_local_z != -280. {
        retire(owner);return;
    }
    // Original alpha is zero before the first state1 tick and on the last
    // visible fade sample. Do not request a new carrier with no visible value.
    if draw.rgba[3]==0 {retire(owner);return;}
    if !OBSERVER.load(Ordering::Acquire) {
        if !particle::observe_release(released){return;}
        OBSERVER.store(true,Ordering::Release);
    }
    let mut path=[0u8;40];path[..MODEL.len()].copy_from_slice(MODEL);
    let sample=Sample{path,owner,epoch,rgba:u32::from_le_bytes(draw.rgba),uv:draw.uv};
    // Real shared renderer admission and native owner epoch, no fall back.
    if !camera_relative::update(&sample) {retire(owner);return;}
    let need=CURRENT.with(|slot|match slot{
        Some(c) if c.sample.owner==owner&&c.sample.epoch==epoch=>{c.sample=sample;c.unit==0}
        None=>{*slot=Some(Carrier{sample,unit:0});true}
        _=>false,
    });
    if !need{return;}
    if unsafe{BANK.resource()}==0{preload();return;}
    // This carrier's world anchor is only the native allocation input.
    // CRM1 overwrites the actual submitted pose with the native render camera.
    let anchor=Anchor::World(ctx.character().position(),ctx.yaw());
    unsafe{BANK.emit_tracked(0,anchor,|unit|{
        CURRENT.with(|slot|if let Some(c)=slot.as_mut(){
            if c.sample.owner==owner&&c.sample.epoch==epoch {c.unit=unit;}
        });
        forge::log::prelude::info!("23605 R36 999:6 real carrier admitted owner={owner:x} epoch={epoch} unit={unit:x}");
    });}
}
