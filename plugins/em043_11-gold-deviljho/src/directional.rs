//! Common original em155 dispatcher for actions 1:0 and 1:18.
//! These two actions submit another action (source mode 4), not a fixed pose.
//! Uses only state committed by the owning em155 action; not an EMC selector.

#[derive(Clone, Copy)]
pub struct DirectionalInput {
    /// Unsigned wrapped direction delta from the committed actor target point.
    pub relative: u16,
    /// Original 0x83 selected zero-based band (actor +2586).
    pub route: u8,
    /// Original 16-bit selector RNG field (actor +1096), not a GU resample.
    pub selector_word: u16,
    /// The original +3268 mask 8; distinct from rage.
    pub mode8: bool,
    /// Original +2739 abort gate.
    pub inhibited: bool,
}

pub fn source_destination(source: (u8,u8), input: DirectionalInput) -> Option<(u8,u8)> {
    if input.inhibited {return None;}
    source_destination_with(source, input.relative, Some(input.mode8),
                            || Some(input.route), || Some(input.selector_word))
}

/// Only query a source actor field on the original branch that consumes it.
/// In particular 1:18's rear turn precedes both the random word and band.
/// A missing source observation is never replaced by zero/an extra GU draw.
fn source_destination_with(source:(u8,u8),relative:u16,mode:Option<bool>,
        band:impl FnOnce()->Option<u8>,word:impl FnOnce()->Option<u16>)->Option<(u8,u8)> {
    let angle=relative.min(relative.wrapping_neg());
    let thirds=||Some(word()?.is_multiple_of(3));
    let dest=match source {
        (1,18) if angle>=0x4000 => (1,6),
        (1,18) => if thirds()? {(1,15)} else {(1,match band()? {1=>23,2=>22,3=>21,_=>5})},
        (1,0) if angle>=0x4000 => {
            let r=band()?;
            if r==2 || (r<2 && mode?) {(3,50)} else {(1,6)}
        }
        (1,0) if angle>=5461 => {
            if mode? {
                match band()? {1=>(3,37),2=>(3,47),_=>(1,5)}
            } else if thirds()? {(1,15)}
            else {(1,match band()? {1=>21,2=>22,_=>23})}
        }
        (1,0) => {
            match band()? {
                2=>(3,47),
                1 if mode?=>(3,40),
                r=>if thirds()? {(1,15)} else {(1,match r {1=>23,3=>21,_=>5})},
            }
        }
        _=>return None,
    };
    Some(dest)
}
/// All source destinations, including unusual mode8 and no-target branches.
/// The shared handler cannot be offered to the compiler as fully closed while
/// any destination is missing. This is a dependency set, not a selector.
pub const DESTINATIONS: [(u8,u8); 10] =
    [(1,5),(1,6),(1,15),(1,21),(1,22),(1,23),(3,37),(3,40),(3,47),(3,50)];


#[cfg(all(feature="actor-edge",target_arch="arm",target_endian="little"))]
#[derive(Clone, Copy)]
pub struct SourceHunterPointKind {
    pub kind:u8,
    pub mode:u16,
    pub hunter_slot:u16,
    pub active_slot_override:bool,
    pub preserve_previous:bool,
    pub locomotion_pose_pending:bool,
    pub feature2_projection:bool,
}

#[cfg(all(feature="actor-edge",target_arch="arm",target_endian="little"))]
#[derive(Clone, Copy)]
pub struct HunterPointReceipt {
    owner:u32,
    attempt:core::num::NonZeroU64,
    hunter:u32,
    // Actual SDK roster generation, not a reusable actor address.
    member:Option<mhgu_sdk::hunter::party::Member>,
    #[cfg(feature="source-main")] peer:Option<mhgu_sdk::entity::MonsterSpawn>,
    #[cfg(feature="source-main")] food:Option<crate::pair_spawn_host::opening::bait32::Food>,
    area:u8,
    action:mhgu_sdk::monster::ActionId,
    position:[f32;3],
}

/// Original 8169918E→81696E72 ordinary kind1/mode0 live-hunter branch.
/// Invoke where original 0x05 commits B24 before the request. Do not use this
/// for corpse/object targets, old point reuse, remote locomotion snapshots,
/// source slot override, or feature2 projection: they have different writers.
#[cfg(all(feature="actor-edge",target_arch="arm",target_endian="little"))]
pub fn capture_source_hunter_point(
    ctx:&mhgu_sdk::monster::context::MonsterContext<'_>,
    requested:mhgu_sdk::monster::ActionId,
    rule:SourceHunterPointKind,
)->Option<HunterPointReceipt> {
    if (rule.kind,rule.mode)!=(1,0) || rule.hunter_slot>=4 ||
       rule.active_slot_override || rule.preserve_previous || rule.locomotion_pose_pending ||
       rule.feature2_projection {return None;}
    live_point(ctx,requested,rule.hunter_slot as u8)
}

/// Native detected primary, current live roster generation and actual room.
/// Used by source range/sector/yaw readers, not by special hold qualification.
#[cfg(all(feature="actor-edge",target_arch="arm",target_endian="little"))]
#[inline(never)]
pub(crate) fn live_primary_member(ctx:&mhgu_sdk::monster::context::MonsterContext<'_>)->Option<(mhgu_sdk::hunter::party::Member,u8)> {
    let slot=ctx.primary_hunter().filter(|&i|i<4 && ctx.detected_hunters()&(1<<i)!=0)?;
    let area=ctx.character().area();
    if ctx.primary_target_zone()!=Some(area){return None}
    let hunter=ctx.primary_hunter_actor()?;
    if hunter.area()!=area||!hunter.is_quest()||!unsafe{hunter.is_alive()}{return None}
    let member=hunter.member().filter(|m|m.generation!=0&&m.slot==slot&&m.actor==hunter.actor_address()&&m.current())?;
    Some((member,area))
}
#[cfg(all(feature="actor-edge",target_arch="arm",target_endian="little"))]
pub(crate) fn live_point(ctx:&mhgu_sdk::monster::context::MonsterContext<'_>,
    requested:mhgu_sdk::monster::ActionId,slot:u8)->Option<HunterPointReceipt> {
    if slot>=4 || !crate::pair_spawn_host::owns_spawn(ctx) ||
       ctx.primary_hunter()!=Some(slot) ||
       ctx.detected_hunters()&(1<<slot)==0 {return None;}
    let attempt=crate::pair_spawn_host::admitted_attempt(ctx)?;
    let hunter=ctx.primary_hunter_actor()?;
    let area=ctx.character().area();
    if ctx.primary_target_zone()!=Some(area) || hunter.area()!=area || !hunter.is_quest() {return None;}
    let (member,member_area)=live_primary_member(ctx)?;
    if member_area!=area||member.actor!=hunter.actor_address()||member.slot!=slot{return None}
    let position=hunter.character().position();
    if !position.into_iter().all(f32::is_finite) {return None;}
    Some(HunterPointReceipt {owner:ctx.actor_address(),attempt,hunter:hunter.actor_address(),member:Some(member),
                             #[cfg(feature="source-main")] peer:None,#[cfg(feature="source-main")] food:None,area,action:requested,position})
}

#[cfg(all(feature="actor-edge",target_arch="arm",target_endian="little"))]
#[derive(Clone, Copy)]
pub struct CommittedDirection {
    /// Snapshot from translated original actor+B24 point publication.
    pub point:HunterPointReceipt,
    /// Originating action admission epoch; the owning actor ledger supplies the current word after 0x84.
    pub source_word_epoch:Option<core::num::NonZeroU64>,
    /// Original 3268 bit8, not an inference from GU rage.
    pub mode8:bool,
    /// Real completion of the original vslot686 entry prelude;
    /// required also for the already-accepted no-peer original case.
    pub prelude_committed:bool,
    pub inhibited:bool,
}

#[cfg(all(feature="actor-edge",target_arch="arm",target_endian="little"))]
pub fn read_admitted_destination(
    ctx:&mhgu_sdk::monster::context::MonsterContext<'_>, source:(u8,u8), input:CommittedDirection,
)->Option<(u8,u8)> {
    if !input.prelude_committed || input.inhibited {return None;}
    let bearing=committed_bearing(ctx,input.point)?;
    // Uses original committed B24 point and current actor orientation;
    // band was committed separately at the owning 0x83 execution edge.
    source_destination_with(source,bearing.wrapping_sub(ctx.yaw()),Some(input.mode8),
        ||crate::pair_spawn_host::source_selected_band(ctx),
        ||crate::pair_spawn_host::current_source_word(ctx,input.source_word_epoch?))
}

#[cfg(all(feature="actor-edge",target_arch="arm",target_endian="little"))]
pub(crate) fn committed_bearing(ctx:&mhgu_sdk::monster::context::MonsterContext<'_>, point:HunterPointReceipt)->Option<u16> {
    if point.owner!=ctx.actor_address() || point.action!=ctx.current_action()
       || Some(point.attempt)!=crate::pair_spawn_host::admitted_attempt(ctx)
       || point.area!=ctx.character().area(){return None;}
    #[cfg(feature="source-main")]
    if let Some(peer)=point.peer{
        if !matches!(ctx.current_action().slot,238|239)||ctx.current_action().group!=3||!crate::pair_spawn_host::validate_peer_point29(ctx,point.hunter,peer,point.area){return None}
        let [ox,_,oz]=ctx.simulation_position();let [x,_,z]=point.position;
        if ![ox,oz,x,z].iter().all(|v|v.is_finite()){return None}
        if (ox,oz)==(x,z){return Some(0)}
        return Some(mhgu_sdk::geometry::Bearing::between_xz((ox,oz),(x,z)).yaw.units());
    }
    #[cfg(feature="source-main")]
    if let Some(food)=point.food{
        if ctx.current_action().group!=3||!matches!(ctx.current_action().slot,242|243)||!crate::pair_spawn_host::opening::bait32::reserved(food){return None}
        let [ox,_,oz]=ctx.simulation_position();let [x,_,z]=point.position;
        if ![ox,oz,x,z].iter().all(|v|v.is_finite()){return None}if (ox,oz)==(x,z){return Some(0)}
        return Some(mhgu_sdk::geometry::Bearing::between_xz((ox,oz),(x,z)).yaw.units());
    }
    if !live_primary_member(ctx).is_some_and(|(m,area)|Some(m)==point.member&&m.actor==point.hunter&&area==point.area){return None;}
    let [ox,_,oz]=ctx.simulation_position();
    let [x,_,z]=point.position;
    if ![ox,oz,x,z].into_iter().all(f32::is_finite) || (ox,oz)==(x,z) {return None;}
    Some(mhgu_sdk::geometry::Bearing::between_xz((ox,oz),(x,z)).yaw.units())
}

/// Source vslot65 (81B4C92C) schedules 1:10 or 1:11 only once the
/// common prelude has cleared +AB3. No idle/pose substitutes.
#[cfg(all(feature="actor-edge",target_arch="arm",target_endian="little"))]
pub fn admitted_side_step(
    ctx:&mhgu_sdk::monster::context::MonsterContext<'_>, point:HunterPointReceipt,
    prelude_committed:bool, inhibited:bool,
)->Option<(u8,u8)> {
    if !prelude_committed || inhibited || !ctx.locally_owned() {return None;}
    Some(source_side_step(committed_bearing(ctx,point)?,ctx.yaw()))
}

fn source_side_step(bearing:u16,yaw:u16)->(u8,u8) {
    // 8168C518: subtract facing and 0x4000, truncate unsigned, compare <0x8000.
    (1, if crate::ordinary_branch::source_side(bearing.wrapping_sub(yaw)) {10} else {11})
}

#[path="turn_profile11.rs"] pub(crate) mod turn_profile;

/// Original 816A3678 / 816A36CA is one timed turn family, not two
/// fixed-motion actions. Original configuration records verified against the
/// readable em155 source at 8262EDCC and 8262EDE8.
#[derive(Clone, Copy)]
pub struct SourceTurn {
    pub aim:u16,
    clips:[u8;3],
    range:u16,
    first:f32,
    last:f32,
    arc:u16,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SourceTurnStep {
    Wait,
    SwitchMotion(u8),
    Face(u16),
    SubmitRecovery,
}

impl SourceTurn {
    pub fn admit(source:(u8,u8), bearing:u16, yaw:u16)->Option<(Self,u8)> {
        let (clips,range,first,last,arc)=turn_profile::turn_config(source)?;
        // All five actual vslots call 816A3678(a3=0). The arc is not a target offset.
        let aim=bearing.wrapping_sub(0x4000);
        let turn=Self{aim,clips,range,first,last,arc};
        Some((turn,turn.clip(aim.wrapping_sub(yaw))))
    }

    /// Restore exact admitted source aim, not a newly sampled target.
    pub(crate) fn restore_turn54(source:(u8,u8),aim:u16,clip:u8)->Option<Self>{
        let (clips,range,first,last,arc)=turn_profile::turn_config(source)?;
        clips.contains(&clip).then_some(Self{aim,clips,range,first,last,arc})
    }
    fn clip(self, delta:u16)->u8 {
        let magnitude=delta.min(delta.wrapping_neg());
        self.clips[if self.range!=0 && magnitude<=self.range {0} else if delta>=0x8000 {1} else {2}]
    }

    pub fn contains_sample(self,sample:f32)->bool { (self.first..self.last).contains(&sample) }

    /// Use one original logic step (not one GU render frame). The caller
    /// supplies verified advancing playback and the original actor's sim and
    /// stage rate. Returns only a decision; native action/turn ownership and
    /// vslot666 submission are left to the logic owner.
    pub fn advance(
        self,yaw:u16,current_clip:u8,inside_source_window:bool,phase_active:bool,
        source_motion_control_active:bool,
        logic_rate:f32,source_speed_bonus:u8,
    )->SourceTurnStep {
        if !phase_active || !logic_rate.is_finite() || logic_rate<=0.
           || !self.clips.contains(&current_clip) {return SourceTurnStep::Wait;}
        // Source records F6..42 and 16384 turn units, rate scaled by
        // actor B20 and (+B71+100)/100 in the same arithmetic order.
        let step=((f32::from(self.arc)/((self.last-self.first)*0.5))*logic_rate*(100f32+source_speed_bonus as f32)/100f32) as u32;
        if step==0 || step>=0x8000 {return SourceTurnStep::Wait;}
        let delta=self.aim.wrapping_sub(yaw);
        let close=(delta.wrapping_add(step as u16) as u32)<step*2;
        // The upstream source +1D4 motion-controller condition is NOT a
        // test of M32 vs the turning clips. A clip alone cannot prove it.
        if !source_motion_control_active {
            if close {return SourceTurnStep::SubmitRecovery;}
            return SourceTurnStep::SwitchMotion(self.clip(delta));
        }
        if !inside_source_window {return SourceTurnStep::Wait;}
        if close {return SourceTurnStep::Face(self.aim);}
        let step=step as u16;
        SourceTurnStep::Face(if delta<0x8000 {yaw.wrapping_add(step)} else {yaw.wrapping_sub(step)})
    }
}

/// Source vslot183 81B4F12C and vslot204 81B4FBBC: identical committed
/// distance resolver with different original destination bases. The snapshot
/// is the admitted actor +A1A value, never a fresh distance measurement.
pub fn source_band_attack(source:(u8,u8),band:u8)->Option<(u8,u8)> {
    let base=match source {(3,33)=>62,(3,54)=>65,(3,82)=>83,_=>return None};
    Some((3,base+match band {1=>0,2=>1,_=>2}))
}

#[cfg(all(feature="actor-edge",target_arch="arm",target_endian="little"))]
#[derive(Clone,Copy)]
pub struct NativeBranchRow {
    pub source:(u8,u8),
    pub destination:mhgu_sdk::monster::ActionId,
}

/// Execute the common source phase-one branch. The supplied row must be from
/// the same mounted native image; incomplete/absent destinations are not
/// acceptable and an accepted GU request is not itself a source RNG receipt.
#[cfg(all(feature="actor-edge",target_arch="arm",target_endian="little"))]
pub fn commit_source_branch(
    ctx:&mut mhgu_sdk::monster::context::MonsterContext<'_>,
    admitted:mhgu_sdk::monster::ActionId, source:(u8,u8),
    input:CommittedDirection, fully_bound_rows:&[NativeBranchRow],
)->Option<mhgu_sdk::monster::ActionId> {
    if ctx.current_action()!=admitted || !ctx.locally_owned() ||
        !crate::pair_spawn_host::owns_spawn(ctx) || ctx.health().0==0 ||
        !input.prelude_committed || input.inhibited {return None;}
    let dest=match source {
        (1,0|18)=>read_admitted_destination(ctx,source,input)?,
        (1,15)=>admitted_side_step(ctx,input.point,input.prelude_committed,input.inhibited)?,
        _=>return None,
    };
    request_destination(ctx,admitted,dest,fully_bound_rows)
}

#[cfg(all(feature="actor-edge",target_arch="arm",target_endian="little"))]
#[inline(never)]
pub(crate) fn commit_range_destination(
    ctx:&mut mhgu_sdk::monster::context::MonsterContext<'_>,
    admitted:mhgu_sdk::monster::ActionId, source:(u8,u8), band:u8,
    rows:&[NativeBranchRow],
)->Option<mhgu_sdk::monster::ActionId> {
    if ctx.current_action()!=admitted || !crate::pair_spawn_host::owns_spawn(ctx) {return None;}
    request_destination(ctx,admitted,source_band_attack(source,band)?,rows)
}

#[cfg(all(feature="actor-edge",target_arch="arm",target_endian="little"))]
fn request_destination(
    ctx:&mut mhgu_sdk::monster::context::MonsterContext<'_>,
    admitted:mhgu_sdk::monster::ActionId,dest:(u8,u8),fully_bound_rows:&[NativeBranchRow],
)->Option<mhgu_sdk::monster::ActionId> {
    let mut filtered=fully_bound_rows.iter().filter(|row|row.source==dest);
    let row=filtered.next()?;
    if filtered.next().is_some() || row.destination==admitted {return None;}
    // GU Interrupt is the team's detached native branch mechanism. The
    // source mode4 publisher is separate and cannot be derived from its enum.
    let pc=ctx.emc_position()?;
    #[cfg(feature="source-main")] let parent_seed=(!ctx.entering_action()&&ctx.current_action()==admitted).then(||ctx.action_seed());
    let sent=ctx.request_action(row.destination,mhgu_sdk::monster::TransitionMode::Interrupt);
    // aa659e2 request_action may return true even if native 76154 rejected.
    // Commit a child token only after the actual target slot and its zero phase are observed
    // on this actor, keeping this exact original Commands cursor.
    let ok=sent && ctx.current_action()==row.destination && ctx.entering_action() && ctx.emc_position()==Some(pc);
    #[cfg(feature="source-main")] if ok {crate::pair_spawn_host::opening::child23::recorded(ctx,admitted,row.destination,4,parent_seed);}
    ok.then_some(row.destination)
}

#[cfg(all(feature="actor-edge",target_arch="arm",target_endian="little"))]
impl HunterPointReceipt {
    #[cfg(feature="source-main")]
    pub(crate) fn peer29(c:&mhgu_sdk::monster::context::MonsterContext<'_>,action:mhgu_sdk::monster::ActionId,actor:u32,spawn:mhgu_sdk::entity::MonsterSpawn,position:[f32;3])->Option<Self>{
        if action!=mhgu_sdk::monster::ActionId::new(3,238)||!crate::pair_spawn_host::validate_peer_point29(c,actor,spawn,c.character().area())||!position.iter().all(|v|v.is_finite()){return None}
        Some(Self{owner:c.actor_address(),attempt:crate::pair_spawn_host::admitted_attempt(c)?,hunter:actor,member:None,peer:Some(spawn),food:None,area:c.character().area(),action,position})
    }
    #[cfg(feature="source-main")]
    pub(crate) fn placed_food(c:&mhgu_sdk::monster::context::MonsterContext<'_>,food:crate::pair_spawn_host::opening::bait32::Food)->Option<Self>{
        if !crate::pair_spawn_host::opening::bait32::reserved(food){return None}
        Some(Self{owner:c.actor_address(),attempt:crate::pair_spawn_host::admitted_attempt(c)?,hunter:0,member:None,peer:None,food:Some(food),area:c.character().area(),action:mhgu_sdk::monster::ActionId::new(3,242),position:food.point})
    }
    #[cfg(feature="source-main")]
    pub(crate) fn at_regular_entry(mut self,c:&mhgu_sdk::monster::context::MonsterContext<'_>)->Option<Self>{
        if !c.entering_action()||!crate::pair_spawn_host::opening::direct_source_site(c,c.current_action()){return None}
        self.action=c.current_action();committed_bearing(c,self)?;Some(self)
    }
    /// At acceptance only: original mode4 derives from the parent's committed
    /// B24 point. Re-key the same position; never perform a second target read.
    pub(crate) fn inherit_accepted(
        mut self,ctx:&mhgu_sdk::monster::context::MonsterContext<'_>,
        parent:mhgu_sdk::monster::ActionId,child:mhgu_sdk::monster::ActionId,
    )->Option<Self> {
        if self.action!=parent || ctx.current_action()!=child || !ctx.entering_action() ||
           self.owner!=ctx.actor_address() || Some(self.attempt)!=crate::pair_spawn_host::admitted_attempt(ctx) ||
           self.area!=ctx.character().area(){return None;}
        #[cfg(feature="source-main")]
        if let Some(peer)=self.peer {
            if parent!=mhgu_sdk::monster::ActionId::new(3,238)||child!=mhgu_sdk::monster::ActionId::new(3,239)||!crate::pair_spawn_host::validate_peer_point29(ctx,self.hunter,peer,self.area){return None}
            self.action=child;return Some(self)
        }
        #[cfg(feature="source-main")]
        if let Some(food)=self.food {if parent!=mhgu_sdk::monster::ActionId::new(3,242)||child!=mhgu_sdk::monster::ActionId::new(3,243)||!crate::pair_spawn_host::opening::bait32::reserved(food){return None} self.action=child;return Some(self)}
        if !live_primary_member(ctx).is_some_and(|(m,area)|Some(m)==self.member&&m.actor==self.hunter&&area==self.area){return None}
        self.action=child;
        Some(self)
    }
}

#[cfg(all(feature="actor-edge",target_arch="arm",target_endian="little"))]
impl HunterPointReceipt {
    pub(crate) fn planar_distance(
        self,ctx:&mhgu_sdk::monster::context::MonsterContext<'_>,
    )->Option<f32> {
        if self.owner!=ctx.actor_address() || self.action!=ctx.current_action() ||
          self.area!=ctx.character().area() ||
          Some(self.attempt)!=crate::pair_spawn_host::admitted_attempt(ctx) {return None;}
        if self.member.is_some()&&!live_primary_member(ctx).is_some_and(|(m,area)|Some(m)==self.member&&m.actor==self.hunter&&area==self.area){return None}
        let [x,_,z]=self.position;
        let [ox,_,oz]=ctx.simulation_position();
        let d=mhgu_sdk::geometry::Bearing::between_xz((ox,oz),(x,z)).distance;
        d.is_finite().then_some(d)
    }
}

/// Original 8171B126: X/Z planar distance with source-space f32 additions before subtracting.
#[cfg(all(feature="source-main",target_arch="arm",target_endian="little"))]
#[inline(never)]
pub(crate) fn ordinary_distance(c:&mhgu_sdk::monster::context::MonsterContext<'_>,p:HunterPointReceipt)->Option<f32>{
  p.planar_distance(c)?;let [x,_,z]=p.position;let [ox,_,oz]=c.simulation_position();
  let dx=(ox+8044.)-(x+8044.);let dz=(oz+8600.)-(z+8600.);let d=libm::sqrtf(dx*dx+dz*dz);
  d.is_finite().then_some(d)
}
/// Source 8171A03E (B24 first) and 81719FC4 (+AC first) use opposite input.
#[cfg(all(feature="source-main",target_arch="arm",target_endian="little"))]
#[inline(never)]
pub(crate) fn original_plane(c:&mhgu_sdk::monster::context::MonsterContext<'_>,p:HunterPointReceipt)->Option<(u16,u16)>{
  committed_bearing(c,p)?; // validates the born actor, owner generation, actual hunter and zone; no target resample
  let [x,_,z]=p.position;let [ox,_,oz]=c.simulation_position();let dx=(x+8044.)-(ox+8044.);let dz=(z+8600.)-(oz+8600.);
  let len=libm::sqrtf(dx*dx+dz*dz);if !len.is_finite()||len<=0.{return None}let x=dx/len;let z=dz/len;
  fn units(x:f32,z:f32)->u16{((libm::atan2f(-z,x)*65536./f32::from_bits(0x40c90fdb)+0.5) as i32) as u16}
  Some((units(x,z),units(-x,-z)))
}


#[cfg(all(feature="source-main",target_arch="arm",target_endian="little"))]
impl HunterPointReceipt{
 pub(crate) fn checkpoint50(self,c:&mhgu_sdk::monster::context::MonsterContext<'_>,attempt:core::num::NonZeroU64)->Option<(u8,[f32;3])>{
  if self.peer.is_some()||self.food.is_some()||self.owner!=c.actor_address()||self.action!=c.current_action()||self.area!=c.character().area()||self.attempt!=attempt||!self.position.iter().all(|v|v.is_finite()){return None}
  let (m,area)=live_primary_member(c)?;if Some(m)!=self.member||m.actor!=self.hunter||area!=self.area{return None}
  let slot=m.slot;
  Some((slot,self.position))
 }
 /// Used only inside the authenticated source checkpoint adoption, after its
 /// receiver's real roster Member was retained and revalidated. Original
 /// captured world position is part of source state, not a fresh guessed aim.
 pub(crate) fn restore50(c:&mhgu_sdk::monster::context::MonsterContext<'_>,attempt:core::num::NonZeroU64,member:mhgu_sdk::hunter::party::Member,position:[f32;3])->Option<Self>{
  if !member.current()||member.generation==0||member.slot>=4||c.primary_hunter()!=Some(member.slot)||c.primary_target_zone()!=Some(c.character().area())||!position.iter().all(|v|v.is_finite()){return None}
  let h=c.primary_hunter_actor()?;if h.actor_address()!=member.actor||h.area()!=c.character().area()||!h.is_quest()||!unsafe{h.is_alive()}{return None}
  Some(Self{owner:c.actor_address(),attempt,hunter:member.actor,member:Some(member),peer:None,food:None,area:c.character().area(),action:c.current_action(),position})
 }
}

#[cfg(feature="source-main")]impl HunterPointReceipt{
 /// Stored original B24 may still be keyed to the actual immediately
 /// preceding range selector. Preserve that key and position separately.
 pub(crate) fn checkpoint_route56(self,c:&mhgu_sdk::monster::context::MonsterContext<'_>,attempt:core::num::NonZeroU64)->Option<[u32;4]>{
   if self.action!=c.current_action()&&self.action!=c.previous_action(){return None}let key=u32::from(self.action.group)|(u32::from(self.action.slot)<<8);let mut probe=self;probe.action=c.current_action();let (_,p)=probe.checkpoint50(c,attempt)?;Some([key,p[0].to_bits(),p[1].to_bits(),p[2].to_bits()])
 }
 pub(crate) fn restore_route56(c:&mhgu_sdk::monster::context::MonsterContext<'_>,attempt:core::num::NonZeroU64,member:mhgu_sdk::hunter::party::Member,w:[u32;4])->Option<Self>{
   if w[0]>65535{return None}let action=mhgu_sdk::monster::ActionId::new(w[0]as u8,(w[0]>>8)as u8);if action!=c.current_action()&&action!=c.previous_action(){return None}
   let mut p=Self::restore50(c,attempt,member,[f32::from_bits(w[1]),f32::from_bits(w[2]),f32::from_bits(w[3])])?;p.action=action;Some(p)
 }
}
