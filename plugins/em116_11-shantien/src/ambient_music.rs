//! Original map63 camp music. Formal m71 uses the shared MBG1 resolver.
//! GU's map sound selector owns all requests, cancellation and mixing.
#[cfg(not(feature="formal-original-deck"))]
use core::{mem::transmute,sync::atomic::{AtomicBool,AtomicU32,Ordering}};
use mhgu_sdk::sync::Shared;
use crate::{native,private_host};
#[cfg(not(feature="formal-original-deck"))]
use mhgu_sdk::service::on_game_thread;
#[cfg(not(feature="formal-original-deck"))]
use crate::{rd,runtime::entry};

type Scope=(u32,u32,u32);

#[cfg(feature="formal-original-deck")]
mod camp {
 use crate::ds_sdk::map_audio::{self,Key,Cue,Rule};
 const RULE:Rule=Rule{
   key:Key{quest:crate::formal_deck::QUEST,logical_map:71,night:0,carrier:2,area:0,original:0},
   stream_mode:1,cue_count:3,
   cues:[Cue{request:551,kind:2,tracks:1,wave:1},
         Cue{request:552,kind:2,tracks:1,wave:2},
         Cue{request:553,kind:2,tracks:1,wave:3},Cue::EMPTY],
 };
 const HIGH_RULE:Rule=Rule{key:Key{quest:crate::formal_deck::HIGH_QUEST,logical_map:71,night:0,carrier:2,area:0,original:0},..RULE};
 extern "C" fn select(key:&Key)->u32{
    if *key!=RULE.key&&*key!=HIGH_RULE.key{return key.original}
   if crate::quest_party::network_hunt().is_some(){return match crate::party_route::camp_mode(){Some(mode @ 1..=3)=>RULE.cues[(mode-1) as usize].request,_=>key.original}}
   let Some(scope)=crate::private_host::camp_music_session()else{return key.original};
   match super::stage_mode(scope){
     mode @ 1..=3=>RULE.cues[(mode-1) as usize].request,
     _=>key.original,
   }
 }
 pub(crate) fn register(){
   let registered=map_audio::api().is_some_and(|api|(api.register)(&RULE,select));
    let high=crate::formal_deck::quest_level(crate::formal_deck::HIGH_QUEST).is_some()&&map_audio::api().is_some_and(|api|(api.register)(&HIGH_RULE,select));
    forge::log::prelude::info!("T156 MBG1 camp registered={} high={}",registered,high);
 }
}
#[cfg(feature="formal-original-deck")]
pub(super) use camp::register;
#[cfg(feature="formal-original-deck")]
pub(super) fn clear(){CAMP.with(|s|*s=((0,0,0),0));}
static CAMP:Shared<(Scope,u32)>=Shared::new(((0,0,0),0));
#[cfg(not(feature="formal-original-deck"))]
static INSTALLED:AtomicBool=AtomicBool::new(false);

#[cfg(not(feature="formal-original-deck"))]
pub(super) fn install(){
 if !on_game_thread()||INSTALLED.swap(true,Ordering::AcqRel){return}
 forge::install_hook!(forge::mem::text_addr(),camp_selector);
}

pub(super) fn accepted(actor:u32,lease:u32,mode:u32){
 if !matches!(mode,1..=3){return}
 let Some((_,active,quest,desc,..))=native::source_identity(actor) else{return};
 let Some(key)=private_host::ambient_session() else{return};
 if active!=lease||(quest,desc)!=(key.0,key.1){return}
 // This is the retained original map state, not a formula using remaining HP.
 // The actor may leave the active roster while the same hunter returns to camp.
 CAMP.with(|o|*o=(key,mode));
}

pub(super) fn stage_mode(scope:Scope)->u32{
 CAMP.with(|(key,mode)|if *key==scope{*mode}else{0})
}
#[cfg(not(feature="formal-original-deck"))]
fn row(bank:u32,cue:u32,wave:u32)->bool{
 let lookup:extern "C" fn(u32,u32)->u32=unsafe{transmute(entry(0xb6d72c))};
 let r=lookup(bank,cue);
 r!=0&&unsafe{rd::<[u32;3]>(r)}==[cue,2,1]&&unsafe{rd::<u32>(r+92)}==wave
}

#[cfg(not(feature="formal-original-deck"))]
#[forge::hook(offset=0x4e5f40)]
unsafe fn camp_selector(audio:u32,carrier:u32,area:u32)->u32{
 let stock=original!(audio,carrier,area);
 if carrier!=2||area!=0||stock!=0||audio==0||!on_game_thread(){return stock}
 let Some(key)=private_host::ambient_session() else{return stock};
 let (state,mode)=CAMP.with(|x|*x);
 if state!=key||!matches!(mode,1..=3){return stock}
 let system=unsafe{rd::<u32>(entry(0x188ca48))};
 // Compare the actual committed carrier & room used by the original caller;
 // do not accept a pending scene or redirect any ordinary map.
 if system==0||unsafe{rd::<[u8;2]>(system+72)}!=[2,0]{return stock}
 if unsafe{rd::<u8>(audio+6805)}!=1{return stock}
 let bank=unsafe{rd::<u32>(audio+6796)};
 if bank==0||unsafe{AtomicU32::from_ptr((bank+80)as *mut u32)}
         .load(Ordering::Acquire)&0x51!=1{return stock}
 // These three authored cue IDs/rows distinguish the R19 bank from retail
 // carrier 2, the frozen R18 asset, and a pending mixed-version overlay.
 if !row(bank,551,1)||!row(bank,552,2)||!row(bank,553,3){return stock}
 550+mode
}
