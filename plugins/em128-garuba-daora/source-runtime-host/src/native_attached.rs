//! Native GU MWD1 independent attached HDE consumer for original em128
//! generic object callbacks. No raw HP writes and no reported hit result:
//! exactly one real handle returned by source-governed submission.
use mhgu_sdk::{monster::{MonsterKind,context::MonsterContext,ActionId},entity::MonsterSpawn,scene::Scene,service};
use super::{ObjectAdmission,Ticket};
struct NativeRow {
    source_row:u16, native_row:u16,site:u32,source_state:u16,flags:u32,
    delay:u16,active:u16,hde:[u8;32],shapes:&'static[u8],
}
include!("native_attached_data.rs");
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum Submit { Deferred, Unbound, Invalid, Expired, Spawned(AttachedHandle) }
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct AttachedHandle {
    pub handle:u32, pub request:Ticket,pub occurrence:u32,
    pub source_row:u16,pub native_row:u16,pub spawn:MonsterSpawn,
    area:u8,quest:u32,flags:u32,source_state:[u8;2],source_motion:u16
}
/// Native owner callback, scoped to the actual private true source actor
/// and the provider's current real source action/seed. Source caller supplies
/// real occurrence time; no sample interpolation generates an attack.
#[derive(Clone,Copy)]
pub struct Scope {
    pub active:Ticket,pub quest:u32,pub area:u8,pub native_action:ActionId,
    pub native_seed:u16,pub elapsed_scene_frames:f32,
}
fn current(ctx:&MonsterContext<'_>,s:Scope)->bool{
    service::on_game_thread()&&ctx.kind()==MonsterKind::large(128,0).unwrap()&&
    ctx.locally_owned()&&ctx.in_active_area()&&ctx.health().0>0&&ctx.character().has_model()&&
    s.active.owner==ctx.actor_address()&&s.active.generation!=0&&s.area==ctx.character().area()&&
    ctx.current_action()==s.native_action&&ctx.action_seed()==s.native_seed&&
    matches!(Scene::current(),Some(Scene::Quest(q)) if q.number()==s.quest&&q.area()==s.area)
}
#[derive(Clone,Copy,PartialEq,Eq)]
enum RowState { Pending, Wrong, Ready }
// GU 70FFC/7105C and 16A4E4 actual resource layouts. The source-compiled
// row is matched with the real loaded HDE + every shape (including gate).
unsafe fn read<T:Copy>(base:u32,offset:u32)->Option<T>{
    if base==0||base&3!=0{return None}
    Some(unsafe{(base.checked_add(offset)? as *const T).read_unaligned()})
}
fn row_state(ctx:&MonsterContext<'_>,row:&NativeRow)->RowState {
    use RowState::*;
    let addr=ctx.actor_address();
    unsafe{
        let Some(hde)=read::<u32>(addr,0x75d4)else{return Pending};
        let Some(hts)=read::<u32>(addr,0x75dc)else{return Pending};
        if !read::<u32>(hde,80).is_some_and(|x|x&1!=0)||!read::<u32>(hts,80).is_some_and(|x|x&1!=0){return Pending}
        let (Some(h),Some(rows),Some(t),Some(groups))=(read::<u32>(hde,0x64),read::<u32>(hde,0x68),read::<u32>(hts,0x64),read::<u32>(hts,0x68)) else{return Pending};
        let (Some(n),Some(gn))=(read::<u32>(h,8),read::<u32>(t,8)) else{return Pending};
        let index=u32::from(row.hde[25]);
        if u32::from(row.native_row)>=n||index>=gn {return Wrong}
        if read::<[u8;32]>(rows,u32::from(row.native_row)*32)!=Some(row.hde){
            return if rows==0{Pending}else{Wrong}
        }
        let Some(group)=read::<u32>(groups,index*4)else{return Pending};
        let Some(count)=read::<u32>(group,4)else{return Pending};
        if count!=(row.shapes.len()/48) as u32{return Wrong}
        let Some(items)=read::<u32>(group,8)else{return Pending};
        for (i,want) in row.shapes.chunks_exact(48).enumerate(){
            let Some(p)=read::<u32>(items,i as u32*4)else{return Pending};
            let Some(actual)=read::<[u8;48]>(p,0)else{return Pending};
            if actual.as_slice()!=want{return Wrong}
        }
    }
    Ready
}
fn binding(a:&ObjectAdmission)->Option<&'static NativeRow>{
    let e=a.event; let k=a.strike;
    ROWS.iter().find(|r|r.source_row==e.row&&k.row==e.row&&
      r.site==e.address&&r.source_state==e.source_state&&r.source_state==a.native_motion&&
      r.flags==e.flags&&!e.angle_relative&&r.delay==k.delay&&r.active==k.active&&
      k.source_update==0x81deb4c1&&k.source_contact==0x81debdcf&&matches!(k.reaction,1..=3)&&k.power>0)
}
pub fn supports_source_row(row:u16)->bool{ROWS.iter().any(|r|r.source_row==row)}
/// Source controller supplies an admitted object, not an arbitrary SDT ID.
/// Keep this admission until it actually returns Spawned, Expired or Invalid.
/// Caller retains occurrence ledger; never resubmit an already accepted id.
pub fn submit(ctx:&mut MonsterContext<'_>,a:ObjectAdmission,scope:Scope)->Submit{
    if scope.active!=a.producer||!current(ctx,scope)||
        !a.origin.iter().all(|v|v.is_finite())||!scope.elapsed_scene_frames.is_finite()||scope.elapsed_scene_frames<0. {
        return Submit::Invalid
    }
    let Some(row)=binding(&a)else{return Submit::Unbound};
    if scope.elapsed_scene_frames>=2.*(f32::from(row.delay)+f32::from(row.active)){return Submit::Expired}
    match row_state(ctx,row){
        RowState::Pending=>return Submit::Deferred,
        RowState::Wrong=>return Submit::Invalid,
        RowState::Ready=>{}
    }
    // MWD1 create_attached_handle -> spawn_contact uses native 70FFC/7105C/
    // 16A4E4 and native 168BE8, independent scene-clock contacts even when
    // three source rows overlap. No two-channel replacement or custom hit.
    let Some(handle)=ctx.spawn_attached_attack_with_handle(row.native_row,scope.elapsed_scene_frames)
        else{return Submit::Deferred};
    Submit::Spawned(AttachedHandle{
       handle,request:a.producer,occurrence:a.occurrence,source_row:row.source_row,
       native_row:row.native_row,spawn:ctx.spawn(),area:scope.area,quest:scope.quest,
       flags:row.flags,source_state:a.source_state_pair,source_motion:a.native_motion
    })
}
impl AttachedHandle {
    /// Cancel only the verified own native handle. Source state and action
    /// ownership come from source 81EC71DA's exact flag gates, not an arbitrary
    /// GU slot or end of motion. Call throughout true owner lifecycle.
    pub fn retain_or_cancel(self,ctx:&MonsterContext<'_>,generation:u32,state:[u8;2],motion:u16)->bool{
        if !service::on_game_thread()||self.request.owner!=ctx.actor_address()||self.spawn!=ctx.spawn(){return false}
        let keep=generation==self.request.generation&&ctx.health().0>0&&ctx.character().area()==self.area&&
          matches!(Scene::current(),Some(Scene::Quest(q)) if q.number()==self.quest)&&
          super::source_events::still_owned(self.flags,self.source_state,state,self.source_motion,motion);
        if !keep{ctx.cancel_world_attack(self.handle);}
        keep
    }
}

// Independent source world rows; shared row_state verifies loaded HDE + HTS bytes.
include!("native_world_data.rs");
pub fn world_row_ready(ctx:&MonsterContext<'_>,source:u16)->bool{
 WORLD_ROWS.iter().find(|x|x.source_row==source).is_some_and(|r|row_state(ctx,r)==RowState::Ready)
}
pub fn world_source_row(ctx:&MonsterContext<'_>,source:u16)->Option<u16>{
 let r=WORLD_ROWS.iter().find(|x|x.source_row==source)?;
 (row_state(ctx,r)==RowState::Ready).then_some(r.native_row)
}
