//! GU owns the bank and fades. This module selects cues only for the matching spawn.
use mhgu_sdk::entity::MonsterSpawn;
#[derive(Default)]
pub struct Playback{pub spawn:Option<MonsterSpawn>,cue:Option<u32>,requested:Option<u32>}
impl Playback{
    pub fn leave(&mut self){self.cue=None;self.requested=None}
    pub fn update(&mut self,spawn:MonsterSpawn,active:bool,base:u32,last:u32,bridge:u32,final_phase:bool){
        if self.spawn!=Some(spawn){self.leave();self.spawn=Some(spawn)}
        if !active{self.leave();return}
        self.cue=super::runtime::get().map(|a|(a.music)(self.cue.unwrap_or(u32::MAX),
            self.requested.unwrap_or(u32::MAX),base,last,bridge,final_phase));
    }
    pub fn select(&mut self,displayed:Option<MonsterSpawn>)->Option<u32>{
        if displayed.is_none() || displayed!=self.spawn{self.leave();return None}
        self.requested=self.cue;
        self.cue
    }
}
#[repr(C)]
pub struct Loop{pub room:u8,pub phase:u8,pub committed_only:bool,pub cue:u16}
pub fn select_loop(rows:&[Loop],room:u8,phase:u8,committed:bool,cinematic:bool)->Option<u16>{
    let api=super::runtime::get()?;
    u16::try_from(unsafe{(api.loop_cue)(rows.as_ptr(),rows.len() as u32,room,phase,committed,cinematic)}).ok()
}
/// Half-open native scene time interval; no late replay after leaving an area.
pub fn cues(rows:&[(f32,u32)],start:f32,end:f32,active:bool,mut emit:impl FnMut(u32)){
    if let Some(api)=super::runtime::get(){
        for &(t,id) in rows{if (api.cue_due)(t,start,end,active){emit(id)}}
    }
}
