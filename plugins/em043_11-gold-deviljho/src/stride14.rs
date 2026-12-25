// Original em155 v58/v59 and v71/72/73; the latter share one M34 setter and one motion loop.
// This module is included inside native_motion. It never drives a diagnostic action or picks a ticket.
#[cfg(feature="source-main")] mod stride {
use super::*;
use core::num::NonZeroU64;
use crate::directional::HunterPointReceipt;
include!("stride14_profile.rs");
include!("ordinary17_profile.rs");
include!("regular25_motion.rs");
pub(super) mod back {include!("back19.rs");}
pub(super) fn back_profile_public(s:(u8,u8))->Option<(u8,f32,i8,Option<f32>)>{back::back_profile(s)}
#[inline(never)]
fn advance_original_root(c:&mut MonsterContext<'_>,clip:u8){
 let angle=Angle::from_units(c.yaw());c.apply_motion_track(packed(u16::from(clip)),angle);
}
#[inline(never)]
fn commit_fan_contacts(c:&mut MonsterContext<'_>,attempt:NonZeroU64,mode8:bool,late:f32,
  owned:&mut [Option<crate::OwnedBodyContact>;8]){
 if !late.is_finite() || late<0. || c.current_action().group!=3{return}
 for sdt in [if mode8{72u8}else{29u8},30u8] {
    commit_attached_sdt(c,attempt,sdt,late,owned);
 }
}
pub(crate) struct Playback{
 action:ActionId,source:(u8,u8),attempt:NonZeroU64,seed:u16,cursor:(u8,u8,u32),area:u8,
 epoch:u64,point:Option<HunterPointReceipt>,last:Option<(f32,f32)>,clip:u8,blend_until:u64,
 back_mode:u16,back_edges:u8,remaining:Option<f32>,done:bool,failed:bool,fan_edge:bool,last_heading:u16,
}
pub(super) fn open(c:&MonsterContext<'_>,a:ActionId,clip:u16,epoch:u64,s:&BodyContactState)->bool{
  s.stride.as_ref().is_some_and(|o|o.action==a&&o.seed==c.action_seed()&&u16::from(o.clip)==clip&&
    Some(o.cursor)==c.emc_position()&&o.area==c.character().area()&&o.epoch==epoch&&epoch>=o.blend_until&&!o.failed&&
    !o.done&&c.character().motion_frame().blend==0.&&c.character().packed_motion()==packed(clip))
}
#[inline(never)]
pub(crate) fn update(c:&mut MonsterContext<'_>,a:ActionId,b:Binding,rate:f32,
 direct:Option<HunterPointReceipt>,mode8:bool,s:&mut BodyContactState)->M20Exit{
 let (Some((clip,base,_in,extra)),Some(attempt),Some(epoch),Some(pc))=(profile(b.source).or_else(||low_back_profile25(b.source)).or_else(||side_profile(b.source)).or_else(||back::back_profile(b.source)).or_else(||crate::common_ground20::profile(b.source)),
   crate::pair_spawn_host::admitted_attempt(c),crate::pair_spawn_host::source_clock_epoch(c),c.emc_position())
 else{return M20Exit::AwaitOwner};
 if a!=c.current_action()||b.clip!=u16::from(clip)||b.start!=0||b.handoff!=0||!c.locally_owned()||c.health().0==0||
    !rate.is_finite()||rate<=0. {return M20Exit::AwaitOwner;}
 if c.entering_action(){
   let previous=c.character().packed_motion();
   if previous!=packed(previous&255)|| (previous&255)>=171 {return M20Exit::AwaitOwner;}
   // A 1:0 / 1:18 parent must actually have submitted THIS destination for this PC. Do not look up a newer hunter.
   let (point,distance)=if matches!((b.source,clip),((3,45),42)|((3,46),43)|((3,0),130)|((3,1),131)) {
       // Original 81D97510 uses no hunter: 195/196 keep the body yaw and the two authored root axes.
       (None,None)
   }else{
       let Some(point)=take_source_branch_point(c,a,s).or(direct) else{return M20Exit::AwaitOwner};
       let Some(distance)=point.planar_distance(c) else{return M20Exit::AwaitOwner};
       (Some(point),Some(distance))
   };
   let back_mode=if back::back_windows(clip).is_some(){let Some(cap)=point.and_then(|p|back::back_mode(c,p))else{return M20Exit::AwaitOwner;};cap}else{0};
   if !c.take_action_entry(){return M20Exit::AwaitOwner;}
   cancel_body_contact(c,s);
   let Some(blend_until)=start_turn_clip(c,clip,epoch,base*rate)else{return M20Exit::AwaitOwner;};
   s.stride=Some(Playback{action:a,source:b.source,attempt,seed:c.action_seed(),cursor:pc,area:c.character().area(),epoch,
       point,last:None,clip,blend_until,back_mode,back_edges:0,remaining:distance,done:false,failed:false,fan_edge:false,last_heading:c.yaw()});
   return M20Exit::Running
 }
 let Some(o)=s.stride.as_mut().filter(|o|o.attempt==attempt&&o.action==a&&o.source==b.source&&o.seed==c.action_seed()&&
        o.cursor==pc&&o.area==c.character().area()&&o.clip==clip&&!o.failed) else{return M20Exit::AwaitOwner};
 if c.character().packed_motion()!=packed(u16::from(clip)){o.failed=true;return M20Exit::AwaitOwner}
 if o.done{return if c.character().motion_ended(){M20Exit::NaturalRecovery}else{M20Exit::AwaitOwner}}
 let m=c.character().motion_frame();
 if !m.frame.is_finite()||!m.next.is_finite()||!m.end.is_finite()||m.end<=0.||m.frame<0.||
    m.next<m.frame&&!m.ended||o.last.is_some_and(|(f,_)|m.frame<f&&!m.ended)||epoch<o.epoch||
    o.epoch.checked_add(1).is_none_or(|t|epoch>t){o.failed=true;return M20Exit::AwaitOwner;}
 let dt=c.character().scene_frames();if !dt.is_finite()||dt<=0.{return M20Exit::AwaitOwner;}
 let advances=m.next>m.frame&&!m.ended;
 let new_step=epoch>o.epoch;
 let fan=matches!(b.source,(3,43|44|80|81));
 let open=epoch>=o.blend_until && m.blend==0.;
 c.set_motion_speed(base*rate);
 if clip==28 && open && advances {
    if new_step && (0. ..LOW_BACK_END25).contains(&m.frame) {
        // v190's source +B62 timer restricts the steering helper, not the callback's
        // own backward movement. Capturing the actual group3 setter, source 05 type1
        // and living target proves +C8D only in this branch; no current re-target.
        if crate::pair_spawn_host::opening::low_back_turn25(c)==Some(true)
          && let Some(p)=o.point {super::tracked_yaw25(c,p,LOW_BACK_TURN25);}
        o.last_heading=c.yaw();
        let here=c.simulation_position();let next=mhgu_sdk::geometry::world_offset(here,Angle::from_units(c.yaw()),[0.,0.,LOW_BACK_Z25]);
        if next.iter().all(|v|v.is_finite()){c.set_simulation_position(next);}
    }
    if !o.fan_edge && m.frame<=LOW_BACK_HIT25 && m.next.min(m.end)>LOW_BACK_HIT25 {
        o.fan_edge=true;let late=(m.next-LOW_BACK_HIT25)/(m.next-m.frame)*dt;
        // Row43 has an intrinsic status. No effective owner has been registered in
        // the ordinary 26 slot; absence closes this one hit, never motion/return.
        commit_attached_sdt(c,attempt,if mode8{43}else{26},late,&mut s.source_turn_contacts);
    }
 }
 if let Some((until,first))=back::back_windows(clip) && open&&advances{
    if new_step&&m.frame>=60.&&m.frame<until&&let Some(p)=o.point{back::back_turn(c,p,o.back_mode);}
    if o.last!=Some((m.frame,m.next)){back::active(c,attempt,&mut o.back_edges,first,(m.frame,m.next,m.end),dt,&mut s.source_turn_contacts,&mut s.world);}
 }
 if fan && new_step && advances && !crate::ordinary_branch::projectile_turn_latched(open,m.frame){
    let Some(target)=o.point.and_then(|v|crate::directional::committed_bearing(c,v))else{return M20Exit::AwaitOwner;};
    let yaw=c.yaw();let delta=target.wrapping_sub(0x4000).wrapping_sub(yaw);
    let step=if delta<=0x8000{i32::from(delta.min(546))}else{-i32::from(delta.wrapping_neg().min(546))};
    c.set_yaw(Angle::from_units(yaw).offset(step));o.last_heading=c.yaw();
 }
 if clip==130 && open && advances && !o.fan_edge && m.frame<=112. && m.next.min(m.end)>112. {
    o.fan_edge=true;
    // v581 81B56C68: independent source rows, not a union with a guessed late hit.
    let late=(m.next-112.)/(m.next-m.frame)*dt;
    commit_attached_sdt(c,attempt,12,late,&mut s.source_turn_contacts);
    commit_attached_sdt(c,attempt,if mode8{53}else{52},late,&mut s.source_turn_contacts);
 }
 if fan && open && advances && !o.fan_edge && m.frame<=80. && m.next.min(m.end)>80. {
    o.fan_edge=true;
    // This is attached GU geometry, not a visual timing cue or a successful hit receipt.
    // Row72's special reaction does not silently inherit row29. Its independent row30 remains real.
    commit_fan_contacts(c,attempt,mode8,(m.next-80.)/(m.next-m.frame)*dt,&mut s.source_turn_contacts);
 }

 // In the original a closed +204 makes "is frame >=60" false, so steering may continue during the blend.
 // No substituted real-time horizon or branch on the updated C94: v71-73 ignore that helper's return.
 if let Some(extra)=extra && new_step && advances{

    if !open || m.frame<STEER_UNTIL{
       let Some(target)=o.point.and_then(|v|crate::directional::committed_bearing(c,v))else{return M20Exit::AwaitOwner;};
       let yaw=c.yaw();let delta=target.wrapping_sub(0x4000).wrapping_sub(yaw);
       let step=if delta<=0x8000{i32::from(delta.min(512))}else{-i32::from(delta.wrapping_neg().min(512))};
       c.set_yaw(Angle::from_units(yaw).offset(step));
       let Some(remaining)=o.remaining.as_mut()else{return M20Exit::AwaitOwner;};*remaining-=extra;
    }
    // Source sub_81D9711C is [start,end), not an unconditional per-render-frame velocity.
    if open && m.frame>=WALK_FIRST && m.frame<WALK_LAST{
       let pos=mhgu_sdk::geometry::world_offset(c.simulation_position(),Angle::from_units(c.yaw()),[0.,0.,extra]);
       if !pos.iter().all(|v|v.is_finite()){o.failed=true;return M20Exit::AwaitOwner;}
       c.set_simulation_position(pos);
    }
 }
 // Common saved LMT motion0 translational track is independent of the actor's manual Z velocity.
 // Repeated reads of identical intervals and another spawn's same clip cannot reapply it.
 if m.next>m.frame && o.last!=Some((m.frame,m.next)){
   advance_original_root(c,clip);
 }
 o.epoch=epoch;o.last=Some((m.frame,m.next));
 if c.character().motion_ended(){o.done=true;M20Exit::NaturalRecovery}else{M20Exit::Running}
}
/// Common original stride movement owner: exact source values only, with
/// independently retained human identity. These five originals have no
/// active hit callback in this driver; fan/back/ground contacts stay held.
pub(super) fn checkpoint50(c:&MonsterContext<'_>,o:&Playback,epoch:u64,attempt:NonZeroU64)->Option<[u32;15]>{
 if !matches!((o.source,o.clip),((1,8),36)|((1,9),37)|((1,21..=23),34))||o.action!=c.current_action()||o.seed!=c.action_seed()||o.attempt!=attempt||Some(o.cursor)!=c.emc_position()||o.area!=c.character().area()||o.epoch!=epoch||o.done||o.failed||o.fan_edge||o.back_mode!=0||o.back_edges!=0{return None}
 let m=c.character().motion_frame();let (a,b)=o.last?;if m.ended||a!=m.frame||b!=m.next||!m.blend.is_finite()||m.blend<0.||m.next<m.frame||c.character().packed_motion()!=packed(o.clip.into()){return None}
 let (seat,pt)=o.point?.checkpoint50(c,attempt)?;let r=o.remaining?;let pos=c.simulation_position();if !r.is_finite()||!pos.iter().all(|v|v.is_finite()){return None}
 Some([u32::from(o.source.0)|(u32::from(o.source.1)<<8)|(u32::from(o.clip)<<16),u32::try_from(o.epoch).ok()?,u32::try_from(o.blend_until).ok()?,a.to_bits(),b.to_bits(),r.to_bits(),u32::from(o.last_heading)|(u32::from(c.yaw())<<16),u32::from(seat),pt[0].to_bits(),pt[1].to_bits(),pt[2].to_bits(),pos[0].to_bits(),pos[1].to_bits(),pos[2].to_bits(),m.blend.to_bits()])
}
pub(super) fn restore50(c:&MonsterContext<'_>,attempt:NonZeroU64,member:mhgu_sdk::hunter::party::Member,w:[u32;15])->Option<(Playback,HunterPointReceipt)>{
 let source=(w[0]as u8,(w[0]>>8)as u8);let clip=(w[0]>>16)as u8;let m=c.character().motion_frame();
 if w[0]>>24!=0||!matches!((source,clip),((1,8),36)|((1,9),37)|((1,21..=23),34))||c.entering_action()||m.ended||m.frame.to_bits()!=w[3]||m.next.to_bits()!=w[4]||m.blend.to_bits()!=w[14]||c.character().packed_motion()!=packed(clip.into())||u32::from(c.yaw())!=w[6]>>16||w[7]!=u32::from(member.slot)||c.simulation_position().map(f32::to_bits)!=[w[11],w[12],w[13]] {return None}
 let binding=resolved_binding(c.current_action())?;if binding.source!=source||binding.clip!=u16::from(clip)||binding.start!=0||binding.handoff!=0{return None}
 let remaining=f32::from_bits(w[5]);if !remaining.is_finite(){return None}
 let point=HunterPointReceipt::restore50(c,attempt,member,[f32::from_bits(w[8]),f32::from_bits(w[9]),f32::from_bits(w[10])])?;
 let out=Playback{action:c.current_action(),source,attempt,seed:c.action_seed(),cursor:c.emc_position()?,area:c.character().area(),epoch:u64::from(w[1]),point:Some(point),last:Some((m.frame,m.next)),clip,blend_until:u64::from(w[2]),back_mode:0,back_edges:0,remaining:Some(remaining),done:false,failed:false,fan_edge:false,last_heading:w[6]as u16};
 Some((out,point))
}

/// A completed original locomotion predecessor may be dropped after its
/// actual generic ordinary return has already committed; no active lane.
pub(super) fn retired_idle55(p:&Playback,c:&MonsterContext<'_>,attempt:NonZeroU64)->bool{p.done&&!p.failed&&p.attempt==attempt&&p.area==c.character().area()&&p.action!=c.current_action()&&Some(p.cursor)==c.emc_position()}

fn attack_window56(source:(u8,u8),clip:u8)->Option<f32>{Some(match(source,clip){((3,43|80),52)|((3,44|81),41)=>80.,((3,40),28)=>LOW_BACK_HIT25,((3,41),29)|((3,55),57)=>back::back_windows(clip)?.1,((3,0),130)=>112.,_=>return None})}
/// Original locomotion attack family before its first actual collision marker.
pub(super) fn checkpoint_attack56(c:&MonsterContext<'_>,o:&Playback,epoch:u64,attempt:NonZeroU64,retired:bool)->Option<[u32;24]>{
 let end=attack_window56(o.source,o.clip)?;let m=c.character().motion_frame();let b=resolved_binding(c.current_action())?;
 if o.action!=c.current_action()||o.source!=b.source||u16::from(o.clip)!=b.clip||o.attempt!=attempt||o.seed!=c.action_seed()||Some(o.cursor)!=c.emc_position()||o.area!=c.character().area()||o.epoch!=epoch||o.done||o.failed||(!retired&&(o.fan_edge||o.back_edges!=0||m.next>end))||m.ended||o.last!=Some((m.frame,m.next))||c.character().packed_motion()!=packed(u16::from(o.clip)){return None}
 let (seat,point,remaining,has)=if o.clip==130{if o.point.is_some()||o.remaining.is_some(){return None}(u32::MAX,[0.;3],0.,0)}else{let (seat,point)=o.point?.checkpoint50(c,attempt)?;(u32::from(seat),point,o.remaining?,1)};
 let pos=c.simulation_position();if ![remaining,m.frame,m.next,m.blend].iter().chain(pos.iter()).all(|v|v.is_finite())||m.next<m.frame{return None}
 let mut w=[0u32;24];w[..19].copy_from_slice(&[u32::from(b.source.0)|(u32::from(b.source.1)<<8)|(u32::from(o.clip)<<16),u32::try_from(epoch).ok()?,u32::try_from(o.blend_until).ok()?,u32::from(o.back_mode),remaining.to_bits(),has,0,0,m.frame.to_bits(),m.next.to_bits(),m.blend.to_bits(),pos[0].to_bits(),pos[1].to_bits(),pos[2].to_bits(),u32::from(c.yaw())|(u32::from(o.last_heading)<<16),seat,point[0].to_bits(),point[1].to_bits(),point[2].to_bits()]);w[19]=u32::from(o.fan_edge)|(u32::from(o.back_edges)<<8);w[20]=u32::from(retired);Some(w)
}
pub(super) fn restore_attack56(c:&MonsterContext<'_>,attempt:NonZeroU64,member:mhgu_sdk::hunter::party::Member,w:[u32;24])->Option<Playback>{
 let b=resolved_binding(c.current_action())?;let clip=u8::try_from(b.clip).ok()?;let end=attack_window56(b.source,clip)?;let m=c.character().motion_frame();
 if w[0]!=u32::from(b.source.0)|(u32::from(b.source.1)<<8)|(u32::from(clip)<<16)||w[6]!=0||w[7]!=0||w[19]&!0x301!=0||w[20]>1||w[21..].iter().any(|&v|v!=0)||!matches!(w[20],0|1)||w[20]==0&&(w[19]!=0||m.next>end)||m.ended||[m.frame.to_bits(),m.next.to_bits(),m.blend.to_bits()]!=[w[8],w[9],w[10]]||c.character().packed_motion()!=packed(u16::from(clip))||c.simulation_position().map(f32::to_bits)!=[w[11],w[12],w[13]]||u32::from(c.yaw())!=w[14]&65535{return None}
 let (point,remaining)=if clip==130{if w[4]!=0||w[5]!=0||w[15]!=u32::MAX||w[16..19]!=[0;3]{return None}(None,None)}else{if w[5]!=1||w[15]!=u32::from(member.slot){return None}let remaining=f32::from_bits(w[4]);if !remaining.is_finite(){return None}(Some(HunterPointReceipt::restore50(c,attempt,member,[f32::from_bits(w[16]),f32::from_bits(w[17]),f32::from_bits(w[18])])?),Some(remaining))};
 if if back::back_windows(clip).is_some(){!matches!(w[3],0|91|182)}else{w[3]!=0}{return None}
 Some(Playback{action:c.current_action(),source:b.source,attempt,seed:c.action_seed(),cursor:c.emc_position()?,area:c.character().area(),epoch:u64::from(w[1]),point,last:Some((m.frame,m.next)),clip,blend_until:u64::from(w[2]),back_mode:w[3]as u16,back_edges:(w[19]>>8)as u8,remaining,done:false,failed:false,fan_edge:w[19]&1!=0,last_heading:(w[14]>>16)as u16})
}

}
