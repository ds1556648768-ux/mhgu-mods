#![no_std]
#[cfg(all(feature="source-main",not(feature="common-large")))]
compile_error!("T157 source-main Checked codec requires CommonLarge; the Native43 registration cannot be published");
#[cfg(feature="common-large")] extern crate alloc;
#[path="../../local/dongshu-Frontier-SDK/src/mod.rs"] mod ds_sdk;
// A prepared definition is not a native registration receipt. QBO1/FRT1 may
// retry only while no irreversible registration attempt has happened. Once
// native register begins no partial registration is retried, except an explicit
// preflight Unavailable (SDK register returns that before touching species).
#[cfg(feature="common-large")]
static REGISTER_CLOSED:core::sync::atomic::AtomicBool=core::sync::atomic::AtomicBool::new(false);
#[cfg(feature="common-large")]
fn registration_open()->bool{!REGISTER_CLOSED.load(core::sync::atomic::Ordering::Acquire)}
static DS_PORT:ds_sdk::monster::Registration=ds_sdk::monster::Registration::new(ds_sdk::monster::HUNTER);
extern "C" fn ds_observe(ctx:&mhgu_sdk::monster::context::MonsterContext<'_>,hit:&mut mhgu_sdk::monster::hit::HunterHit<'_>){
    use em043_11_source_bindings::pair_spawn_host as pair;
    use em043_11_source_bindings::short_lane_trial as trial;
    let formal = pair::admitted_attempt(ctx).is_some();
    if formal { pair::observe_hunter_contact(ctx,hit); }
    #[cfg(feature="source-main")] if !ctx.locally_owned() && pair::observed_attempt(ctx).is_some(){
        pair::receipts::capture_peer(ctx,hit,forge::mem::text_addr());
    }
    let admitted = formal || trial::owned(ctx);
    admitted.then(|| DS_PORT.observe(ctx, hit));
}

use em043_11_source_bindings::pair_spawn_host::GeneratedPair;
use mhgu_sdk::monster;

mod combat;
#[cfg(feature="common-large")] mod body_carve68;
#[cfg(feature="common-large")] mod quest_stat69;
#[cfg(feature="source-main")] mod replication42;
#[cfg(feature="source-main")] mod checkpoint48;
#[cfg(feature="source-main")] mod world_rx44;
#[cfg(feature="source-main")] mod mount_identity;
#[cfg(feature="native43")]
mod formal_archive;
#[cfg(feature="native43")]
use em043_11_source_bindings::pair_spawn_host::predation;
#[cfg(all(feature="native43",any(feature="internal-native-emc",feature="original-leaf10",feature="isolated-short-lane")))]
compile_error!("use --no-default-features for isolated trials");
#[cfg(feature="original-leaf10")]
mod original_leaf10;
#[cfg(all(feature="original-leaf10",any(feature="internal-native-emc",feature="isolated-short-lane")))]
compile_error!("one offline fixture per build");
#[cfg(all(feature="internal-native-emc",not(feature="native43")))]
mod internal_native_emc;
#[cfg(all(feature="isolated-short-lane",feature="internal-native-emc"))]
compile_error!("build one isolated trial at a time");

fn retire_receipts(actor: u32) {
    #[cfg(feature="source-main")] replication42::retire(actor);
    report_receipts(DS_PORT.retire_observer(actor));
}

fn report_receipts((settled, guarded): (u32, u32)) {
    if settled != 0 || guarded != 0 {
        forge::log::prelude::info!("FHR receipts unguarded={} guarded={}", settled, guarded);
    }
}

#[cfg(feature="common-large")]
fn report_body_carve68(actor:u32,area:u8,observed:bool){forge::log::prelude::info!("T157 actual native corpse gather allocation actor={:#x} area={} observed={}",actor,area,observed);}
unsafe extern "C" fn formal_spawn(ctx: &mut monster::context::MonsterContext<'_>) {
    use em043_11_source_bindings::pair_spawn_host as pair;
    pair::observe_native_exit(retire_receipts);
    #[cfg(feature="common-large")] pair::observe_body_carve68(report_body_carve68);
    unsafe { pair::formal_spawn(ctx) }
    #[cfg(feature="native43")]
    formal_archive::attach_receipt(ctx);
    if let Some(definition)=combat::pair() { unsafe {definition.attach_target(ctx,forge::mem::text_addr());} }
}

extern "C" fn formal_destroy(actor: u32) {
    use em043_11_source_bindings::pair_spawn_host as pair;
    if pair::detach_native_actor(actor) { retire_receipts(actor); }
    else {#[cfg(feature="source-main")] replication42::retire(actor);}
    pair::observe_native_exit(retire_receipts);
}

/// QBO1 is the team SDK's existing native quest-board observer. It fires
/// while a player actually browses the next quest, including after a same-ID
/// hunt. Only the existing positive Scene village/lobby exit check can close
/// our local source owner. No new hook, timer, completion or reward write.
#[cfg(feature="source-main")]
#[inline(never)]
extern "C" fn observe_reaccept59(){
    #[cfg(feature="common-large")] if registration_open(){bind();}
    em043_11_source_bindings::pair_spawn_host::observe_native_exit(retire_receipts);
}
#[cfg(feature="source-main")]
#[inline(never)]
fn bind_reaccept59()->bool{
    mhgu_sdk::quest::board_observe::register(observe_reaccept59)
}

extern "C" fn bind() {
    #[cfg(feature="common-large")] if !registration_open(){return}
    #[cfg(feature="native43")]
    if !em043_11_source_bindings::pair_spawn_host::predation::compatible(&combat::SPECIES) {
        forge::log::prelude::error!("T157 source rig: incompatible explicit resource bindings");
        return;
    }
    #[cfg(feature="common-large")] if !bind_reaccept59(){
        forge::log::prelude::error!("T157 CommonLarge: native metadata readiness observer unavailable");
    }
    let Some(pair) = combat::prepare_pair() else {
        #[cfg(feature="common-large")] forge::log::prelude::info!("T157 CommonLarge: awaiting real native rank-points table; retry on quest-board");
        use em043_11_source_bindings::pair_inputs::host_readback as receipt;
        forge::log::prelude::info!(
            "em043_11 offline host: no complete combat definition; main {}/{}, DTT {:?}; nothing registered",
            receipt::READBACK_MAIN_COUNT, receipt::READBACK_EXPECTED_MAIN_COUNT, receipt::READBACK_DTT_GROUP,
        );
        return;
    };
    if let Some(reason) = ds_sdk::runtime::startup(bind) {
        forge::log::prelude::info!("DS130 {} FRT1 {}", env!("CARGO_PKG_NAME"), reason);
        return;
    }
    #[cfg(feature="source-main")] if !bind_reaccept59(){
        forge::log::prelude::error!("T157 QBO1 unavailable: same-task reaccept exit observation unavailable");
    }
    #[cfg(feature="source-main")] let definition=pair.opening_definition(formal_destroy);
    #[cfg(not(feature="source-main"))] let definition=pair.definition(formal_destroy);
    #[cfg(feature="native43")]
    if definition.is_ok() && !formal_archive::bind() {
        forge::log::prelude::error!("T157 source archive: ARD1 pre-first-read capability unavailable; retry before native registration on QBO1");
        return;
    }
    #[cfg(feature="common-large")]
    if !quest_stat69::bind() || !body_carve68::bind(){
        forge::log::prelude::error!("T157 native materials source identity not registered; no corpse with unknown drops admitted");
        return;
    }
    #[cfg(feature="common-large")]
    if REGISTER_CLOSED.swap(true,core::sync::atomic::Ordering::AcqRel){return}
    if let Err(error) = definition.and_then(|definition| DS_PORT.register(&definition, monster::register)) {
        // Only Unavailable is explicitly an SDK preflight rejection. For all
        // later errors the SDK documents that a registered species may remain.
        #[cfg(feature="common-large")]
        if matches!(error,monster::RegisterError::Unavailable(_)){
            REGISTER_CLOSED.store(false,core::sync::atomic::Ordering::Release);
        }
        forge::log::prelude::error!("em043_11 registration rejected: {error:?}");
    } else {
        #[cfg(feature="native43")]
        {
            // DS_PORT.register has returned and released the definitions lock.
            // Published keys do not prove the corresponding resources resident.
            let base=forge::mem::text_addr();
            #[cfg(feature="source-main")] em043_11_source_bindings::pair_spawn_host::bind_low_world_clock(base);
            for slot in predation::DONOR_SLOTS {
                match unsafe {ds_sdk::archive_preload::resource_key(base,combat::SPECIES.id,slot)} {
                    Some(key)=>forge::log::prelude::info!("T157 donor slot={} key={:#x}",slot as u8,key),
                    None=>forge::log::prelude::error!("T157 unpublished donor slot={}",slot as u8),
                }
            }
        }
        forge::log::prelude::info!("DS140 register {}", env!("CARGO_PKG_NAME"));
    }
}

// The same single public SDK startup route used by the team's migrated species.
#[forge::entry]
fn start() {
    #[cfg(any(feature="native43",not(any(feature="internal-native-emc",feature="original-leaf10"))))]
    monster::when_ready(bind);
    #[cfg(all(feature="internal-native-emc",not(feature="native43")))]
    monster::when_ready(internal_native_emc::bind);
    #[cfg(feature="original-leaf10")]
    monster::when_ready(original_leaf10::bind);
}

#[cfg(feature="isolated-short-lane")]
mod short_lane_probe;
