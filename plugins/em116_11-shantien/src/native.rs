//! Private integration through the team's actual SPC7 and behavior registries.
//! No serializable IDs are authored by this plugin and Forge start is inert.
extern crate alloc;
use self::alloc::boxed::Box;
use core::ptr::{read_volatile,write_volatile};
use mhgu_sdk::{monster::{ActionId,MonsterDefinition,MonsterEntity,MonsterKind,
 behavior::BehaviorHooks,context::MonsterContext,direction::AttackDirection,species::{SpeciesDefinition,SpeciesIcon,SpeciesName}},
 service::on_game_thread};
use crate::{rd,SESSION_MAGIC,presentation,runtime,landing,phase,binder,binder_pull,handoff};
use crate::resources::BODY_RESOURCES;

#[derive(Clone,Copy)]
struct NativeState { kind:u16, active:u32, scene:u32, descriptor:u32, counter:u32, actor:u32, lease:u32, revision:u8, set_id:u16,
 #[cfg(feature="native-arena-local")]
 arena_reaction:bool,
 #[cfg(feature="native-arena-local")]
 arena_discovered:bool,
 #[cfg(feature="formal-original-deck")]
 source_phase:u8,
 #[cfg(feature="formal-original-deck")]
 deck_reaction:Option<u8>,
 #[cfg(feature="formal-original-deck")]
 deck_pending:bool,
 #[cfg(feature="formal-original-deck")]
 last_battle_area:u8,
 #[cfg(feature="formal-original-deck")]
 camp_origin:u8,
 #[cfg(feature="formal-original-deck")]
 camp_seen:bool,
}
const ZERO:NativeState=NativeState{kind:0,active:0,scene:0,descriptor:0,counter:0,actor:0,lease:0,revision:0,set_id:u16::MAX,
 #[cfg(feature="native-arena-local")]
 arena_reaction:false,
 #[cfg(feature="native-arena-local")]
 arena_discovered:false,
 #[cfg(feature="formal-original-deck")]
 source_phase:0,
 #[cfg(feature="formal-original-deck")]
 deck_reaction:None,
 #[cfg(feature="formal-original-deck")]
 deck_pending:true,
 #[cfg(feature="formal-original-deck")]
 last_battle_area:0,
 #[cfg(feature="formal-original-deck")]
 camp_origin:0,
 #[cfg(feature="formal-original-deck")]
 camp_seen:false,
};
static mut STATE:NativeState=ZERO;
static CLASS77_DIRECTIONS:[AttackDirection;10]=[
 AttackDirection::OwnerAtSpawn(0),AttackDirection::OwnerAtSpawn(0),
 AttackDirection::OwnerAtSpawn(0),AttackDirection::OwnerAtSpawn(0),
 AttackDirection::OwnerAtSpawn(0),AttackDirection::OwnerAtSpawn(0),
 AttackDirection::OwnerAtSpawn(0),AttackDirection::OwnerAtSpawn(0),
 AttackDirection::Native,AttackDirection::Native,
];
#[cfg(feature="original-collapse-development")]
const DECK_ROWS:usize=if cfg!(feature="formal-original-deck"){64}else{60};
#[cfg(feature="original-collapse-development")]
static DECK_DIRECTIONS:[AttackDirection;DECK_ROWS]={
 let mut d=[AttackDirection::Native;DECK_ROWS];
 let mut i=0;
 while i<8{d[i]=AttackDirection::OwnerAtSpawn(0);i+=1}
 d[46]=AttackDirection::OwnerAtSpawn(0);d[47]=AttackDirection::OwnerAtSpawn(0);
 d[48]=AttackDirection::OwnerAtSpawn(0);d[49]=AttackDirection::OwnerAtSpawn(0);
 d[50]=AttackDirection::OwnerAtSpawn(8192);d[51]=AttackDirection::OwnerAtSpawn(0);
 d[52]=AttackDirection::OwnerAtSpawn(16384);
 d[53]=AttackDirection::OwnerAtSpawn(0);d[54]=AttackDirection::OwnerAtSpawn(0);
 d[55]=AttackDirection::OwnerAtSpawn(0);
 d[56]=AttackDirection::OwnerAtSpawn(0);d[57]=AttackDirection::OwnerAtSpawn(0);
 d[58]=AttackDirection::OwnerAtSpawn(0);d[59]=AttackDirection::OwnerAtSpawn(0);
 #[cfg(feature="formal-original-deck")]
 let d=crate::action_batch::deck_directions(d);
 d
};
static HOOKS:BehaviorHooks=BehaviorHooks {on_spawn:Some(spawn),on_action_tick:Some(tick),..BehaviorHooks::EMPTY};
// Target choice is separate from the local facility/camera owner.
// The roster's active-area/excluded tests do not include the separate
// 27BCD0 flag and real uPlayerQuest HP check. Use the same predicate for
// admission AND the selected target, not only when a later move consumes it.
#[inline(never)]
fn eligible_source_hunter(ctx:&MonsterContext<'_>,slot:u8)->Option<(u32,[f32;3])>{
 let hunter=ctx.hunter_in_area_by_slot(slot)?;
 let actor=hunter.actor_address();let pos=hunter.character().position();
 (actor!=0&&actor!=ctx.actor_address()&&hunter.area()==ctx.character().area()&&hunter.is_quest()&&
     unsafe{hunter.is_alive()&&runtime::stock1(0x27bcd0,actor)==1}&&pos.into_iter().all(f32::is_finite)).then_some((actor,pos))
}
#[inline(never)]
pub(super) fn select_live_hunter(ctx:&mut MonsterContext<'_>)->Option<u8>{
 if !ctx.locally_owned()||ctx.health().0==0{return None}
 let recognized=ctx.detected_hunters();
 if let Some(slot)=ctx.primary_hunter().filter(|_|selected_hunter(ctx).is_some()){return Some(slot)}
 let own=ctx.simulation_position();
 let (candidate,actor,_,_)= (0u8..4).filter_map(|i|{
   let (actor,p)=eligible_source_hunter(ctx,i)?;let x=p[0]-own[0];let y=p[1]-own[1];let z=p[2]-own[2];let d=x*x+y*y+z*z;
   d.is_finite().then_some((i,actor,d,recognized&(1<<i)==0))
 }).min_by(|a,b|a.3.cmp(&b.3).then_with(||a.2.total_cmp(&b.2)))?;
 if recognized&(1<<candidate)==0{ctx.engage_hunter(candidate);}
 if ctx.detected_hunters()&(1<<candidate)==0{return None}
 if ctx.primary_hunter()!=Some(candidate){ctx.track_hunter(candidate);}
 // Read the actual native target actor again after the tracking write;
 // it can differ from the roster slot during target or room transition.
 (ctx.primary_hunter()==Some(candidate)&&selected_hunter(ctx)==Some(actor)).then_some(candidate)
}
// Source target must be an acknowledged native primary hunter, not the facility user.
#[inline(never)]
pub(super) fn selected_hunter(ctx:&MonsterContext<'_>)->Option<u32>{
 let slot=ctx.primary_hunter()?;
 if slot>=4||ctx.detected_hunters()&(1<<slot)==0{return None}
 let (actor,_)=eligible_source_hunter(ctx,slot)?;
 (ctx.primary_hunter_actor()?.actor_address()==actor).then_some(actor)
}
pub(super) fn local_quest_hunter()->Option<u32>{
 let h=unsafe{mhgu_sdk::hunter::Hunter::local()}?;
 h.is_quest().then_some(h.actor_address()).filter(|&a|a!=0)
}
pub(super) fn source_actor_scope(ctx:&MonsterContext<'_>,lease:u32)->bool{
 let s=get();
 #[cfg(feature="formal-original-deck")]
 if s.camp_seen||s.camp_origin!=0||!formal_live_actor(s,ctx.actor_address()){return false}
 s.actor==ctx.actor_address()&&s.lease==lease&&lease!=0&&s.active!=0&&ctx.locally_owned()&&ctx.health().0>0&&
    landing::profile_scope(ctx.character().area(),lease)
}
fn get()->NativeState{unsafe{read_volatile(&raw const STATE)}}
fn set(s:NativeState){unsafe{write_volatile(&raw mut STATE,s)}}
pub(crate) fn has_attached_actor()->bool{get().actor!=0}
pub(crate) fn solo()->Option<(u32,u32)>{
 let base=forge::mem::text_addr();
 unsafe{
   let q=rd::<u32>(base+0x188ad90);
   let n=rd::<u32>(base+0x18843f0);
   let r=rd::<u32>(base+0x1885b58);
   if q==0||n==0||r==0||rd::<u32>(n+520)!=0||rd::<u8>(n+1598)!=0{return None}
   if rd::<u32>(q+76)!=1||rd::<u8>(q+80)!=2||rd::<u8>(q+85)!=0{return None}
   let mut it=rd::<[u32;4]>(r+28).into_iter().filter(|&actor|actor!=0);
   if it.next().is_none()||it.next().is_some(){return None}
   let d=rd::<u32>(q+164);
   (d!=0).then_some((q,d))
 }
}
#[cfg(feature="formal-original-deck")]
pub(super) fn network_session()->Option<(u32,u32)>{
 let party=crate::quest_party::network_hunt()?;
 let base=forge::mem::text_addr();
 let q=unsafe{rd::<u32>(base+0x188ad90)};if q==0{return None}
 let d=unsafe{rd::<u32>(q+164)};
 (d!=0&&unsafe{rd::<u32>(d+8)}==party.quest&&unsafe{rd::<u8>(d+16)}==71&&crate::formal_deck::quest_level(party.quest).is_some()).then_some((q,d))
}
fn source_session()->Option<(u32,u32)>{
 #[cfg(feature="formal-original-deck")] if let Some(x)=network_session(){return Some(x)}
 solo()
}
/// A local developer harness may register one already authorized private kind.
/// Do not invoke for an arbitrary numeric ID; registration lasts until process exit.
/// No quest writes, spawned objects or global edits are performed by this entry.
#[cfg(not(feature="formal-original-deck"))]
#[unsafe(no_mangle)]
pub extern "C" fn shantien_native_register(packed:u32,abi:u32)->u32{ register(packed,abi) }
pub(crate) fn register(packed:u32,abi:u32)->u32{
 if !on_game_thread()||crate::ds_sdk::runtime::get().is_none()||abi!=SESSION_MAGIC||packed>0xfff||get().kind!=0{return 0}
 let k=MonsterKind::new(packed as u16);
 if !k.is_valid_large(){return 0}
 let spec=SpeciesDefinition::custom(k,BODY_RESOURCES,
   SpeciesName::Single(c"Shantien"),SpeciesIcon::Atlas(10));
 // Native recognition is required in numbered hunts. It must not write
 // the Frontier source phase, which the formal owner holds separately.
 #[cfg(any(feature="native-arena-local",feature="formal-original-deck"))]
 let spec=SpeciesDefinition{alerts_hunters:Some(true),..spec};
 let spec=Box::leak(Box::new(spec));
 let directions:&[AttackDirection]=&CLASS77_DIRECTIONS;
 #[cfg(feature="original-collapse-development")]
 let directions=if crate::private_host::wants_deck_ground(k.get()){&DECK_DIRECTIONS[..]}else{directions};
 let ent=MonsterEntity{on_hunter_hit:Some(crate::ds_observe),hooks:Some(&HOOKS),directions:Some(directions),
  #[cfg(feature="formal-original-deck")]
  replication:Some(mhgu_sdk::monster::Replication::Checked(&crate::body_network::CODEC)),
  ..MonsterEntity::new(spec)};
 let entities=Box::leak(Box::new([ent]));
 if !crate::ds_sdk::monster::accepts_variant(entities){forge::log::prelude::error!("variant species mismatch");return 0}
 if crate::DS_PORT.register(&MonsterDefinition{entities,on_destroy:Some(destroyed)}, mhfz_sdk::monster::register_port).inspect(|_|{forge::log::prelude::info!("DS140 register shantien-local-11023585");}).is_err(){return 0}
 set(NativeState{kind:packed as u16,..ZERO});1
}
/// Arm only an already active, explicitly selected private host session. Can
/// be called before the body has finished native async loading.
#[cfg(not(feature="formal-original-deck"))]
#[unsafe(no_mangle)]
pub extern "C" fn shantien_native_arm(abi:u32,epoch:u32)->u32{ arm(abi,epoch) }
pub(crate) fn arm(abi:u32,epoch:u32)->u32{
 if !on_game_thread()||abi!=SESSION_MAGIC||epoch==0{return 0}
 let mut s=get();
 if s.kind==0||s.actor!=0||s.active!=0{return 0}
 let Some((g,d))=source_session() else{return 0};
 s.scene=g;s.descriptor=d;s.active=epoch;set(s);presentation::prepare();crate::flight_fx::prepare();
 #[cfg(feature="original-collapse-development")]
 {crate::volcano_fx::prepare();crate::volcano_voice::prepare();
  if crate::private_host::wants_deck_ground(s.kind){crate::volcano_fx::prepare_deck();}
 }
 1
}
fn accept(ctx:&mut MonsterContext<'_>){
 #[cfg(feature="native-arena-local")]
 {
   if !arena_present(ctx){return}
   if get().active==0{crate::private_host::arm_arena(ctx);}
 }
 #[cfg(feature="formal-original-deck")]
 if get().active==0{crate::private_host::arm_formal_deck(ctx);}
 let mut s=get();
 let identity=ctx.spawn();
 if s.kind==0||identity.kind!=s.kind||s.active==0||source_session()!=Some((s.scene,s.descriptor))||
   !ctx.locally_owned()||!ctx.in_active_area()||ctx.health().0==0||ctx.roster_slot().is_none(){return}
 let actor=ctx.actor_address();
 if s.actor!=0{return}
 #[cfg(feature="formal-original-deck")]
 let transfer=if crate::quest_party::network_hunt().is_some(){Some(crate::source_checkpoint::admission(ctx))}else{None};
 #[cfg(feature="formal-original-deck")]
 if transfer.as_ref().is_some_and(|x|matches!(x,crate::source_checkpoint::Admission::Unavailable)){return}
 // Validates the exact original-derived BDD and TUN, native backing actor
 // and resource pointers. Never populate them by hand for a spawned actor.
 // Native 0xADB3C runs stock first; arming here cannot replay a selected clip.
 let serial=s.counter.wrapping_add(1).max(1);
 let rc=unsafe{crate::shantien_pilot_attach(actor,SESSION_MAGIC,serial)};
 if rc!=1{return}
 #[cfg(feature="formal-original-deck")]
 forge::log::prelude::info!("T156 R48 attached actor={} lease={}",actor,serial);
 #[cfg(not(feature="native-arena-local"))]
 landing::bind(ctx,serial);
 #[cfg(feature="formal-original-deck")]
 {
   s.last_battle_area=ctx.character().area();
   match &transfer{
     Some(crate::source_checkpoint::Admission::Resume(c))=>{s.source_phase=c.phase;s.deck_pending=c.pending;s.deck_reaction=None;}
     Some(crate::source_checkpoint::Admission::Formation(r))=>{s.source_phase=r.phase;s.deck_pending=r.pending;s.deck_reaction=None;}
     Some(crate::source_checkpoint::Admission::Volcano(_)|crate::source_checkpoint::Admission::FinalReturn(_)|crate::source_checkpoint::Admission::Terminal(_))=>{s.source_phase=3;s.deck_pending=false;s.deck_reaction=None;}
     _=>{}
   }
 }
 s.actor=actor;s.lease=serial;s.counter=serial;s.revision=identity.revision;s.set_id=identity.set_id;set(s);
 #[cfg(feature="formal-original-deck")]
 let formation_count=transfer.as_ref().and_then(|t|match t{crate::source_checkpoint::Admission::Formation(r)=>Some(r.courage),_=>None});
 #[cfg(feature="formal-original-deck")]
 if let Some(t)=transfer{
   if !matches!(&t,crate::source_checkpoint::Admission::Initial){OPEN_TICKS.store(60,core::sync::atomic::Ordering::Relaxed);}
   if let crate::source_checkpoint::Admission::Volcano(a)=&t{
     if !crate::collapse_network::activate_arrival(ctx,serial,*a){detach(actor);return}
   }
   if let crate::source_checkpoint::Admission::FinalReturn(r)=&t{
     if !crate::handoff::adopt_settled_final(ctx,serial,*r)||!crate::final_live::adopt_final(ctx,serial,*r)||!crate::volcano_opening::resume_return(ctx,serial,*r){detach(actor);return}
   }
   if let crate::source_checkpoint::Admission::Terminal(r)=&t{if !crate::collapse_checkpoint::resume(ctx,serial,*r){detach(actor);return}}
   if let crate::source_checkpoint::Admission::Formation(r)=&t{if !crate::formation_checkpoint::resume(ctx,serial,*r){detach(actor);return}}
   if !crate::source_checkpoint::attached(ctx,t){detach(actor);return}
 }
 if crate::private_host::exact_armed(s.scene,s.descriptor){
   crate::air_courage::bind(actor,serial);
   #[cfg(feature="formal-original-deck")] if let Some(c)=formation_count{if !crate::air_courage::resume_count(actor,serial,c){detach(actor);return}}
   #[cfg(feature="formal-original-deck")]
   {crate::binder_hud::install();crate::midphase_live::install_flight();}
   #[cfg(all(feature="original-collapse-development",not(feature="formal-original-deck")))]
   crate::battle_music::prepare(s.kind);
 }
}
unsafe extern "C" fn spawn(ctx:&mut MonsterContext<'_>){
    #[cfg(feature="formal-original-deck")] crate::source_checkpoint::listen();
    crate::ds_sdk::lifecycle::spawn(ctx);
    #[cfg(feature="formal-original-deck")]
    OPEN_TICKS.store(0,core::sync::atomic::Ordering::Relaxed);
accept(ctx)}
#[cfg(feature="formal-original-deck")]
static OPEN_TICKS:core::sync::atomic::AtomicU32=core::sync::atomic::AtomicU32::new(0);

#[cfg(feature="formal-original-deck")]
pub(super) fn trace_attach()->bool{
 matches!(OPEN_TICKS.load(core::sync::atomic::Ordering::Relaxed),1|59|179)
}
#[cfg(feature="formal-original-deck")]
fn initial_body(ctx:&mut MonsterContext<'_>){
 // R33 MOD: 0..3 (texture 08) and 14..25 (07) are secondary skins.
 // 12/13 repeat every triangle of 8/9. Keep 11's independent strips.
 for group in 0..26 {ctx.set_draw_group_visible(group,(4..=11).contains(&group));}
}
unsafe extern "C" fn tick(ctx:&mut MonsterContext<'_>,action:ActionId){
    #[cfg(feature="formal-original-deck")] crate::source_checkpoint::listen();
    crate::ds_sdk::lifecycle::frame(ctx,action);
    #[cfg(feature="formal-original-deck")] if ctx.health().0==0{crate::private_host::observe_native_hp_zero(ctx);}
    #[cfg(feature="formal-original-deck")]
    {crate::world_child_fx::collapse_net::tick(ctx);crate::world_special::net::retire_identity(ctx);crate::stationary_world_network::retire_identity(ctx);crate::primary_contact_network::retire_identity(ctx);if !ctx.locally_owned(){if get().actor==ctx.actor_address(){detach(ctx.actor_address());}crate::body_network::replica_tick(ctx);crate::original_motion_fx::peer::replica_tick(ctx);crate::volcano_fx::peer::replica_tick(ctx);crate::collapse_network::replica_tick(ctx);crate::binder_pull::net::peer_tick(ctx);crate::binder::network::visualnet::peer_tick(ctx);crate::primary_contact_network::replica_tick(ctx);crate::storm_network::replica_tick(ctx);crate::stationary_world_network::replica_tick(ctx);crate::world_special::net::replica_tick(ctx);if let Some(p)=crate::body_network::replica_phase(ctx){crate::binder::network::pickup_tick(ctx,p);}return}else{crate::storm_network::retire_replica(ctx);}}

    if crate::DS_PORT.first_tick(){forge::log::prelude::info!("DS140 tick shantien-local-11023585 actor={}",ctx.actor_address());}

 let mut s=get();let actor=ctx.actor_address();
 if s.actor!=0&&s.actor!=actor{return}
 #[cfg(feature="formal-original-deck")]
 if s.actor==actor&&actor!=0 {
   // GU still owns the dead actor through the slay tally and carve window.
   // A retired pilot must not reacquire its actor on a later corpse tick.
   if s.lease==0{return}
   let id=ctx.spawn();
   if ctx.health().0==0&&(id.kind,id.set_id,id.revision)==(s.kind,s.set_id,s.revision){
     forge::log::prelude::info!("T156 hp_zero actor={} lease={} area={} phase={}",actor,s.lease,ctx.character().area(),s.source_phase);
     crate::midphase_live::cancel(ctx,s.lease);
     release_pilot(actor,true);
     return
   }
 }
 if s.active!=0&&source_session()!=Some((s.scene,s.descriptor)){
   if s.actor==actor {detach(actor)} else if s.actor==0{s.active=0;set(s);}
   return
 }
 if s.actor==0 {accept(ctx);s=get();}
 #[cfg(feature="formal-original-deck")]
 if ctx.character().area()==1&&ctx.in_active_area()&&ctx.health().0>0 {
   let frame=OPEN_TICKS.fetch_add(1,core::sync::atomic::Ordering::Relaxed);
   if frame==0||frame==59&&ctx.character().draw_group_visible(3){initial_body(ctx);}
   if matches!(frame,0|59|179)||frame%600==599{
     if s.source_phase==2{
       forge::log::prelude::info!("T156 R48 flight pos={:?} yaw={} outside={}",ctx.simulation_position(),ctx.yaw(),!landing::in_box(ctx.simulation_position()));
     }
     forge::log::prelude::info!("T156 R48 deck phase={} hp={:?} slot={} pending={} landing={} busy={} mid={} final={}",
       s.source_phase,ctx.health(),action.slot,s.deck_pending,landing::busy(s.lease),runtime::phase_lease_busy(actor,s.lease),
       crate::midphase_live::shantien_midphase_source_status(SESSION_MAGIC,actor),
       crate::final_live::shantien_final_source_status(SESSION_MAGIC,actor));
     forge::log::prelude::info!("T156 R48 frame={} solo={} armed={} lease={} group={} clip={} sample={} detection={} target={:?} emc={:?}",
       frame,solo().is_some(),s.active,s.lease,action.group,ctx.character().packed_motion(),ctx.character().motion_frame().frame,ctx.detected_hunters(),ctx.primary_hunter(),ctx.emc_position());
   }
 }
 if s.actor!=actor{return}
 let id=ctx.spawn();
 if id.kind!=s.kind||id.set_id!=s.set_id||id.revision!=s.revision||ctx.health().0==0||!ctx.locally_owned(){
   detach(actor);return
 }
 // The clock belongs to the live actor, not the move. Run before any
 // deck/phase/reaction return and before a new source marker can rearm it.
 #[cfg(feature="formal-original-deck")]
 crate::deck_propeller::on_actor_tick(actor,s.lease,ctx.character().scene_frames());
 #[cfg(feature="formal-original-deck")]
 crate::deck_storm::tick(ctx,s.lease,s.source_phase);
 #[cfg(feature="formal-original-deck")]
 crate::deck_gong::pulse_tick(ctx,s.lease);
 #[cfg(feature="formal-original-deck")]
 crate::world_special::tick(ctx,s.lease);
 #[cfg(feature="formal-original-deck")]
 #[cfg(feature="formal-original-deck")] crate::volcano_fx::peer::begin(ctx,s.lease);
 let source_voice=crate::volcano_voice::capture(ctx,s.lease,action);
 #[cfg(feature="formal-original-deck")]
 let source_fx=crate::original_motion_fx::capture(ctx,s.lease,action,s.source_phase);
 #[cfg(feature="formal-original-deck")]
 crate::original_motion_fx::ordinary_ambient(ctx,s.lease,s.source_phase);
 #[cfg(feature="formal-original-deck")]
 crate::world_child_fx::prepare(ctx,s.lease);
 #[cfg(feature="native-arena-local")]
 arena_tick(ctx,action,s);
 #[cfg(not(feature="native-arena-local"))]
 original_stage_tick(ctx,action,s);
 #[cfg(feature="formal-original-deck")]
 {
   let after=get();if after.actor==actor&&after.lease==s.lease&&after.active!=0{crate::world_child_fx::tick(ctx,s.lease);}
 }
 #[cfg(feature="formal-original-deck")]
 if let Some(p)=source_fx {
   let after=get();
   if after.actor==actor&&after.lease==s.lease&&after.active!=0{crate::original_motion_fx::consume(ctx,p,after.source_phase);}
 }
 #[cfg(feature="formal-original-deck")]
 if let Some(p)=source_voice {
   let after=get();
   if after.actor==actor&&after.lease==s.lease&&after.active!=0{crate::volcano_voice::consume(ctx,p);}
 }
 #[cfg(feature="formal-original-deck")]
 {
   let after=get();
   if after.actor==actor&&after.lease==s.lease&&after.active!=0 {
     crate::body_network::owner_tick(ctx,after.source_phase);
     crate::party_route::publish(ctx,after.lease,after.source_phase);
     crate::original_motion_fx::peer::owner_tick(ctx,after.lease,after.source_phase);
     crate::volcano_fx::peer::owner_tick(ctx,after.lease);
     crate::primary_contact_network::owner_tick(ctx);
      crate::stationary_world_network::owner_tick(ctx);
     crate::binder::network::pickup_tick(ctx,after.source_phase);
     crate::binder::network::authority_tick(ctx,after.lease);
     crate::binder::network::stock_publish(ctx);
     crate::source_checkpoint::publish(ctx,checkpoint_clean(ctx,after));
     crate::formation_checkpoint::publish(ctx,if after.source_phase<=2&&!after.camp_seen&&after.camp_origin==0&&after.deck_reaction.is_none()&&!landing::busy(after.lease)&&!phase::running(actor,after.lease)&&!crate::final_live::running(actor,after.lease){crate::formation_checkpoint::capture(ctx,after.lease,after.deck_pending,after.source_phase)}else{None});
     crate::collapse_movie::publish(ctx,if after.source_phase==3&&ctx.character().area()==1{crate::final_live::movie_checkpoint(ctx,after.lease)}else{None});
     crate::collapse_checkpoint::publish(ctx,if after.source_phase==3&&ctx.character().area()==1{crate::collapse_checkpoint::capture(ctx,after.lease)}else{None});
     crate::volcano_checkpoint::publish(ctx,if after.source_phase==3{crate::volcano_opening::return_checkpoint(ctx,after.lease)}else{None});
   }
 }
 #[cfg(feature="formal-original-deck")] crate::volcano_fx::peer::end();
}
// A monster outside the displayed area can stop ticking. Remember only a
// confirmed camp visit for this live spawn. Never dereference it from STU1.
#[cfg(feature="formal-original-deck")]
pub(super) fn observe_camp(){
 let mut s=get();
 if s.actor==0||s.lease==0||s.active==0||solo()!=Some((s.scene,s.descriptor))||
    !crate::private_host::at_camp(s.scene,s.descriptor){return}
 if !s.camp_seen&&s.camp_origin==0{s.camp_seen=true;set(s);}
 if let Some(room)=crate::final_live::camp_exit(s.actor,s.lease)
    &&room==s.last_battle_area{
   crate::crash_route::camp_exit(room);
 }
}
// CommonLarge may switch between its two neutral slots while the private
// clip is still playing. Callers separately verify clip, owner and phase.
pub(super) fn same_driver(current:ActionId,expected:ActionId)->bool{
 current==expected||cfg!(feature="formal-original-deck")&&current.group==0&&expected.group==0&&
 current.slot<=1&&expected.slot<=1
}
#[cfg(feature="formal-original-deck")]
pub(super) fn finish_flinch(ctx:&mut MonsterContext<'_>,action:ActionId){
 if action.group!=10||!matches!(action.slot,0|1|7|8|14|15|20|21|114..=117)||
    ctx.current_action()!=action||!ctx.character().motion_ended()||ctx.health().0==0{return}
 let idle=ActionId::new(0,0);
 if ctx.request_action(idle,mhgu_sdk::monster::TransitionMode::Interrupt)&&ctx.current_action()==idle{
   ctx.set_motion_speed(1.);
   forge::log::prelude::info!("T156 R48 flinch ended slot={} area={}",action.slot,ctx.character().area());
 }
}
#[cfg(not(feature="native-arena-local"))]
fn original_stage_tick(ctx:&mut MonsterContext<'_>,action:ActionId,s:NativeState){
 #[cfg(feature="formal-original-deck")]
 let mut s=s;
 let actor=ctx.actor_address();
 #[cfg(feature="formal-original-deck")]
 {
   // A camp display change is not a monster destruction callback. Keep
   // the same live spawn and phase, but retire offensive state once.
   let room=ctx.character().area();
   let in_camp=network_session().is_none()&&crate::private_host::at_camp(s.scene,s.descriptor);
   if s.camp_seen||in_camp{
     // STU1 can see the whole camp visit between two actor ticks. Use
     // the last co-located battle room, never the first room after it.
     if !matches!(s.last_battle_area,1|2){return}
     s.camp_seen=false;
     if s.camp_origin==0{
       s.camp_origin=s.last_battle_area;s.deck_reaction=None;set(s);
       if binder_pull::interrupted(actor,s.lease){ctx.set_motion_speed(1.);}
       binder::drop_lease(s.lease);
       runtime::pause_for_camp(actor,s.lease);
       crate::midphase_live::pause_contact(ctx,s.lease);
       crate::final_live::interrupted(ctx,s.lease);
       crate::projectile::clear(ctx,s.lease);
       if s.camp_origin==1{crate::volcano_shell::clear(ctx,s.lease);}
       crate::volcano_opening::pause_for_camp(ctx,s.lease);
       crate::flight_fx::reset();presentation::release(false);
       crate::original_motion_fx::reset();
       forge::log::prelude::info!("T156 camp actor={} lease={} from={} phase={}",actor,s.lease,s.camp_origin,s.source_phase);
     }
     if in_camp{return}
   }
   if s.camp_origin==0&&matches!(room,1|2)&&room!=s.last_battle_area&&
      ctx.in_active_area()&&formal_live_actor(s,actor)&&
      unsafe{mhgu_sdk::hunter::Hunter::local()}.is_some_and(|h|h.area()==room&&h.in_displayed_area()){
     s.last_battle_area=room;set(s);
   }
   if s.camp_origin!=0{
     if room!=s.camp_origin||!formal_live_actor(s,actor)||!ctx.in_active_area()||
       !unsafe{mhgu_sdk::hunter::Hunter::local()}.is_some_and(|h|h.area()==room&&h.in_displayed_area()){return}
     if room==1{
       // Re-entry gates the ordinary deck loop below. Use its native
       // recovery APIs here, after the same-spawn/same-room checks above.
       let current=ctx.current_action();
       if current.group==10{
         if !landing::busy(s.lease){finish_flinch(ctx,current);}
         // Re-evaluate the actual resulting action next tick.
         return
       }
       if current.group!=0{return}
       if select_live_hunter(ctx).is_none()||ctx.current_action().group!=0{return}
       forge::log::prelude::info!("T156 R89 camp target reacquired actor={} area={} seat={:?}",actor,room,ctx.primary_hunter());
     }
     s.camp_origin=0;set(s);
     forge::log::prelude::info!("T156 return actor={} lease={} area={} phase={}",actor,s.lease,room,s.source_phase);
     if room==1&&can_dispatch(actor)&&
       !landing::busy(s.lease)&&!runtime::phase_lease_busy(actor,s.lease)&&!matches!(ctx.character().packed_motion(),152|153){
       resume_ended_selector(ctx);
       return
     }
   }
 }
 crate::flight_fx::step(ctx,s.lease);
 if handoff::hold_deck_logic(actor){
   #[cfg(feature="formal-original-deck")]
   if s.deck_reaction.is_some(){s.deck_reaction=None;set(s);}
   #[cfg(feature="original-collapse-development")]
   runtime::cancel_deck_action(actor,s.lease);
   #[cfg(feature="formal-original-deck")]
   if !crate::handoff::owned_audit_scope(actor).is_some_and(|id|id.phase==3){
      crate::volcano_shell::clear(ctx,s.lease);
   }
   crate::projectile::clear(ctx,s.lease);
   #[cfg(feature="original-collapse-development")]
   crate::volcano_opening::tick(ctx,action,s.lease);
   return
 }
 // Independent class-62 flight persists through a body reaction or clip
 // switch but not a room/owner departure.
 if ctx.in_active_area()&&ctx.roster_slot().is_some(){
   crate::projectile::scene(ctx,s.lease);
   #[cfg(feature="formal-original-deck")]
   if ctx.character().area()==1{crate::volcano_shell::scene(ctx,s.lease);}
 }
 if action.group==10 {
   #[cfg(feature="formal-original-deck")]
   if action.slot==7&&ctx.in_active_area()&&ctx.locally_owned()&&ctx.health().0>0&&
      ctx.character().area()==1&&formal_live_actor(s,actor){
     // Observe, do not veto the GU damage transaction. In the 21:42 trace
     // native 10:7 retained M63 through its last pose, so destroying the real
     // 4:23/4:7 owner here falsely skipped M64 and immediately reselected.
     let on_pull=binder_pull::same_ground_follow(ctx,s.lease);
     if on_pull||crate::deck_gong::same_ground_follow(ctx,s.lease){
       finish_flinch(ctx,action);
       if on_pull{binder_pull::step(ctx,s.lease);}
       return
     }
   }
   #[cfg(feature="formal-original-deck")]
   crate::deck_gong::interrupt(s.lease);
   #[cfg(feature="formal-original-deck")]
   if ctx.character().area()==1&&formal_live_actor(s,actor)&&s.deck_reaction!=Some(action.slot){
     s.deck_reaction=Some(action.slot);s.deck_pending=true;set(s);
     forge::log::prelude::info!("T156 R48 reaction slot={} clip={} phase={} hp={}",action.slot,ctx.character().packed_motion(),s.source_phase,ctx.health().0);
   }
   if binder_pull::interrupted(actor,s.lease){ctx.set_motion_speed(1.);}
   presentation::release(false);
   phase::cancel(actor,s.lease);
   crate::midphase_live::cancel(ctx,s.lease);
   crate::final_live::interrupted(ctx,s.lease);
   unsafe{crate::shantien_pilot_accepted_reaction(actor,s.lease)};
   landing::reaction(ctx,action,s.lease);
   #[cfg(feature="formal-original-deck")]
   if s.deck_reaction==Some(action.slot)&&formal_live_actor(s,actor)&&ctx.in_active_area()&&
      ctx.character().area()==1&&!landing::busy(s.lease){
     finish_flinch(ctx,action);
   }
   return
 }
 if !ctx.in_active_area()||ctx.roster_slot().is_none(){
   // Do not run the custom command after a room or ownership change.
   detach(actor);return
 }
 #[cfg(feature="formal-original-deck")]
 if s.deck_reaction.is_some()&&ctx.character().area()==1&&action.group==0&&formal_live_actor(s,actor){
   forge::log::prelude::info!("T156 R48 return from reaction clip={} phase={}",ctx.character().packed_motion(),s.source_phase);
   s.deck_reaction=None;s.deck_pending=true;set(s);
   // Only restore this body's four A3 scripts if GU left a spent
   // reaction table behind. Never overwrite an executing instruction.
   if !selector_ready(ctx)&&ctx.emc_position().is_none()&&!landing::busy(s.lease)&&
      !runtime::phase_lease_busy(actor,s.lease)&&s.source_phase<2{
     ctx.resume_emc_at_state(0);
   }
 }
 if let Some(slot)=ctx.roster_slot(){
   #[cfg(feature="formal-original-deck")]
   if ctx.character().area()==1 {
     if !crate::deck_gong::step(s.lease) { binder::interact(ctx,s.lease,s.source_phase); }
   } else { crate::deck_gong::clear(s.lease); }
   binder::step(ctx,s.lease);
   #[cfg(feature="formal-original-deck")]
   crate::deck_cannon::observe(actor,s.lease);
   if binder_pull::step(ctx,s.lease){
     #[cfg(feature="original-collapse-development")]
     runtime::cancel_deck_action(actor,s.lease);
     #[cfg(feature="formal-original-deck")]
     if s.source_phase==1&&ctx.character().packed_motion()==11{queue_deck(ctx);}
     return
   }
   #[cfg(feature="formal-original-deck")]
   if crate::deck_gong::react(ctx,s.lease,s.source_phase){return}
   presentation::tick(ctx,s.lease,action,runtime::is_exact_attack(actor,s.lease));
   let phase_handled=phase::tick(ctx,action,s.lease);
   let (stagger_handled,_stagger_returned)=
       if phase_handled{(false,false)}else{landing::stagger_step(ctx,s.lease)};
   if phase_handled||stagger_handled||
      crate::final_live::tick(ctx,action,s.lease)||crate::midphase_live::tick(ctx,action,s.lease){
       #[cfg(feature="original-collapse-development")]
       runtime::cancel_deck_action(actor,s.lease);
       #[cfg(feature="formal-original-deck")]
       if (phase_handled||_stagger_returned)&&formal_live_actor(s,actor)&&
          ctx.current_action().group==0&&(_stagger_returned||phase::completed_entry(ctx,s.lease)){
          resume_ended_selector(ctx);
       }
       return
   }
   let result=unsafe{crate::shantien_pilot_after_selection(actor,s.lease,slot as u32)};
   #[cfg(feature="formal-original-deck")]
   if ctx.character().area()==crate::formal_deck::DECK&&formal_live_actor(s,actor)&&
      ctx.current_action().group==0&&!landing::busy(s.lease)&&!crate::deck_gong::holding(s.lease)&&can_dispatch(actor){
     let clip=ctx.character().packed_motion();
     if s.source_phase==2&&!runtime::phase_lease_busy(actor,s.lease)&&crate::midphase_live::resume_formation(ctx,s.lease){
       let mut current=get();current.deck_pending=false;set(current);return
     }
     if !runtime::phase_lease_busy(actor,s.lease)&&crate::midphase_live::exhausted_on_deck(ctx,s.lease){
       if !selector_ready(ctx)&&ctx.emc_position().is_none(){ctx.resume_emc_at_state(0);}
       queue_deck(ctx);
     }
     if runtime::phase_lease_busy(actor,s.lease){
       if s.deck_pending&&runtime::owns_deck_action(actor,s.lease){
         let mut current=get();current.deck_pending=false;set(current);
       }
     }else if !matches!(clip,152|153)||landing::retired_orphan(ctx,s.lease){
       // The formal body can stay at offset zero for the entire battle.
       // Keep a completed return pending across a temporarily lost target.
       let complete=matches!((result,clip),(10,1|11)|(5,11))||
           matches!(clip,64|150)&&ctx.character().motion_ended()||
           s.source_phase==1&&phase::completed_entry(ctx,s.lease)||
           runtime::unbound_ended(ctx,s.lease)||runtime::retired_ground_ended(ctx,s.lease);
       if complete {queue_deck(ctx);}
       let st=unsafe{rd::<u32>(actor+0x1428)};
       let grounded=s.source_phase==2&&st!=0&&unsafe{rd::<u8>(st+442)}==0;
       if get().deck_pending&&(s.source_phase<2||grounded)&&selector_ready(ctx)&&
          (clip!=64||ctx.character().motion_ended()){
         if select_live_hunter(ctx).is_some() {
           if unsafe{runtime::deck_selector(actor,ctx)}{
             let mut current=get();current.deck_pending=false;set(current);
           }
         }
       }
     }
   }
   #[cfg(not(feature="formal-original-deck"))]
   let _=result;
   if landing::step(ctx,s.lease){
     unsafe{crate::shantien_pilot_after_selection(actor,s.lease,slot as u32)};
   }
 }
}
#[cfg(feature="native-arena-local")]
pub(super) fn arena_present(ctx:&MonsterContext<'_>)->bool{
 ctx.locally_owned()&&ctx.health().0!=0&&ctx.character().area()==1&&
 mhgu_sdk::scene::Scene::active_area()==Some(1)&&ctx.roster_slot().is_some()&&
 unsafe{mhgu_sdk::hunter::Hunter::local()}.is_some_and(|hunter|hunter.area()==1)
}
#[cfg(feature="native-arena-local")]
fn arena_tick(ctx:&mut MonsterContext<'_>,action:ActionId,mut s:NativeState){
 let actor=ctx.actor_address();
 // The native update precedes this callback. Retire even during hitstun;
 // death stays native and is never handled by the ship controller here.
 if !arena_present(ctx)||action.group==11||!crate::private_host::exact_armed(s.scene,s.descriptor){
   detach(actor);return
 }
 if action.group==10{
   if !s.arena_reaction{
     s.arena_reaction=true;set(s);
     unsafe{crate::shantien_pilot_accepted_reaction(actor,s.lease)};
   }
   return
 }
 let after_reaction=s.arena_reaction&&action.group==0&&ctx.previous_action().group==10;
 if s.arena_reaction{s.arena_reaction=false;set(s);}
 let Some(slot)=ctx.roster_slot()else{return};
 let result=unsafe{crate::shantien_pilot_after_selection(actor,s.lease,slot as u32)};
 // The A3 script can reach its end before the native detection bit is set.
 // On the first neutral tick after real discovery, recover that cursor once
 // for this actor lease. Do not roll periodically or replace an armed attack.
 let idle=ctx.current_action().group==0&&!runtime::arena_ground_active(actor,s.lease);
 let first_discovery=!s.arena_discovered&&idle&&ctx.detected_hunters()&1!=0;
 if first_discovery || !s.arena_discovered&&ctx.detected_hunters()&1!=0&&runtime::arena_ground_active(actor,s.lease){
   s.arena_discovered=true;set(s);
 }
 // Do not reroll if GU already started its next accepted attack. Recovery
 // keeps the GU-selected motion; only the normal source ending owns M1.
 if (result==10&&ctx.character().packed_motion()==1)
    ||(after_reaction&&idle)||first_discovery{
   arena_resume_selector(ctx);
 }
}
#[cfg(feature="native-arena-local")]
fn arena_resume_selector(ctx:&mut MonsterContext<'_>){
 // Outside the runtime's mutable lease; native resume may call A3.
 if !arena_present(ctx)||ctx.detected_hunters()&1==0||ctx.current_action().group!=0{return}
 resume_ended_selector(ctx);
}
#[cfg(any(feature="native-arena-local",feature="formal-original-deck"))]
fn resume_ended_selector(ctx:&mut MonsterContext<'_>){
 #[cfg(feature="formal-original-deck")]
 if ctx.character().area()==crate::formal_deck::DECK{queue_deck(ctx);return}
 if selector_ended(ctx){ctx.resume_emc_at_state(ctx.emc_state());}
}
#[cfg(any(feature="native-arena-local",feature="formal-original-deck"))]
pub(super) fn selector_ended(ctx:&MonsterContext<'_>)->bool{
 let table=ctx.emc_table();
 let state=ctx.emc_state();
 if table!=0||state>=4{return false}
 // The assembled body has four identical A3/0x73 source-selector scripts,
 // of four bytes each. Do not overwrite a cursor which already points to
 // native selection or another active instruction.
 match ctx.emc_position(){
   None=>true,
   Some((0,slot,3|4))=>slot==state,
   _=>false,
 }
}
#[cfg(feature="formal-original-deck")]
pub(super) fn selector_ready(ctx:&MonsterContext<'_>)->bool{
 selector_ended(ctx)||matches!(ctx.emc_position(),Some((0,0..=3,0)))
}
#[cfg(feature="formal-original-deck")]
pub(super) fn queue_deck(ctx:&MonsterContext<'_>){
 let mut s=get();
 if s.actor==ctx.actor_address()&&s.lease!=0&&ctx.character().area()==1{
   s.deck_pending=true;set(s);
 }
}
extern "C" fn destroyed(actor:u32){
    #[cfg(feature="formal-original-deck")]
    if actor!=0&&get().actor==actor{
       forge::log::prelude::info!("T156 native_destroy actor={}",actor);
    }
    crate::ds_sdk::lifecycle::destroy(actor);
    #[cfg(feature="formal-original-deck")]
    {crate::world_child_fx::collapse_net::destroy(actor);crate::body_network::destroy(actor);crate::stationary_world_network::destroy(actor);crate::world_special::net::destroy(actor);crate::primary_contact_network::destroy(actor);crate::storm_network::destroy(actor);crate::gong_network::destroy();crate::binder::network::leave_deck();}

 {
   let (settled,guarded)=crate::DS_PORT.retire_observer(actor);
   if settled!=0 || guarded!=0 {forge::log::prelude::info!("FHR receipts unguarded={} guarded={}",settled,guarded);}
 }
 detach(actor);
}
fn detach(actor:u32){release_pilot(actor,false)}
fn release_pilot(actor:u32,await_destroy:bool){
 let mut s=get();
 if actor==0||actor!=s.actor{return}
 if s.lease==0{
   // The combat resources were already returned at zero HP.
   if !await_destroy{s.actor=0;set(s);}
   return
 }
 #[cfg(feature="formal-original-deck")]
 crate::deck_propeller::retire(actor,s.lease);
 #[cfg(feature="formal-original-deck")]
 crate::deck_storm::retire(actor,s.lease);
 #[cfg(feature="formal-original-deck")]
 crate::deck_cannon::forget(actor,s.lease);
 #[cfg(feature="formal-original-deck")]
 crate::deck_gong::retire(s.lease);
 #[cfg(feature="formal-original-deck")]
 crate::world_special::clear(actor,s.lease);
 handoff::reset_for(actor);crate::air_courage::reset(actor,s.lease);crate::flight_fx::reset();
 #[cfg(feature="original-collapse-development")]
 crate::volcano_opening::reset(actor);
 #[cfg(feature="formal-original-deck")]
 if let Some(ctx)=unsafe{MonsterContext::from_raw(actor)}{crate::volcano_shell::clear(&ctx,s.lease);}
 #[cfg(feature="formal-original-deck")]
 crate::original_motion_fx::reset();
 presentation::release(true);binder::drop_lease(s.lease);landing::reset();phase::reset();crate::midphase_live::reset();crate::final_live::reset();
 unsafe{crate::shantien_pilot_detach(actor,s.lease)};
 #[cfg(feature="native-arena-local")]
 {s.arena_reaction=false;s.arena_discovered=false;}
 #[cfg(feature="formal-original-deck")]
 {s.source_phase=0;s.deck_reaction=None;s.deck_pending=true;s.last_battle_area=0;s.camp_origin=0;s.camp_seen=false;}
 if !await_destroy{s.actor=0;}
 s.active=0;s.lease=0;s.scene=0;s.descriptor=0;set(s);
}
#[cfg(not(feature="formal-original-deck"))]
#[unsafe(no_mangle)]
pub extern "C" fn shantien_native_disarm(abi:u32)->u32{ disarm(abi) }
pub(crate) fn disarm(abi:u32)->u32{
 if !on_game_thread()||abi!=SESSION_MAGIC{return 0}
 #[cfg(feature="formal-original-deck")] crate::world_child_fx::collapse_net::reset();
 let mut s=get();
 if s.actor!=0{detach(s.actor);}else{handoff::reset_for(0);landing::reset();s.active=0;s.scene=0;s.descriptor=0;set(s);}
 1
}
#[cfg(feature="formal-original-deck")]
pub(super) fn facility_authority(ctx:&MonsterContext<'_>,lease:u32,quest:u32,desc:u32)->bool{
 let s=get();let spawn=ctx.spawn();
 ctx.locally_owned()&&ctx.health().0!=0&&ctx.roster_slot().is_some()&&ctx.in_active_area()&&ctx.character().area()==1&&
   s.actor==ctx.actor_address()&&s.active!=0&&s.lease==lease&&lease!=0&&s.scene==quest&&s.descriptor==desc&&
   (spawn.kind,spawn.set_id,spawn.revision)==(s.kind,s.set_id,s.revision)&&crate::formal_deck::actual_hunt(Some(1))
}
/// Source selection and motion ownership is independent of physical scene transfer.
pub(crate) fn source_identity(actor:u32)->Option<(u32,u32,u32,u32,u16,u16,u8)>{
 let s=get();
 if actor==0||s.actor!=actor||s.active==0||s.lease==0||!on_game_thread()||source_session()!=Some((s.scene,s.descriptor)){return None}
 #[cfg(feature="formal-original-deck")] if !formal_live_actor(s,actor){return None}
 Some((s.active,s.lease,s.scene,s.descriptor,s.kind,s.set_id,s.revision))
}
/// Physical deck-to-volcano scene transfer has not yet been certified online.
pub(crate) fn transfer_identity(actor:u32)->Option<(u32,u32,u32,u32,u16,u16,u8)> {
 let s=get();
 let local=solo()==Some((s.scene,s.descriptor));
 #[cfg(feature="formal-original-deck")]
 let local=local||actor!=0&&s.actor==actor&&s.lease!=0&&network_session()==Some((s.scene,s.descriptor))&&crate::collapse_network::transport_ready()&&
   unsafe{MonsterContext::from_raw(actor)}.is_some_and(|ctx|ctx.locally_owned()&&ctx.health().0>0&&crate::quest_party::network_hunt().is_some_and(|p|ctx.network_controller()==Some(p.local_slot)));
 (actor!=0&&s.actor==actor&&s.active!=0&&s.lease!=0&&on_game_thread()&&local)
  .then_some((s.active,s.lease,s.scene,s.descriptor,s.kind,s.set_id,s.revision))
}
/// Resolve only the registered private hunter + actor + map scope for
/// an existing GU battle selection call. Never create a BGM request.
#[cfg(feature="original-collapse-development")]
pub(super) fn bgm_actor(set_id:u16)->Option<(u32,u32,u8)>{
 let s=get();
 if s.set_id!=set_id||!crate::private_host::exact_armed(s.scene,s.descriptor){return None}
 let (_,lease,_,_,_,_,_)=source_identity(s.actor)?;
 let area=unsafe{rd::<u8>(s.actor+0x1054)};
 if !matches!(area,1|2){return None}
 let hunter=local_quest_hunter()?;
 if unsafe{rd::<u8>(hunter+0x1054)}!=area{return None}
 Some((s.actor,lease,area))
}
// EMC and facility contacts can run before the next action tick retires the
// controller. Use the registered native actor's current health/area/identity,
// not the old lease alone. Scene handoff has a separate pending ownership gate.
#[cfg(feature="formal-original-deck")]
fn checkpoint_clean(ctx:&MonsterContext<'_>,s:NativeState)->Option<(u8,bool)>{
 let a=ctx.actor_address();
 (s.source_phase<=1&&crate::midphase_live::early_seed_snapshot(a,s.lease).is_none()&&s.deck_reaction.is_none()&&!s.camp_seen&&s.camp_origin==0&&s.last_battle_area==1&&
   formal_live_actor(s,a)&&!handoff::hold_deck_logic(a)&&!phase::running(a,s.lease)&&!crate::midphase_live::running(a,s.lease)&&
   !crate::final_live::running(a,s.lease)&&binder_pull::checkpoint_idle()&&!binder_pull::running(a,s.lease)&&!landing::busy(s.lease)&&runtime::checkpoint_idle(a,s.lease)&&
   crate::air_courage::checkpoint_idle(a,s.lease)&&crate::deck_gong::checkpoint_idle()&&crate::gong_network::checkpoint_idle()&&
   crate::binder::checkpoint_idle()&&crate::deck_propeller::checkpoint_idle()&&crate::projectile::checkpoint_idle()&&crate::volcano_shell::checkpoint_idle()&&
   crate::terrain_column::checkpoint_idle()&&crate::world_special::checkpoint_idle()&&crate::world_child_fx::checkpoint_idle()&&
   crate::original_motion_fx::checkpoint_idle()&&crate::stationary_world_network::checkpoint_idle()&&crate::primary_contact_network::checkpoint_idle()
 ).then_some((s.source_phase,s.deck_pending))
}
#[cfg(feature="formal-original-deck")]
fn formal_live_actor(s:NativeState,actor:u32)->bool{
 if actor==0||s.actor!=actor||!on_game_thread()||
    !crate::private_host::exact_armed(s.scene,s.descriptor){return false}
 let Some(ctx)=(unsafe{MonsterContext::from_raw(actor)}) else{return false};
 let id=ctx.spawn();
 (id.kind,id.set_id,id.revision)==(s.kind,s.set_id,s.revision)&&ctx.health().0>0&&
 ctx.locally_owned()&&ctx.roster_slot().is_some()&&
 crate::formal_deck::actual_hunt(Some(ctx.character().area()))
}
// One phase owner for the numbered original hunt. The older explicitly
// private host keeps its historical fixture ABI; the m16 trial stays at 0.
pub(super) fn source_phase(actor:u32,lease:u32,status:u32)->Option<u8>{
 if status==0{return None}
 #[cfg(feature="formal-original-deck")]
 {
   let s=get();
   return (actor!=0&&lease!=0&&s.actor==actor&&s.lease==lease&&s.active!=0).then_some(s.source_phase);
 }
 #[cfg(not(feature="formal-original-deck"))]
 {
   let _=(actor,lease);
   if crate::private_host::arena_mode(){Some(0)}else{Some(unsafe{rd(status+704)})}
 }
}

pub(super) enum SourceEntry { Takeoff80, Formation60, Collapse40 }
pub(super) fn accept_source_entry(ctx:&MonsterContext<'_>,lease:u32,status:u32,entry:SourceEntry)->bool{
 let actor=ctx.actor_address();
 let (from,to)=match entry{
   SourceEntry::Takeoff80=>(0,1),SourceEntry::Formation60=>(1,2),SourceEntry::Collapse40=>(2,3),
 };
 if source_phase(actor,lease,status)!=Some(from)||crate::private_host::arena_mode(){return false}
 #[cfg(feature="formal-original-deck")]
 {
   let mut s=get();
   if !formal_live_actor(s,actor)||ctx.character().area()!=crate::formal_deck::DECK{return false}
   s.source_phase=to;
   set(s);
   forge::log::prelude::info!("T156 phase actor={} lease={} from={} to={} hp={}",actor,lease,from,to,ctx.health().0);
 }
 #[cfg(not(feature="formal-original-deck"))]
 unsafe{write_volatile((status+704)as *mut u8,to)}
 true
}
pub(crate) fn can_dispatch(actor:u32)->bool{
 let s=get();
 #[cfg(feature="formal-original-deck")]
 if s.camp_seen||s.camp_origin!=0||!formal_live_actor(s,actor){return false}
 #[cfg(feature="native-arena-local")]
 {
   if actor==0||s.actor!=actor||s.active==0||!on_game_thread()||
      solo()!=Some((s.scene,s.descriptor))||!crate::private_host::exact_armed(s.scene,s.descriptor){return false}
   let Some(ctx)=(unsafe{MonsterContext::from_raw(actor)})else{return false};
   let id=ctx.spawn();
   return (id.kind,id.set_id,id.revision)==(s.kind,s.set_id,s.revision)&&
       arena_present(&ctx)&&ctx.current_action().group==0;
 }
 #[cfg(not(feature="native-arena-local"))]
 {actor!=0&&s.actor==actor&&s.active!=0&&!handoff::hold_deck_logic(actor)&&!phase::running(actor,s.lease)&&!crate::midphase_live::running(actor,s.lease)&&!crate::final_live::running(actor,s.lease)&&!binder_pull::running(actor,s.lease)&&!landing::stagger_running(s.lease)&&on_game_thread()&&source_session()==Some((s.scene,s.descriptor))}
}
#[unsafe(no_mangle)]
pub extern "C" fn shantien_native_status(abi:u32)->u32{
 if !on_game_thread()||abi!=SESSION_MAGIC{return 0}
 let s=get();u32::from(s.kind!=0)|((s.active!=0) as u32)<<1|((s.actor!=0)as u32)<<2|presentation::ready_flags()
}

/// Opt in only for developer-owned private runtime with verified st343
/// geometry and unscaled X/Z. No new map/stage ID is created.
#[cfg(not(feature="formal-original-deck"))]
#[unsafe(no_mangle)]
pub extern "C" fn shantien_native_deck_profile(abi:u32,source_stage:u32,active_native_area:u32)->u32{ deck_profile(abi,source_stage,active_native_area) }
pub(crate) fn deck_profile(abi:u32,source_stage:u32,active_native_area:u32)->u32{
 if !on_game_thread()||abi!=SESSION_MAGIC||get().active==0||get().actor!=0{return 0}
 u32::from(landing::select_profile(source_stage,active_native_area))
}

pub(crate) fn binder_scope(actor:u32)->Option<(u32,u32,u32)>{
 let s=get();
 if !can_dispatch(actor) {
  // Source class95 is independent of phase2's original flight driver.
  // A legitimate staged shot must still be allowed to reach the same
  // native actor, but not through an unrelated reaction or collapse.
  if !crate::midphase_live::running(actor,s.lease)&&!binder_pull::running(actor,s.lease){return None}
  if s.actor!=actor||handoff::hold_deck_logic(actor)||crate::final_live::running(actor,s.lease)||
     phase::running(actor,s.lease)||landing::stagger_running(s.lease){return None}
 }
 binder_owner_scope(actor)
}
pub(crate) fn binder_owner_scope(actor:u32)->Option<(u32,u32,u32)>{
 let s=get();
 #[cfg(feature="formal-original-deck")]
 if s.camp_seen||s.camp_origin!=0||!formal_live_actor(s,actor){return None}
 if s.actor!=actor||actor==0||s.active==0||!on_game_thread()||solo()!=Some((s.scene,s.descriptor)){return None}
 let area=unsafe{rd::<u8>(actor+0x1054)};
 if !landing::profile_scope(area,s.lease){return None}
 let h=local_quest_hunter()?;
 if unsafe{rd::<u8>(h+0x1054)}!=area{return None}
 Some((s.lease,h,u32::from(area)))
}


pub(super) fn air_damage_scope()->Option<(u32,u32,u32,u32)>{
 let s=get();
 if s.actor==0||!crate::private_host::exact_armed(s.scene,s.descriptor){return None}
 let (lease,hunter,room)=binder_owner_scope(s.actor)?;
 Some((s.actor,lease,hunter,room))
}



#[cfg(feature="formal-original-deck")]
pub(super) fn low_deck_resume_boundary(ctx:&MonsterContext<'_>,lease:u32,phase:u8)->bool{
 low_deck_ground_boundary(ctx,lease,phase)&&runtime::formation_checkpoint_idle(ctx.actor_address(),lease)
}
#[cfg(feature="formal-original-deck")]
pub(super) fn low_deck_ground_boundary(ctx:&MonsterContext<'_>,lease:u32,phase:u8)->bool{
 let s=get();let a=ctx.actor_address();
 s.source_phase==phase&&phase<=2&&s.lease==lease&&s.deck_reaction.is_none()&&!s.camp_seen&&s.camp_origin==0&&s.last_battle_area==1&&
 formal_live_actor(s,a)&&!handoff::hold_deck_logic(a)&&!phase::running(a,lease)&&!crate::midphase_live::running(a,lease)&&
 !crate::final_live::running(a,lease)&&!binder_pull::running(a,lease)&&!landing::busy(lease)
}
