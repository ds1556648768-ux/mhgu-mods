//! T157 local adapter. No hook, no synthetic key, no extra archive request.
use core::ffi::CStr;
use mhgu_sdk::archive::{self,Route};
use em043_11_source_bindings::pair_spawn_host::predation;
const TARGET:&CStr=c"arc\\enemy\\em043_11";
/// Call in bind, before DS_PORT.register, only for a complete formal definition.
pub fn bind()->bool {
    let route=Route{namespace:c"em043_11",archive:TARGET,dependency:Some(predation::DONOR)};
    archive::root::bind(route)
}
/// Observe at formal_spawn, outside registration/loader locks, after base actor
/// init. This deliberately cannot fetch a missing archive or turn a key into a hit.
/// A false result is not permission to synthesize a tail or a capture event.
fn observe()->Option<core::num::NonZeroU32>{
    // CommonLarge normal combat requires only its own source-converted
    // resources. Do not make a live capture/optional animation or absent
    // tail-donor member a prerequisite for ordinary source execution.
    #[cfg(feature="common-large")]
    let slots=&[
        mhgu_sdk::monster::species::ResourceSlot::Model,
        mhgu_sdk::monster::species::ResourceSlot::Motion1,
        mhgu_sdk::monster::species::ResourceSlot::Attack,
        mhgu_sdk::monster::species::ResourceSlot::HitSize,
        mhgu_sdk::monster::species::ResourceSlot::Commands,
        mhgu_sdk::monster::species::ResourceSlot::Tuning,
        mhgu_sdk::monster::species::ResourceSlot::BaseParameters,
        mhgu_sdk::monster::species::ResourceSlot::Body,
        mhgu_sdk::monster::species::ResourceSlot::Parts,
        mhgu_sdk::monster::species::ResourceSlot::Carve0,
        mhgu_sdk::monster::species::ResourceSlot::Carve1,
        mhgu_sdk::monster::species::ResourceSlot::Carve2,
        mhgu_sdk::monster::species::ResourceSlot::Carve3,
        mhgu_sdk::monster::species::ResourceSlot::Carve4,

    ][..];
    #[cfg(not(feature="common-large"))]
    let slots=&predation::DONOR_SLOTS[..];
    let mut keys=[0u32;14];
    for (i,&slot) in slots.iter().enumerate(){
        let Some(key)=(unsafe{crate::ds_sdk::archive_preload::resource_key(
            forge::mem::text_addr(),crate::combat::SPECIES.id,slot)}) else{
            forge::log::prelude::error!("T157 ARD1 unpublished required slot {}",slot as u8);return None
        };
        keys[i]=key;
    }
    let expected=(1u32<<slots.len())-1;
    let r=archive::root::receipt(TARGET,&keys[..slots.len()])?;
    forge::log::prelude::info!("T157 ARD1 native={} donorReady={} targetRef={} denied={} flags={:#x} checked={:#x} ready={:#x} failed={:#x} pending={:#x} absent={:#x}",
        r.requests,r.donor_ready_before_target,r.target_returned_ref,r.denied,r.donor_flags,r.checked,r.ready,r.failed,r.pending,r.absent);
    (r.last_donor_ready==r.requests && r.last_target_ref==r.requests && r.donor_flags==1 && r.checked==expected && r.ready==expected && r.failed==0 && r.pending==0 && r.absent==0).then(||core::num::NonZeroU32::new(r.requests)).flatten()
}

// The required entries were observed inside one accepted root transaction. Cache
// only with this admitted, generation-checked source monster. Never save a
// pending result, use a returned key as residency, or acquire a second pin.
pub fn attach_receipt(ctx:&mhgu_sdk::monster::context::MonsterContext<'_>){
    use em043_11_source_bindings::pair_spawn_host as host;
    #[cfg(feature="source-main")] if !ctx.locally_owned() && host::observed_attempt(ctx).is_some(){
        if observe().is_some(){match crate::mount_identity::probe(){
            crate::mount_identity::Probe::Verified(_)=>{crate::replication42::peer_ready(ctx);host::death_ready58(ctx);}
            crate::mount_identity::Probe::Unavailable=>{}
            crate::mount_identity::Probe::Mismatch=>{crate::replication42::peer_mount_failed(ctx);forge::log::prelude::error!("T157 peer mounted ARC byte mismatch");}
        }}
        return
    }
    if host::admitted_attempt(ctx).is_some() && host::source_root_receipt(ctx).is_none() {
        if let Some(serial)=observe(){host::record_source_root_receipt(ctx,serial);}
    }
    #[cfg(feature="source-main")] if host::source_root_receipt(ctx).is_some() && host::opening::begin_mount(ctx) {
        match crate::mount_identity::probe(){
            crate::mount_identity::Probe::Verified((h,t))=>{
                if host::opening::record_mount(ctx,h,t){host::death_ready58(ctx);forge::log::prelude::info!("T157 mounted HDE/HTS/Commands + motion bank verified");}
            }
            crate::mount_identity::Probe::Unavailable=>{host::opening::mount_pending(ctx);forge::log::prelude::info!("T157 mounted ARC I/O pending (retry next real source second)");}
            crate::mount_identity::Probe::Mismatch=>forge::log::prelude::error!("T157 mounted ARC byte mismatch, ordinary source execution remains gated"),
        }
    }
}

#[cfg(feature="source-main")]#[inline(never)]pub(crate) fn handoff_mount48()->Option<(core::num::NonZeroU32,[u8;32],[u8;32])>{let d=observe()?;let (h,t)=crate::mount_identity::verified()?;Some((d,h,t))}
