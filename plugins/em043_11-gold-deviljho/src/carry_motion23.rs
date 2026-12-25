
// Original v207/v210 reuse v233's M25 ballistic and original st461 collision rule.
// This lane starts M25 at frame zero; v233's M22 -> M25(F34) remains unchanged.
#[derive(Clone,Copy)]
pub(crate) struct CarryArc23{p:pursuit17::Captured,remaining:f32}
#[inline(never)]
pub(crate) fn carry_arc23(c:&MonsterContext<'_>,dist:f32)->Option<CarryArc23>{
    if !dist.is_finite()||dist<0.{return None}
    Some(CarryArc23{p:pursuit17::capture23(c,dist)?,remaining:dist})
}
#[inline(never)]
pub(crate) fn carry_walk23(c:&mut MonsterContext<'_>,arc:&mut CarryArc23,frame:f32,b20:f32)->bool{
    if !(60. ..94.).contains(&frame)||arc.remaining<=0.{return true}
    pursuit17::carry_walk(c,&mut arc.p,&mut arc.remaining,frame,b20)
}
#[inline(never)]
pub(crate) fn play_carry23(c:&mut MonsterContext<'_>,clip:u8,epoch:u64,rate:f32)->Option<u64>{
  if !rate.is_finite()||rate<=0.{return None}
  if clip==141 {
    // v155 sets CB3.0 immediately before v670; in 81695980 this writes -99, bypassing default blend.
    previous_source_outgoing36(c)?;
    c.play_clip_blended(packed(141),0,0.);c.set_motion_speed(rate);Some(epoch)
  }else{start_source_clip(c,clip,0,epoch,rate)}
}
/// Present-to-next is a native animation interval, not the 30 Hz source logic clock.
#[inline(never)]
pub(crate) fn apply_named_root24(c:&mut MonsterContext<'_>,clip:u8,last:&mut f32)->bool{
 if !matches!(clip,25|54|133|137|139|141|144|165)||!c.locally_owned()||!c.in_active_area()
    ||c.character().packed_motion()!=packed(clip.into())||crate::pair_spawn_host::opening::verified_rows(c).is_none(){return false}
 let m=c.character().motion_frame();
 if !m.frame.is_finite()||!m.next.is_finite()||!m.end.is_finite()||m.frame<0.||m.next<=m.frame||m.next<=*last{return false}
 // A discarded or suspended native interval is not accumulated as extra distance later.
 *last=m.next;c.apply_motion_track(packed(clip.into()),Angle::from_units(c.yaw()));true
}
pub(crate) fn carry_profile23(clip:u8)->Option<(f32,i8)>{
  // em155 EMD+0x0C, and independent 12-byte motion bank signed incoming from +6.
  Some(match clip{25=>(f32::from_bits(0x3fa66666),4),54=>(1.,2),144=>(1.,0),133=>(1.,4),141=>(1.,2),137=>(1.,4),165=>(f32::from_bits(0x3f8ccccd),4),139=>(1.,2),_=>return None})
}


/// One actual pending native clip request; the owner supplies exact source
/// action/seed/cursor/instance and releases the source entry only on readback.
/// Keep original signed blend and rate; no retry may advance the source
/// selector or overwrite the prior native clip's playback speed.
#[derive(Clone,Copy)]
pub(crate) struct CarryLaunch67 {
    clip:u8, rate:f32, blend_ticks:u64,
    pub(crate) last_request:Option<u64>,
    previous_clip:Option<u16>,
    pub(crate) accepted_until:Option<u64>,
}
impl CarryLaunch67 {
    #[inline(never)]
    pub(crate) fn prepare(c:&MonsterContext<'_>,clip:u8,rate:f32)->Option<Self>{
        if !rate.is_finite()||rate<=0.||!matches!(clip,25|54|133|141|144){return None}
        let (_,incoming)=carry_profile23(clip)?;
        let out=previous_source_outgoing36(c)?;
        // Original v155/CB3.0 dispatches M141 with the -99 no-blend rule.
        let blend=if clip==141{0}else if incoming!=0{incoming}else{out};
        if blend<0{return None}
        let half=blend as u64/2;
        Some(Self{clip,rate,blend_ticks:if half==0{0}else{half+1},last_request:None,previous_clip:None,accepted_until:None})
    }
    #[inline(never)]
    fn observed(c:&MonsterContext<'_>,wanted:u16)->bool{
        let m=c.character().motion_frame();
        c.character().packed_motion()==wanted&&m.frame.is_finite()&&m.next.is_finite()&&m.blend.is_finite()&&m.end.is_finite()&&m.frame>=0.&&m.end>0.&&m.frame<=m.end
    }
    #[inline(never)]
    pub(crate) fn step(&mut self,c:&mut MonsterContext<'_>,epoch:u64)->Option<u64>{
        let wanted=packed(self.clip.into());
        if let Some(until)=self.accepted_until {return Self::observed(c,wanted).then_some(until)}
        let scope=(c.spawn(),c.current_action(),c.action_seed(),c.emc_position(),c.character().area());
        // Different prior clip + current correct real clip is accepted even
        // if GU published after the issuing callback. Same-packed stale pose
        // must instead show an immediate reset when issued.
        if self.last_request.is_some()&&self.previous_clip.is_some_and(|p|p!=wanted)&&Self::observed(c,wanted){
            let until=epoch.checked_add(self.blend_ticks)?;self.accepted_until=Some(until);
            c.set_motion_speed(self.rate);return Some(until)
        }
        if self.last_request.is_some()&&c.character().packed_motion()==wanted{
            // Ambiguous same-packed request: never repeatedly restart a
            // possibly accepted pose merely because no positive reset seen.
            return None
        }
        if self.last_request==Some(epoch){return None}
        let prior=c.character().packed_motion();let before=c.character().motion_frame();
        // Native play is void (AFF40 -> AFDA4 may refuse). Compare the
        // actual immediate sample/terminal state around this exact request.
        c.play_clip_blended(wanted,0,(self.blend_ticks*2) as f32);
        self.last_request=Some(epoch);self.previous_clip=Some(prior);
        if (c.spawn(),c.current_action(),c.action_seed(),c.emc_position(),c.character().area())!=scope||!Self::observed(c,wanted){return None}
        let after=c.character().motion_frame();
        if prior==wanted&&!(before.frame.is_finite()&&(after.frame<before.frame||before.ended&&!after.ended)){return None}
        let until=epoch.checked_add(self.blend_ticks)?;self.accepted_until=Some(until);
        c.set_motion_speed(self.rate);Some(until)
    }
}
