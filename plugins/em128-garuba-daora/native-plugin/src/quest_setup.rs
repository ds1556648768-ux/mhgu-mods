//! Original task 23489, GU native task candidate 11023489 / m75 day.
//! QSD1 extends Sword King's one existing BAAAC hook; no extra local hook.
use mhgu_sdk::{service,stage::{MapId,StageManager},monster::context::MonsterContext};
use crate::read;
pub const MAP:MapId=MapId(75);
#[repr(C)] struct QuestStatRows{quest:u32,species:u16,set_id:u16,rank:[u8;3],mask:[u8;3],pad:[u8;2],expected:[[u32;8];3],values:[[u32;8];3]}
const _:()=assert!(core::mem::size_of::<QuestStatRows>()==208);
#[repr(C)] struct QuestStatApi{register:extern "C" fn(&QuestStatRows)->bool}
const ROWS:[[u32;8];3]=[
 [0x40800000,0x41080000,0x3f333333,0x40400000,0x40333333,0x400ccccd,0x400ccccd,0x4059999a],
 [0x40500000,0x40c00000,0x3f400000,0x40266666,0x4019999a,0x3fe66666,0x40000000,0x40200000],
 [0x400ccccd,0x40600000,0x3f800000,0x3f800000,0x3f800000,0x3f800000,0x3f800000,0x3f800000]];
static SOURCE:QuestStatRows=QuestStatRows{quest:11023489,species:128,set_id:0,rank:[110,95,70],mask:[0,0,4],pad:[0;2],expected:ROWS,values:{let mut x=ROWS;x[2][2]=0x3ee66666;x}};
pub fn register()->bool{
 let Some(api)= (unsafe{service::find_on_game_thread::<QuestStatApi>(c"mhgu::QuestStatRowsV1",u32::from_le_bytes(*b"QSD1"))})else{return false};
 if !(api.register)(&SOURCE){return false}
 let Some(stage)=StageManager::current()else{return false};
 stage.register(MAP,3,[Some(c"大型探査船"),Some(c"Large Exploration Ship"),None,None,None,None,None,Some(c"大型探索船"),Some(c"大型探索船")]).is_ok()
}
fn status(ctx:&MonsterContext<'_>)->Option<u32>{unsafe{read::<u32>(ctx.actor_address(),5160)}}
pub fn actual_rank_and_hp(ctx:&MonsterContext<'_>)->bool{
 let Some(s)=status(ctx)else{return false};
 ctx.spawn().set_id==SOURCE.set_id&&ctx.health().1==28000&&unsafe{read::<[u8;3]>(s,924)}==Some(SOURCE.rank)
}
pub fn actual_initial_damage(ctx:&MonsterContext<'_>)->bool{
 let Some(s)=status(ctx)else{return false};
 // C0528 initial actual result; no extra writes, no invented accepted marker.
 actual_rank_and_hp(ctx)&&unsafe{read::<f32>(s,900)}==Some(6.)&&unsafe{read::<u32>(s,904)}==Some(0x3ee66666)
}
