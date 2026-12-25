//! Local Shantien encounters. The formal day quest owns its map and
//! requires the matching quest, map, species and offline session.
extern crate alloc;
use alloc::{ffi::CString,format};
use core::sync::atomic::{AtomicBool,Ordering};
use mhgu_sdk::{
 monster::{self,MonsterKind,species::SpeciesManager},
 quest::{QuestManager,UnlockDecision},scene::Scene,
 service::on_game_thread,stage::{self,MapId,StageManager},sync::Shared,
};
use crate::{native,rd,runtime::entry,SESSION_MAGIC};

const MAP:MapId=MapId(71);
pub(super) const KIND:u16=0x0b74; // em116_11
#[cfg(feature="native-arena-local")]
include!("arena_identity.rs");
fn is_arena(qid:u32)->bool{
 #[cfg(feature="native-arena-local")]
 {return qid==ARENA_QUEST}
 #[cfg(not(feature="native-arena-local"))]
 {let _=qid;false}
}
pub(super) fn arena_mode()->bool{is_arena(get().qid)}
#[cfg(not(feature="formal-original-deck"))]
const SOURCE:[u8;32]=[0x58,0xff,0x62,0x4c,0xad,0xc4,0xf9,0x1e,0x50,0x76,0xcf,0x0e,0x54,0x23,0x7e,0xad,0xda,0xb2,0x1f,0xfe,0xa4,0x7d,0x2d,0x21,0x2a,0x35,0x1d,0xcd,0xd7,0x43,0xb0,0x73];
#[derive(Clone,Copy)]
struct Host{qid:u32,phase:u32,serial:u32,desc:u32,quest:u32,original_level:u16}
const EMPTY:Host=Host{qid:0,phase:0,serial:0,desc:0,quest:0,original_level:1};
static HOST:Shared<Host>=Shared::new(EMPTY);
// Only files visible through the already-selected private local build.
// This is an availability check, never a synthetic resource-ready flag.
static FINAL_FILES:AtomicBool=AtomicBool::new(false);
/// Each local native participant can visit the encounter without ever becoming
/// the monster controller. Keep that real visit until an actual hub callback.
#[cfg(feature="formal-original-deck")]
#[derive(Clone,Copy)]
struct Visit{number:u32,quest:u32,desc:u32,slot:u8,slot_generation:u32,life:crate::shared_world_api::Life,network:bool,hp_zero:bool}
#[cfg(feature="formal-original-deck")]
static VISIT:Shared<Option<Visit>>=Shared::new(None);

pub(super) fn final_files_present()->bool{FINAL_FILES.load(Ordering::Relaxed)}

fn get()->Host{HOST.with(|p|*p)}
fn rdval<T:Copy>(addr:u32)->T{unsafe{rd(addr)}}
fn singleton(off:u32)->u32{rdval(entry(off))}
fn valid_qty(t:u32,d:u32)->bool{d!=0&&t!=0&&rdval::<u32>(d+8)==t&&rdval::<u8>(d+16)==if is_arena(t){16}else{MAP.get()}}
fn offline_scope(arena:bool)->bool{
 let n=singleton(0x18843f0);let system=singleton(0x188ca48);
 n!=0&&system!=0&&rdval::<u32>(n+520)==0&&rdval::<u8>(n+1598)==0&&(arena||rdval::<u8>(system+165)==0)
}
#[cfg(not(feature="formal-original-deck"))]
fn offline_jpn()->bool{offline_scope(false)}
#[cfg(feature="formal-original-deck")]
fn formal_mode(qid:u32)->bool{crate::formal_deck::quest_id(qid)}
#[cfg(feature="formal-original-deck")]
fn formal_allowed(qid:u32)->bool{crate::formal_deck::quest_level(qid).is_some()}
#[cfg(not(feature="formal-original-deck"))]
fn formal_allowed(_qid:u32)->bool{false}
#[cfg(not(feature="formal-original-deck"))]
fn formal_mode(_qid:u32)->bool{false}
fn host_offline(qid:u32)->bool{
 #[cfg(feature="formal-original-deck")]
 if formal_mode(qid){
   let system=singleton(0x188ca48);
   return system!=0&&offline_scope(true)&&crate::formal_deck::language_ready(rdval(system+165))
 }
 offline_scope(is_arena(qid))
}
#[cfg(not(feature="formal-original-deck"))]
fn word(data:&[u8],pos:usize)->u32{u32::from_le_bytes(data[pos..pos+4].try_into().unwrap())}
#[cfg(not(feature="formal-original-deck"))]
fn marker(data:&[u8])->Option<(u32,u32,u16)>{
 if data.len()!=52||data[4..36]!=SOURCE||data[40..44]!=[0x74,0x0b,71,1]{return None}
 let tail=word(data,48);
 let level=match &data[..4]{
  b"SH49" if tail==0=>1,
  // Explicit development metadata only. Never infer FZ extreme level
  // from GU rank, quest numbering, equipment, HP or EMD stats.
  #[cfg(feature="original-collapse-development")]
  b"SH50" if tail>0&&tail<=u32::from(u16::MAX)=>tail as u16,
  _=>return None,
 };
 let id=word(data,36);
 (id/10000==1999&&word(data,44)!=0).then(||(id,word(data,44),level))
}
pub(super) fn verification(bytes:&[u8])->u32{bytes.iter().fold(2166136261u32,|a,&b|(a^u32::from(b)).wrapping_mul(16777619))}
#[cfg(feature="native-arena-local")]
extern "C" fn init_arena(){
 let Some(q)=QuestManager::current()else{return};
 // The numbered package is the authority. No private marker or m71 data
 // may arm this native-arena build. Check the actual quest files here;
 // the native spawn callback verifies the loaded BDD/DTB body.
 let Ok(Some(ext))=q.read_romfs(ARENA_EXT)else{return};
 if ext.len()<219||word(&ext,12)!=ARENA_QUEST||ext[20]!=16||ext[16]!=1||ext[31]!=1||
     u16::from_le_bytes([ext[32],ext[33]])!=KIND||u16::from_le_bytes([ext[100],ext[101]])!=KIND||
     verification(&ext)!=ARENA_EXT_FNV{return}
 let Ok(Some(arc))=q.read_romfs(ARENA_ARC)else{return};
 if arc.len()!=ARENA_ARC_SIZE||verification(&arc)!=ARENA_ARC_FNV{return}
 // QST4 caps reads at 1 MiB. The enemy ARC is larger. Use Forge's
 // native existence API rather than silently failing before registration.
 let body=format!("{}:/{}",forge::fs::romfs::mount_point(),ARENA_BODY);
 if !forge::fs::file_exists(&body){return}
 if SpeciesManager::current().is_some_and(|s|s.is_registered(MonsterKind::new(KIND)))||
   q.register_unlock(unlock).is_err(){return}
 HOST.with(|h|*h=Host{qid:ARENA_QUEST,phase:1,..EMPTY});
 monster::when_ready(init_monster);
}
#[cfg(feature="native-arena-local")]
pub(super) fn arm_arena(ctx:&mhgu_sdk::monster::context::MonsterContext<'_>){
 let mut h=get();
 if !is_arena(h.qid)||!matches!(h.phase,2|3)||!on_game_thread()||!offline_scope(true)||ctx.kind().get()!=KIND||
    !native::arena_present(ctx){return}
 let Some((q,d))=native::solo()else{return};
 // Exiting area 1 detaches the old observer but can leave this quest
 // active. Reattach only inside that very same live quest descriptor.
 // native::arm refuses an already active lease; a new attempt has a new serial.
 if !valid_qty(h.qid,d) || (h.phase==3&&(h.quest,h.desc)!=(q,d)){return}
 let serial=h.serial.wrapping_add(1).max(1);
 if native::arm(SESSION_MAGIC,serial)!=1{return}
 h.serial=serial;h.quest=q;h.desc=d;h.phase=3;HOST.with(|out|*out=h);
}

#[cfg(feature="formal-original-deck")]
#[inline(never)]
pub(super) fn observe_formal_quest(){
 use mhgu_sdk::hunter::{Hunter,party::{member,Role}};
 if !on_game_thread(){return}
 let Some(Scene::Quest(q))=Scene::current()else{return};let number=q.number();
 if !formal_allowed(number)||q.map_id()!=MAP||q.is_night(){return}
 let Some(h)=(unsafe{Hunter::local()}).filter(|h|h.is_quest())else{return};
 let Some(m)=member(h.actor_address()).filter(|m|m.role==Role::Player&&m.slot<4&&m.current()&&m.generation!=0)else{return};
 let online=native::network_session();
 if online.is_some()&&!crate::quest_party::network_hunt().is_some_and(|p|p.local_slot==m.slot&&p.member(m,false)){return}
 let Some((quest,desc))=online.or_else(native::solo)else{return};if !valid_qty(number,desc){return}
 let Some(life)=crate::shared_world_api::world_life().map(|a|(a.current)(m.actor)).filter(|l|l.quest!=0&&l.actor!=0&&l.hunter==m.actor)else{return};
 let mut next=Visit{number,quest,desc,slot:m.slot,slot_generation:m.generation,life,network:online.is_some(),hp_zero:false};
 let first=VISIT.with(|v|{match *v{
   None=>{*v=Some(next);true},
   Some(old) if (old.number,old.quest,old.desc,old.slot,old.life.quest)==(number,quest,desc,m.slot,life.quest)=>{next.hp_zero=old.hp_zero;*v=Some(next);false},
   _=>false,
 }});
 if first{forge::log::prelude::info!("T156 participant_begin quest={} local_slot={} local_generation={} life_quest={} network={}",number,m.slot,m.generation,life.quest,u8::from(next.network));}
}
#[cfg(feature="formal-original-deck")]
#[inline(never)]
pub(super) fn observe_native_hp_zero(ctx:&mhgu_sdk::monster::context::MonsterContext<'_>){
 if ctx.spawn().kind!=KIND||ctx.health().0!=0||ctx.roster_slot().is_none()||!matches!(ctx.character().area(),1|2){return}
 let Some(Scene::Quest(q))=Scene::current()else{return};if q.map_id()!=MAP||!formal_allowed(q.number()){return}
 let Some((quest,desc))=native::network_session().or_else(native::solo)else{return};
 // HP0 is an actual native actor observation, not completion, a slay tally,
 // a cart count, or a reward receipt. Every local participant may see it.
 let found=VISIT.with(|v|{
    let Some(p)=v.as_mut().filter(|p|p.number==q.number()&&p.quest==quest&&p.desc==desc&&!p.hp_zero)else{return None};
    p.hp_zero=true;Some(*p)
 });
 if let Some(v)=found{let spawn=ctx.spawn();forge::log::prelude::info!("T156 participant_native_hp_zero quest={} local_slot={} life_quest={} set_id={} revision={} controller={:?}",v.number,v.slot,v.life.quest,spawn.set_id,spawn.revision,ctx.network_controller());}
}
#[cfg(feature="formal-original-deck")]
#[inline(never)]
fn reclaim_formal_hub()->bool{
 if !on_game_thread()||!matches!(Scene::current(),Some(Scene::Village(_)|Scene::Lobby(_))){return false}
 let h=get();let visit=VISIT.with(|v|*v);
 if h.phase!=3&&visit.is_none(){return true}
 // On a real hub return the native actor must already have been destroyed;
 // never retire a live corpse or fabricate a quest result to reopen the board.
 if native::has_attached_actor(){return false}
 // Ask the existing sole shared world lifecycle owner to observe this real
 // native hub. The local previous quest epoch must actually have ended.
 if let Some(v)=visit{
   let Some(owner)=crate::shared_world_api::world_lifecycle_host()else{return false};(owner.observe)();
   let Some(api)=crate::shared_world_api::world_life()else{return false};
   if (api.current)(v.life.hunter).quest==v.life.quest{return false}
 }
 if native::disarm(SESSION_MAGIC)!=1{return false}
 crate::deck_cloud::forget_hub();crate::deck_cannon::forget_hub();crate::binder_hud::forget_hub_sight();
 forge::log::prelude::info!("T156 confirmed hub retired private sky/weather/cannon/sight cache");
 crate::deck_scene_audio::clear();crate::ambient_music::clear();crate::party_route::reset();crate::collapse_network::reset();
 crate::source_checkpoint::reset_hub();crate::formation_checkpoint::consumed();crate::collapse_checkpoint::consumed();crate::volcano_checkpoint::consumed();crate::collapse_movie::reset_hub();
 crate::binder::network::reset_hub();crate::binder_pull::net::reset_hub();crate::gong_network::destroy();
 HOST.with(|p|{if p.phase==3{p.phase=2;}p.desc=0;p.quest=0;});VISIT.with(|v|*v=None);
 if let Some(v)=visit{forge::log::prelude::info!("T156 participant_hub_return quest={} local_slot={} local_generation={} old_life_quest={} network={} former_controller={} observed_hp_zero={}",v.number,v.slot,v.slot_generation,v.life.quest,u8::from(v.network),u8::from(h.phase==3),u8::from(v.hp_zero));}
 else{forge::log::prelude::info!("T156 counter_return serial={}",h.serial);}
 true
}
#[cfg(feature="formal-original-deck")]
extern "C" fn native_board_return(){if formal_mode(get().qid){let _=reclaim_formal_hub();}}

// Callback is intentionally locked unless scope AND all audited runtime
// registrations exist. Quest manifest lock is the default fallback.
extern "C" fn unlock(number:u32)->UnlockDecision{
 let h=get();
 if h.qid==0{return UnlockDecision::Native}
 if formal_mode(h.qid){
   if !formal_mode(number){return UnlockDecision::Native}
   if !formal_allowed(number){return UnlockDecision::Locked}
 }else if number!=h.qid{return UnlockDecision::Native}
 if !on_game_thread(){return UnlockDecision::Locked}
 // Only the actual native hub return and retirement of the body may
 // relinquish the old lease, independently of network lobby mode;
 // replaced/recycled quest pointers alone do not attest a completed return.
 let in_hub=matches!(Scene::current(),Some(Scene::Village(_)|Scene::Lobby(_)));
 if !in_hub{return UnlockDecision::Locked}
 #[cfg(feature="formal-original-deck")]
 if formal_mode(h.qid)&&!reclaim_formal_hub(){return UnlockDecision::Locked}
 #[cfg(not(feature="formal-original-deck"))]
 if h.phase==3 {
   if native::has_attached_actor(){return UnlockDecision::Locked}
   #[cfg(feature="original-collapse-development")]
   crate::deck_scene_audio::clear();
   if native::disarm(SESSION_MAGIC)!=1{return UnlockDecision::Locked}
   HOST.with(|p|{p.phase=2;p.desc=0;p.quest=0;});
 }
 // Cleanup of a completed/abandoned native quest is not permission to
 // take a multiplayer task. Existing EXT and counter lock are retained.
 if !host_offline(number){return UnlockDecision::Locked}
 if get().phase>=2&&
   (is_arena(h.qid)||StageManager::current().is_some_and(|m|m.is_registered(MAP)))&&
   SpeciesManager::current().is_some_and(|s|s.is_registered(MonsterKind::new(KIND))){
     UnlockDecision::Unlocked
 }else{UnlockDecision::Locked}
}
pub(crate) fn queue(){
 #[cfg(feature="formal-original-deck")]
 crate::deck_gong::install();
 // May be loaded before SDK. Its callback uses no other service until Stage
 // is published; all failed or missing startup prerequisites remain locked.
 #[cfg(feature="native-arena-local")]
 stage::when_ready(init_arena);
 #[cfg(feature="formal-original-deck")]
 stage::when_ready(init_formal_deck);
 #[cfg(not(any(feature="native-arena-local",feature="formal-original-deck")))]
 stage::when_ready(init_stage);
}
#[cfg(feature="formal-original-deck")]
extern "C" fn init_formal_deck(){
 use crate::formal_deck;
 if !on_game_thread()||get().qid!=0{return}
 let Some(manager)=QuestManager::current()else{return};
 if cfg!(feature="m71-map-only"){
   let registered=formal_deck::register_map(&manager);
   forge::log::prelude::info!("T156 m71 map-only registered={}",registered);
   return
 }
 let Some(original_level)=formal_deck::admission(&manager,formal_deck::QUEST)else{forge::log::prelude::info!("DS140 deck_blocked m71");return};
 let high_level=formal_deck::admission(&manager,formal_deck::HIGH_QUEST);
 forge::log::prelude::info!("T156 R72 separate Lv500 verified={}",high_level==Some(500));
 // The verified release must own its own map before exposing the quest.
 if SpeciesManager::current().is_some_and(|s|s.is_registered(MonsterKind::new(KIND)))||
    !formal_deck::register_map(&manager)||manager.register_unlock(unlock).is_err(){return}
 FINAL_FILES.store(true,Ordering::Relaxed); // verified package files, not native scene Ready
 HOST.with(|h|*h=Host{qid:formal_deck::QUEST,phase:1,original_level,..EMPTY});
 // Existing native board owner, no duplicate hooks. The unlock callback
 // remains the fallback when a board observer is unavailable.
 let board=mhgu_sdk::quest::board_observe::register(native_board_return);
 forge::log::prelude::info!("T156 native participant board observer={}",board);
 // Runtime owns the map music resolver. Weather is dispatched by STU1.
 crate::deck_scene_audio::prepare();
 monster::when_ready(init_monster);
}
#[cfg(feature="formal-original-deck")]
pub(super) fn arm_formal_deck(ctx:&mhgu_sdk::monster::context::MonsterContext<'_>){
 use crate::formal_deck;
 use mhgu_sdk::hunter::Hunter;
 let mut h=get();
 let online=native::network_session();
 let migrated=online.is_some()&&h.phase==3&&online==Some((h.quest,h.desc))&&!native::has_attached_actor();
 let area=ctx.character().area();
 let arrival=online.is_some()&&area==formal_deck::VOLCANO&&crate::collapse_network::arrival_admission(ctx).is_some();
 if area!=formal_deck::DECK&&!arrival{return}
 if !formal_mode(h.qid)||!(h.phase==2||migrated)||!on_game_thread()||
    (online.is_none()&&!host_offline(h.qid))||
    !StageManager::current().is_some_and(|stage|stage.is_registered(MAP))||
    !formal_deck::actual_hunt(Some(area))||ctx.kind().get()!=KIND||!ctx.in_active_area()||
    !ctx.locally_owned()||ctx.health().0==0||ctx.roster_slot().is_none()||
    !unsafe{Hunter::local()}.is_some_and(|hunter|hunter.area()==area&&hunter.in_displayed_area()){return}
 let Some(Scene::Quest(active))=Scene::current()else{return};
 let number=active.number();
 let Some(level)=formal_deck::quest_level(number)else{return};
 let Some((quest,desc))=online.or_else(native::solo)else{return};
 if online.is_some()&&matches!(crate::source_checkpoint::admission(ctx),crate::source_checkpoint::Admission::Unavailable){return}
 if !valid_qty(number,desc){return}
 let serial=h.serial.wrapping_add(1).max(1);
 if native::arm(SESSION_MAGIC,serial)!=1{return}
 if native::deck_profile(SESSION_MAGIC,343,formal_deck::DECK.into())!=1{
   native::disarm(SESSION_MAGIC);return
 }
 h.serial=serial;h.quest=quest;h.desc=desc;h.phase=3;h.qid=number;h.original_level=level;
 forge::log::prelude::info!("T156 R72 quest={} sourceAI level={} serial={}",number,level,serial);
 HOST.with(|out|*out=h);
}

#[cfg(not(feature="formal-original-deck"))]
extern "C" fn init_stage(){
 let Some(q)=QuestManager::current()else{return};
 let Ok(Some(data))=q.read_romfs(c"nativeNX/loc/shantien-local.private") else{return};
 let Some((qid,crc,original_level))=marker(&data) else{return};
 let Ok(path)=CString::new(format!("nativeNX/loc/quest/questData/questData_{qid}.ext"))else{return};
 let Ok(Some(ext))=q.read_romfs(&path)else{return};
 // The package tool rejects any other variant or remapped identity before
 // producing this exact EXT. FNV detects accidental file swaps, not trust.
 let solo_limiter = |ext: &[u8]| (ext[26] == 47 && !matches!(ext[27],47..=49)) ||
     (ext[27] == 47 && !matches!(ext[26],47..=49));
 if ext.len()<219||word(&ext,12)!=qid||ext[20]!=MAP.get()||ext[16]!=1||ext[31]!=1||!solo_limiter(&ext)||
    u16::from_le_bytes([ext[32],ext[33]])!=KIND||
    u16::from_le_bytes([ext[100],ext[101]])!=KIND||verification(&ext)!=crc{return}
 let Some(m)=StageManager::current()else{return};
 if m.is_registered(MAP)||SpeciesManager::current().is_some_and(|s|s.is_registered(MonsterKind::new(KIND))){return}
 // Scope the startup callback; no implicit claim of a namespace and no
 // replacing someone else's registration. Map registration is process-only.
 let mut names=[None;9];names[0]=Some(c"Shantien [local private]");
 if q.register_unlock(unlock).is_err()||m.register(MAP,3,names).is_err(){return}
 // QST4 reads small metadata with a 1 MiB cap. The actual volcano ARC
 // is larger; probe it via Forge's mounted RomFS without reading it.
 // This does not assert readiness: original_route checks loaded native
 // SIS, exact placement and the event resource before allowing movie 3.
 let volcano=format!("{}:/nativeNX/arc/stage/m71d/a02.arc",forge::fs::romfs::mount_point());
 FINAL_FILES.store(forge::fs::file_exists(&volcano)&&[
   c"nativeNX/loc/arc/stage/map_com/m71.arc",
   c"nativeNX/arc/stage/m71d/m71d.arc",
   c"nativeNX/jpn/arc/stage/mapUI/m71d/a02_ui_jpn.arc",
 ].into_iter().all(|p|matches!(q.read_romfs(p),Ok(Some(x)) if !x.is_empty())),Ordering::Relaxed);

 HOST.with(|h|*h=Host{qid,phase:1,original_level,..EMPTY});
 #[cfg(feature="original-collapse-development")]
 crate::ambient_music::install();
 #[cfg(feature="original-collapse-development")]
 crate::deck_scene_audio::prepare();
 monster::when_ready(init_monster);
}
extern "C" fn init_monster(){
    if let Some(reason)=crate::ds_sdk::runtime::startup(init_monster){forge::log::prelude::info!("DS140 {} FRT1 {}",env!("CARGO_PKG_NAME"),reason);return}
    crate::ds_sdk::lifecycle::subscribe(ds_lifecycle);
 let h=get();
 if h.phase!=1||!on_game_thread(){return}
 let Some(s)=SpeciesManager::current()else{return};
 if s.is_registered(MonsterKind::new(KIND))||native::register(KIND.into(),SESSION_MAGIC)!=1{return}
 #[cfg(not(feature="formal-original-deck"))]
 if !is_arena(h.qid){
   let Some(m)=StageManager::current()else{return};
   if m.set_tick(MAP,Some(stage_tick)).is_err(){return}
 }
 #[cfg(feature="formal-original-deck")]
 {
   crate::battle_music::prepare(KIND);
   crate::ambient_music::register();
 }
 HOST.with(|h|h.phase=2);
}
#[cfg(not(feature="formal-original-deck"))]
extern "C" fn stage_tick(area:u8){
 let mut h=get();
 if h.phase<2||!on_game_thread(){return}
 let q=singleton(0x188ad90);
 let d=if q==0{0}else{rdval::<u32>(q+164)};
 if !offline_jpn()||!valid_qty(h.qid,d)||native::solo()!=Some((q,d)){
   #[cfg(feature="original-collapse-development")]
   crate::deck_scene_audio::clear();
   if h.desc!=0{native::disarm(SESSION_MAGIC);h.phase=2;h.quest=0;h.desc=0;HOST.with(|out|*out=h);}
   return
 }
 if h.phase==3&&h.quest==q&&h.desc==d{
   #[cfg(feature="original-collapse-development")]
   crate::deck_scene_audio::step(area);
   return
 }
 if h.phase==3{
   native::disarm(SESSION_MAGIC);
   h.phase=2;h.quest=0;h.desc=0;HOST.with(|out|*out=h);
 }
 // 23585d0 places hunter initially in st342 and the actor in st343.
 // No teleport/spawn wrapper; STU1 executes after actual native stage move.
 if area>1{return}
 let serial=h.serial.wrapping_add(1).max(1);
 if native::arm(SESSION_MAGIC,serial)!=1{return}
 if native::deck_profile(SESSION_MAGIC,343,1)!=1{
   native::disarm(SESSION_MAGIC);return
 }
 h.serial=serial;h.quest=q;h.desc=d;h.phase=3;HOST.with(|out|*out=h);
}
#[cfg(feature="original-collapse-development")]
pub(super) fn ambient_session()->Option<(u32,u32,u32)>{
 if !on_game_thread(){return None}
 let (quest,desc)=native::solo()?;
 let h=get();
 #[cfg(feature="formal-original-deck")]
 if h.serial!=0&&at_camp(quest,desc){return Some((quest,desc,h.serial))}
 (h.serial!=0&&exact_armed(quest,desc))
    .then_some((quest,desc,h.serial))
}
#[cfg(feature="original-collapse-development")]
pub(super) fn wants_deck_ground(kind:u16)->bool{
 let h=get();kind==KIND&&h.qid!=0&&(h.phase==1||(formal_mode(h.qid)&&h.phase==2))
}
#[cfg(feature="formal-original-deck")]
pub(super) fn camp_music_session()->Option<(u32,u32,u32)>{
 // MBG1 already matched the current scene, area, carrier and ready bank.
 // Audio selection can precede hunter display. Do not use this for travel.
 let h=get();
 let (quest,desc)=native::solo()?;
 (h.phase==3&&h.serial!=0&&formal_mode(h.qid)&&h.quest==quest&&h.desc==desc&&
   host_offline(h.qid)&&valid_qty(h.qid,desc)).then_some((quest,desc,h.serial))
}
#[cfg(feature="formal-original-deck")]
pub(super) fn at_camp(quest:u32,desc:u32)->bool{
 let h=get();
 formal_mode(h.qid)&&h.phase==3&&h.quest==quest&&h.desc==desc&&host_offline(h.qid)&&
 valid_qty(h.qid,desc)&&Scene::active_area()==Some(0)&&
 unsafe{mhgu_sdk::hunter::Hunter::local()}.is_some_and(|h|h.area()==0&&h.in_displayed_area())&&
 matches!(Scene::current(),Some(Scene::Quest(q))
 if q.number()==h.qid&&q.map_id()==MAP&&!q.is_night()&&q.area()==0)
}
pub(crate) fn exact_armed(quest:u32,desc:u32)->bool{
 let h=get();
 #[cfg(feature="formal-original-deck")]
 if formal_mode(h.qid)&&!crate::formal_deck::actual_hunt(None){return false}
 let live=host_offline(h.qid);
 #[cfg(feature="formal-original-deck")] let live=live||native::network_session()==Some((quest,desc));
 h.phase==3&&h.quest==quest&&h.desc==desc&&live&&valid_qty(h.qid,desc)
}
#[cfg(feature="original-collapse-development")]
pub(super) fn extreme_level(actor:u32)->Option<u16>{
 let (_,_,quest,desc,..)=native::source_identity(actor)?;
 exact_armed(quest,desc).then(||get().original_level)
}
#[unsafe(no_mangle)]
pub extern "C" fn shantien_private_host_status(abi:u32,field:u32)->u32{
 if abi!=SESSION_MAGIC||!on_game_thread(){return 0}
 let h=get();
 match field {0=>h.phase,1=>h.qid,2=>h.serial,3=>u32::from(h.desc!=0&&exact_armed(h.quest,h.desc)),4=>u32::from(h.original_level),_=>0}
}

fn ds_lifecycle(e:&crate::ds_sdk::lifecycle::Event){
    #[cfg(feature="formal-original-deck")] crate::stationary_world_network::observe(e);
    use crate::ds_sdk::lifecycle as bus;
    if e.has(bus::SPAWN|bus::CONTROL|bus::DEATH|bus::DESTROY|bus::AREA){
        forge::log::prelude::info!("DS140 life shantien-local-11023585 actor={} generation={} flags={} controller={} local={}",
            e.current.actor,e.current.generation,e.flags,e.current.controller,e.current.local);
    }
}
