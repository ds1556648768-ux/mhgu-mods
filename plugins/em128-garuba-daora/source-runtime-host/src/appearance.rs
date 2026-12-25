/// Runtime visibility derived from the original four Vita tables, not from
/// guessed textures, opacity, or GU rage state.
use mhgu_sdk::{monster::{MonsterKind,context::MonsterContext},service};
struct DrawRule{group:u16,phases:u8,required:u16,forbidden:u16}
include!("appearance_data.rs");
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum Asset { HD, SD }
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct DisplayReceipt{pub source_mask:u16,pub groups:u16,pub verified:u16}
impl Asset{
 pub const fn groups(self)->u16{match self{Self::HD=>26,Self::SD=>27}}
 fn rules(self)->&'static[DrawRule]{match self{Self::HD=>HD_GROUPS,Self::SD=>SD_GROUPS}}
}
/// Caller must supply the actual bound appearance MOD and Parts archive
/// identity. Once loaded, only GU native reward completion and native tail
/// detach are accepted, never a hit or timer approximation.
/// Read the native reward bits on every peer; only visual state is written.
pub fn apply(ctx:&mut MonsterContext<'_>,asset:Asset,verified_mod_and_parts:bool)->Option<DisplayReceipt>{
 if !verified_mod_and_parts||!service::on_game_thread()||ctx.kind()!=MonsterKind::large(128,0).unwrap()||!ctx.character().has_model(){return None}
 let mut mask=0u16;
 if ctx.tail_detached(){mask|=1;}
 if ctx.part_break_reward_reported(1){mask|=2;}
 if ctx.part_break_reward_reported(2){mask|=4;}
 let mut verified=0;
 for r in asset.rules(){
  let visible=r.phases!=0&&mask&r.required==r.required&&mask&r.forbidden==0;
  if ctx.character().draw_group_visible(r.group)!=visible{
   ctx.set_draw_group_visible(r.group,visible);
  }
  if ctx.character().draw_group_visible(r.group)==visible{verified+=1;}
 }
 Some(DisplayReceipt{source_mask:mask,groups:asset.groups(),verified})
}
