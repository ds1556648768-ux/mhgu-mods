
//! One team-native EMC integration fixture, Slay1/Slay2; never Frontier AI parity.
use em043_11_source_bindings::{
    native_motion::{BodyAttackBinding,M10Destination,M10RunAdmission,M20Exit,MotionClock,m10_f2,m20_batch},
    short_lane_trial as trial,
};
use mhgu_sdk::{
    monster::{self,ActionId,MonsterDefinition,MonsterEntity,MonsterKind,
        behavior::BehaviorHooks,context::{MotionSegment,MonsterContext},
        species::{SpeciesDefinition,SpeciesName}},
    sync::Shared,
};
use mhgu_sdk::monster::species::{Resource,ResourceSlot,SpeciesIcon};
const ID:u32=11954851;
const KIND:MonsterKind=MonsterKind::large(43,11).unwrap();
const RUN:ActionId=ActionId::new(3,128);
const HIT:ActionId=ActionId::new(3,129);
const WAIT:ActionId=ActionId::new(3,130);
const BODY:BodyAttackBinding=BodyAttackBinding {
    row:m20_batch::ATTACK_SDT_147_58.0,
    hde_sha256:m20_batch::HDE_SHA,hts_sha256:m20_batch::HTS_SHA,
    motion0_sha256:m10_f2::RUN10_MOTION0_SHA,
};
struct State {
    actor:u32,
    spawn:mhgu_sdk::entity::MonsterSpawn,
    combat:trial::SoloCombat,
    paired:bool,
    completed:bool,
    destination:Option<[f32;3]>,
}
static PRIVATE:Shared<[Option<State>;2]>=Shared::new([None,None]);
static SEQ:core::sync::atomic::AtomicU32=core::sync::atomic::AtomicU32::new(0);
const PAIR_SETS:[&str;2]=["b_m70em043_11a","b_m70em043_11b"];
static RESOURCES:&[Resource]=&[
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
    ..SpeciesDefinition::custom(KIND,RESOURCES,SpeciesName::Single(c"Golden Deviljho (native trial)"),SpeciesIcon::Inherit)
};
static HOOKS:BehaviorHooks=BehaviorHooks{
    on_spawn:Some(spawn),on_action_tick:Some(tick),..BehaviorHooks::EMPTY
};
static DEFINITION:MonsterDefinition=MonsterDefinition{
    entities:&[MonsterEntity{on_hunter_hit:Some(crate::ds_observe),
        hooks:Some(&HOOKS),
        emc_query:Some(query),
        directions:Some(&m20_batch::ATTACK_DIRECTIONS),
        ..MonsterEntity::new(&SPECIES)
    }],
    on_destroy:Some(destroy),..MonsterDefinition::DEFAULT
};

pub(crate) extern "C" fn bind() {
    if let Some(reason)=crate::ds_sdk::runtime::startup(bind){forge::log::prelude::info!("DS130 {} FRT1 {}",env!("CARGO_PKG_NAME"),reason);return}
    if !trial::native_trial_files_present() && !pair_files_present() {
        forge::log::prelude::info!("em155 native fixture: no mounted Slay1/2 EXT/QDL");
        return;
    }
    if let Err(err)=crate::DS_PORT.register(&DEFINITION, monster::register).inspect(|_| {
        forge::log::prelude::info!("DS140 register {}-internal_native_emc",env!("CARGO_PKG_NAME"));
    }){
        forge::log::prelude::error!("em155 native fixture registration failed: {err:?}");
    }
}
fn clock()->MotionClock<'static>{
    // Deliberate native trial presentation, not source vslot660 equivalence.
    MotionClock{speed:1.,blend:4.,markers:&[],walk_motion0_sha256:None}
}
fn pair_plan(attempt:core::num::NonZeroU64)->em043_11_source_bindings::pair_spawn_host::RegisteredHunt{
    em043_11_source_bindings::pair_spawn_host::RegisteredHunt::official_ruins(
        trial::PAIR_TRIAL_QUEST,attempt,PAIR_SETS)
}
fn pair_files_present()->bool{
    em043_11_source_bindings::pair_spawn_host::mounted_trial_pair(&pair_plan(core::num::NonZeroU64::MIN))
}
unsafe extern "C" fn spawn(ctx:&mut MonsterContext<'_>) {
    use em043_11_source_bindings::pair_spawn_host as pair;
    let paired=mhgu_sdk::scene::Scene::current().is_some_and(|scene|matches!(scene,
        mhgu_sdk::scene::Scene::Quest(q) if q.number()==trial::PAIR_TRIAL_QUEST));
    let admitted=if paired {
        if PRIVATE.with(|p|p.iter().all(Option::is_none)){
            let Some(id)=core::num::NonZeroU64::new(u64::from(SEQ.fetch_add(1,core::sync::atomic::Ordering::Relaxed))+1) else{return;};
            if !pair::arm(pair_plan(id)){return;}
        }
        unsafe{pair::on_native_spawn(ctx);}
        trial::native_pair_admitted(ctx)
    }else{trial::on_solo_spawn(ctx,ID)};
    if admitted {
        PRIVATE.with(|p|{
            if p.iter().flatten().any(|s|s.actor==ctx.actor_address() || s.spawn==ctx.spawn()){return;}
            if let Some(slot)=p.iter_mut().find(|s|s.is_none()){
                *slot=Some(State{actor:ctx.actor_address(),spawn:ctx.spawn(),combat:trial::SoloCombat::default(),
                    paired,completed:false,destination:None});
            }
        });
    }
}
extern "C" fn destroy(actor:u32){
    use em043_11_source_bindings::pair_spawn_host as pair;
    let pair_exists = PRIVATE.with(|p| {
        for e in p.iter_mut() {
            if e.as_ref().is_some_and(|s| s.actor == actor) { *e = None; }
        }
        p.iter().flatten().any(|s| s.paired)
    });
    if trial::detach_trial_actor(actor) || pair::detach_native_actor(actor) {
        crate::report_receipts(crate::DS_PORT.retire_observer(actor));
    }
    if !pair_exists { pair::observe_native_exit(crate::retire_receipts); }
}
extern "C" fn query(ctx:&MonsterContext<'_>,id:u8)->i32 {
    if id==220&&trial::native_trial_target(ctx).is_some(){1}else{0}
}
unsafe extern "C" fn tick(ctx:&mut MonsterContext<'_>,action:ActionId){
    let actor=ctx.actor_address();
    if !ctx.locally_owned(){return;}
    let item=PRIVATE.with(|p|{
        let i=p.iter().position(|e|e.as_ref().is_some_and(|s|s.actor==actor&&s.spawn==ctx.spawn()))?;
        Some((i,p[i].take()?))
    });
    let Some((index,mut state))=item else{return;};
    if crate::DS_PORT.first_tick() {
        forge::log::prelude::info!("DS140 tick {}-internal_native_emc actor={}",env!("CARGO_PKG_NAME"),ctx.actor_address());
    }
    let run=&mut state.combat;
    if action.group==11&&ctx.health().0==0 {
        run.cancel_contact(ctx);
        if state.paired {trial::tick_pair_slain(ctx,action,&mut state.completed);}
        else {trial::tick_solo_slain(ctx,action,true,m10_f2::RUN10_MOTION0_SHA);}
    } else if action==WAIT && ctx.health().0>0 && ctx.current_action()==WAIT {
        let ended=ctx.tick_motion_sequence_local(0,&[MotionSegment{
            clip:1,markers:&[],transition:MotionSegment::ON_END
        }],|_,_|4.,|_,_,_,_|{});
        if ended&&ctx.character().packed_motion()==1 {ctx.resume_emc_at_state(0);}
    } else if action==RUN && ctx.current_action()==RUN {
        if ctx.entering_action() {
            state.destination=trial::native_trial_target(ctx).filter(|_|state.paired||trial::admit_native_trial_run(ctx));
            if state.destination.is_some() {
                if let Some(yaw)=ctx.target_yaw(){ctx.set_yaw(yaw);}
            }
        }
        if let Some(point)=state.destination {
            let admitted=M10RunAdmission{
                destination:M10Destination::OriginalSelectedPoint(point),
                original_size_percent:100,original_feature2:false,followup:HIT,
            };
            let running=run.tick_run(ctx,clock(),BODY,admitted);
            if !running&&ctx.character().packed_motion()==10&&ctx.character().motion_ended(){
                run.cancel_contact(ctx);
                ctx.resume_emc_at_state(0);
            }
        } else {ctx.resume_emc_at_state(0);}
    } else if action==HIT {
        if run.tick_contact(ctx,clock(),BODY,Some(false),None)==M20Exit::NaturalRecovery {
            run.cancel_contact(ctx);
            ctx.resume_emc_at_state(0);
        }
    } else {run.cancel_contact(ctx);}
    // Revalidate after SDK calls that could retire an actor.
    if if state.paired {trial::native_pair_admitted(ctx)} else {trial::native_solo_admitted(ctx)} {
        PRIVATE.with(|p| if p[index].is_none(){p[index]=Some(state);});
    }
}
