use super::GeneratedPair;
#[cfg(feature="native43")]
use mhgu_sdk::monster::species::{SpeciesDefinition,SpeciesName};
#[cfg(all(feature="native43",not(feature="common-large")))]
use mhgu_sdk::monster::MonsterKind;
#[cfg(all(feature="native43",not(feature="common-large")))]
pub(crate) static SPECIES:SpeciesDefinition=SpeciesDefinition{
    // Inherit only the retail constructor and vtable. A retail resource
    // fallback would silently mix a different rig and hit table into T157.
    resources:mhgu_sdk::monster::species::ResourceSource::Custom(em043_11_source_bindings::species::RESOURCES_NATIVE43),
    name:SpeciesName::Single(c"Golden Deviljho (native43 offline)"),
    ..SpeciesDefinition::variant_of(em043_11_source_bindings::species::SPECIES_NATIVE43,MonsterKind::large(43,0).unwrap())
};


// The same source-converted 46-bone physical rig has explicit logical
// remapping and standard HDE/HTS, BDD, DTB, Commands and five LMT banks.
// CommonLarge does not inherit retail object layout or implicit resources.
// The seven explicitly verified existing donor entries stay under their real
// ARD1 dependency; they are not proof of a native hold or a source tail cut.
#[cfg(feature="common-large")]
pub(crate) static SPECIES:SpeciesDefinition=SpeciesDefinition{
    alerts_hunters:Some(true),
    ..SpeciesDefinition::custom(
        em043_11_source_bindings::species::SPECIES_NATIVE43,
        em043_11_source_bindings::species::RESOURCES_NATIVE43,
        SpeciesName::Single(c"Golden Deviljho"),
        mhgu_sdk::monster::species::SpeciesIcon::Atlas(34))
};
#[cfg(feature="common-large")]
static COMMON_HOOKS:em043_11_source_bindings::pair_spawn_host::NativePairHooks=hooks();
#[cfg(feature="common-large")]
static COMMON:mhgu_sdk::sync::Shared<Option<&'static GeneratedPair>>=mhgu_sdk::sync::Shared::new(None);

/// Source verified GU 1.4: native species id43 maps dense row34, tile34.
/// The old species inherited base monster rank points. Preserve the *actual*
/// original GU value from GU manager 0x1885468 live rOtQuestExpBias (not a guessed value).
#[cfg(feature="common-large")]
fn native_rank_points()->Option<u16>{
    if !mhgu_sdk::service::on_game_thread(){return None}
    let text=forge::mem::text_addr();
    if text==0{return None}
    unsafe{
        if ((text+0x264240) as *const [u32;4]).read()!=[0xe92d4800,0xe3022b34,0xe7900002,0xebffc42a] ||
           ((text+0x2552fc) as *const [u32;4]).read()!=[0xe1a02000,0xe3a00000,0xe5923064,0xe1530001]{return None}
        let manager=((text+0x1885468) as *const u32).read();
        if manager==0||manager&3!=0{return None}
        let table=((manager+11060) as *const u32).read();
        if table==0||table&3!=0{return None}
        let count=((table+100) as *const u32).read();
        let rows=((table+108) as *const u32).read();
        if count<=34||rows==0||rows&3!=0{return None}
        Some(((rows+8*34+4) as *const u16).read())
    }
}
#[cfg(feature="common-large")]
pub(crate) fn prepare_pair()->Option<&'static GeneratedPair>{
    if let Some(pair)=COMMON.with(|q|*q){return Some(pair)}
    let points=native_rank_points()?;
    // Real points must be bound before any species registration. This leaks
    // exactly one immutable definition for the entire plugin lifetime.
    let species=alloc::boxed::Box::leak(alloc::boxed::Box::new(SpeciesDefinition{
        hunter_rank_points:Some(points),..SPECIES
    }));
    let p=alloc::boxed::Box::leak(alloc::boxed::Box::new(GeneratedPair::native43(
        mhgu_sdk::monster::MonsterEntity{directions:Some(&LAUNCH40_DIRECTIONS),
          replication:Some(mhgu_sdk::monster::Replication::Checked(&crate::replication42::CODEC)),
          ..mhgu_sdk::monster::MonsterEntity::new(species)}, &COMMON_HOOKS,None,query,crate::ds_observe)));
    COMMON.with(|q|*q=Some(p));Some(p)
}
#[cfg(feature="common-large")]
pub(crate) fn pair()->Option<&'static GeneratedPair>{COMMON.with(|q|*q)}

// The default entity owns the native constructor and the generated custom
// command resource. Registration is checked separately in definition().
#[cfg(all(feature="native43",not(feature="common-large")))]
static NATIVE:GeneratedPair=GeneratedPair::native43(
    mhgu_sdk::monster::MonsterEntity{directions:Some(&LAUNCH40_DIRECTIONS),
        #[cfg(feature="source-main")] replication:Some(mhgu_sdk::monster::Replication::Checked(&crate::replication42::CODEC)),..mhgu_sdk::monster::MonsterEntity::new(&SPECIES)}, &hooks(), None, query, crate::ds_observe);
#[cfg(feature="native43")]
static LAUNCH40_DIRECTIONS:[mhgu_sdk::monster::direction::AttackDirection;162]={
    use mhgu_sdk::monster::direction::AttackDirection::*;let mut rows=[Native;162];rows[159]=RelativeToHunter(-16384);rows[160]=RelativeToHunter(-16384);rows
};

#[cfg(feature="native43")]
extern "C" fn query(ctx:&mhgu_sdk::monster::context::MonsterContext<'_>,id:u8)->i32 {
    if let Some(value)=em043_11_source_bindings::emc_target::private(ctx,id) {return value;}
    // Actual CommonLarge parent slot133 (0x1734d44) points to 0x6bf2c,
    // mov r0,0; bx lr. Mounted source EMC contains only private selectors
    // 201..230, so the stock Native43 selectors (some extending past
    // uFestaEnemy size 51904) must never be called on this actor.
    #[cfg(feature="common-large")] {0}
    #[cfg(not(feature="common-large"))] {
        unsafe {crate::ds_sdk::emc::em043_parent(forge::mem::text_addr(),ctx,id)}.unwrap_or(0)
    }
}
#[cfg(all(feature="native43",not(feature="common-large")))]
pub(crate) fn pair()->Option<&'static GeneratedPair>{Some(&NATIVE)}
#[cfg(not(feature="native43"))]
pub(crate) fn pair()->Option<&'static GeneratedPair>{None}
#[cfg(not(feature="common-large"))]
pub(crate) fn prepare_pair()->Option<&'static GeneratedPair>{pair()}

pub(crate) unsafe extern "C" fn tick(ctx:&mut mhgu_sdk::monster::context::MonsterContext<'_>,
                          action:mhgu_sdk::monster::ActionId) {
    #[cfg(feature="source-main")] {
        use em043_11_source_bindings::pair_spawn_host as pair;
        pair::death_living58(ctx);
        if ctx.health().0==0&&action.group==11&&ctx.current_action()==action{
            crate::replication42::death_clean58(ctx);
            if ctx.locally_owned()&&pair::death_source58(ctx,action){crate::replication42::owner_death58(ctx);return}
            let pose=crate::replication42::peer_death_pose58(ctx);if pair::death_visual58(ctx,action,forge::mem::text_addr(),pose){crate::replication42::owner_death58(ctx);return}
        }
    }
    #[cfg(feature="source-main")] if !ctx.locally_owned(){
        em043_11_source_bindings::pair_spawn_host::observe_peer_frame(ctx);
        if crate::replication42::peer_hunter_poll(ctx)&&em043_11_source_bindings::pair_spawn_host::retry_peer_receipts(ctx){
            crate::replication42::peer_hunter_ready(ctx);
        }
        if crate::replication42::peer_readiness_poll(ctx){crate::formal_archive::attach_receipt(ctx);}
        crate::replication42::peer_tick(ctx);return
    }
    #[cfg(feature="source-main")] {let _=crate::replication42::adopt_checkpoint(ctx);}
    #[cfg(feature="source-main")]
    if em043_11_source_bindings::pair_spawn_host::target_poll_due(ctx){
        if let Some(p)=pair(){
            if unsafe{p.attach_target(ctx,forge::mem::text_addr())}{
                forge::log::prelude::info!("T157 native target/session readiness recovered on existing source clock");
            }
        }
    }
    #[cfg(feature="source-main")]
    if em043_11_source_bindings::pair_spawn_host::root_poll_due(ctx){
        crate::formal_archive::attach_receipt(ctx);
    }
    #[cfg(all(feature="native43",not(feature="source-main")))]
    if ctx.entering_action() && em043_11_source_bindings::pair_spawn_host::source_uses_native_predation_front(action){
        crate::formal_archive::attach_receipt(ctx);
    }
    #[cfg(feature="common-large")] if em043_11_source_bindings::pair_spawn_host::owns_spawn(ctx) && em043_11_source_bindings::pair_spawn_host::common_unavailable_hold_action(action){
        // This lane requires an unavailable actual hunter hold producer. Do
        // not simulate a hold, spoof the negative child, or enter em043
        // private actions. Resume the real compiled EMC, which retains the
        // original weighted table. This candidate explicitly omits the lane.
        if ctx.entering_action(){forge::log::prelude::info!("T157 CommonLarge hold lane gated {}:{}",action.group,action.slot);}
        ctx.resume_emc();crate::replication42::owner_tick(ctx);return;
    }
    if let Some(pair)=pair() {pair.dispatch(ctx,action);}
    #[cfg(feature="source-main")] crate::replication42::owner_tick(ctx);
}

pub const fn hooks() -> em043_11_source_bindings::pair_spawn_host::NativePairHooks {
    GeneratedPair::hooks_with_motion_tick(crate::formal_spawn,tick)
}
