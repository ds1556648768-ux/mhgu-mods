//! Numeric #11023585 day deck admission. Single STG2 owner with a shared STU1 update.
extern crate alloc;
use core::ffi::CStr;
use mhgu_sdk::{quest::QuestManager,scene::Scene,stage::MapId};
pub(super) const QUEST:u32=11023585;
pub(super) const MAP:MapId=MapId(71);
pub(super) const DECK:u8=1;
pub(super) const VOLCANO:u8=2;
const BODY:&str="nativeNX/arc/enemy/em116_11.arc";
const EXT:&CStr=c"nativeNX/loc/quest/questData/questData_11023585.ext";
const ARC:&CStr=c"nativeNX/loc/arc/quest/q11023585.arc";
const OVERVIEW:&CStr=c"nativeNX/loc/arc/stage/map_com/m71.arc";
const COMMON:&CStr=c"nativeNX/arc/stage/m71d/m71d.arc";
const REGIONS:[&str;4]=[
 "nativeNX/arc/stage/m71d/a00.arc",
 "nativeNX/arc/stage/m71d/a01.arc",
 "nativeNX/arc/stage/m71d/a02.arc",
 "nativeNX/arc/stage/shantien_collapse_private.arc",
];
struct File { size:usize, fnv:u32 }
struct MapSeal {
 overview:File, common:File,
 /// Match a verified resource language, not the historical Japanese-only marker.
 languages:u16,
}
include!("formal_deck_identity.rs");
include!("formal_map_candidate.rs");

#[path="../local/dongshu-Frontier-SDK/pending.rs"]
mod pending;
use mhgu_sdk::sync::Shared;
use pending::StageHub;
static HUB:Shared<StageHub<2>>=Shared::new(StageHub::new(71,QUEST));
static LAST_AREA:Shared<u8>=Shared::new(255);

extern "C" fn stage_update(area:u8){
 if area>VOLCANO{return}
 #[cfg(feature="formal-original-deck")] {crate::party_route::prepare();crate::collapse_network::prepare();crate::collapse_network::local_tick(area);}
 if area!=DECK{crate::gong_network::leave_deck();crate::binder::network::leave_deck();}else{crate::binder::network::prepare();}
 if !cfg!(feature="m71-map-only"){crate::world_special::register_host();crate::private_host::observe_formal_quest();}
 #[cfg(feature="gong-native-slot")]
 crate::deck_gong_slot::step(area);
 crate::deck_cannon::step(area);
 let notify=HUB.with(|hub|hub.snapshot());
 notify(area);
}
extern "C" fn observe_area(map:u8,area:u8){
 #[cfg(feature="formal-original-deck")]
 crate::deck_propeller::observe_room(area);
 #[cfg(feature="formal-original-deck")]
 crate::deck_storm::room(area);
 if LAST_AREA.with(|last|core::mem::replace(last,area))!=area{
   forge::log::prelude::info!("T156 stage map={} area={}",map,area);
 }
 #[cfg(feature="formal-original-deck")]
 if area==VOLCANO{crate::handoff::settle_volcano();}
 if !cfg!(feature="m71-map-only")&&area==0{
   if crate::quest_party::network_hunt().is_some(){crate::party_route::camp_tick();}else{crate::native::observe_camp();}
 }
}
extern "C" fn weather(_map:u8,area:u8){
 crate::deck_scene_audio::step(area);
 #[cfg(feature="formal-original-deck")]
 crate::deck_cloud::step(area);
}
// STU1 is single-slot. Subscribe only after this plugin acquires the map.
// A failed tick registration leaves the quest locked.
pub(super) fn register_map(manager:&QuestManager)->bool {
 let (overview,common)=if cfg!(feature="m71-map-only"){
   (&MAP_OVERVIEW,&MAP_COMMON)
 }else{
   (&DEVELOPMENT_MAP.overview,&DEVELOPMENT_MAP.common)
 };
 let Some(stage)=mhgu_sdk::stage::StageManager::current() else{
   forge::log::prelude::error!("T156 m71 STG2 unavailable");return false
 };
 if stage.is_registered(MAP){forge::log::prelude::error!("T156 m71 already owned");return false}
 if !matches(manager,OVERVIEW,overview)||!matches(manager,COMMON,common){
   forge::log::prelude::error!("T156 m71 overview/common mismatch");return false
 }
 for path in &REGIONS[..3]{
   if !mounted(path){forge::log::prelude::error!("T156 m71 missing {}",path);return false}
 }
 #[cfg(feature="gong-native-slot")]
 if cfg!(feature="m71-map-only") || !crate::deck_gong_slot::prepare(manager){
   forge::log::prelude::error!("T156 R60 exact deck or slot5 init unavailable; m71 not registered");return false
 }
 let mut names=[None;9];
 names[0]=Some(c"大型探査船");
 names[1]=Some(c"Large Exploration Ship");
 names[7]=Some(c"大型探查船");
 names[8]=Some(c"大型探查船");
 if stage.register(MAP,3,names).is_err()||!stage.is_registered(MAP){forge::log::prelude::error!("T156 m71 STG2 registration failed");return false}
 if !HUB.with(|hub|hub.subscribe(1,observe_area)&&
    (cfg!(feature="m71-map-only")||hub.subscribe(2,weather))){return false}
 if stage.set_tick(MAP,Some(stage_update)).is_err(){
   HUB.with(|hub|{hub.remove(1);hub.remove(2);});
   forge::log::prelude::error!("T156 m71 STG2 registered, STU1 unavailable");
   return false
 }
 #[cfg(feature="gong-native-slot")]
 crate::deck_gong_slot::mark_registered();
 if !cfg!(feature="m71-map-only"){crate::world_special::register_host();}
 // This line identifies the owner only after both GU calls succeeded.
 // A map-only run supplies evidence for the files, never quest authority.
 forge::log::prelude::info!("T156 m71 STG2+STU1 owner=shantien map_only={} overview={}:{:08x} common={}:{:08x}",
   cfg!(feature="m71-map-only"),overview.size,overview.fnv,common.size,common.fnv);
 true
}
include!("formal_deck_source_level.rs");
include!("formal_deck_high_identity.rs");
static VALID_QUESTS:Shared<u8>=Shared::new(0);
pub(super) fn quest_id(number:u32)->bool{matches!(number,QUEST|HIGH_QUEST)}
pub(super) fn quest_level(number:u32)->Option<u16>{
 let (bit,level)=match number{QUEST=>(1,ORIGINAL_DAY_LEVEL),HIGH_QUEST=>(2,HIGH_LEVEL),_=>return None};
 VALID_QUESTS.with(|m|(*m&bit!=0).then_some(level))
}

fn matches(manager:&QuestManager,path:&CStr,file:&File)->bool {
 matches!(manager.read_romfs(path),Ok(Some(bytes)) if bytes.len()==file.size
    && crate::private_host::verification(&bytes)==file.fnv)
}
fn mounted(path:&str)->bool {
 forge::fs::file_exists(&alloc::format!("{}:/{}",forge::fs::romfs::mount_point(),path))
}
pub(super) fn admission(manager:&QuestManager,number:u32)->Option<u16> {
 // Validate the quest pair before trying to acquire this map.
 let seal=&DEVELOPMENT_MAP;
 if seal.languages==0||QUEST!=11000000+u32::from(ORIGINAL_DAY_QUEST){return None}
 let (ep,ap,ef,af,bit,level)=match number{
   QUEST=>(EXT,ARC,&DRAFT_EXT,&DRAFT_ARC,1,ORIGINAL_DAY_LEVEL),
   HIGH_QUEST=>(HIGH_EXT,HIGH_ARC,&HIGH_EXT_FILE,&HIGH_ARC_FILE,2,HIGH_LEVEL),_=>return None};
 let ext=manager.read_romfs(ep).ok()??;
 if ext.len()!=ef.size||crate::private_host::verification(&ext)!=ef.fnv||
    u32::from_le_bytes(ext[12..16].try_into().ok()?)!=number||
    ext[20..23]!=[MAP.get(),0,50]||ext[16]!=1||ext[31]!=1||
    u16::from_le_bytes(ext[32..34].try_into().ok()?)!=crate::private_host::KIND||
    u16::from_le_bytes(ext[34..36].try_into().ok()?)!=1||
    u16::from_le_bytes(ext[100..102].try_into().ok()?)!=crate::private_host::KIND||
    !((ext[26]==47&&!matches!(ext[27],47..=49))||(ext[27]==47&&!matches!(ext[26],47..=49))){
    return None
 }
 if !matches(manager,ap,af)||!mounted(BODY)||!mounted(REGIONS[3]){return None}
 VALID_QUESTS.with(|m|*m|=bit);
 Some(level)
}
pub(super) fn language_ready(language:u8)->bool {
 language<9 && DEVELOPMENT_MAP.languages&(1<<language)!=0
}
pub(super) fn actual_hunt(area:Option<u8>)->bool {
 matches!(Scene::current(),Some(Scene::Quest(q))
   if quest_level(q.number()).is_some()&&q.map_id()==MAP&&!q.is_night()
       && matches!(q.area(),DECK|VOLCANO) && area.is_none_or(|a|q.area()==a))
}
