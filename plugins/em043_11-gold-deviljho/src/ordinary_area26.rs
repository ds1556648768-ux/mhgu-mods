// Negative proof for another area uses the hunter's own advancing ordinary
// pose, not the room number. The original source tests 2:157/158 before range.
use super::*;
use mhgu_sdk::hunter::{Hunter,party::Member};
use crate::ds_sdk::{hunter::Life,predation::{controlled_life_at,hunter_state_at}};

/// Reuse the same FHL1 quest for both spawned monsters. FHL1::born is not
/// idempotent: only an actually new, live locally-owned roster incarnation
/// with NO existing FHL1 identity may be offered to the existing producer.
#[inline(never)]
pub(super) fn life(c:&MonsterContext<'_>,base:u32,q:u32,m:Member)->Option<Life>{
 let saved=with_admitted_controller(c,|h,_,_|{
     (h.hunter_session==Some(q)).then(||h.census_members26.get(m.index()).copied()).flatten()
 }).flatten()?;
 let first=saved.is_none_or(|(old,_)|old!=m);
 let now=unsafe{controlled_life_at(base,q,m,first)}?;
 // A factory replacement at the very same address must not inherit a previous FHL1 identity.
 if saved.is_some_and(|(old,l)|old!=m&&old.actor==m.actor&&l==now){return None}
 with_admitted_controller(c,|h,_,_|{
     let record=h.census_members26.get_mut(m.index())?;
     if h.hunter_session!=Some(q)||*record!=saved{return None}
     *record=Some((m,now));Some(now)
 }).flatten()
}

#[derive(Clone,Copy,PartialEq,Eq)]
struct Key{member:Member,life:Life,area:u8,monster_area:u8,action:(u16,u16),motion:u16,
           weapon:u8,stock:Option<stock25::Binding>,end:u32,source:ActionId,seed:u16,pc:(u8,u8,u32)}
#[derive(Clone,Copy)]
pub(in super::super) struct Past{key:Key,epoch:u64,frame:f32,advanced:bool}

#[inline(never)]
fn sample(base:u32,m:Member,h:Hunter<'_>,l:Life)->Option<((u16,u16),u16,u8,u8,Option<stock25::Binding>,f32,f32)>{
 if !m.current()||m.generation==0||!m.role.controlled()||h.actor_address()!=m.actor||!h.is_quest()||
    !unsafe{h.is_alive()}||h.airborne()||unsafe{h.is_restrained()||ha::forced(m.actor)||ha::waiting_to_start(m.actor)}{return None}
 let weapon=h.equipped_weapon()?;
 // Those fourteen families have six genuine GU hunter style archives each. In
 // particular GU creates type 15 through a distinct factory/input family; it
 // is not an NPC Palico and cannot be dismissed as an empty party slot.
 if !matches!(weapon,0..=4|6..=14){return None}
 let state=unsafe{hunter_state_at(base,l,m.slot)}?;
 let a=h.current_action();let ch=h.character();let motion=ch.packed_motion();let f=ch.motion_frame();let dt=ch.scene_frames();
 if state.holder_set_id!=u16::MAX||a!=state.action||h.area()!=state.area||state.area==u8::MAX||
    motion>>8>=8||!f.frame.is_finite()||!f.end.is_finite()||f.blend!=0.||f.frame<0.||f.frame>=f.end||
    !dt.is_finite()||dt<=0.{return None}
 let normal=movement::ground_idle(a)||(!unsafe{ha::weapon_drawn(m.actor)}&&movement::sheathed_movement(a));
 let stock=if normal{None}else{Some(stock25::observe(m,h,a,motion)?)};
 (m.current()&&h.current_action()==a&&ch.packed_motion()==motion&&h.area()==state.area&&h.equipped_weapon()==Some(weapon)).then_some((a,motion,state.area,weapon,stock,f.frame,f.end))
}

/// Two successive *source* epochs with an advancing same native clip. Same
/// source epoch may be reused only for an identical sample already qualified.
/// Pauses, unloaded animation, warps, a clip reset, fresh role/life, remote,
/// private motions or an unresolved true hold all remain unknown.
#[inline(never)]
pub(super) fn outside(c:&MonsterContext<'_>,t:u64,base:u32,q:u32,m:Member,h:Hunter<'_>,l:Life)->bool{
 let Some(v)=sample(base,m,h,l) else{return false};
 let (a,motion,area,weapon,stock,frame,end)=v;let ma=c.character().area();
 if area==ma||ma==u8::MAX||l.quest!=q||sample(base,m,h,l)!=Some(v){return false}
 let Some(pc)=c.emc_position() else{return false};
 let key=Key{member:m,life:l,area,monster_area:ma,action:a,motion,weapon,stock,end:end.to_bits(),
             source:c.current_action(),seed:c.action_seed(),pc};
 with_admitted_controller(c,|r,i,epoch|{
    if epoch!=t || r.hunter_session!=Some(q)||!r.targets[i].tracking_open(){return false}
    let Some(live)=r.live[i].as_mut() else{return false};
    if live.epoch!=t{return false}
    let Some(cell)=live.opening.outside26.get_mut(m.index()) else{return false};
    let advanced=cell.is_some_and(|old|old.key==key &&
        ((old.epoch.checked_add(1)==Some(t)&&frame>old.frame) ||
         (old.epoch==t&&frame==old.frame&&old.advanced)));
    *cell=Some(Past{key,epoch:t,frame,advanced});advanced
 }).unwrap_or(false)
}
