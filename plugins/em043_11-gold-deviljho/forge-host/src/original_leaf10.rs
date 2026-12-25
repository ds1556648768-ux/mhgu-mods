
//! Isolated one-monster proof of native leaf10 only. No weighted selection,
//! phase mode, death, install or full encounter is implied by this mount.
use em043_11_source_bindings::{
    native_motion::{self,BodyAttackBinding,MotionClock,M20Exit,M21Admission,M21LeafImage,TurnRecoveryInput},
    pair_spawn_host as pair,
};
use mhgu_sdk::{monster::{self,ActionId,MonsterDefinition,MonsterEntity,MonsterKind,context::MonsterContext,
    species::{Resource,ResourceSlot,SpeciesDefinition,SpeciesIcon,SpeciesName}},sync::Shared};
use core::num::NonZeroU64;

const KIND:MonsterKind=MonsterKind::large(43,11).unwrap();
const HIT:ActionId=ActionId::new(3,232);
const IDLE:ActionId=ActionId::new(3,236);
const REST:ActionId=ActionId::new(3,237);
const RESOURCES:&[Resource]=&[
    Resource{slot:ResourceSlot::Model,path:cr"enemy\em043\em043_11\mod\em043_11"},
    Resource{slot:ResourceSlot::Motion0,path:cr"enemy\em043\em043_11\mot\fz_pose"},
    Resource{slot:ResourceSlot::EffectUnique,path:cr"effect\frontier_em043_11\particles"},
    Resource{slot:ResourceSlot::Attack,path:cr"enemy\hit_data\em043_11_attackdata"},
    Resource{slot:ResourceSlot::HitSize,path:cr"enemy\hit_data\em043_11_hitsize"},
    Resource{slot:ResourceSlot::Tuning,path:cr"enemy\data\em043_11_dttune"},
    Resource{slot:ResourceSlot::Commands,path:cr"enemy\cmd_tbl\em043_11_cmdtbl"},
];
static SPECIES:SpeciesDefinition=SpeciesDefinition{
    alerts_hunters:Some(true),
    ..SpeciesDefinition::custom(KIND,RESOURCES,SpeciesName::Single(c"Golden Deviljho (source leaf10 proof)"),SpeciesIcon::Inherit)
};
static HOOKS:mhgu_sdk::monster::behavior::BehaviorHooks=pair::isolated_source_hooks(spawn,tick);
static DEFINITION:MonsterDefinition=MonsterDefinition{
    entities:&[MonsterEntity{on_hunter_hit:Some(crate::ds_observe),hooks:Some(&HOOKS),emc_query:Some(query),..MonsterEntity::new(&SPECIES)}],
    on_destroy:Some(destroy),..MonsterDefinition::DEFAULT
};
struct Scope {
    actor:u32,
    area:u8,
    hp:u32,
    offset:u32,
    current:Option<(ActionId,u16,Option<(u8,u8,u32)>)>,
    waiting:Option<u64>,
}
static SCOPE:Shared<Option<Scope>>=Shared::new(None);
static NEXT:core::sync::atomic::AtomicU32=core::sync::atomic::AtomicU32::new(0);
pub extern "C" fn bind() {
    if let Some(reason)=crate::ds_sdk::runtime::startup(bind){forge::log::prelude::info!("DS130 {} FRT1 {}",env!("CARGO_PKG_NAME"),reason);return}
    if !em043_11_source_bindings::short_lane_trial::native_trial_files_present(){return;}
    if let Err(e)=crate::DS_PORT.register(&DEFINITION, monster::register).inspect(|_| {
        forge::log::prelude::info!("DS140 register {}-original_leaf10",env!("CARGO_PKG_NAME"));
    }){forge::log::prelude::error!("em155 isolated leaf10: {e:?}");}
}
unsafe extern "C" fn spawn(ctx:&mut MonsterContext<'_>){
    if !ctx.locally_owned() || ctx.in_battle() || SCOPE.with(|slot|slot.is_some()){return;}
    let value=NEXT.fetch_add(1,core::sync::atomic::Ordering::Relaxed);
    let Some(attempt)=NonZeroU64::new(u64::from(value)+1) else{return;};
    if !pair::arm(pair::RegisteredHunt::retained_ruins_single(attempt)){return;}
    if !pair::admit_source_leaf10(ctx){return;}
    SCOPE.with(|slot|*slot=Some(Scope{actor:ctx.actor_address(),area:ctx.character().area(),
        hp:ctx.health().0,offset:0,current:None,waiting:None}));
}
extern "C" fn destroy(actor:u32){
    SCOPE.with(|slot| if slot.as_ref().is_some_and(|s| s.actor == actor) { *slot = None; });
    if pair::detach_native_actor(actor) { crate::report_receipts(crate::DS_PORT.retire_observer(actor)); }
    pair::observe_native_exit(crate::retire_receipts);
}
fn same_hunt(ctx:&MonsterContext<'_>,s:&Scope)->bool {
    ctx.locally_owned() && pair::owns_spawn(ctx) && s.actor==ctx.actor_address() &&
    s.area==ctx.character().area() && ctx.health().0!=0 &&
    ctx.primary_hunter().is_some_and(|i|i<4 && ctx.detected_hunters()&(1<<i)!=0) &&
    ctx.primary_hunter_actor().is_some_and(|h|h.area()==s.area && h.is_quest())
}
extern "C" fn query(ctx:&MonsterContext<'_>,id:u8)->i32 {
    i32::from(id==220 && SCOPE.with(|slot|slot.as_ref().is_some_and(|s|s.offset==0 &&
        s.hp==ctx.health().0 && same_hunt(ctx,s) &&
        pair::leaf10_damage_state(ctx)==pair::LeafDamageState::Verified)))
}
unsafe extern "C" fn tick(ctx:&mut MonsterContext<'_>,action:ActionId){
    if !pair::owns_spawn(ctx) { return; }
    let Some(mut s)=SCOPE.with(|slot| {
        if slot.as_ref()?.actor == ctx.actor_address() { slot.take() } else { None }
    }) else {return;};
    if crate::DS_PORT.first_tick() {
        forge::log::prelude::info!("DS140 tick {}-original_leaf10 actor={}",env!("CARGO_PKG_NAME"),ctx.actor_address());
    }
    tick_scoped(ctx,action,&mut s);
    if pair::owns_spawn(ctx) {SCOPE.with(|slot|*slot=Some(s));}
}
fn tick_scoped(ctx:&mut MonsterContext<'_>,action:ActionId,s:&mut Scope){
    if s.offset==u32::MAX{return;}
    let edge=(action,ctx.action_seed(),ctx.emc_position());
    let same=same_hunt(ctx,s);
    let evidence=pair::leaf10_damage_state(ctx);
    if s.offset==0 && action!=HIT{return;}
    if !same || evidence!=pair::LeafDamageState::Verified || (s.offset==0 && s.hp!=ctx.health().0) {
        // Source update and final GU settlement are separate callbacks. Allow
        // one source update for the pending receipt, without running any new
        // action, renewing a hit, or throwing away the existing native clip.
        if let pair::LeafDamageState::Pending(t)=evidence && same && s.offset!=0 && s.current==Some(edge) &&
            (action==HIT || action==IDLE) && s.waiting.is_none_or(|first|first==t) {
            s.waiting=Some(t); return;
        }
        s.offset=u32::MAX;
        pair::retire_admitted_contact(ctx);
        return;
    }
    s.waiting=None;
    if s.offset!=0 && !(action==HIT || action==IDLE || action==REST) {
        // A newly selected flinch/area/other animation is not our M21.
        s.offset=u32::MAX; pair::retire_admitted_contact(ctx);return;
    }
    let body=BodyAttackBinding{row:native_motion::m21_batch::ATTACK_SDT_147_25.0,
        hde_sha256:native_motion::m21_batch::HDE_SHA,hts_sha256:native_motion::m21_batch::HTS_SHA,
        motion0_sha256:native_motion::m21_batch::M10_M34_MOTION0_SHA};
    // Scope: actual singleton mount; clean full-HP source-init lane with
    // no authored wait opcode or other source action before either M21.
    let recovery=|ctx:&MonsterContext<'_>| {let (still_enraged,rage_timer,pending_rage,mode_flags,meter)=pair::leaf10_recovery(ctx,action)?; Some(TurnRecoveryInput{
        still_enraged,rage_timer,pending_rage,mode_flags,source_inhibited:false,
        no_priority_target:true,meter,idle_native:IDLE,idle_motion_mode:0,
        registered_motion0:native_motion::m21_batch::M10_M34_MOTION0_SHA,
        source_wait_ticks:0,selector_reset:false,
    })};
    if action==HIT {
        let Some(image)=M21LeafImage::from_compiled_row(1,0,
            include_bytes!("../../build/t126-inputs/em155-true-selectors/generated/leaf-10.bin")) else{return;};
        let Some((1,0,offset))=ctx.emc_position() else{return;};
        if ctx.entering_action(){
            if !(s.offset==0 && offset==3 || s.offset==3 && offset==6){return;}
            // The real 30-Hz source prelude owns the meter for this edge.
            // Do not charge twice if the renderer presented a GU subframe first.
            if pair::leaf10_recovery(ctx,action).is_none(){return;}
            s.offset=offset;
            s.current=Some(edge);
        }
        let r=pair::drive_compiled_m21_leaf(ctx,action,MotionClock{speed:1.,blend:4.,markers:&[],walk_motion0_sha256:None},
            M21Admission{body,source_step_rate:1.},image);
        if r==M20Exit::NaturalRecovery {
            if let Some(input)=recovery(ctx){pair::drive_turn_recovery(ctx,action,input);}
        }
    } else if action==IDLE {
        s.current=Some(edge);
        if let Some(input)=recovery(ctx){pair::drive_turn_recovery(ctx,action,input);}
    } else if action==REST && ctx.take_action_entry() {
        ctx.play_clip(1,0);
    }
}
