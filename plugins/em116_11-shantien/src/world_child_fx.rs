//! Source stationary/moving children from the exact source bank. Native
//! parent tokens, independent child spawn origins, source bank clock.
extern crate alloc;
use alloc::vec::Vec;
use mhfz_sdk::effects::{ChildClock,ChildEmitter};
use mhgu_sdk::{monster::context::MonsterContext,particle::Anchor,sync::Shared};
use crate::ds_sdk::media::Units;
include!("world_child_tracks.rs");
include!("program_world_routes.rs");
#[path="collapse_visual.rs"] pub(super) mod collapse_net;
type Owner=(u32,u32,u8);
struct Parent{id:Option<u32>,tracks:&'static [ChildEmitter],at:[f32;3],clock:ChildClock,born:bool}
struct State{owner:Option<Owner>,parents:Vec<Parent>,units:Vec<Units>}
static STATE:Shared<State>=Shared::new(State{owner:None,parents:Vec::new(),units:Vec::new()});
pub(super) fn has_tracks(route:usize)->bool{!tracks(route).is_empty()}
pub(super) fn reset(){STATE.with(|s|{s.owner=None;s.parents.clear();s.units.clear();});}
pub(super) fn prepare(ctx:&MonsterContext<'_>,lease:u32){
 if lease==0||!ctx.locally_owned()||!ctx.in_active_area(){reset();return}
 let key=(ctx.actor_address(),lease,ctx.character().area());
 STATE.with(|s|{
   if s.owner!=Some(key){s.owner=Some(key);s.parents.clear();s.units.clear();}
   s.units.retain(Units::live);
 });
}
fn fire(owner:Owner,rows:Vec<(usize,[f32;3])>)->bool{
 let mut accepted=false;
 for (route,p) in rows{
   if !p.iter().all(|v|v.is_finite()){continue}
   let unit=unsafe{Units::track_for(owner.0,|cb|crate::volcano_fx::emit_motion(route,Anchor::World(p,0),cb))};
   if let Some(unit)=unit{STATE.with(|s|if s.owner==Some(owner){s.units.push(unit);accepted=true;crate::volcano_fx::peer::birth(1,route,p,[0;3],0);});}
 }
 accepted
}
pub(super) fn birth(route:usize,id:u32,at:[f32;3]){
 if id==0||tracks(route).is_empty()||!at.iter().all(|v|v.is_finite())||!crate::volcano_fx::recovered_ready(){return}
 let mut p=Parent{id:Some(id),tracks:tracks(route),at,clock:ChildClock::default(),born:true};
 let mut rows=Vec::new();
 // Native child clock includes age zero once, independently of future
 // motion changes. Already emitted child units keep their own lifetimes.
 p.clock.advance(0.,tracks(route),f32::INFINITY,|c|rows.push((c.route,c.world_position(at))));
 let owner=STATE.with(|s|{let owner=s.owner?;s.parents.push(p);Some(owner)});
 if let Some(owner)=owner{fire(owner,rows);}
}
pub(super) fn follow(id:u32,at:[f32;3]){
 if !at.iter().all(|v|v.is_finite()){return}
 STATE.with(|s|if let Some(p)=s.parents.iter_mut().find(|v|v.id==Some(id)){p.at=at});
}
pub(super) fn stop(id:u32){STATE.with(|s|s.parents.retain(|p|p.id!=Some(id)));}
pub(super) fn tick(ctx:&MonsterContext<'_>,lease:u32){
 let key=(ctx.actor_address(),lease,ctx.character().area());
 if !ctx.locally_owned()||!ctx.in_active_area(){reset();return}
 let dt=ctx.character().scene_frames();
 if !dt.is_finite()||dt<=0.{return}
 let mut rows=Vec::new();
 STATE.with(|s|{
    if s.owner!=Some(key){s.owner=Some(key);s.parents.clear();s.units.clear();return}
    // One source bank frame per GU scene unit (two per FZ 30Hz tick).
    // On birth the age-zero key was submitted; don't advance it twice.
    s.parents.retain_mut(|p|{
       if p.born{p.born=false;return true}
       p.clock.advance(dt,p.tracks,f32::INFINITY,|c|rows.push((c.route,c.world_position(p.at))))
    });
 });
 fire(key,rows);
}

/// M1160 source collapse film uses a world-only controller, not a monster
/// damage shell or a synthetic stage transition. The frame is consumed by
/// the existing real film driver; children keep their independent clocks.
pub(super) fn collapse_at_frame(ctx:&MonsterContext<'_>,lease:u32,seen:&mut bool,frame:f32,next:f32){
 if *seen||frame>COLLAPSE_MARK||next<=COLLAPSE_MARK{return}
 if !ctx.locally_owned()||!ctx.in_active_area()||ctx.character().area()!=1||!crate::volcano_fx::recovered_ready(){return}
 let key=(ctx.actor_address(),lease,ctx.character().area());
 if STATE.with(|s|s.owner)!=Some(key){return}
 *seen=true;
 if crate::quest_party::network_hunt().is_some(){collapse_net::source_birth(ctx);return}
 stationary(key,COLLAPSE_ROUTE,COLLAPSE_POSITION,COLLAPSE_CHILDREN);
}
/// Shared world controller: a real stationary source parent accepts independent
/// child tracks. Already born children retain their source lifetimes.
fn stationary(key:Owner,route:usize,at:[f32;3],tracks:&'static [ChildEmitter]){
 if !fire(key,alloc::vec![(route,at)]){return}
 if tracks.is_empty(){return}
 let mut p=Parent{id:None,tracks,at,clock:ChildClock::default(),born:true};
 let mut rows=Vec::new();p.clock.advance(0.,p.tracks,f32::INFINITY,|c|rows.push((c.route,c.world_position(p.at))));
 STATE.with(|s|if s.owner==Some(key){s.parents.push(p)});
 fire(key,rows);
}

pub(super) fn column_pulse(ctx:&MonsterContext<'_>,lease:u32,at:[f32;3],first:bool){
 let owner=(ctx.actor_address(),lease,ctx.character().area());
 if !ctx.locally_owned()||!ctx.in_active_area()||STATE.with(|s|s.owner)!=Some(owner){return}
 if first{stationary(owner,COLUMN_FIRST,at,&[]);}
 stationary(owner,COLUMN_REPEAT,at,COLUMN_CHILDREN);
}

pub(super) fn checkpoint_idle()->bool{STATE.with(|s|s.parents.is_empty()&&s.units.iter().all(|u|!u.live()))}
