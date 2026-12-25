//! Original Class62/282 -> 283 geometric source producer and visual lifecycle.
//! Source row initialized from actual 40B descriptor: delay12/active200/power80/reaction3.
//! 10A936C4 converts delay to six source ticks; 112AE093 changes power/reaction
//! to 0/45 on update with previous age4, before the nominal initial delay ends.
//! Do not publish a positive HP hit or pretend WDR1 source qualification.
extern crate alloc;
use alloc::vec::Vec;
use mhgu_sdk::{monster::context::MonsterContext,stage,sync::Shared};
#[derive(Clone,Copy)]struct Column{at:[f32;3],age:u16,stamp:(u32,u16)}
struct State{owner:Option<(u32,u32,u8)>,columns:Vec<Column>}
static LIVE:Shared<State>=Shared::new(State{owner:None,columns:Vec::new()});
const TERMINAL:u16=301;
const REACTION_CHANGE:u16=5; // source increment precedes old-age==4 branch
const RAW_DELAY:u16=12;
const ZERO_HP_REACTION:u16=45;
const RADIUS:f32=300.; // original shape133 radius100 * source +EC=3.0
const DECK_INSET:f32=200.;
/// Source 10D0DD60: strict inset is applied only in physical st343.
fn admitted(area:u8,p:[f32;3])->bool{
 area==2||(area==1&&p[0]>6608.+DECK_INSET&&p[0]<9337.-DECK_INSET&&p[2]>7612.+DECK_INSET&&p[2]<10173.-DECK_INSET)
}
/// Called once per actual source tick of a live 282 beam until its first
/// floor-qualified callback. `true` means the source consumed that callback,
/// even when its independent terrain/actor authorization rejected the child.
pub(super) fn floor_callback(ctx:&MonsterContext<'_>,lease:u32,start:[f32;3],end:[f32;3],stamp:(u32,u16))->bool{
 if lease==0||!ctx.locally_owned()||!ctx.in_active_area()||!start.into_iter().chain(end).all(f32::is_finite){return false}
 let c=ctx.character();let area=c.area();
 // PC 112B34C7..34E2 obtains floor beneath the actual mouth (+44),
 // not under the distal endpoint. No valid native floor -> cannot classify.
 let Some(y)=c.floor_at(start)else{return false};
 if !y.is_finite()||end[1]>y{return false}
 // PC 112B38D8..3939: segment trace mouth->axis tip; if no intersection
 // is returned, the same measured mouth-under-floor height replaces tip Y.
 let p=stage::trace_segment(area,start,end,1,0x02000000)
   .map(|hit|hit.position).filter(|p|p.into_iter().all(|v|v.is_finite())).unwrap_or([end[0],y,end[2]]);
 if !admitted(area,p){return true}
 let key=(ctx.actor_address(),lease,area);
 LIVE.with(|s|{
    if s.owner!=Some(key){s.owner=Some(key);s.columns.clear();}
    s.columns.push(Column{at:p,age:0,stamp});
 });
 forge::log::prelude::info!("T156 R83 source282 terrain creates independent 283 at {:?}, raw delay={}, scaled r={}; source response{} pending authentic qualification; no HP substitute",p,RAW_DELAY,RADIUS,ZERO_HP_REACTION);
 true
}
pub(super) fn tick(ctx:&MonsterContext<'_>,lease:u32){
 if !ctx.locally_owned()||!ctx.in_active_area(){clear(ctx,lease);return}
 let key=(ctx.actor_address(),lease,ctx.character().area());
 let Some(stamp)=crate::source_visual_clock::native_clock()else{return};
 let mut pulse=Vec::new();
 LIVE.with(|s|{
   if s.owner!=Some(key){s.owner=None;s.columns.clear();return}
   s.columns.retain_mut(|v|{
      if stamp.0<v.stamp.0{return false}
      let ticks=stamp.1.wrapping_sub(v.stamp.1);if ticks==0{return true}
      v.stamp=stamp;v.age=v.age.saturating_add(ticks);
      // No stale callbacks replayed following an unsampled native update.
      // 112AE046 old age4 emits both 25 and 30 once; other keys use updated age%15.
      if v.age==REACTION_CHANGE{pulse.push((v.at,true));}
      else if v.age<=300&&v.age>4&&v.age%15==0{pulse.push((v.at,false));}
      // Original +0x6A=99 is refreshed through age300, then set0 at 301.
      // Exact non-damage collision admission remains gated: pre-delay power
      // is not active and reaction45 is not equivalent to an ordinary GU hit.
      v.age<TERMINAL
   });
 });
 for (p,first) in pulse{crate::world_child_fx::column_pulse(ctx,lease,p,first);}
}
pub(super) fn clear(ctx:&MonsterContext<'_>,lease:u32){
 LIVE.with(|s|if s.owner.is_some_and(|(actor,epoch,_)|(actor,epoch)==(ctx.actor_address(),lease)){s.owner=None;s.columns.clear();});
}

pub(super) fn checkpoint_idle()->bool{LIVE.with(|s|s.columns.is_empty())}
