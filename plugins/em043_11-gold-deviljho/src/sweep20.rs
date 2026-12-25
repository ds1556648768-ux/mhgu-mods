// Shared regular controller for the two em155 actions selected consecutively by original macro87.
// A phase is not a different EMC submission. Only the real second clip end can release the original macro PC.
#[cfg(feature="source-main")]
pub(super) mod sweep {
use super::*;use core::num::NonZeroU64;
use crate::directional::HunterPointReceipt;
include!("sweep20_profile.rs");
include!("compound21_profile.rs");
pub(crate) struct Playback{action:ActionId,attempt:NonZeroU64,seed:u16,pc:(u8,u8,u32),area:u8,
 point:HunterPointReceipt,mirror:bool,phase:u8,epoch:u64,until:u64,prior:Option<(f32,f32)>,seen:u8,
 step:u16,leap_z:f32,done:bool,failed:bool}
#[inline(never)]
fn field_angle(n:i16)->u16{((f32::from(n)*65536./360.+0.5) as i32) as u16}
fn dist(a:u16,b:u16)->u16{let d=a.wrapping_sub(b);d.min(d.wrapping_neg())}
#[inline(never)]
pub(super) fn slew_original(c:&mut MonsterContext<'_>,angle:u16,step:u16){slew(c,angle,step)}
fn slew(c:&mut MonsterContext<'_>,angle:u16,step:u16){
 let old=c.yaw();let diff=angle.wrapping_sub(old);
 let d=if diff<=0x8000{i32::from(diff.min(step))}else{-i32::from(diff.wrapping_neg().min(step))};
 c.set_yaw(Angle::from_units(old).offset(d));
}
fn profile(n:u8)->Option<(f32,i8)>{clip(n).or_else(||leap_clip(n))}
fn first(s:(u8,u8))->Option<(u8,u8,bool)>{match s{(3,9)=>Some((142,143,false)),(3,74)=>Some((23,149,false)),(3,75)=>Some((24,164,true)),_=>None}}
fn current(c:&MonsterContext<'_>,p:&Playback,a:ActionId)->bool{
 !p.failed&&p.action==a&&a==c.current_action()&&p.seed==c.action_seed()&&p.area==c.character().area()&&
 Some(p.pc)==c.emc_position()&&Some(p.attempt)==crate::pair_spawn_host::admitted_attempt(c)&&c.locally_owned()&&c.health().0>0
}
#[inline(never)]
pub(super) fn receipt(c:&MonsterContext<'_>,a:ActionId,s:&BodyContactState)->Option<u16>{
 let p=s.sweep.as_ref()?;(current(c,p,a)&&c.character().packed_motion()==packed(p.phase.into())).then_some(p.phase.into())
}
#[inline(never)]
pub(super) fn entry_step(c:&MonsterContext<'_>,point:HunterPointReceipt,mirror:bool)->Option<u16>{
 let (_,raw)=crate::directional::original_plane(c,point)?;let yaw=c.yaw();let k=field_angle(FIRST_DEG);
 let reference=if mirror{yaw.wrapping_sub(k)}else{yaw.wrapping_add(k)};Some(dist(raw.wrapping_sub(0x4000),reference)/14)
}
#[inline(never)]
pub(super) fn first_steer(c:&mut MonsterContext<'_>,point:HunterPointReceipt,mirror:bool,step:u16){
 let Some((quadrant,raw))=crate::directional::original_plane(c,point)else{return};
 let yaw=c.yaw();let s=field_angle(FIRST_DEG);let guard=if mirror{yaw.wrapping_add(s)}else{yaw.wrapping_sub(s)};
 let side=quadrant.wrapping_sub(guard).wrapping_sub(0x4000)<0x8000;
 if side==mirror&&dist(raw.wrapping_sub(0x4000),yaw.wrapping_add(s))>=field_angle(5){
    slew(c,if mirror{raw.wrapping_sub(0x8000)}else{raw},step)
 }
}
#[inline(never)]
fn steering(c:&mut MonsterContext<'_>,p:&Playback,first_phase:bool,frame:f32){
 let (lower,upper)=if first_phase{(12.,40.)}else{(64.,108.)};
 if !(lower..upper).contains(&frame) {
   // 816A2FEA(...,130,0) uses the same original target. The actual selection
   // of, and admission with, this hunter point establishes nonzero C8D. The return
   // value is deliberately not used to decide recovery in either original controller.
   if !first_phase&&(254. ..338.).contains(&frame)&&let Some((_,raw))=crate::directional::original_plane(c,p.point){
      slew(c,raw.wrapping_sub(0x4000),130);
   }
   return
 }
 if first_phase{first_steer(c,p.point,p.mirror,p.step);return}
 let Some((quadrant,raw))=crate::directional::original_plane(c,p.point)else{return};
 let (threshold,offset)=GATES[usize::from(p.mirror)];let yaw=c.yaw();
 let guard=yaw.wrapping_add(field_angle(offset+180));
 let side=quadrant.wrapping_sub(guard).wrapping_sub(0x4000)<0x8000;
 if side!=p.mirror&&dist(raw.wrapping_add(0x4000),yaw.wrapping_add(field_angle(offset)))>=field_angle(threshold){
     slew(c,raw.wrapping_add(0x4000),910)
 }
}
#[inline(never)]
pub(super) fn advance(c:&mut MonsterContext<'_>,a:ActionId,b:Binding,rate:f32,point:Option<HunterPointReceipt>,s:&mut BodyContactState)->M20Exit{
 let (Some((start,last,mirror)),Some(t),Some(pc),Some(epoch))=(first(b.source),crate::pair_spawn_host::admitted_attempt(c),c.emc_position(),crate::pair_spawn_host::source_clock_epoch(c))else{return M20Exit::AwaitOwner};
 if b.slot!=a.slot||a!=c.current_action()||b.clip!=u16::from(start)||b.start!=0||!c.locally_owned()||c.health().0==0||!rate.is_finite()||rate<=0.{return M20Exit::AwaitOwner}
 if c.entering_action(){
   let Some(point)=take_source_branch_point(c,a,s).or(point)else{return M20Exit::AwaitOwner};
   let leap=start==142;let (step,leap_z)=if leap{
      let Some(d)=crate::directional::ordinary_distance(c,point)else{return M20Exit::AwaitOwner};
      (0,(d.clamp(LEAP_Z[0],LEAP_Z[1])+LEAP_Z[2])/7.)
   }else{let Some(k)=entry_step(c,point,mirror)else{return M20Exit::AwaitOwner};(k,0.)};
   let Some((base,_))=profile(start)else{return M20Exit::AwaitOwner};
   if previous_source_outgoing36(c).is_none()||!c.take_action_entry(){return M20Exit::AwaitOwner}
   cancel_body_contact(c,s);let Some(until)=start_source_clip(c,start,0,epoch,base*rate)else{return M20Exit::AwaitOwner};
   s.sweep=Some(Playback{action:a,attempt:t,pc,area:c.character().area(),point,mirror,phase:start,epoch,until,prior:None,seen:0,
        seed:c.action_seed(),step,leap_z,done:false,failed:false});return M20Exit::Running
 }
 let Some(p)=s.sweep.as_mut().filter(|v|current(c,v,a)&&v.attempt==t&&pc==v.pc&&v.mirror==mirror)else{return M20Exit::AwaitOwner};
 if c.character().packed_motion()!=packed(p.phase.into()){p.failed=true;return M20Exit::AwaitOwner}
 if p.done{return if p.phase==last&&c.character().motion_ended(){M20Exit::NaturalRecovery}else{M20Exit::AwaitOwner}}
 let m=c.character().motion_frame();let dt=c.character().scene_frames();
 if !m.frame.is_finite()||!m.next.is_finite()||!m.end.is_finite()||!m.blend.is_finite()||m.blend<0.||
   m.frame<0.||m.end<=0.||m.next<m.frame&&!m.ended||p.prior.is_some_and(|(f,_)|m.frame<f&&!m.ended)||
   epoch<p.epoch||epoch>p.epoch.saturating_add(1){p.failed=true;return M20Exit::AwaitOwner}
 if !dt.is_finite()||dt<=0.{return M20Exit::AwaitOwner}
 let initial=p.phase==start;let leap=start==142;let moved=m.next>m.frame&&p.prior!=Some((m.frame,m.next));let open=epoch>=p.until&&m.blend==0.;
 let Some((base,_))=profile(p.phase)else{return M20Exit::AwaitOwner};c.set_motion_speed(base*rate);
 if moved && open {
   // Crossings are sampled in actual GU animation units and retain their original half-open convention.
   // The zeroed original first phase is not repeated when the second clip starts in the same action.
   let events:&[(f32,u8)]=match(leap,initial){(true,true)=>&[(80.,55),(116.,70)],(true,false)=>&[(50.,64)],(false,true)=>if mirror{&[(60.,69),(110.,61)]}else{&[(60.,22),(110.,61)]},(false,false)=>&[(124.,73),(130.,74)]};
   for (i,(f,row)) in events.iter().copied().enumerate(){if p.seen&(1<<i)==0&&m.frame<=f&&m.next.min(m.end)>f{
     p.seen|=1<<i;let late=(m.next-f)/(m.next-m.frame)*dt;
     if leap{
       // form11_ordinary is the true 816B2CCC result for both #55917 seats. Row70 additionally needs B5C.0.
       if row!=70||(crate::fan55917::form11_ordinary(c,t)==Some(true)&&crate::common_ground20::source_tail_detached(c)){
         commit_attached_sdt(c,t,row,late,&mut s.source_turn_contacts);
       }
     }else if initial{commit_attached_sdt(c,t,row,late,&mut s.source_turn_contacts);}
     else if row==73&&let Some(id)=crate::pair_spawn_host::opening::verified_rows(c){
       s.world.emit_origin73(c,id,late);
     } // Row74 is a distinct, delayed reaction3 from joint41 and owner floor708, never a second row73.
   }}
   if epoch>p.epoch &&!m.ended{
     if leap {
       if initial&&(0. ..30.).contains(&m.frame)&&let Some((_,raw))=crate::directional::original_plane(c,p.point){
         slew(c,raw.wrapping_sub(0x4000),546);
       }
     }else{steering(c,p,initial,m.frame);}
     if initial && ((!leap&&(70. ..96.).contains(&m.frame))||(leap&&(96. ..110.).contains(&m.frame))){
       let at=mhgu_sdk::geometry::world_offset(c.simulation_position(),Angle::from_units(c.yaw()),[0.,0.,if leap{p.leap_z}else{MANUAL_Z}]);
       if !at.into_iter().all(f32::is_finite){p.failed=true;return M20Exit::AwaitOwner}c.set_simulation_position(at);
     }
   }
 }
 if moved{c.apply_motion_track(packed(p.phase.into()),Angle::from_units(c.yaw()));}
 p.prior=Some((m.frame,m.next));p.epoch=epoch;
 // 8173331C is a >= predicate, not a crossing, and the animation lock must be clear.
 if initial&&open&&((!leap&&m.frame>=146.)||(leap&&moved&&m.frame<=184.&&m.next.min(m.end)>184.)) {
   let Some((base,_))=profile(last)else{return M20Exit::AwaitOwner};
   if let Some(until)=start_source_clip(c,last,0,epoch,base*rate){p.phase=last;p.until=until;p.prior=None;p.seen=0;}
   else{p.failed=true;return M20Exit::AwaitOwner}
 }else if !initial&&c.character().motion_ended(){p.done=true;return M20Exit::NaturalRecovery}
 M20Exit::Running
}
/// Common first-phase attack owner, before any real source row is emitted.
pub(super) fn checkpoint56(c:&MonsterContext<'_>,o:&Playback,epoch:u64,attempt:NonZeroU64,retired:bool)->Option<[u32;24]>{
 let b=resolved_binding(c.current_action())?;let (start,last,mirror)=first(b.source)?;let m=c.character().motion_frame();let end=if start==142{80.}else{60.};
 if o.action!=c.current_action()||o.attempt!=attempt||o.seed!=c.action_seed()||Some(o.pc)!=c.emc_position()||o.area!=c.character().area()||o.epoch!=epoch||o.mirror!=mirror||!matches!(o.phase,p if p==start||p==last)||o.done||o.failed||(!retired&&(o.phase!=start||o.seen!=0||m.next>end))||m.ended||o.prior!=Some((m.frame,m.next))||c.character().packed_motion()!=packed(u16::from(o.phase)){return None}
 let (seat,point)=o.point.checkpoint50(c,attempt)?;let pos=c.simulation_position();if ![o.leap_z,m.frame,m.next,m.blend].iter().chain(pos.iter()).all(|v|v.is_finite())||m.next<m.frame{return None}
 let mut w=[0u32;24];w[..19].copy_from_slice(&[u32::from(b.source.0)|(u32::from(b.source.1)<<8)|(u32::from(o.phase)<<16),u32::try_from(epoch).ok()?,u32::try_from(o.until).ok()?,u32::from(o.step),o.leap_z.to_bits(),u32::from(mirror),0,0,m.frame.to_bits(),m.next.to_bits(),m.blend.to_bits(),pos[0].to_bits(),pos[1].to_bits(),pos[2].to_bits(),u32::from(c.yaw()),u32::from(seat),point[0].to_bits(),point[1].to_bits(),point[2].to_bits()]);w[19]=u32::from(o.seen);w[20]=u32::from(retired);Some(w)
}
pub(super) fn restore56(c:&MonsterContext<'_>,attempt:NonZeroU64,member:mhgu_sdk::hunter::party::Member,w:[u32;24])->Option<Playback>{
 let b=resolved_binding(c.current_action())?;let (start,last,mirror)=first(b.source)?;let m=c.character().motion_frame();let end=if start==142{80.}else{60.};
 let phase=(w[0]>>16)as u8;if w[0]>>24!=0||!matches!(phase,p if p==start||p==last)||w[0]!=u32::from(b.source.0)|(u32::from(b.source.1)<<8)|(u32::from(phase)<<16)||w[3]>65535||w[5]!=u32::from(mirror)||w[6]!=0||w[7]!=0||w[19]>3||w[20]>1||w[21..].iter().any(|&v|v!=0)||w[20]==0&&(phase!=start||w[19]!=0||m.next>end)||m.ended||[m.frame.to_bits(),m.next.to_bits(),m.blend.to_bits()]!=[w[8],w[9],w[10]]||c.character().packed_motion()!=packed(u16::from(phase))||c.simulation_position().map(f32::to_bits)!=[w[11],w[12],w[13]]||u32::from(c.yaw())!=w[14]||w[15]!=u32::from(member.slot){return None}
 let leap_z=f32::from_bits(w[4]);if !leap_z.is_finite(){return None}let point=HunterPointReceipt::restore50(c,attempt,member,[f32::from_bits(w[16]),f32::from_bits(w[17]),f32::from_bits(w[18])])?;
 Some(Playback{action:c.current_action(),attempt,seed:c.action_seed(),pc:c.emc_position()?,area:c.character().area(),point,mirror,phase,epoch:u64::from(w[1]),until:u64::from(w[2]),prior:Some((m.frame,m.next)),seen:w[19]as u8,step:w[3]as u16,leap_z,done:false,failed:false})
}

}
