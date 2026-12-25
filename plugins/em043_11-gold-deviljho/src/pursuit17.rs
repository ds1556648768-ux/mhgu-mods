// One actual M22→M25 controller for source 3:83..85. Unknown original predicates do not become a miss or a guard.
#[cfg(feature="source-main")] mod pursuit17 {
use super::*;
include!("pursuit17_data.rs");
mod floor19 {include!("st461_floor19.rs");}
pub(super) fn material20(c:&MonsterContext<'_>,p:[f32;3])->Option<u16>{floor19::surface(c,p).map(|v|v.0)}
pub(super) fn peer_material30(c:&MonsterContext<'_>,p:[f32;3])->Option<u16>{floor19::classified(c,p).map(|v|v.0)}
#[derive(Clone,Copy)] pub(super) struct Captured {
    cap:f32, select_phase:u8,old:Option<(f32,f32)>,ground_unseen:bool,takeoff:Option<(u16,f32)>,
}
#[derive(Clone,Copy)] pub struct FloorProbe{ source_b20:f32 }
impl Captured {pub(super) fn unverified_geometry(&self)->bool{self.ground_unseen||self.takeoff.is_none()}}
impl FloorProbe{
 /// Authentic +B20 from M25's EMD row and this individual's original independent CC4 branch.
 /// For an angry individual no multiplier is inferred from GU's battle flag.
 pub fn active(flags:u8,raging:bool)->Option<Self>{
  if raging{return None}
  let mode=usize::from(flags&8!=0)+2*usize::from(flags&0x20!=0);
  Some(Self{source_b20:range_profile::clip(25)?.0*crate::directional::turn_profile::MODE_RATES[mode]})
 }
}
#[inline(never)]
pub(super) fn launch(c:&mut MonsterContext<'_>,o:&mut RangeFamilyProgress,clock:&MotionClock<'_>,epoch:u64,
   frame:f32,next:f32,open:bool)->bool{
 let Some(v)=crate::ordinary_branch::pursuit_followup(o.source,open,frame,next)else{return false};
 if o.clip!=22 || !o.reached || c.character().packed_motion()!=packed(22) || c.current_action()!=o.action{return false}
 let Some(distance)=o.scope.point.planar_distance(c)else{return false};
 let Some((base,_))=range_profile::clip(v.clip as u8)else{return false};
 let ticks=u64::from(v.blend_argument/2)+1;let Some(until)=epoch.checked_add(ticks)else{return false};
 if !crate::pair_spawn_host::pursuit_entry(c,o.attempt,epoch,o.action,o.scope.seed,o.cursor){return false}
 // Explicit blend=20, start=34. Neither is the previous descriptor's default nor a guessed duration.
 let takeoff=floor19::at_takeoff(c,c.simulation_position());
 c.play_clip_blended(packed(v.clip),u32::from(v.start_argument),(ticks*2)as f32);
 c.set_motion_speed(base*clock.speed);o.clip=v.clip;o.last=f32::from(v.start_argument);o.remaining=distance;
 o.contact_cursor=o.last;o.contact_mask=0;o.root_queued=0.;
 o.scope.blend_until=until;o.scope.previous=None;o.scope.pursuit=Some(Captured{cap:distance.min(DISTANCE_CAP),
       select_phase:3,old:None,ground_unseen:false,takeoff});true
}

pub(super) fn capture23(c:&MonsterContext<'_>,dist:f32)->Option<Captured>{
    let takeoff=floor19::at_takeoff(c,c.simulation_position());
    Some(Captured{cap:dist.min(DISTANCE_CAP),select_phase:0,old:None,ground_unseen:takeoff.is_none(),takeoff})
}
pub(super) fn carry_walk(c:&mut MonsterContext<'_>,p:&mut Captured,remain:&mut f32,frame:f32,b20:f32)->bool{
    if !b20.is_finite()||b20<=0.{return false}
    walk(c,p,remain,frame,Some(FloorProbe{source_b20:b20}));!p.ground_unseen
}

/// Advance only within the original unconditional, single, coplanar surface from real grounded takeoff.
/// A different source tag uses the original rollback fields and therefore cannot be reconstructed from GU target X/Z.
#[inline(never)]
fn walk(c:&mut MonsterContext<'_>,p:&mut Captured,remaining:&mut f32,sample:f32,probe:Option<FloorProbe>){
 if p.ground_unseen{return}
 let (Some(get),Some((tag,y0)))=(probe,p.takeoff)else{p.ground_unseen=true;return};
 let at=c.simulation_position();
 if floor19::surface(c,at)!=Some((tag,y0)){p.ground_unseen=true;return}
 let dz=p.cap/17.*get.source_b20;
 let orig=[at[0]+8044.,at[1],at[2]+8600.];
 let to=mhgu_sdk::geometry::world_offset(orig,Angle::from_units(c.yaw()),[0.,0.,dz]);
 let aim=[to[0]-8044.,at[1],to[2]-8600.];
 if !aim.iter().all(|v|v.is_finite()) || !dz.is_finite() || dz<=0. ||
    floor19::surface(c,aim)!=Some((tag,y0)){p.ground_unseen=true;return}
 *remaining-=dz;
 let x=((94.-sample)/34.).max(0.);
 let y=if *remaining<=0.{y0}else{(y0+libm::sinf(f32::from_bits(0x40490fdb)*x)*(p.cap*f32::from_bits(0x3e4ccccd))).max(y0)};
 c.set_simulation_position([aim[0],y,aim[2]]);
}
#[inline(never)]
pub(super) fn advance(c:&mut MonsterContext<'_>,o:&mut RangeFamilyProgress,epoch:u64,source_tick:bool,
    sample:f32,next:f32,open:bool,b:RangeAdmission)->RangeReceipt{
 let Some(ref mut p)=o.scope.pursuit else{return RangeReceipt::Held};
 if c.character().packed_motion()!=packed(25)||c.action_seed()!=o.scope.seed{return RangeReceipt::Held}
 if p.select_phase==3 && c.character().motion_ended() && p.old.is_none(){return RangeReceipt::Active(25)}
 if source_tick && p.select_phase==3{
    if (!open || (0. ..30.).contains(&sample))&& !range_steer(c,o.scope.point,2731,0x4000){return RangeReceipt::Held}
    if open && (60. ..94.).contains(&sample)&&o.remaining>0.{walk(c,p,&mut o.remaining,sample,b.pursuit_floor);}
 }
 // F160 hands the *request* to an independent owner; an unqualified observation is not ineligibility.
 // v233..235 refresh +520 during phase3, not on each phase4 retry; obtain a strictly scoped
 // qualified positive or true negative, never infer it from the roster count or a hunter's existence.
 let observed=if source_tick && !p.ground_unseen {crate::pair_spawn_host::pursuit_outcome(c,o.source,epoch,p.select_phase==3)}else{None};
 if p.select_phase==3 && open && sample<=160.&&next>160. && b.original_recovery_inhibited==Some(false){p.select_phase=4;}
 if source_tick && p.select_phase==4 && b.original_recovery_inhibited==Some(false){
    let arg=CarryArc23{p:*p,remaining:o.remaining};
    if observed!=Some(crate::ordinary_branch::TargetOutcome::Committed) {
       if crate::pair_spawn_host::opening::pursuit_miss24(c,o.action,o.attempt,o.cursor,o.scope.seed,o.scope.area,epoch,arg,observed){o.complete=true;}
    }else if !p.ground_unseen && let Some(target)=observed{
       let request=crate::ordinary_branch::pursuit_continuation(4,open,sample,next,false,Some(target));
       if let Some(request)=request&&crate::pair_spawn_host::pursuit_submit(c,request).is_some(){o.complete=true;}
    }
 }
 p.old=Some((sample,next));RangeReceipt::Active(25)
}
}
