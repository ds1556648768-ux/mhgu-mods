// One Frontier source setter and one GU action identity for the original phase byte's whole lifetime.
// Never dispatch pseudo source actions to change internal clips or redraw the parent's random word.
#[cfg(feature="source-main")]
pub(super) mod sequence {
use super::*;
use core::num::NonZeroU64;
include!("sequence15_profile.rs");
pub(crate) struct Playback{
    action:ActionId,attempt:NonZeroU64,seed:u16,cursor:(u8,u8,u32),area:u8,
    point:crate::directional::HunterPointReceipt,phase:u8,epoch:u64,blend_until:u64,
    previous:Option<(f32,f32)>,seen:u8,done:bool,failed:bool,
}
impl Playback{
 fn matches(&self,c:&MonsterContext<'_>,a:ActionId,t:NonZeroU64,pc:(u8,u8,u32))->bool{
   self.action==a&&a==c.current_action()&&self.attempt==t&&self.seed==c.action_seed()&&self.cursor==pc&&
     self.area==c.character().area()&&!self.failed&&c.locally_owned()&&c.health().0>0
 }
}
/// Real accepted parent, as opposed to the current monster merely matching a compiled pair of slot numbers.
pub(super) fn parent(s:&BodyContactState,to:ActionId,t:NonZeroU64,pc:(u8,u8,u32))
   ->Option<(ActionId,crate::directional::HunterPointReceipt)>{
  let p=s.long_run.as_ref()?;
  let SourceRunExit::Mode0Action{source,native}=p.exit else{return None};
  (matches!(source,(3,31|56)) && native==to&&p.attempt==t&&p.requested==Some(to)&&p.cursor==pc&&!p.failed&&
      p.published_heading.is_some()).then_some((p.action,p.ordinary_point?))
}
pub(super) fn receipt(c:&MonsterContext<'_>,a:ActionId,s:&BodyContactState)->Option<u16>{
 let o=s.sequence.as_ref()?;let pc=c.emc_position()?;
 (o.matches(c,a,crate::pair_spawn_host::admitted_attempt(c)?,pc)&&
    c.character().packed_motion()==packed(u16::from(o.phase))).then_some(u16::from(o.phase))
}
fn next(c:&mut MonsterContext<'_>,o:&mut Playback,to:u8,start:u32,epoch:u64)->bool{
 let Some((raw,_))=clip(to)else{return false};
 let Some(until)=start_source_clip(c,to,start,epoch,raw*EM005_RATE)else{return false};
 o.phase=to;o.blend_until=until;o.previous=None;o.seen=0;o.epoch=epoch;true
}
#[inline(never)]
pub(super) fn advance(c:&mut MonsterContext<'_>,a:ActionId,b:Binding,rate:f32,mode8:bool,
                      direct:Option<crate::directional::HunterPointReceipt>,state:&mut BodyContactState)->M20Exit{
 let (Some(t),Some(pc),Some(epoch))=(crate::pair_spawn_host::admitted_attempt(c),c.emc_position(),
       crate::pair_spawn_host::source_clock_epoch(c))else{return M20Exit::AwaitOwner};
 if a!=c.current_action()||a.slot!=b.slot||b.source!=(3,56)||b.clip!=20||b.handoff!=104||
    b.start!=0||!rate.is_finite()||rate<=0.||!c.locally_owned()||c.health().0==0{return M20Exit::AwaitOwner}
 if c.entering_action(){
   let prev=c.character().packed_motion();
   let point=if let Some((pa,raw))=parent(state,a,t,pc){
      if prev!=packed(10){return M20Exit::AwaitOwner}let Some(p)=raw.inherit_accepted(c,pa,a)else{return M20Exit::AwaitOwner};p
   }else{
      if previous_source_outgoing36(c).is_none()||!crate::pair_spawn_host::opening::direct_source_site(c,a){return M20Exit::AwaitOwner}
      let Some(p)=direct else{return M20Exit::AwaitOwner};p
   };
   if crate::directional::committed_bearing(c,point).is_none()||!c.take_action_entry(){return M20Exit::AwaitOwner}
   let Some((base,_))=clip(20)else{return M20Exit::AwaitOwner};
   cancel_body_contact(c,state);
   let Some(blend_until)=start_source_clip(c,20,0,epoch,base*rate)else{return M20Exit::AwaitOwner};
   state.sequence=Some(Playback{action:a,attempt:t,seed:c.action_seed(),cursor:pc,area:c.character().area(),point,
      phase:20,epoch,blend_until,previous:None,seen:0,done:false,failed:false});
   return M20Exit::Running;
 }
 let Some(o)=state.sequence.as_mut().filter(|v|v.matches(c,a,t,pc))else{return M20Exit::AwaitOwner};
 if c.character().packed_motion()!=packed(u16::from(o.phase)){o.failed=true;return M20Exit::AwaitOwner}
 let m=c.character().motion_frame();let dt=c.character().scene_frames();
 if !m.frame.is_finite()||!m.next.is_finite()||!m.end.is_finite()||!m.blend.is_finite()||m.blend<0.||
    m.end<=0.||m.frame<0.||m.next<m.frame&&!m.ended||epoch<o.epoch||epoch>o.epoch.saturating_add(1)||
    o.previous.is_some_and(|(f,_)|m.frame<f&&!m.ended){o.failed=true;return M20Exit::AwaitOwner}
 if o.done{return if o.phase==57 && c.character().motion_ended(){M20Exit::NaturalRecovery}else{M20Exit::AwaitOwner}}
 if !dt.is_finite()||dt<=0.{return M20Exit::AwaitOwner}
 let open=epoch>=o.blend_until&&m.blend==0.;let hi=m.next.min(m.end);
 let changes=hi>m.frame&&o.previous!=Some((m.frame,m.next));
 let crossing=|f:f32|open&&changes&&m.frame<=f&&hi>f;
 let sample=|f:f32| (m.next-f)/(m.next-m.frame)*dt;
 let Some((base,_))=clip(o.phase)else{o.failed=true;return M20Exit::AwaitOwner};
 c.set_motion_speed(base*if o.phase==20{rate}else{EM005_RATE});
 if o.phase==58 && epoch>o.epoch && !m.ended{
    // Original 816A310E feeds the *same* accepted B24 to 816A2DDE, cap546,
    // and does not use the helper's return value to gate this transition.
    if let Some((_,target))=crate::directional::original_plane(c,o.point){
       let yaw=c.yaw();let diff=target.wrapping_sub(0x4000).wrapping_sub(yaw);
       let step=if diff<=0x8000{i32::from(diff.min(546))}else{-i32::from(diff.wrapping_neg().min(546))};
       c.set_yaw(Angle::from_units(yaw).offset(step));
    }
 }
 if changes {
    c.apply_motion_track(packed(u16::from(o.phase)),Angle::from_units(c.yaw()));
    let event: &[(f32,u8)]=match o.phase{20=>&[(2.,17),(24.,19),(30.,18)],57=>&[(112.,57)],_=>&[]};
    for (ix,&(f,sdt)) in event.iter().enumerate(){
       if o.seen&(1<<ix)==0 && crossing(f){
         o.seen|=1<<ix;
         // The ordinary 19 cannot stand in for special row40 when source mode8 is set.
         commit_attached_sdt(c,t,if sdt==19&&mode8{40}else{sdt},sample(f),&mut state.source_turn_contacts);
       }
    }
 }
 if o.phase==57 && o.seen&0x10==0 && crossing(124.) {
   o.seen|=0x10;
   if let Some(id)=crate::pair_spawn_host::opening::verified_rows(c){
        state.world.emit_ground83(c,id,sample(124.));
   }
 }
 let phase=o.phase;o.epoch=epoch;o.previous=Some((m.frame,m.next));
 if phase==20 && crossing(104.){
    if !next(c,o,58,0,epoch){o.failed=true;return M20Exit::AwaitOwner}
 }else if phase==58&&c.character().motion_ended(){
    if !next(c,o,57,110,epoch){o.failed=true;return M20Exit::AwaitOwner}
 }else if phase==57&&c.character().motion_ended(){
    // The source calls v666 on native completion unconditionally. Hit callbacks (including the
    // as-yet unmapped zero-power reaction26) are not v666's producer. Its own gates still apply.
    o.done=true;return M20Exit::NaturalRecovery
 }
 M20Exit::Running
}
}
