#![no_std]
extern crate alloc;
use alloc::collections::BTreeMap;
use mhgu_sdk::{monster::{self,ActionId,MonsterKind,MonsterDefinition,MonsterEntity,context::MonsterContext,behavior::BehaviorHooks,species::{Resource,ResourceSlot,SpeciesDefinition,SpeciesIcon,SpeciesName}},scene::Scene,entity::MonsterSpawn,sync::Shared,service};
use garuba_native_control::{Action,Execution,Completion,NativeClosure,Ticket,Step,native_motion_host::{Host,Binding,Tick,single_literal}};
include!("motion_rows.rs");
include!("command_bytes.rs");
mod turn;
mod rage_consumer;
mod travel;
mod world_fx;
mod aerial;
mod death;
mod quest_setup;
mod stage_travel;
use turn::Turn;
const KIND: MonsterKind=MonsterKind::large(128,0).unwrap();
const QUEST:u32=11023489;
const RESOURCES:&[Resource]=&[
 Resource{slot:ResourceSlot::Model,path:c"enemy\\em128\\em128_00\\mod\\em128_00"},
 Resource{slot:ResourceSlot::Motion0,path:c"enemy\\em128\\em128_00\\mot\\fz_pose"},
 Resource{slot:ResourceSlot::EffectUnique,path:c"effect\\frontier_em128_00\\particles"},
 Resource{slot:ResourceSlot::Parts,path:c"enemy\\dt_base\\em128_00_dtbparts"},
 Resource{slot:ResourceSlot::Commands,path:c"enemy\\cmd_tbl\\em128_00_cmdtbl"},
 Resource{slot:ResourceSlot::Attack,path:c"enemy\\hit_data\\em128_00_attackdata"},
 Resource{slot:ResourceSlot::HitSize,path:c"enemy\\hit_data\\em128_00_hitsize"},
 Resource{slot:ResourceSlot::Body,path:c"enemy\\hit_data\\em128_00_bodydata"},
 Resource{slot:ResourceSlot::BaseParameters,path:c"enemy\\dt_base\\em128_00_dtbase"},
 Resource{slot:ResourceSlot::Tuning,path:c"enemy\\data\\em128_00_dttune"},
];
static SPECIES:SpeciesDefinition=SpeciesDefinition{alerts_hunters:Some(true),..SpeciesDefinition::custom(KIND,RESOURCES,SpeciesName::Single(c"Garuba Daora"),SpeciesIcon::Texture{code:10128,path:c"GUI\\frontier\\species\\em128_00"})};
static HOOKS:BehaviorHooks=BehaviorHooks{on_spawn:Some(spawned),on_action_tick:Some(tick),..BehaviorHooks::EMPTY};
static DEFINITION:MonsterDefinition=MonsterDefinition{entities:&[MonsterEntity{hooks:Some(&HOOKS),..MonsterEntity::new(&SPECIES)}],on_destroy:Some(destroyed)};
struct State{spawn:MonsterSpawn,generation:u32,seed:u16,wrapper:ActionId,execution:Execution,host:Option<(Host,Ticket,u16)>,turn:Option<(Turn,Ticket)>,travel:Option<(travel::Travel,Ticket)>,child_parent:Option<Ticket>,child_budget:Option<f32>,timed_steer:Option<travel::TimedSteer>,aerial:Option<(aerial::Aerial,Ticket)>,blast:Option<(aerial::Blast,Ticket)>,flank:Option<(aerial::Flank,Ticket)>,started:bool,blocked:bool,returning:bool,program:u32,death_finished:bool,air_death:Option<death::AirDeath>}
// Non-install diagnostic only: rejected before any source action is played.
static REJECTED:Shared<BTreeMap<u32,u32>>=Shared::new(BTreeMap::new());
fn diagnose_reject(ctx:&MonsterContext<'_>,source:u8){let bit=1u32<<source;let first=REJECTED.with(|a|{let old=a.entry(ctx.actor_address()).or_insert(0);let first=*old&bit==0;*old|=bit;first});if first{forge::log::prelude::warn!("garuba: source macro {source} NOT IMPLEMENTED/QUALIFIED; diagnostic pre-admission only");}}
static STATES:Shared<(u32,BTreeMap<u32,State>)>=Shared::new((0,BTreeMap::new()));
unsafe fn read<T:Copy>(base:u32,off:u32)->Option<T>{if base==0||base&3!=0{return None}Some(unsafe{(base.checked_add(off)? as *const T).read_unaligned()})}
/// GU B49E54 and 957400 native LMT bank0 pointer, resource ready bit and rebased clip pointers.
fn motion_ready(ctx:&MonsterContext<'_>)->bool{unsafe{
 let Some(res)=read::<u32>(ctx.actor_address(),3844)else{return false};
 if !read::<u32>(res,80).is_some_and(|v|v&1==1){return false}
 let Some(header)=read::<u32>(res,100)else{return false};
 if read::<[u8;6]>(header,0)!=Some(*b"LMT\0C\0")||read::<u16>(header,6)!=Some(200){return false}
 MOTION_ROWS.iter().all(|&(slot,n)|read::<u32>(header,8+4*u32::from(slot)).is_some_and(|ptr|read::<u32>(ptr,8)==Some(n)&&read::<u32>(ptr,12)==Some(if matches!(slot,1|2|11|12|23|31|49|51|64|66|69|71){0}else{u32::MAX})))
}}
fn appearance_asset(ctx:&MonsterContext<'_>)->Option<garuba_native_control::appearance::Asset>{unsafe{
 use garuba_native_control::appearance::Asset;
 let actor=ctx.actor_address();let model=read::<u32>(actor,240)?;let parts=read::<u32>(actor,30192)?;
 if read::<u32>(model,80)?&1==0||read::<u32>(parts,80)?&1==0||read::<u32>(model,104)?!=54{return None}
 let materials=read::<u32>(model,132)?;if read::<u32>(actor,252)?!=materials{return None}
 let asset=match (materials,read::<u32>(model,148)?){(67,26)=>Asset::HD,(72,27)=>Asset::SD,_=>return None};
 let table=read::<u32>(model,152)?;let mut mask=0u32;
 for i in 0..u32::from(asset.groups()){let id=read::<u32>(table,i*32)?;if id>=u32::from(asset.groups())||mask&(1<<id)!=0{return None}mask|=1<<id;}
 if mask!=(1<<asset.groups())-1{return None} Some(asset)
}}
/// GU 8282C / SDK emc_script: actor+29428 owns registry of live script pointer arrays.
/// Check the actual loaded bytecode, not merely a private action ID. Byte pointers need
/// not be aligned; pointer table positions are checked by `read`.
fn actual_program(ctx:&MonsterContext<'_>)->Option<u32>{unsafe{
 let tables=read::<u32>(ctx.actor_address(),29428)?;
 for (idx,want) in [(0u32,SOURCE_STATES),(1u32,SOURCE_MACROS)]{
  let scripts=read::<u32>(tables,idx*4)?;
  for (j,expected) in want.iter().enumerate(){let pc=read::<u32>(scripts,j as u32*4)?;
   if pc==0{return None}
   for (k,&v) in expected.iter().enumerate(){let a=pc.checked_add(k as u32)?;if (a as *const u8).read()!=v{return None}}
  }
  if read::<u32>(scripts,want.len()as u32*4)?!=0{return None}
 }
 Some(tables)
}}
fn correct_cursor(ctx:&MonsterContext<'_>,action:ActionId)->bool{
 let Some((table,state,offset))=ctx.emc_position()else{return false};
 if action==ActionId::new(3,170){return table==0&&state==0&&offset==3}
 if action==ActionId::new(3,171){return table==0&&matches!(state,1|3)&&offset==3}
 table==1&&offset==3&&SOURCE_MACROS.get(state as usize).is_some_and(|bytes|*bytes==[0,3,action.slot,255])
}
fn exact_end(ctx:&MonsterContext<'_>,row:u16)->bool{let ch=ctx.character();let f=ch.motion_frame();let Some((_,frames))=MOTION_ROWS.iter().find(|x|x.0==row)else{return false};ch.packed_motion()==row&&f.ended&&f.blend==0.&&(f.end-(*frames-1)as f32).abs()<=1.}
fn reset_motion(ctx:&mut MonsterContext<'_>){ctx.close_attacks();ctx.set_local_motion([0.;3],[0.;3]);}
fn present(ctx:&MonsterContext<'_>)->bool{service::on_game_thread()&&ctx.kind()==KIND&&ctx.in_active_area()&&ctx.character().has_model()&&matches!(Scene::current(),Some(Scene::Quest(q)) if q.number()==QUEST&&q.map_id()==quest_setup::MAP&&q.area()==ctx.character().area())}
fn owner(ctx:&MonsterContext<'_>)->bool{present(ctx)&&ctx.locally_owned()}
unsafe extern "C" fn spawned(ctx:&mut MonsterContext<'_>){rage_consumer::forget(ctx.actor_address());travel::forget(ctx.actor_address());aerial::forget(ctx.actor_address());REJECTED.with(|a|{a.remove(&ctx.actor_address());});STATES.with(|s|{s.1.remove(&ctx.actor_address());});}
extern "C" fn destroyed(actor:u32){rage_consumer::forget(actor);travel::forget(actor);aerial::forget(actor);REJECTED.with(|a|{a.remove(&actor);});STATES.with(|s|{s.1.remove(&actor);});}
fn new_state(ctx:&MonsterContext<'_>,generation:u32,action:ActionId)->State{State{spawn:ctx.spawn(),generation,seed:ctx.action_seed(),wrapper:action,execution:Execution::new(ctx.actor_address(),generation),host:None,turn:None,travel:None,child_parent:None,child_budget:None,timed_steer:None,aerial:None,blast:None,flank:None,started:false,blocked:false,returning:false,program:0,death_finished:false,air_death:None}}
#[derive(Clone,Copy)] enum Next{None,Resume,State(u8),FinishDead}
unsafe extern "C" fn tick(ctx:&mut MonsterContext<'_>,action:ActionId){
 if !service::on_game_thread()||ctx.kind()!=KIND{return}
 // Never force an unqualified source task or interpret another actor's loaded resources.
 let bank=motion_ready(ctx);
 if bank {if let Some(asset)=appearance_asset(ctx){let _=garuba_native_control::appearance::apply(ctx,asset,true);}}
 let able=owner(ctx)&&bank&&quest_setup::actual_rank_and_hp(ctx);
 // Accepted death is a LOCAL pose/harvest on every peer, not an AI decision.
 let death_local=present(ctx)&&bank&&action.group==11&&matches!(action.slot,0|1)&&ctx.health().0==0;
 rage_consumer::drain(ctx);
 aerial::tick_objects(ctx,able);
 let next=STATES.with(|all|{
  let addr=ctx.actor_address();let seed=ctx.action_seed();
  let replace=all.1.get(&addr).is_none_or(|s|s.spawn!=ctx.spawn()||s.seed!=seed||s.wrapper!=action);
  if replace{if let Some(mut old)=all.1.remove(&addr){if let Some((f,_))=old.flank.as_mut(){f.close(ctx);}if let Some((a,_))=old.aerial.as_mut(){a.close(ctx);}if old.travel.is_some()||old.child_parent.is_some()||old.timed_steer.is_some(){travel::forget(addr);}if let Some((h,_,_))=old.host.as_mut(){h.close(ctx);}}
   let Some(g)=all.0.checked_add(1)else{return Next::None};all.0=g;all.1.insert(addr,new_state(ctx,g,action));}
  let s=all.1.get_mut(&addr).unwrap();
  if !able{travel::forget(addr);if let Some((f,_))=s.flank.as_mut(){f.close(ctx);s.flank=None;s.blocked=true;}if s.blast.take().is_some(){s.blocked=true;}if let Some((a,_))=s.aerial.as_mut(){a.close(ctx);s.aerial=None;s.blocked=true;}if let Some((h,_,_))=s.host.as_mut(){h.close(ctx);s.host=None;s.blocked=true;}if s.travel.is_some(){s.travel=None;s.blocked=true;}if !death_local{return Next::None}}
  // Native group11 is authoritative. Original 81AAE25C action slot2
  // begins row64 in flight and row65 only after real floor contact.
  if death_local {
   let phase=unsafe{read::<u32>(ctx.actor_address(),5160).and_then(|p|read::<u8>(p,417))};
   if phase==Some(255){s.death_finished=true;return Next::None}
   if s.death_finished||phase.is_none(){return Next::None}
   if !s.started{
    let mode=ctx.rule_state().move_mode;
    if mode==1 {
     let Some(mut air)=death::AirDeath::prepare(ctx)else{return Next::None};
     if !ctx.take_action_entry(){return Next::None}
     if !air.start(ctx){return Next::None}
     s.air_death=Some(air);s.started=true;return Next::None
    }
    if mode!=0||action.slot!=0||!ctx.take_action_entry(){return Next::None}
    reset_motion(ctx);ctx.set_motion_speed(1.0);ctx.play_clip_blended(68,0,2.);s.started=true;return Next::None
   }
   let done=if let Some(air)=s.air_death.as_mut(){air.tick(ctx)}else{exact_end(ctx,68)};
   // Set terminal bit only after native finish_slain_motion commits 255.
   if done&&phase.is_some_and(|v|v!=0&&v!=255){return Next::FinishDead}return Next::None
  }
  if !able{return Next::None}
  // Native 10:0 (Sword King CommonLarge small flinch) maps to the original
  // Garuba reaction 4:0: 81AAD446 row61, then 81AADF88 -> 81AB2616(0,1,0).
  // Do not map the part-qualified 10:1, airborne reactions or altered source
  // protection into this generic branch. Native HP and mode are authoritative.
  if action==ActionId::new(10,0)&&ctx.health().0>0&&ctx.rule_state().move_mode==0 {
   if s.program==0{let Some(v)=actual_program(ctx)else{return Next::None};s.program=v;}
   if unsafe{read::<u32>(ctx.actor_address(),29428)}!=Some(s.program){return Next::None}
   if !s.started{
    if !ctx.take_action_entry(){return Next::None}
    reset_motion(ctx);ctx.set_motion_speed(1.0);ctx.play_clip_blended(61,0,2.);s.started=true;return Next::None
   }
   if exact_end(ctx,61)&&!s.returning{reset_motion(ctx);s.returning=true;return Next::State(1)}
   return Next::None
  }
  if s.blocked{return Next::None}
  if action.group!=3||!matches!(action.slot,170|171|190..=220){return Next::None}
  if s.program==0{let Some(v)=actual_program(ctx)else{return Next::None};s.program=v;}
  if unsafe{read::<u32>(ctx.actor_address(),29428)}!=Some(s.program)||!correct_cursor(ctx,action){
   // Reentry or owner switch cannot reuse a stale source cursor.
   if let Some((a,_))=s.aerial.as_mut(){a.close(ctx);}s.aerial=None;s.blast=None;if let Some((f,_))=s.flank.as_mut(){f.close(ctx);}s.flank=None;
   if let Some((h,_,_))=s.host.as_mut(){h.close(ctx);}s.host=None;s.blocked=true;return Next::None
  }
  let speed=1.0; // 816A12B0 / 8173D710 unmodified source actor speed; no unproven rage multiplier.
  if s.returning{return Next::Resume}
  if action==ActionId::new(3,170){
   if !s.started&&!quest_setup::actual_initial_damage(ctx){return Next::None}
   // 81AA9BCC: source row70, original row table blend=8, wait motion-active clear, reset motion and return main state1.
   if !s.started{if ctx.take_action_entry(){rage_consumer::birth(ctx,s.generation);ctx.play_clip_blended(70,0,8.);s.started=true;}return Next::None}
   if exact_end(ctx,70){reset_motion(ctx);s.returning=true;return Next::Resume}return Next::None
  }
  if action==ActionId::new(3,171){
   if !s.started{if !ctx.take_action_entry(){return Next::None}s.started=true;}
   if ctx.health().0==0{return Next::None}
   if ctx.in_battle()&&ctx.primary_hunter().is_some()&&ctx.primary_target_position().is_some(){return Next::State(4+u8::from(ctx.is_enraged()))}
   // 0:1 source idle, literal row1. No fabricated target or rerolled ticket.
   let idle=if ctx.is_enraged(){31}else{1};
   if ctx.character().packed_motion()!=idle||exact_end(ctx,idle){ctx.play_clip_blended(idle,0,if idle==31{0.}else{6.});}
   return Next::None
  }
  if action.group!=3||!(190..=220).contains(&action.slot)||ctx.health().0==0{return Next::None}
  if !s.started{
   let Some(yaw)=ctx.target_yaw()else{return Next::None};let angle=(yaw.units().wrapping_sub(ctx.yaw())as i16).unsigned_abs()>3641;
   // 23489 original rank7 and original 343/344 both take the default source branch (not stage278).
   if !ctx.take_action_entry(){return Next::None}
   // Preserve the exact original EMC tickets. Unsupported entire macro or unavailable
   // verified prior source state is rejected BEFORE turn/body admission, never a fake closure.
   // Native debug candidate only: this biases played distribution; never release/install.
   let source=action.slot-190;
   let permitted=match source {
    3|4|5|18|19=>true,
    6|7=>stage_travel::source_far_return(ctx), // source 81AABD20/81AABDB6 phase0 only; no attack coverage
    8=>travel::TimedSteer::new(ctx).is_some(),
    21..=25=>travel::Travel::qualifies(ctx),
    // Exact source world rows must be present before these branches can be
    // admitted. Their controllers/FX still incomplete, so fail closed.
    16=>aerial::qualifies(ctx,garuba_native_control::multi_aerial::Route::Fourteen),
    17=>aerial::qualifies(ctx,garuba_native_control::multi_aerial::Route::Fifteen),
    9=>aerial::flank_qualifies(ctx),
    10=>aerial::blast_qualifies(ctx),
    _=>false,
   };
   if !permitted{diagnose_reject(ctx,source);s.started=true;s.returning=false;s.blocked=true;reset_motion(ctx);return Next::State(1)}
   if s.execution.begin(source,angle,343,None).is_err(){s.blocked=true;return Next::None}s.started=true;
  }
  if let Some((turn,t))=s.turn.as_mut(){
   ctx.set_motion_speed(speed);
   if !turn.tick(ctx,speed){if let Some((h,_,_))=s.host.as_mut(){h.close(ctx);}s.host=None;s.blocked=true;return Next::None}
   if s.host.is_none(){
    // 81AA9D88 has an actual target-turn completion substate and only then
    // 81AB2616(0,1,0) resumes the original macro's translated continuation.
    if !exact_end(ctx,turn.row()){return Next::None}
    if !turn.done(){s.blocked=true;return Next::None}
    reset_motion(ctx);
    if s.execution.complete(Completion::Finished(NativeClosure{request:*t,original_controller_closed:true,saved_continuation_resumed:true,native_phase_closed:true,required_child_closed:true})).is_err(){s.blocked=true;return Next::None}
    s.turn=None;
   }
  }
  if let Some((f,t))=s.flank.as_mut(){
   match f.tick(ctx,&mut s.execution,s.generation){
    aerial::Result::Playing=>return Next::None,
    aerial::Result::Invalid=>{f.close(ctx);s.blocked=true;return Next::None},
    aerial::Result::Closed=>{
     f.close(ctx);
     let receipt=NativeClosure{request:*t,original_controller_closed:true,saved_continuation_resumed:true,native_phase_closed:true,required_child_closed:true};
     if s.execution.complete(Completion::Finished(receipt)).is_err(){s.blocked=true;return Next::None}
     reset_motion(ctx);s.flank=None;
    }
   }
  }
  if let Some((b,t))=s.blast.as_mut(){
   match b.tick(ctx,&mut s.execution,s.generation){
    aerial::Result::Playing=>return Next::None,
    aerial::Result::Invalid=>{s.blocked=true;return Next::None},
    aerial::Result::Closed=>{
     let receipt=NativeClosure{request:*t,original_controller_closed:true,saved_continuation_resumed:true,native_phase_closed:true,required_child_closed:true};
     if s.execution.complete(Completion::Finished(receipt)).is_err(){s.blocked=true;return Next::None}
     reset_motion(ctx);s.blast=None;
    }
   }
  }
  if let Some((a,t))=s.aerial.as_mut(){
   match a.tick(ctx,&mut s.execution,s.generation,QUEST){
    aerial::Result::Playing=>return Next::None,
    aerial::Result::Invalid=>{a.close(ctx);s.blocked=true;return Next::None},
    aerial::Result::Closed=>{
     let receipt=NativeClosure{request:*t,original_controller_closed:true,saved_continuation_resumed:true,native_phase_closed:true,required_child_closed:true};
     if s.execution.complete(Completion::Finished(receipt)).is_err(){s.blocked=true;return Next::None}
     reset_motion(ctx);s.aerial=None;
    }
   }
  }
  if let Some((travel,parent))=s.travel.as_mut(){
   match travel.tick(ctx){
    travel::Result::Moving=>return Next::None,
    travel::Result::Invalid=>{s.blocked=true;return Next::None},
    travel::Result::Child=>{
     let parent=*parent;
     let Ok(child)=s.execution.begin_travel_child(parent)else{s.blocked=true;return Next::None};
     let binding=Binding{source:child.action,row:97,native:action,quest:QUEST,area:ctx.character().area()};
     let Some(h)=Host::start_literal(ctx,child,binding,true)else{s.blocked=true;return Next::None};
     s.host=Some((h,child,97));s.child_parent=Some(parent);s.child_budget=Some(travel.remaining());s.travel=None;return Next::None
    }
   }
  }
  if let Some((h,t,row))=s.host.as_mut(){
   if t.action==Action(3,6){
    let ch=ctx.character();let f=ch.motion_frame();
    if ch.packed_motion()==84{
     if !s.timed_steer.as_mut().is_some_and(|v|v.tick(ctx))||!ctx.set_flying(!f.ended&&f.frame>=100.&&f.frame<200.){h.close(ctx);s.blocked=true;return Next::None}
    }
   }
   if t.action==Action(3,16){
    // 81AAC1F2 + 817333AA original mode1 F44..286. 81AAE25C mode1
    // is an actual airborne fall state (row64, descend, ground collision -> row65).
    // Native GU BC8B0 provides the ground/flying transition and wall probes.
    let ch=ctx.character();let f=ch.motion_frame();
    if ch.packed_motion()==83&&f.blend==0.&&!ctx.set_flying(!f.ended&&f.frame>=44.&&f.frame<286.){h.close(ctx);s.blocked=true;return Next::None}
   }
   match h.tick(ctx,&mut s.execution,s.generation,[t.action.0,t.action.1],*row){
    Tick::Playing=>return Next::None,
    Tick::NativeMotionEnded=>{
     // Source 3:1/2 fixed turn and 3:3/16/31 literal controllers have direct closures.
     // Both reset motion and enter 81AB2616(0,1,0) after the original motion active flag clears.
     // This is the translated local source continuation, not the GU EMC resume yet.
     if !matches!(t.action,Action(3,1)|Action(3,2)|Action(3,3)|Action(3,6)|Action(3,16)|Action(3,31))||s.turn.is_some_and(|(turn,_)|!turn.done()){s.blocked=true;h.close(ctx);return Next::None}
     h.close(ctx);reset_motion(ctx);
     if t.action==Action(3,6)&&!s.timed_steer.take().is_some_and(|a|a.finish(ctx)){s.blocked=true;return Next::None}
     let receipt=NativeClosure{request:*t,original_controller_closed:true,saved_continuation_resumed:true,native_phase_closed:true,required_child_closed:true};
     if let Some(parent)=s.child_parent.take(){
      if s.execution.close_travel_child(receipt)!=Ok(parent){s.blocked=true;return Next::None}
      if s.execution.complete(Completion::Finished(NativeClosure{request:parent,..receipt})).is_err(){s.blocked=true;return Next::None}
      let Some(budget)=s.child_budget.take()else{s.blocked=true;return Next::None};travel::commit(ctx,budget);
     }else if s.execution.complete(Completion::Finished(receipt)).is_err(){s.blocked=true;return Next::None}
     s.host=None;s.turn=None;
    }
    Tick::Unbound|Tick::Interrupted=>{h.close(ctx);s.blocked=true;return Next::None}
   }
  }
  // A missing original controller must NOT be skipped or substituted with a new roll.
  match s.execution.advance(|a|matches!(a,Action(1,3)|Action(1,4)|Action(1,5..=9)|Action(3,1)|Action(3,2)|Action(3,3)|Action(3,4)|Action(3,5)|Action(3,6)|Action(3,7)|Action(3,8)|Action(3,14)|Action(3,15)|Action(3,16)|Action(3,31))){
   Ok(Step::Request(t))=>{
    ctx.set_motion_speed(speed);
    match t.action{
     Action(1,3)|Action(1,4)=>{
       if let Some(turn)=Turn::target(ctx,t.action,speed){ctx.play_clip_blended(turn.row(),0,2.);s.turn=Some((turn,t));}else{s.blocked=true;}
     }
     Action(1,5..=9)=>{
       if let Some(walk)=travel::Travel::start(ctx,t.action){s.travel=Some((walk,t));}else{s.blocked=true;}
     }
     Action(3,4)|Action(3,5)=>{
       // Source phase0: 81AABD72 / 81AABE08. This is an actual intentional
       // no-motion source exit (distance > 1000), not a strike or failed attack.
       if !stage_travel::source_far_return(ctx){s.blocked=true;return Next::None}
       reset_motion(ctx);
       let receipt=NativeClosure{request:t,original_controller_closed:true,saved_continuation_resumed:true,native_phase_closed:true,required_child_closed:true};
       if s.execution.complete(Completion::Finished(receipt)).is_err(){s.blocked=true;return Next::None}
       forge::log::prelude::debug!("garuba source stage travel phase0 far exit, no attack");
     }
     Action(3,7)=>{if let Some(f)=aerial::Flank::start(ctx,t,action,QUEST){s.flank=Some((f,t));}else{s.blocked=true;}},
     Action(3,8)=>{if let Some(b)=aerial::Blast::start(ctx,t,action){s.blast=Some((b,t));}else{s.blocked=true;}},
     Action(3,14)|Action(3,15)=>{if let Some(a)=aerial::Aerial::start(ctx,t,action){s.aerial=Some((a,t));}else{s.blocked=true;}},
     Action(3,1)|Action(3,2)=>{
       let row=if t.action==Action(3,1){55}else{56};
       let binding=Binding{source:t.action,row,native:action,quest:QUEST,area:ctx.character().area()};
       if let (Some(h),Some(turn))=(Host::attach(ctx,t,binding),Turn::fixed(t.action,row)){
        ctx.play_clip_blended(row,0,2.);s.host=Some((h,t,row));s.turn=Some((turn,t));
       }else{s.blocked=true;}
     }
     _=>{
      if t.action==Action(3,6){let Some(steer)=travel::TimedSteer::new(ctx)else{s.blocked=true;return Next::None};s.timed_steer=Some(steer);}
      let Some((row,_))=single_literal(t.action)else{s.blocked=true;return Next::None};let binding=Binding{source:t.action,row,native:action,quest:QUEST,area:ctx.character().area()};
      if let Some(h)=Host::start_literal(ctx,t,binding,true){s.host=Some((h,t,row));}else{s.blocked=true;}
     }
    }
    Next::None
   }
   Ok(Step::ReturnToOriginalTable)=>{s.returning=true;Next::Resume}
   Ok(Step::AwaitReceipt)=>Next::None,
   Err(_)=>{s.blocked=true;Next::None}
  }
 });
 // Dispatch native interpreter outside state lock: engine may call us synchronously.
 match next{Next::Resume=>ctx.resume_emc(),Next::State(n)=>ctx.resume_emc_at_state(n),Next::FinishDead=>ctx.finish_slain_motion(),Next::None=>{}}
}
extern "C" fn bind(){if let Err(e)=mhfz_sdk::monster::register_port(&DEFINITION){forge::log::prelude::error!("garuba native candidate: {e:?}");}}
extern "C" fn boot(){if !quest_setup::register(){forge::log::prelude::error!("garuba NOT ACTIVE: source stat/map registration unavailable");return}monster::when_ready(bind);}
mod entrypoint{#[forge::entry] fn start(){mhgu_sdk::stage::when_ready(super::boot);}}
