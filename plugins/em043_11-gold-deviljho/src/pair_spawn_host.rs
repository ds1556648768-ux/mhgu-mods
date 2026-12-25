//! Admission from the real GU monster spawn callback, not from roster position.
//! The quest owner arms this before first spawn using the registered QDL/SIS.
#[path="pending.rs"]
pub mod pending;
#[path="actor_receipts.rs"]
pub mod receipts;
#[path="native_predation.rs"]
pub mod predation;
#[cfg(not(feature="native43-team-probe"))]
#[path="settled_consumer.rs"]
mod settled;
#[path="source_feeding.rs"]
pub mod feeding;
#[path="target_host.rs"]
pub mod target_host;
#[path="opening_runtime.rs"] pub mod opening;
#[cfg(feature="source-main")] #[path="hunger_scene19.rs"] mod hunger_scene;
#[cfg(feature="source-main")] pub use hunger_scene::bind_low_world_clock;
#[cfg(feature="source-main")] #[path="peer_absent19.rs"] mod peer_absent;
#[path="action_batch.rs"]
pub mod action_batch;

/// Route through this crate's lifecycle client, the same one used by spawn and frame.
/// This is contact identity only. Settlement stays with the native hit service.
pub fn observe_hunter_contact(ctx:&MonsterContext<'_>,hit:&mhgu_sdk::monster::hit::HunterHit<'_>) {
    receipts::capture(ctx,hit);
    crate::ds_sdk::lifecycle::hit(ctx,hit.hunter().actor_address(),hit.hit_serial());
}

use alloc::{ffi::CString, format};
use core::num::NonZeroU64;
use mhgu_sdk::{
    entity::MonsterSpawn,
    monster::{
        ActionId, BehaviorEvent, MonsterKind, behavior::BehaviorHooks, context::MonsterContext,
        MonsterDefinition, MonsterEntity, RegisterError,
    },
    quest::QuestManager,
    scene::Scene,
    stage::{MapId, StageManager},
    sync::Shared,
};
use crate::source_rage::{SourceRage, SourceRageCommit};
use crate::pair_inputs::{PairState, SourceLayout, host_readback::{RUINS_ANCHORS, RUINS_MAP}};

const NEVER: u16 = u16::MAX;
const GOLD: u16 = 2859;

#[derive(Clone, Copy)]
pub struct SpawnAnchor {
    pub area: u8,
    pub boss_set: &'static str,
    pub position: [f32; 3],
}

#[derive(Clone, Copy)]
pub struct RegisteredHunt {
    pub quest_id: u32,
    pub map_id: u8,
    pub night: bool,
    pub attempt: NonZeroU64,
    pub anchors_in_qdl_order: [SpawnAnchor; 2],
    native_count: usize,
    pub layout: SourceLayout,
}

impl RegisteredHunt {
    /// Compose #55917 with a real, separately registered GU task ID and
    /// the QDL's own two BOSS_SET names, never the #54849 task.
    pub fn official_ruins(quest_id: u32, attempt: NonZeroU64, boss_sets: [&'static str; 2]) -> Self {
        Self {
            quest_id, map_id: RUINS_MAP, night: false, attempt,
            anchors_in_qdl_order: core::array::from_fn(|slot| SpawnAnchor {
                area: RUINS_ANCHORS[slot].0, boss_set: boss_sets[slot], position: RUINS_ANCHORS[slot].1,
            }),
            layout: SourceLayout::Ruins97Daylight,
            native_count: 2,
        }
    }

    /// User's retained Slay1 and Slay2 use one formal em155 body. The
    /// singleton follows its own mounted EXT/QDL; a missing second
    /// actor is never consumed as a downed partner.
    pub fn retained_ruins_single(attempt:NonZeroU64)->Self {
        let anchor=SpawnAnchor{area:1,boss_set:"b_m70em043_11",position:[435.,0.,-363.]};
        Self {
            quest_id:crate::short_lane_trial::SOLO_QUEST,
            map_id:RUINS_MAP,night:false,attempt,
            anchors_in_qdl_order:[anchor;2],layout:SourceLayout::Ruins97Daylight,
            native_count:1,
        }
    }

    fn mount_receipt(&self)->Option<bool> {
        match self.native_count {
            1 if self.quest_id==crate::short_lane_trial::SOLO_QUEST=>
                crate::short_lane_trial::mounted_solo(self.quest_id),
            2=>read_presented_slay_two(self),
            _=>None,
        }
    }
}

/// State advanced by the formal 30 Hz actor hook. No fixture uses this path.
#[derive(Clone,Copy)]
struct LiveController {
    opening:opening::Opening,
    resource_root:Option<core::num::NonZeroU32>,
    leaf10:bool,
    paid_action:Option<(ActionId,u16,Option<(u8,u8,u32)>)>,
    projected_814:Option<[f32;2]>,
    #[cfg(feature="source-main")] pursuit_side_effect:Option<PursuitEffect17>,
    rage: SourceRage,
    flags: u8,
    mode8_tick: Option<u16>,
    entry_pending: bool,
    last_entry: Option<(ActionId,u16,Option<(u8,u8,u32)>)>,
    epoch: u64,
}
#[cfg(feature="source-main")] #[derive(Clone,Copy)]
struct PursuitEffect17{spawn:MonsterSpawn,action:ActionId,seed:u16,pc:(u8,u8,u32),area:u8, cleared_source_530:u32,or_418:u32}
impl LiveController {
    const BIRTH:Self=Self {opening:opening::Opening::BIRTH,resource_root:None,leaf10:false,paid_action:None,projected_814:None,#[cfg(feature="source-main")] pursuit_side_effect:None,rage:SourceRage::INITIAL,flags:0,mode8_tick:None,entry_pending:false,last_entry:None,epoch:0};
}

struct ActiveHunt {
    // One FHL1 owner for the whole QDL, including both Slay2 actors.
    // Some(0) records a refused begin and never takes over another client.
    hunter_session:Option<u32>,
    #[cfg(feature="source-main")] census_members26:[Option<(mhgu_sdk::hunter::party::Member,crate::ds_sdk::hunter::Life)>;4],
    plan: RegisteredHunt,
    admitted: [Option<MonsterSpawn>; 2],
    actors: [Option<u32>; 2],
    // Real remote spawns seen after leaving their initial anchor have no QDL ordinal proof.
    // Keep an independent observation-only ledger; never allocate AI/contact slots.
    late_peers:[Option<(MonsterSpawn,u32)>;2],
    #[cfg(feature="source-main")] removed_body:[Option<peer_absent::Tomb>;2],
    contact: [ContactSlot; 2],
    motion_receipt: [Option<MotionReceipt>; 2],
    source_band: [Option<SelectedBand>; 2],
    source_point: [Option<SourcePointRoute>; 2],
    source_word: [Option<SourceWord>; 2],
    source_rng: Option<crate::source_random::SourceStreams>,
    source_clock:[Option<SourceClock>;2],
    source_meter: [Option<MeterReceipt>; 2],
    tables: [crate::controller_route::TableSlots; 2],
    targets:[target_host::Driver;2],
    receipts: [receipts::ActorReceipts;2],
    live: [Option<LiveController>; 2],
    flag_2726: [Option<(u64,u8)>; 2],
    supplemental: Option<PairState>,
}

#[derive(Clone, Copy)]
struct RangeContinuation {
    parent: ActionId,
    action: ActionId,
    cursor: (u8,u8,u32),
    point: crate::directional::HunterPointReceipt,
}

#[derive(Clone, Copy)]
struct SelectedBand {
    continuation: Option<RangeContinuation>,
    hunter:u32,
    member:mhgu_sdk::hunter::party::Member,
    area:u8,
    band:u8,
}

#[derive(Clone, Copy)]
struct MotionReceipt {
    action: ActionId,
    seed: u16,
    clip: u16,
    sample: f32,
    natural_end: bool,
}

pub(crate) fn reset_motion_receipt(ctx: &MonsterContext<'_>, action: ActionId, clip:u16, start: f32) -> bool {
    let seed=ctx.action_seed();
    with_motion_receipt(ctx, |r| {
        *r = Some(MotionReceipt { action, seed, clip, sample: start, natural_end: false });
        true
    }).unwrap_or(false)
}

pub(crate) fn acknowledge_motion_receipt(
    ctx: &MonsterContext<'_>, action: ActionId, clip:u16, sample: f32, natural_end: bool,
) -> bool {
    let seed=ctx.action_seed();
    with_motion_receipt(ctx, |r| {
        let Some(r) = r.as_mut().filter(|r| r.action == action && r.seed == seed && r.clip == clip && !r.natural_end) else { return false; };
        if !sample.is_finite() || sample < r.sample { return false; }
        let advanced = sample > r.sample;
        r.sample = sample;
        // GU can set its motion-ended flag after exposing the final sample.
        // Record terminal completion without applying the same delta twice.
        r.natural_end = natural_end;
        advanced
    }).unwrap_or(false)
}

/// One-shot native motion-ended receipt for the original recovery producer.
/// This retires only the clock record. It never queues an EMC action.
pub fn take_source_motion_end(ctx: &MonsterContext<'_>, action: ActionId, clip:u16) -> bool {
    if ctx.current_action() != action || ctx.character().packed_motion() != crate::species::motion(clip) ||
        !ctx.character().motion_ended()
    {
        return false;
    }
    let seed=ctx.action_seed();
    with_motion_receipt(ctx, |r| {
        if r.as_ref().is_some_and(|r| r.action == action && r.seed == seed && r.clip == clip && r.natural_end) {
            *r = None;
            true
        } else {
            false
        }
    }).unwrap_or(false)
}

pub fn take_walk_natural_end(ctx: &MonsterContext<'_>, action:ActionId) -> bool {
    take_source_motion_end(ctx,action,34)
}

fn with_motion_receipt<T>(ctx: &MonsterContext<'_>, f: impl FnOnce(&mut Option<MotionReceipt>) -> T) -> Option<T> {
    if !ctx.locally_owned() || !owns_spawn(ctx) { return None; }
    let spawn = ctx.spawn();
    let actor = ctx.actor_address();
    OWNER.with(|(_, active)| {
        let hunt = active.as_mut()?;
        let index = hunt.admitted.iter().zip(hunt.actors)
            .position(|(s,a)| *s == Some(spawn) && a == Some(actor))?;
        Some(f(&mut hunt.motion_receipt[index]))
    })
}

fn with_band<T>(ctx:&MonsterContext<'_>, f:impl FnOnce(&mut Option<SelectedBand>)->T)->Option<T> {
    if !ctx.locally_owned() || !owns_spawn(ctx) {return None;}
    let spawn=ctx.spawn();
    let actor=ctx.actor_address();
    OWNER.with(|(_,active)| {
        let hunt=active.as_mut()?;
        let index=hunt.admitted.iter().zip(hunt.actors)
            .position(|(s,a)|*s==Some(spawn)&&a==Some(actor))?;
        Some(f(&mut hunt.source_band[index]))
    })
}

fn selected_hunter(ctx:&MonsterContext<'_>)->Option<(u32,u8)> {
    crate::directional::live_primary_member(ctx).map(|(m,area)|(m.actor,area))
}

pub(crate) fn publish_selected_band(ctx:&MonsterContext<'_>, band:u8)->bool {
    if band>4 {return false;}
    let Some((member,area))=crate::directional::live_primary_member(ctx) else {
        let _=with_band(ctx,|slot|*slot=None);
        return false;
    };
    with_band(ctx,|slot| {
        *slot=Some(SelectedBand{hunter:member.actor,member,area,band,continuation:None}); true
    }).unwrap_or(false)
}

/// The directional action reads the same committed 0x83 result, even if
/// the target moves within the area after selection. A different hunter
/// or lost ownership may not inherit the prior band.
pub fn source_selected_band(ctx:&MonsterContext<'_>)->Option<u8> {
    let cur=crate::directional::live_primary_member(ctx);
    with_band(ctx,|slot|match (cur,slot.as_ref()) {
        (Some((member,area)),Some(s)) if s.member==member&&s.hunter==member.actor && s.area==area=>Some(s.band),
        _=>{*slot=None; None},
    }).flatten()
}

#[derive(Clone,Copy)]
enum PointOrigin {
    Source(crate::directional::SourceHunterPointKind),
    Retail(crate::target_action::TargetHunter,u8),
}

#[derive(Clone,Copy)]
struct SourcePointRoute {
    origin:PointOrigin,
    holder:u32,
    member:mhgu_sdk::hunter::party::Member,
    area:u8,
    committed_b24:Option<crate::directional::HunterPointReceipt>,
}

impl SourcePointRoute {
    fn read(self,ctx:&MonsterContext<'_>)->Option<crate::directional::HunterPointReceipt> {
        if crate::directional::live_primary_member(ctx)!=Some((self.member,self.area)){return None}
        match self.origin {
            PointOrigin::Source(rule)=>crate::directional::capture_source_hunter_point(ctx,ctx.current_action(),rule),
            PointOrigin::Retail(target,slot)=>{
                if !receipts::live_target(ctx,target) {return None;}
                crate::directional::live_point(ctx,ctx.current_action(),slot)
            }
        }
    }
}

fn with_source_point<R>(ctx:&MonsterContext<'_>,f:impl FnOnce(&mut Option<SourcePointRoute>)->R)->Option<R>{
    if !ctx.locally_owned() || !owns_spawn(ctx) {return None;}
    let actor=ctx.actor_address();
    let spawn=ctx.spawn();
    OWNER.with(|(_,hunt)|{
        let active=hunt.as_mut()?;
        let pos=active.admitted.iter().zip(active.actors)
            .position(|(s,a)|*s==Some(spawn)&&a==Some(actor))?;
        Some(f(&mut active.source_point[pos]))
    })
}

/// Call only with the decoded original target assignment on its publisher
/// edge. The GU primary hunter matching it is necessary, but not proof of
/// the source branch by itself.
pub fn source_hunter_route_accepted(
    ctx:&MonsterContext<'_>,rule:crate::directional::SourceHunterPointKind,
)->bool{
    let Some((member,area))=crate::directional::live_primary_member(ctx) else{
        clear_source_hunter_route(ctx);
        return false;
    };
    if crate::directional::capture_source_hunter_point(ctx,ctx.current_action(),rule).is_none(){
        clear_source_hunter_route(ctx);
        return false;
    }
    with_source_point(ctx,|route|*route=Some(SourcePointRoute{
        origin:PointOrigin::Source(rule),holder:member.actor,member,area,committed_b24:None
    })).is_some()
}

pub fn clear_source_hunter_route(ctx:&MonsterContext<'_>){
    with_source_point(ctx,|entry|*entry=None);
}

/// Source 816A7F34 publication at 0x42 entry is a fresh exact-kind B24
/// capture. The query's preliminary validity probe must not write B24.
pub(crate) fn source_yaw_relative(ctx:&MonsterContext<'_>,commit:bool)->Option<u16>{
    let route=with_source_point(ctx,|slot|{
        let route=slot.as_mut()?;
        if commit {route.committed_b24=None;}
        Some(*route)
    }).flatten()?;
    if route.area!=ctx.character().area() ||
       !ctx.primary_hunter_actor().is_some_and(|h|h.actor_address()==route.holder){return None;}
    let point=route.read(ctx)?;
    let bearing=crate::directional::committed_bearing(ctx,point)?;
    if commit {
        with_source_point(ctx,|slot|{
            let current=slot.as_mut()?;
            if current.member!=route.member||current.holder!=route.holder || current.area!=route.area{return None;}
            current.committed_b24=Some(point);
            Some(())
        }).flatten()?;
    }
    Some(bearing.wrapping_sub(ctx.yaw()))
}

/// Subsequent source consumer may read B24 as committed by this opcode,
/// not recalculate using the stale cached GU target position.
pub fn original_yaw_point(ctx:&MonsterContext<'_>)->Option<crate::directional::HunterPointReceipt>{
    let point=with_source_point(ctx,|state|state.and_then(|entry|entry.committed_b24)).flatten()?;
    crate::directional::committed_bearing(ctx,point)?;
    Some(point)
}

#[cfg(feature="source-main")]
#[inline(never)]
pub(crate) fn retained_regular_b24(c:&MonsterContext<'_>)->Option<crate::directional::HunterPointReceipt>{
   let p=with_source_point(c,|e| {
       let r=(*e)?; if r.area!=c.character().area()||!c.primary_hunter_actor().is_some_and(|h|h.actor_address()==r.holder){return None}
       r.committed_b24
   }).flatten()?;p.at_regular_entry(c)
}

#[derive(Clone,Copy)]
struct SourceWord {
    epoch:NonZeroU64,
    value:u16,
}

fn with_source_word<T>(ctx:&MonsterContext<'_>, f:impl FnOnce(&mut Option<SourceWord>)->T)->Option<T> {
    if !ctx.locally_owned() || !owns_spawn(ctx) {return None;}
    let spawn=ctx.spawn();
    let actor=ctx.actor_address();
    OWNER.with(|(_,active)| {
        let hunt=active.as_mut()?;
        let index=hunt.admitted.iter().zip(hunt.actors)
            .position(|(s,a)|*s==Some(spawn)&&a==Some(actor))?;
        Some(f(&mut hunt.source_word[index]))
    })
}

/// Seed only via the original publisher's post-acceptance receipt. The
/// source event owner must carry the actual published +1096 word and a
/// strictly increasing action admission epoch. GU action_seed is not it.
pub fn source_word_admitted(ctx:&MonsterContext<'_>, action:ActionId, source_epoch:NonZeroU64,
                            committed_word:u16)->bool {
    if ctx.current_action()!=action || !ctx.entering_action() {return false;}
    with_source_word(ctx,|slot|{
        if slot.as_ref().is_some_and(|old|old.epoch>=source_epoch) {return false;}
        *slot=Some(SourceWord{epoch:source_epoch,value:committed_word});
        true
    }).unwrap_or(false)
}

/// Cross-engine publisher for a translated original *immediate* source
/// RNG write. Call only after the owning request has proved that the
/// original path performs a draw (not the saved-word/deferred cases).
/// Native GU word supplies initial hunt entropy only; it is never used
/// as a replacement +1096 value or consumed per frame.
pub fn source_rng_draw_admitted(
    ctx:&MonsterContext<'_>, action:ActionId, source_epoch:NonZeroU64,
    original_immediate_draw:bool, original_setter_draws_mode1:bool,
)->Option<u16> {
    if (!original_immediate_draw && !original_setter_draws_mode1) || ctx.current_action()!=action || !ctx.entering_action()
       || !ctx.locally_owned() || !owns_spawn(ctx) || !mhgu_sdk::service::on_game_thread()
    {return None;}
    // Opening slots precede the regular source-main LMT mapping.
    if action.group!=3 || (crate::native_motion::resolved_binding(action).is_none()
        && opening::mapped(action).is_none()){return None;}
    let actor=ctx.actor_address();
    let spawn=ctx.spawn();
    OWNER.with(|(_,active)| {
        let hunt=active.as_mut()?;
        let index=hunt.admitted.iter().zip(hunt.actors)
            .position(|(s,a)|*s==Some(spawn)&&a==Some(actor))?;
        if hunt.source_word[index].is_some_and(|prior| prior.epoch>=source_epoch) {return None;}
        let rng=hunt.source_rng.get_or_insert_with(||crate::source_random::SourceStreams::new(ctx.action_seed() as u8));
        let word=rng.admitted_original_word(original_immediate_draw,original_setter_draws_mode1)?;
        hunt.source_word[index]=Some(SourceWord{epoch:source_epoch,value:word});
        Some(word)
    })
}

pub(crate) fn source_word_ready(ctx:&MonsterContext<'_>)->bool {
    with_source_word(ctx,|slot|slot.is_some()).unwrap_or(false)
}

/// One 0x84 dispatch, one modulo-u16 increment. No frame-based
/// debouncing: the source interpreter may execute two in the same tick.
pub(crate) fn source_word_step(ctx:&MonsterContext<'_>)->bool {
    with_source_word(ctx,|slot|slot.as_mut().is_some_and(|word|{
        word.value=word.value.wrapping_add(1);
        true
    })).unwrap_or(false)
}

pub fn current_source_word(ctx:&MonsterContext<'_>, source_epoch:NonZeroU64)->Option<u16> {
    with_source_word(ctx,|slot|slot.as_ref().filter(|w|w.epoch==source_epoch).map(|w|w.value)).flatten()
}

#[derive(Clone,Copy)]
struct MeterReceipt {
    sequence:u64,
    value:Option<crate::source_meter::SourceCombatMeter>,
    birth_epoch_only:bool,
    mode8:Option<crate::source_meter::Mode8Meter>,
}

impl MeterReceipt {
    fn at_epoch(self, epoch: u64) -> Option<crate::source_meter::SourceCombatMeter> {
        if self.birth_epoch_only && epoch != 0 { return None; }
        self.value
    }
}

#[derive(Clone,Copy)]
pub enum SourceMeterCommit {
    OrdinaryPrelude{action:(u8,u8),order:crate::source_meter::SourceEntryOrder},
    Mode8Tick{source_tick:u16,step:i16,upper:i16},
    OrdinarySigned(i32),
    Unknown,
}

fn with_meter<T>(ctx:&MonsterContext<'_>, f:impl FnOnce(&mut ActiveHunt,usize)->T)->Option<T> {
    if !ctx.locally_owned() || !owns_spawn(ctx) {return None;}
    let spawn=ctx.spawn();
    let actor=ctx.actor_address();
    OWNER.with(|(_,active)| {
        let hunt=active.as_mut()?;
        let index=hunt.admitted.iter().zip(hunt.actors)
            .position(|(s,a)|*s==Some(spawn)&&a==Some(actor))?;
        Some(f(hunt,index))
    })
}

/// Original normal initialization receipt, not a convenient battle-start reset.
pub fn source_meter_initialized(ctx:&MonsterContext<'_>, source_init_committed:bool)->bool {
    if !source_init_committed || ctx.in_battle() {return false;}
    with_meter(ctx,|hunt,index|{
        let slot=&mut hunt.source_meter[index];
        if slot.is_some(){return false;}
        *slot=Some(MeterReceipt{sequence:0,value:Some(crate::source_meter::SourceCombatMeter::ORDINARY_INIT),birth_epoch_only:false,mode8:None});
        true
    }).unwrap_or(false)
}

/// Only a contiguous, actual committed source event sequence can maintain
/// the meter. Unknown modes, missing events, and guest-side calls cannot
/// influence the selector's 0x9a result.
pub fn feed_source_meter(ctx:&MonsterContext<'_>, sequence:u64, commit:SourceMeterCommit)->bool {
    with_meter(ctx,|hunt,index|{
        if let Some(live)=hunt.live[index] {
            // A stopped source clock cannot send this actor through the isolated path.
            let current=hunt.source_clock[index].is_some_and(|clock|clock.epoch==live.epoch);
            let owned_by_controller=matches!(commit,
                SourceMeterCommit::OrdinaryPrelude{..}|SourceMeterCommit::Mode8Tick{..});
            if !current || owned_by_controller {return false;}
        }
        let Some(r)=hunt.source_meter[index].as_mut() else{return false;};
        if sequence<=r.sequence {return false;}
        if r.sequence.checked_add(1)!=Some(sequence) {r.value=None;}
        r.sequence=sequence;
        r.birth_epoch_only=false;
        if r.mode8.is_some(){r.mode8=None;r.value=None;return false;} // not the ordinary-delta domain
        r.value=r.value.and_then(|m|match commit {
            SourceMeterCommit::OrdinaryPrelude{action,order}=>m.apply_ordinary_prelude(action,order),
            SourceMeterCommit::Mode8Tick{source_tick,step,upper}=>m.apply_mode8_source_tick(source_tick,step,upper),
            SourceMeterCommit::OrdinarySigned(delta)=>m.apply_committed_ordinary_delta(delta),
            SourceMeterCommit::Unknown=>None,
        });
        r.value.is_some()
    }).unwrap_or(false)
}

fn with_controller<R>(ctx:&MonsterContext<'_>, f:impl FnOnce(&mut ActiveHunt,usize,u64)->R)->Option<R> {
    if !ctx.in_active_area() || ctx.health().0==0 {return None;}
    with_admitted_controller(ctx,f)
}

// A second QDL anchor may spawn outside the active area. Bind its identity
// at admission; only with_controller can drive its combat clock.
fn with_observed_hunt<R>(ctx:&MonsterContext<'_>,f:impl FnOnce(&mut ActiveHunt)->R)->Option<R>{
    let attempt=observed_attempt(ctx)?;OWNER.with(|(_,active)|active.as_mut().filter(|h|h.plan.attempt==attempt).map(f))
}
fn with_observed_slot<R>(ctx:&MonsterContext<'_>,f:impl FnOnce(&mut ActiveHunt,usize)->R)->Option<R>{
    let attempt=observed_attempt(ctx)?;let actor=ctx.actor_address();let spawn=ctx.spawn();
    OWNER.with(|(_,active)|{let h=active.as_mut().filter(|h|h.plan.attempt==attempt)?;
       let i=h.admitted.iter().zip(h.actors).position(|(s,a)|*s==Some(spawn)&&a==Some(actor))?;Some(f(h,i))})
}

fn with_admitted_controller<R>(ctx:&MonsterContext<'_>,f:impl FnOnce(&mut ActiveHunt,usize,u64)->R)->Option<R> {
    let attempt=admitted_attempt(ctx)?;
    let actor=ctx.actor_address();
    let spawn=ctx.spawn();
    OWNER.with(|(_,active)| {
        let h=active.as_mut().filter(|h|h.plan.attempt==attempt)?;
        let i=h.admitted.iter().zip(h.actors).position(|(s,a)|*s==Some(spawn)&&a==Some(actor))?;
        let epoch=h.source_clock[i]?.epoch;
        Some(f(h,i,epoch))
    })
}

/// Inputs from the original phase dispatcher, never GU frame guesses.
pub enum ControllerEvent<'a> {
    /// After v653's non-AB3 gate. Source actions and global timer only.
    TargetScan { action:(u8,u8), hunters:&'a [(u8,u8)], tick:u16 },
    Publish,
    ClearAndPublish,
    ResetTargetCount,
    /// Only after 81B4A632 and its target-index/target-state writes.
    TargetSelected(Option<u32>),
    TargetLock(Option<u32>),
    /// Original v160 after the live holder and cooldown checks.
    QualifiedPhaseTwo { hunter:u32, token:u16, crossing:Option<i16> },
    /// Original active/expired v666 arm: no pending-rage qualifiers are read.
    ExpiredRecovery { inhibited_2739:bool },
    /// Actual v666 entry. Pending gates come from +2733 and 8169C1F6(8).
    Recovery { inhibited_2739:bool, source_group:u8, blocked_2733:bool,
               status8:bool },
}

#[derive(Clone,Copy)]
pub enum ControllerResult {
    Applied,
    EnterPhaseThree,
    ContinueRecovery,
    ResetAndContinue,
    Request(u8,u8,u8),
    ResetAndRequest(u8,u8,u8),
}

/// Formal #55917 uses form 11. The target bit is owned by acquisition,
/// never supplied by the action asking to return to the selector.
pub fn source_controller_event(ctx:&MonsterContext<'_>, epoch:u64, event:ControllerEvent<'_>)->Option<ControllerResult> {
    use crate::pair_inputs::host_readback::{TARGET_PHASE_LIMIT,TARGET_RECOVERY_LIMIT};
    use ControllerEvent::*;
    use ControllerResult::*;
    with_controller(ctx,|h,i,current|{
        let live=h.live[i].as_mut()?;
        if current!=epoch || live.epoch!=epoch {return None;}
        let slots=&mut h.tables[i];
        match event {
            Publish=>slots.publish(false,slots.known_bit4()?),
            ClearAndPublish=>slots.clear_target_and_publish(false),
            ResetTargetCount=>slots.start_target_action(),
            TargetScan{action,hunters,tick}=>slots.scan_targets(action,hunters,tick,
                crate::pair_inputs::host_readback::TARGET_SCAN_PERIOD,epoch)?,
            TargetSelected(target)=>slots.establish_target(target),
            TargetLock(target)=>slots.commit_target_lock(target),
            QualifiedPhaseTwo{hunter,token,crossing}=>{
                // Actor +3 is the original species byte, not GU clip ID.
                let crossed=crossing==Some(crate::pair_inputs::host_readback::TARGET_CROSSING);
                if slots.target_phase_two(hunter,155,token,crossed,epoch,TARGET_PHASE_LIMIT)? {
                    return Some(EnterPhaseThree);
                }
            }
            Recovery{..}|ExpiredRecovery{..}=>{
                let r=&h.receipts[i];
                if !r.sampled_owner26(){return None;}
                if (r.damage_unknown||live.rage.pending_exact27().is_none()) && live.rage.flag_2726()==0 && live.flags&8==0 {
                    match event{
                        Recovery{source_group,blocked_2733,status8,..} if source_group==4||blocked_2733||status8=>(),
                        _=>return None
                    }
                }
                // The expired, active arm does not consume +AAD or status8,
                // and must not invent values for those unrelated begin gates.
                let bit4=slots.known_bit4()?;
                let active=live.rage.flag_2726()!=0;
                let expire=active && !live.rage.positive_timer()?;
                let (begin,inhibited_2739)=match event{
                   ExpiredRecovery{inhibited_2739} if expire=>(false,inhibited_2739),
                   Recovery{inhibited_2739,source_group,blocked_2733,status8}=>
                       (live.rage.can_begin(source_group,blocked_2733,status8,live.flags),inhibited_2739),
                   _=>return None
                };
                if begin {
                    let configured_duration=crate::pair_inputs::host_readback::RAGE_DURATION;
                    slots.publish(false,bit4);
                    live.rage=live.rage.apply(SourceRageCommit::Begin{configured_duration,variant3:false});
                    h.flag_2726[i]=Some((epoch,live.rage.flag_2726()));
                }
                if expire {
                    slots.publish(false,bit4);
                    if !inhibited_2739 {return Some(ResetAndRequest(1,31,4));}
                }
                if inhibited_2739 {
                    return Some(if expire || begin {ResetAndRequest(0,1,0)} else {Request(0,1,0)});
                }
                if bit4 {
                    slots.target_count()?;
                    if let Some((a,b,c))=slots.recover_target(false,TARGET_RECOVERY_LIMIT) {
                        return Some(ResetAndRequest(a,b,c));
                    }
                }
                return Some(if begin {ResetAndContinue} else {ContinueRecovery});
            }
        }
        Some(Applied)
    }).flatten()
}

// 81699694 -> 81699828. Match em110/111's integer HP bands; the source
// accumulator truncates each contribution before the next hit arrives.
fn accumulate_hit(live:&mut LiveController,signed_input:i16,hp:u32,max:u32) {
    use crate::pair_inputs::host_readback::{RAGE_THRESHOLD,RAGE_GAINS};
    live.rage=live.rage.hit(signed_input,hp,max,live.flags,RAGE_THRESHOLD,&RAGE_GAINS);
}

// Team queue semantics only. Never submit a fabricated pending::Damage or
// write +A8C. The strict settlement consumer is excluded from this build.
#[cfg(feature="native43-team-probe")]
extern "C" fn team_damage_queued(ctx:&MonsterContext<'_>,part:u8,accepted:i32) {
    if part>=8 || accepted<=0 || !receipts::retail_owned(ctx) {return;}
    let (hp,max)=ctx.health();
    if hp==0 || max==0 {return;}
    let Ok(amount)=i16::try_from(accepted) else {return};
    with_controller(ctx,|h,i,epoch|{
        let Some(live)=h.live[i].as_mut() else {return};
        if live.epoch!=epoch || live.rage.flag_2726()!=0 {return;}
        accumulate_hit(live,amount,hp.min(max),max);
    });
}

/// 8168A67C -> 81699828 reads the pre-commit health ratio. The separate
/// positive MSD1 settlement keeps the genuine post-commit value.
/// The signed contribution must belong to this hit, not a raw GU HP delta.
#[cfg(not(feature="native43-team-probe"))]
pub fn source_rage_hit(ctx:&MonsterContext<'_>,epoch:u64,settlement:u64,damage:pending::Damage,before:u32)->bool {
    if !receipts::retail_owned(ctx) {return false;}
    with_controller(ctx,|h,i,current|{
        let Some(live)=h.live[i].as_mut() else {return false};
        if current!=epoch || live.epoch!=epoch {return false;}
        let r=&mut h.receipts[i];
        let Some(actor)=r.actor else {return false};
        let Some((signed,hp,max))=damage.confirmed(actor,settlement) else {return false};
        let Ok(signed_input)=i16::try_from(signed) else {return false};
        if signed<=0 || hp==0 || hp.checked_add(signed as u32)!=Some(before) ||
           before>max || r.settled_hp!=Some((before,max)) || settlement<=r.last_damage {return false;}
        r.last_damage=settlement;
        accumulate_hit(live,signed_input,before,max);
        true
    }).unwrap_or(false)
}

/// A producer can change the rage latch, but only the clock advances it.
pub fn commit_source_rage(ctx:&MonsterContext<'_>, epoch:u64, event:SourceRageCommit)->bool {
    if !matches!(event,SourceRageCommit::Pending|SourceRageCommit::End) {return false;}
    with_controller(ctx,|h,i,current|{
        let Some(live)=h.live[i].as_mut() else {return false};
        if current!=epoch || live.epoch!=epoch {return false;}
        live.rage=live.rage.apply(event);
        h.flag_2726[i]=Some((epoch,live.rage.flag_2726()));
        true
    }).unwrap_or(false)
}

/// Only a real mode change supplies the original global 16-bit tick.
/// Preserve the independently acquired target bit.
#[cfg(feature="source-main")] pub(crate) fn pursuit_entry(c:&MonsterContext<'_>,attempt:NonZeroU64,epoch:u64,a:ActionId,seed:u16,pc:(u8,u8,u32))->bool{
    if c.current_action()!=a || c.action_seed()!=seed || c.emc_position()!=Some(pc)||admitted_attempt(c)!=Some(attempt)||
        !matches!(crate::native_motion::source_key(a),Some((3,83..=85)))||!receipts::retail_owned(c){return false}
    with_admitted_controller(c,|h,i,t|{
        let l=h.live[i].as_mut()?;if t!=epoch || l.epoch!=t||!h.receipts[i].sampled_owner26(){return None}
        // Original A34E: clear +530, CC4|=1. B488 sets the source monster's +418 bit, not a hunter hit.
        l.flags|=1;l.pursuit_side_effect=Some(PursuitEffect17{spawn:c.spawn(),action:a,seed,pc,area:c.character().area(),cleared_source_530:0,or_418:0x20000});
        Some(())
    }).flatten().is_some()
}
#[cfg(feature="source-main")] pub(crate) fn pursuit_outcome(c:&mut MonsterContext<'_>,src:(u8,u8),epoch:u64,refresh:bool)->Option<crate::ordinary_branch::TargetOutcome>{
    if !with_admitted_controller(c,|h,i,t|{let l=h.live[i]?;let e=l.pursuit_side_effect?;
        Some(t==epoch && e.spawn==c.spawn()&&e.action==c.current_action()&&e.seed==c.action_seed()&&Some(e.pc)==c.emc_position()&&e.area==c.character().area()&&l.flags&1!=0&&e.cleared_source_530==0&&e.or_418==0x20000)
    }).flatten()?{return None}
    target_host::original_pursuit_target(c,src,epoch,refresh)
}
#[cfg(feature="source-main")] pub(crate) fn pursuit_submit(c:&mut MonsterContext<'_>,r:(u8,u8,u8))->Option<ActionId>{target_host::branch_request(c,r)}
pub fn commit_source_modes(ctx:&MonsterContext<'_>, epoch:u64, flags:u8, tick:u16)->bool {
    with_controller(ctx,|h,i,current|{
        let Some(live)=h.live[i].as_mut() else {return false};
        if current!=epoch || live.epoch!=epoch {return false;}
        if let Some(m)=h.source_meter[i].as_mut() && let Some(w)=m.mode8.as_mut(){
            if flags&8==0 {return false;}
            let ok=w.observe(epoch,tick,crate::pair_inputs::host_readback::MODE8_STEP,crate::pair_inputs::host_readback::MODE8_LIMIT);
            m.value=w.bounds.exact();if ok{live.flags=(live.flags&!0x48)|(flags&0x48);}live.mode8_tick=None;return ok
        }
        live.flags=(live.flags&!0x48)|(flags&0x48);live.mode8_tick=(flags&8!=0).then_some(tick);
        true
    }).unwrap_or(false)
}

/// The native think hook precedes the action callback. Sample phase zero
/// only at the original prelude, never from a repeated post-dispatch tick.
fn projected_actor(ctx:&MonsterContext<'_>)->Option<[f32;2]> {
    if ctx.character().area()!=1 {return None;}
    crate::sector_query::ruins_battle_xz(ctx.character().position())
}

pub(crate) fn ordered_sector(ctx:&MonsterContext<'_>)->Option<i32> {
    let (monster,route)=with_controller(ctx,|h,i,epoch|{
        let live=h.live[i]?;
        if live.epoch!=epoch || h.plan.map_id!=RUINS_MAP {return None;}
        Some((live.projected_814?,h.source_point[i]?))
    })??;
    if route.area!=1 || ctx.character().area()!=1 {return None;}
    let hunter=ctx.primary_hunter_actor()?;
    if hunter.actor_address()!=route.holder {return None;}
    route.read(ctx)?;
    let point=crate::sector_query::ruins_battle_xz(hunter.character().position())?;
    Some(crate::sector_query::case(monster,point,ctx.yaw()))
}

fn advance_controller(ctx:&MonsterContext<'_>) {
    use crate::source_meter::SourceEntryOrder::PreludeSawActionPhaseZero;
    use crate::pair_inputs::host_readback::{MODE8_STEP,MODE8_LIMIT};
    let action=ctx.current_action();
    let cursor=(action,ctx.action_seed(),ctx.emc_position());
    let entering=ctx.entering_action();
    let advanced=source_clock_advanced(ctx);
    #[cfg(feature="source-main")] hunger_scene::observe(ctx);
    #[cfg(feature="common-large")] let gated=common_unavailable_hold_action(action);
    #[cfg(not(feature="common-large"))] let gated=false;
    let source=if gated{None}else{crate::native_motion::source_key(action)};
    let projected=projected_actor(ctx);
    let mut entered=None;
    with_controller(ctx,|h,i,epoch|{
        let Some(live)=h.live[i].as_mut() else {return};
        // Only the completed source update publishes +814. An area
        // change invalidates even the cached subframe immediately.
        if advanced || projected.is_none() {live.projected_814=projected;}
        // GU can consume its entry byte between two Frontier updates. Carry
        // only an unconsumed entry for the same action, seed and EMC cursor.
        if live.last_entry!=Some(cursor) {
            live.entry_pending=false;
            live.last_entry=None;
        }
        if entering && live.last_entry.is_none() {
            live.last_entry=Some(cursor);
            live.entry_pending=true;
        }
        if !advanced || live.epoch.checked_add(1)!=Some(epoch) {return;}
        let first=core::mem::take(&mut live.entry_pending);
        if !entering {live.last_entry=None;}
        let flags=live.flags;
        live.rage=live.rage.tick_observed(flags,h.tables[i].known_bit4());
        live.epoch=epoch;
        h.flag_2726[i]=Some((epoch,live.rage.flag_2726()));
        if first && !gated {
            h.targets[i].begin(action,epoch);
            live.paid_action=None;
            entered=source.map(|s|(epoch,s));
        }
        let Some(meter)=h.source_meter[i].as_mut() else {return};
        meter.birth_epoch_only=false;
        if let Some(w)=meter.mode8.as_mut(){
            // A per-monster epoch is an update witness, not the global native u16.
            // If the shared value was not observed for this epoch, carry BOTH possibilities.
            if flags&8==0||!w.advance(epoch,None,MODE8_STEP,MODE8_LIMIT){meter.mode8=None;meter.value=None;}
            else{meter.value=w.bounds.exact();}
            if first&&source.is_some(){live.paid_action=Some(cursor);}
        }else if let Some(tick)=live.mode8_tick.as_mut() {
            *tick=tick.wrapping_add(1);
            meter.value=meter.value.and_then(|v|v.apply_mode8_source_tick(*tick,MODE8_STEP,MODE8_LIMIT));
        } else if flags&8!=0 {meter.value=None;} else if first && !gated && !(action.group==3 && matches!(action.slot,208|209)) {
            // The two M58/M57 internal transitions stay inside 3:56.
            // An unbound private action has no proven source cost.
            if let Some(key)=source {
                meter.value=meter.value.and_then(|v|v.apply_ordinary_prelude(key,PreludeSawActionPhaseZero));
                  live.paid_action=Some(cursor);
            } else if action.group==3 && action.slot>=128 && !(live.leaf10 && matches!(action.slot,236|237)) {meter.value=None;}
        }
    });
    // Dispatch after the meter prelude and outside the actor ledger lock.
    // Do not use raw GU action numbers as original em155 requests.
    if let Some((epoch,source))=entered {
        match source {
            (3,6|13|76)=>{
                // Opcode 05 writes B24 for the accepted request. The yaw
                // arm may have just completed 1:8 under a different action.
                if source==(3,6) {source_yaw_relative(ctx,true);}
                source_controller_event(ctx,epoch,ControllerEvent::ResetTargetCount);}
            // v158/v228 clear and publish at the accepted follow-up entry.
            (3,8|78)=>{
                with_controller(ctx,|h,i,_|h.targets[i].clear_lock());
                source_controller_event(ctx,epoch,ControllerEvent::ClearAndPublish);
            }
            (1,31)=>{if commit_source_rage(ctx,epoch,SourceRageCommit::End){
                #[cfg(all(feature="source-main",not(feature="native43-team-probe")))]
                settled::after_original_end26(ctx,epoch);
            }}
            (0,23)=>{
                with_controller(ctx,|h,i,_|{
                    if let Some(live)=h.live[i].as_mut() {
                        live.flags|=0x40;
                        live.rage=live.rage.apply(SourceRageCommit::Begin{
                            configured_duration:crate::pair_inputs::host_readback::RAGE_DURATION,
                            variant3:false});
                        h.flag_2726[i]=Some((epoch,live.rage.flag_2726()));
                    }
                });
            }
            _=>{}
        }
    }
}

fn live_source_meter(h:&ActiveHunt,index:usize,epoch:u64)->Option<crate::source_meter::SourceCombatMeter> {
    let live=h.live[index]?;
    if live.epoch!=epoch {return None;}
    h.source_meter[index]?.at_epoch(epoch)
}

pub(crate) fn state3_case(ctx:&MonsterContext<'_>)->i32 {
    with_controller(ctx,|h,i,epoch| {
        if !h.receipts[i].sampled_owner26(){return None;}
        let (_,flag)=h.flag_2726[i].filter(|&(tick,_)|tick==epoch)?;
        let table=h.tables[i].state3_table(flag,live_source_meter(h,i,epoch))?;
        crate::pair_inputs::STATES.iter().position(|s|s.table==table && s.key==0)
            .map(|n|n as i32+1)
    }).flatten().unwrap_or(0)
}

pub(crate) fn source_meter_half_query(ctx:&MonsterContext<'_>)->i32 {
    with_controller(ctx,|h,i,epoch|{
        let exact=live_source_meter(h,i,epoch).map(|m|m.condition_9a(crate::source_meter::SOURCE_METER_PERCENT));
        exact.or_else(||h.source_meter[i]?.mode8.filter(|w|w.epoch==epoch)?.bounds.half(crate::source_meter::SOURCE_METER_PERCENT))
    }).flatten().unwrap_or(0)
}

static OWNER: Shared<(u64, Option<ActiveHunt>)> = Shared::new((0, None));

fn scene_matches(plan: &RegisteredHunt, scene: &Scene) -> bool {
    matches!(scene, Scene::Quest(q)
        if q.number() == plan.quest_id && q.map_id().0 == plan.map_id && q.is_night() == plan.night)
}

fn actual_scene(plan: &RegisteredHunt) -> bool {
    Scene::current().is_some_and(|scene| scene_matches(plan, &scene))
}

fn completed_scene_exit(plan: &RegisteredHunt, scene: &Scene) -> bool {
    matches!(scene, Scene::Village(_) | Scene::Lobby(_))
        || matches!(scene, Scene::Quest(q) if q.number() != 0 && q.number() != plan.quest_id)
}

fn word16(raw: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(raw.get(at..at + 2)?.try_into().ok()?))
}
fn word32(raw: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(raw.get(at..at + 4)?.try_into().ok()?))
}

/// Verify the existing team's emitted loose mirrors; the candidate also must
/// attest at pack time that these EXT/QDL bytes are identical to its own ARC.
fn loaded_slay_two(plan: &RegisteredHunt, ext: &[u8], qdl: &[u8]) -> bool {
    let Some(map) = plan.map_id.checked_add(if plan.night { 100 } else { 0 }) else {
        return false;
    };
    if ext.len() != 369
        || qdl.len() != 308
        || word32(ext, 12) != Some(plan.quest_id)
        || ext.get(16) != Some(&1)
        || ext.get(20) != Some(&map)
        || ext.get(31) != Some(&1)
        || word16(ext, 32) != Some(GOLD)
        || word16(ext, 34) != Some(2)
        || !ext.get(40..46).is_some_and(|sub| sub.iter().all(|&x| x == 0))
        || word16(ext, 100) != Some(GOLD)
        || word16(ext, 113) != Some(GOLD)
        || !ext.get(126..165).is_some_and(|rows| rows.iter().all(|&x| x == 0))
    {
        return false;
    }
    let [a, b] = plan.anchors_in_qdl_order;
    // Bonus payout slots are not a primary Slay2 admission prerequisite.
    if a.boss_set == b.boss_set {
        return false;
    }
    plan.anchors_in_qdl_order.into_iter().enumerate().all(|(i, anchor)| {
        let at = 12 + i * 20;
        let name = anchor.boss_set.as_bytes();
        !name.is_empty()
            && name.len() < 16
            && name.iter().all(|&c| c.is_ascii_alphanumeric() || c == b'_')
            && qdl.get(at + 16..at + 20) == Some(&[0x1d, 0x70, 0x53, 0x25])
            && qdl.get(at..at + 16).is_some_and(|row| {
                row.starts_with(name) && row[name.len()..].iter().all(|&c| c == 0)
            })
    })
}

/// Both real task mirrors must be readable from the current GU mount.
/// Do not infer count from roster size, source task numbers or kill logging.
fn read_presented_slay_two(plan: &RegisteredHunt) -> Option<bool> {
    let board = QuestManager::current()?;
    let ext = CString::new(format!("nativeNX/loc/quest/questData/questData_{:07}.ext", plan.quest_id)).ok()?;
    let qdl = CString::new(format!("nativeNX/loc/quest/questLink/questLink_{:07}.qdl", plan.quest_id)).ok()?;
    let ext = board.read_romfs(&ext).ok()??;
    let qdl = board.read_romfs(&qdl).ok()??;
    Some(loaded_slay_two(plan, &ext, &qdl))
}

fn route_ready(plan: &RegisteredHunt) -> bool {
    match plan.layout {
        SourceLayout::Day53 => !plan.night,
        SourceLayout::Night54 => plan.night,
        SourceLayout::Ruins97Daylight => {
            plan.map_id == RUINS_MAP && !plan.night
                && StageManager::current().is_some_and(|stage| stage.is_registered(MapId(RUINS_MAP)))
                && plan.anchors_in_qdl_order.map(|a| (a.area, a.position))
                    == (if plan.native_count==1 {[(1,[435.,0.,-363.]);2]}else{RUINS_ANCHORS})
        }
    }
}

/// Source-space layouts (#54849 and its unregistered set numbers) are rejected.
/// Caller supplies only accepted formal task, map and actual attempt receipt.
pub fn arm(plan: RegisteredHunt) -> bool {
    if !mhgu_sdk::service::on_game_thread() {
        return false;
    }
    let Some(scene) = Scene::current() else {
        return false;
    };
    let [a, b] = plan.anchors_in_qdl_order;
    if !mhgu_sdk::quest::is_valid_custom_quest_id(plan.quest_id)
        || !route_ready(&plan)
        || !scene_matches(&plan, &scene)
        || plan.mount_receipt() != Some(true)
        || a.area == u8::MAX || b.area == u8::MAX
        || (plan.native_count==2 && a.area == b.area && a.position == b.position)
        || !a.position.into_iter().chain(b.position).all(f32::is_finite)
    {
        return false;
    }
    OWNER.with(|(last, active)| {
        if plan.attempt.get() <= *last {
            return false;
        }
        // Moving to a different native quest is positive evidence the old
        // attempt exited. Reload of the same quest still requires end() or
        // an observed village/lobby transition; loading/None is not evidence.
        if active.as_ref().is_some_and(|h| !completed_scene_exit(&h.plan, &scene)
            && !(plan.quest_id==crate::short_lane_trial::PAIR_TRIAL_QUEST
                 && h.plan.quest_id==plan.quest_id && h.admitted.iter().all(Option::is_some)
                 && h.actors.iter().all(Option::is_none) && h.late_peers.iter().all(Option::is_none))) {
            return false;
        }
        *last = plan.attempt.get();
        *active = Some(ActiveHunt {
            hunter_session:None,
            #[cfg(feature="source-main")] census_members26:[None;4],
            plan,
            admitted: [None, None],
            actors: [None, None],
            late_peers:[None;2],
            #[cfg(feature="source-main")] removed_body:[None,None],
            contact: core::array::from_fn(|_| ContactSlot::Vacant),
            motion_receipt: [None; 2],
            source_band: [None; 2],
            source_point: [None; 2],
            source_word: [None; 2],
            source_rng: None,
            source_clock:[Some(SourceClock::default());2],
            source_meter: [None; 2],
            tables: Default::default(),
            targets: Default::default(),
            receipts: Default::default(),
            live: [None; 2],
            flag_2726: [None; 2],
            supplemental: PairState::supplemental_goals(plan.layout),
        });
        true
    })
}

/// Call from the hunt owner's existing scene-update route. Do not treat a
/// transient missing scene snapshot as a return to the village.
pub fn observe_native_exit(retire: fn(u32)) -> bool {
    if !mhgu_sdk::service::on_game_thread() {
        return false;
    }
    if !OWNER.with(|(_, active)| active.is_some()) { return false; }
    let Some(scene) = Scene::current() else {
        return false;
    };
    let actors = OWNER.with(|(_, active)| {
        if completed_scene_exit(&active.as_ref()?.plan, &scene) {
            active.take().map(|hunt| (hunt.actors,hunt.late_peers,hunt.hunter_session,hunt.receipts))
        } else { None }
    });
    let Some((actors,late_peers,session,receipts)) = actors else { return false };
    #[cfg(not(feature="native43-team-probe"))]
    for r in receipts {settled::forget(r.damage_watch);}
    receipts::end_session(session);
    for actor in actors.into_iter().flatten().chain(late_peers.into_iter().flatten().map(|(_,a)|a)) {
        #[cfg(feature="source-main")] opening::flash_fx30::forget_actor(actor);
        retire(actor);
    }
    true
}

pub fn end(attempt: NonZeroU64) {
    let session=OWNER.with(|(_, active)| {
        if active.as_ref()?.plan.attempt!=attempt {return None;}
        active.take().map(|h|(h.hunter_session,h.receipts))
    });
    if let Some((session,rs))=session{
        #[cfg(not(feature="native43-team-probe"))]
        for r in rs {settled::forget(r.damage_watch);}
        receipts::end_session(session);
    }
}

pub unsafe extern "C" fn on_native_spawn(ctx: &mut MonsterContext<'_>) {
    admit_native_spawn(ctx, false);
}

fn admit_native_spawn(ctx: &mut MonsterContext<'_>, formal: bool) {
    let Some(plan) = OWNER.with(|(_, active)| active.as_ref().map(|h| h.plan)) else {
        return;
    };
    let id = ctx.spawn();
    if (!ctx.locally_owned() && !formal) || id.kind != GOLD || id.set_id == NEVER || !actual_scene(&plan) {
        return;
    }
    let area = ctx.character().area();
    let position = ctx.simulation_position();
    // On confirmed initial spawn only: do not choose the closest anchor or
    // assume QDL ordinal equals a native set ID. An ambiguous spawn is not bound.
    let matches = plan.anchors_in_qdl_order.map(|a| a.area == area && a.position == position);
    let slot = match (plan.native_count,matches) {
        (1,[true,true])|(2,[true,false])=>0,
        (2,[false,true])=>1,
        _=>return,
    };
    OWNER.with(|(_, active)| {
        let Some(h) = active.as_mut().filter(|h| h.plan.attempt == plan.attempt) else {
            return;
        };
        if h.admitted[slot].is_some()
            || h.actors.contains(&Some(ctx.actor_address()))
            || h.admitted.iter().flatten().any(|old| old.set_id == id.set_id)
            || h.late_peers.iter().flatten().any(|(old,a)|old.set_id==id.set_id || *a==ctx.actor_address())
            || h.actors.iter().flatten().count()+h.late_peers.iter().flatten().count()>=h.plan.native_count
        {
            return;
        }
        // Native Slay2 owns required objective counting. The optional
        // original extra-goal observer cannot veto this actor's AI identity.
        h.admitted[slot] = Some(id);
        h.actors[slot] = Some(ctx.actor_address());
        if ctx.locally_owned() {h.contact[slot] = ContactSlot::Ready(crate::native_motion::BodyContactState::default());} else {h.source_clock[slot]=None;}
        if formal && ctx.locally_owned() {
            // The two local quests use the fixed #55917 form-11 profile.
            // 816B159C initializes the meter and +2726. 8108CA1C calls the
            // vslot 693 publisher with the newly created actor's clear target bit.
            // Subsequent epochs advance in the formal source update.
            h.tables[slot].start_target_action();
            h.tables[slot].clear_target_and_publish(false);
            h.live[slot] = Some(LiveController{projected_814:projected_actor(ctx),..LiveController::BIRTH});
            h.flag_2726[slot] = Some((0, 0));
            h.source_meter[slot] = Some(MeterReceipt {
                sequence: 0,
                value: Some(crate::source_meter::SourceCombatMeter::ORDINARY_INIT),
                birth_epoch_only: true,mode8:None,
            });
        }
        if let Some(goals) = &mut h.supplemental {
            let _ = goals.observe_host_spawn(slot, id);
        }
    });
}

#[cfg(feature="source-main")]
#[inline(never)]
fn observe_late_peer(c:&MonsterContext<'_>)->bool{
    if c.locally_owned()||c.network_controller().is_none()||c.kind().0!=GOLD||c.actor_address()==0{return false}
    let Some(generation)=crate::pair_inputs::native_generation(c.spawn())else{return false};if generation==0{return false}
    let Some(plan)=OWNER.with(|(_,a)|a.as_ref().map(|h|h.plan))else{return false};if !actual_scene(&plan){return false}
    let spawn=c.spawn();let actor=c.actor_address();
    OWNER.with(|(_,active)|{let Some(h)=active.as_mut().filter(|h|h.plan.attempt==plan.attempt)else{return false};
        if h.admitted.iter().zip(h.actors).any(|(s,a)|*s==Some(spawn)&&a==Some(actor))||h.late_peers.contains(&Some((spawn,actor))){return true}
        // Reject identity/address conflicts. A reused set requires the native
        // destructor to retire the old address. Never assign a guessed QDL ordinal.
        if h.removed_body.iter().flatten().any(|d|d.spawn.set_id==spawn.set_id)||h.admitted.iter().zip(h.actors).any(|(s,a)|a.is_some()&&s.is_some_and(|v|v.set_id==spawn.set_id))||h.actors.contains(&Some(actor))||
           h.late_peers.iter().flatten().any(|(s,a)|s.set_id==spawn.set_id||*a==actor){return false}
        if h.actors.iter().flatten().count()+h.late_peers.iter().flatten().count()>=h.plan.native_count{return false}
        let Some(cell)=h.late_peers.iter_mut().find(|x|x.is_none())else{return false};*cell=Some((spawn,actor));true
    })
}

/// SDK destroy observer is global and runs on a retiring address. Match only
/// addresses backed by our confirmed spawn callback, without reading a retired
/// actor. The native destructor owns native collision removal. Keep the verified
/// birth in the quest ledger for settlement, but no further AI/hit dispatch may
/// use it even if the engine reuses the address.
pub fn detach_native_actor(actor: u32) -> bool {
    #[cfg(feature="source-main")] let mut retiring_food=None;
    #[cfg(not(feature="native43-team-probe"))]
    settled::forget_actor(actor);
    let detached=OWNER.with(|(_, active)| {
        if let Some(hunt)=active.as_mut(){if let Some(i)=hunt.late_peers.iter().position(|x|x.is_some_and(|(_,a)|a==actor)){#[cfg(feature="source-main")] if let Some((spawn,_))=hunt.late_peers[i]{peer_absent::late_destroy58(hunt,spawn,actor);}hunt.late_peers[i]=None;return true;}}
        if let Some(hunt) = active.as_mut()
            && let Some(index) = hunt.actors.iter().position(|a| *a == Some(actor))
        {
            #[cfg(feature="source-main")] peer_absent::on_destroy(hunt,index,actor);
            hunt.actors[index] = None;
            hunt.contact[index] = ContactSlot::Vacant;
            hunt.motion_receipt[index] = None;
            hunt.source_band[index] = None;
            hunt.source_point[index] = None;
            hunt.source_word[index] = None;
            hunt.source_clock[index]=None;
            hunt.source_meter[index] = None;
            hunt.tables[index] = Default::default();
            hunt.targets[index]=Default::default();
            hunt.receipts[index]=Default::default();
            #[cfg(feature="source-main")] { retiring_food=hunt.live[index].and_then(|l|l.opening.active_food()); }
            hunt.live[index] = None;
            hunt.flag_2726[index] = None;
            return true;
        }
        false
    });
    if detached {
        #[cfg(feature="source-main")] if let Some(food)=retiring_food{opening::bait32::release(food);}
        #[cfg(feature="source-main")] opening::flash_fx30::retire_actor(actor);
        crate::ds_sdk::lifecycle::destroy(actor);
        let session=OWNER.with(|(_,active)|{
            let h=active.as_mut()?;
            if h.actors.iter().all(Option::is_none)&&h.late_peers.iter().all(Option::is_none) {h.hunter_session.take()} else {None}
        });
        receipts::end_session(session);
    }
    detached
}

/// Formal quests start at a verified native birth. A second anchor joins
/// the same attempt. Never infer a new attempt from two retired addresses.
pub unsafe extern "C" fn formal_spawn(ctx: &mut MonsterContext<'_>) {
    use crate::short_lane_trial::{SOLO_QUEST, PAIR_TRIAL_QUEST};
    if !mhgu_sdk::service::on_game_thread()
        || ctx.spawn().kind != GOLD || ctx.spawn().set_id == NEVER || ctx.actor_address() == 0 {
        return;
    }
    let Some(scene) = Scene::current() else { return };
    let Scene::Quest(q) = &scene else { return };
    if !matches!(q.number(), SOLO_QUEST | PAIR_TRIAL_QUEST) { return; }
    let (last, current) = OWNER.with(|(last, active)| (*last, active.as_ref().map(|h| h.plan)));
    if current.is_some_and(|plan| !scene_matches(&plan, &scene)) { return }
    if current.is_none() {
        let Some(attempt) = last.checked_add(1).and_then(NonZeroU64::new) else { return };
        let plan = match q.number() {
            SOLO_QUEST => RegisteredHunt::retained_ruins_single(attempt),
            PAIR_TRIAL_QUEST => RegisteredHunt::official_ruins(PAIR_TRIAL_QUEST, attempt,
                ["b_m70em043_11a", "b_m70em043_11b"]),
            _ => return,
        };
        if (ctx.locally_owned() && !plan.anchors_in_qdl_order.iter().any(|a| a.area == ctx.character().area()
            && a.position == ctx.simulation_position())) || !arm(plan) { return }
    }
    admit_native_spawn(ctx, true);
    #[cfg(feature="source-main")] if !ctx.locally_owned()&&observed_attempt(ctx).is_none(){observe_late_peer(ctx);}
    if observed_attempt(ctx).is_some() {
        crate::ds_sdk::lifecycle::subscribe(receipts::on_lifecycle);
        #[cfg(feature="source-main")] crate::ds_sdk::lifecycle::subscribe(crate::world_net44::on_lifecycle);
        crate::ds_sdk::lifecycle::spawn(ctx);
        #[cfg(feature="source-main")] if !ctx.locally_owned() {receipts::start_peer(ctx);}
    }
}

const HOOKS: BehaviorHooks = BehaviorHooks {
    on_spawn: None,
    on_think: Some(on_native_source_update),
    on_event: Some(on_native_event),
    ..BehaviorHooks::EMPTY
};

unsafe extern "C" fn on_native_event(ctx: &mut MonsterContext<'_>, event: BehaviorEvent) {
    #[cfg(feature="source-main")] if let BehaviorEvent::PartThresholdCrossed{..}=event {opening::reject_hurt_wait(ctx);}
    if let BehaviorEvent::AreaChanged { from,to }=event {
        #[cfg(feature="source-main")] opening::flash_fx30::retire(ctx);
        #[cfg(feature="source-main")] opening::slain::area_changed(ctx);
        #[cfg(feature="source-main")] opening::invalidate(ctx,ctx.emc_table()<=1 && opening::flash_clear29(ctx)==Some(true) && receipts::retail_owned(ctx));
        // Leaving the active area or losing a clock sample must not prevent
        // invalidation. Never reset a live epoch to the birth epoch.
        let Some(attempt)=observed_attempt(ctx) else {return};
        let id=ctx.spawn();
        let actor=ctx.actor_address();
        OWNER.with(|(_,active)| {
            let Some(h)=active.as_mut().filter(|h|h.plan.attempt==attempt) else {return};
            let Some(i)=h.admitted.iter().zip(h.actors)
                .position(|(spawn,address)|*spawn==Some(id)&&address==Some(actor)) else {return};
            h.targets[i].reset();
            h.tables[i].clear_target_and_publish(false);
            h.receipts[i].invalidate();
            h.source_point[i]=None;
            h.source_band[i]=None;
            h.flag_2726[i]=None;
            if let Some(live)=h.live[i].as_mut() {live.last_entry=None;live.entry_pending=false;}
            if let Some(clock)=h.source_clock[i].as_mut() {
                clock.advanced_this_update=false;
                clock.remaining_scene_frames=0.;
            }
        });
        crate::ds_sdk::lifecycle::area(ctx,from,to);
        retire_admitted_contact(ctx);
    }
}

/// A complete compiler-produced entity and the native hook set that owns its
/// real action callback. Build this as a static in the final plugin.
pub struct GeneratedPair([MonsterEntity; 1], Option<&'static target_host::Hooks>, &'static action_batch::Inputs);

pub struct NativePairHooks(BehaviorHooks);

impl GeneratedPair {
    pub const fn new(
        mut entity: MonsterEntity,
        hooks: &'static NativePairHooks,
        target: &'static target_host::Hooks,
        inputs: &'static action_batch::Inputs,
        observer: extern "C" fn(&MonsterContext<'_>, &mut mhgu_sdk::monster::hit::HunterHit<'_>),
    ) -> Self {
        entity.hooks = Some(&hooks.0);
        entity.on_hunter_hit = Some(observer);
        entity.emc_query = Some(crate::emc_target::QUERY);
        Self([entity],Some(target),inputs)
    }

    #[cfg(feature="native43")]
    pub const fn native43(mut entity:MonsterEntity,hooks:&'static NativePairHooks,
        target:Option<&'static target_host::Hooks>,
        query:mhgu_sdk::monster::behavior::EmcQueryFn,
        observer:extern "C" fn(&MonsterContext<'_>,&mut mhgu_sdk::monster::hit::HunterHit<'_>))->Self {
        entity.hooks=Some(&hooks.0);
        entity.on_hunter_hit=Some(observer);
        entity.on_damage_credit=Some(receipts::credit_damage);
        #[cfg(feature="source-main")] {entity.ailments=Some(&opening::REACTIONS29);}
        #[cfg(feature="native43-team-probe")]
        {entity.on_damage_queued=Some(team_damage_queued);}
        entity.emc_query=Some(query);
        #[cfg(feature="source-main")] let service=&action_batch::NATURAL;
        #[cfg(not(feature="source-main"))] let service=&action_batch::FIXED;
        Self([entity],target,service)
    }

    pub fn dispatch(&self,ctx:&mut MonsterContext<'_>,action:ActionId) {
        #[cfg(feature="source-main")] if opening::slain::tick(ctx,action){return}
        #[cfg(feature="source-main")] let entry=opening::entry_witness(ctx,action);
        #[cfg(feature="source-main")] {
            opening::observe_entry(ctx,action);
            if opening::tick(ctx,action) || opening::step_simple(ctx,action) {
                opening::finish_entry(ctx,entry);return;
            }
        }
        // The formal native43 path must not bypass original v666 by using the fixed diagnostic reader.
        #[cfg(feature="source-main")] let inputs=self.2;
        #[cfg(not(feature="source-main"))] let inputs=if action.group==3 && crate::pair_inputs::family(action.slot)==Some(crate::pair_inputs::Family::Motion) {
            &action_batch::FIXED
        } else {self.2};
        action_batch::tick(ctx,action,inputs);
        #[cfg(feature="source-main")] {
            opening::finish_entry(ctx,entry);opening::observe_dispatched(ctx,action);
        }
    }

    /// # Safety
    /// text must be Forge's live GU 1.4 ARM text address for this callback.
    pub unsafe fn attach_target(&self,ctx:&MonsterContext<'_>,text:u32)->bool {
        if !predation::compatible(self.0[0].species) {return false;}
        let attached=match self.1 {
            Some(hooks)=>unsafe {target_host::attach(ctx,hooks,text)},
            None=>unsafe {target_host::attach_retail(ctx,text)},
        };
        // The native retail path now binds its incoming damage stream before
        // outgoing session/watch readiness. Source hook path keeps its
        // original attach-before-birth ordering.
        #[cfg(not(feature="native43-team-probe"))]
        if attached && self.1.is_some() {settled::birth(ctx);}
        attached
    }

    /// The generator uses this around its real action tick, not a synthetic
    /// clock. Other action scheduling still belongs to the original EMC.
    pub const fn hooks_with_motion_tick(
        spawn: unsafe extern "C" fn(&mut MonsterContext<'_>),
        tick: unsafe extern "C" fn(&mut MonsterContext<'_>, ActionId),
    ) -> NativePairHooks {
        NativePairHooks(BehaviorHooks {
            on_spawn: Some(spawn),
            on_action_tick: Some(tick),
            ..HOOKS
        })
    }

    /// Explicit offline opening candidate. Never advertises combat_inputs_ready;
    /// it uses the actual native43 entity, callbacks and Commands registration.
    #[cfg(feature="source-main")]
    pub fn opening_definition(&'static self,destroy:extern "C" fn(u32))->Result<MonsterDefinition,RegisterError>{
        let [e]=&self.0;let kind=MonsterKind(GOLD);
        if e.species.id!=kind || !predation::compatible(e.species) || e.emc.is_some() ||
            e.emc_query.is_none() || e.on_hunter_hit.is_none() || e.on_damage_credit.is_none() ||
            !e.hooks.is_some_and(|h|h.on_spawn.is_some() && h.on_think.is_some() && h.on_event.is_some() && h.on_action_tick.is_some()){
            return Err(RegisterError::InvalidEntity(kind));
        }
        Ok(MonsterDefinition{entities:&self.0,on_destroy:Some(destroy)})
    }
    /// Use the team service, with the spawn, area change, and destroy hooks
    /// bound together. A partial compiled table cannot become a candidate.
    pub fn definition(&'static self, destroy: extern "C" fn(u32)) -> Result<MonsterDefinition, RegisterError> {
        let [entity] = &self.0;
        let kind = MonsterKind(GOLD);
        if cfg!(feature="native43-team-probe") || !crate::pair_inputs::combat_inputs_ready()
            || !predation::compatible(entity.species)
            || entity.species.id != kind
            // Native43 loads the compiled EMC from Commands, not an overlay.
            || self.1.is_none()
            || (entity.emc.is_none() && entity.on_damage_credit.is_none())
            || entity.emc_query.is_none() || entity.on_hunter_hit.is_none()
            || !entity.hooks.is_some_and(|h| {
                h.on_spawn.is_some() && h.on_event.is_some() && h.on_action_tick.is_some()
            })
        {
            return Err(RegisterError::InvalidEntity(kind));
        }
        Ok(MonsterDefinition {
            entities: &self.0,
            on_destroy: Some(destroy),
        })
    }
}

/// Must be called by the confirmed slay settlement provider, not a death tick.
pub fn slay(attempt: NonZeroU64, id: MonsterSpawn) -> bool {
    let Some(plan) = OWNER.with(|(_, active)| active.as_ref().map(|h| h.plan)) else {
        return false;
    };
    if plan.attempt != attempt || !actual_scene(&plan) {
        return false;
    }
    OWNER.with(|(_, active)| {
        let Some(h) = active.as_mut().filter(|h| h.plan.attempt == attempt) else {
            return false;
        };
        h.admitted.contains(&Some(id))
            && h.supplemental.as_mut().is_some_and(|goals| goals.observe_committed_slay(id))
    })
}

pub fn admitted(attempt: NonZeroU64) -> Option<[Option<MonsterSpawn>; 2]> {
    OWNER.with(|(_, active)| active.as_ref().filter(|h| h.plan.attempt == attempt).map(|h| h.admitted))
}

/// Call only from the real successful 0x8004 quest objective provider.
/// This is not a damage meter or an approximation based on HP.
pub fn damage_success(attempt: NonZeroU64, id: MonsterSpawn, target: u16) {
    let Some(plan) = OWNER.with(|(_, active)| active.as_ref().map(|h| h.plan)) else {
        return;
    };
    if plan.attempt != attempt || !actual_scene(&plan) {
        return;
    }
    OWNER.with(|(_, active)| {
        if let Some(h) = active.as_mut().filter(|h| h.plan.attempt == attempt) {
            if h.admitted.contains(&Some(id)) {
                if let Some(goals) = &mut h.supplemental {
                    goals.observe_native_damage_success(id, target);
                }
            }
        }
    });
}

pub fn outcome(attempt: NonZeroU64) -> Option<(bool, [bool; 2])> {
    OWNER.with(|(_, active)| {
        active.as_ref().filter(|h| h.plan.attempt == attempt)
            .and_then(|h| h.supplemental.as_ref())
            .map(|goals| (goals.complete(), goals.subgoal_conditions()))
    })
}

/// Both positively admitted actors use this independently for actual queries.
pub fn owns_spawn(ctx: &MonsterContext<'_>) -> bool {
    ctx.in_active_area() && ctx.health().0 > 0 && admitted_attempt(ctx).is_some()
}

/// Real task and native instance; allows retiring a contact after HP reached zero.
pub fn admitted_attempt(ctx: &MonsterContext<'_>) -> Option<NonZeroU64> {
    observed_attempt(ctx).filter(|_|ctx.locally_owned() && with_observed_slot(ctx,|h,i|h.live[i].is_some()).unwrap_or(false))
}

#[cfg(feature="source-main")]
pub fn observe_peer_frame(ctx:&MonsterContext<'_>){if !ctx.locally_owned()&&observed_attempt(ctx).is_some(){crate::ds_sdk::lifecycle::frame(ctx,ctx.current_action());crate::world_net44::depart_owner52(ctx);}}
/// Retry only a true, living peer identity. No local control or source
/// selection is admitted by this receipt-only route.
#[cfg(feature="source-main")]
#[inline(never)]
pub fn retry_peer_receipts(ctx:&MonsterContext<'_>)->bool{receipts::start_peer(ctx)}

pub fn observed_attempt(ctx:&MonsterContext<'_>)->Option<NonZeroU64> {
    if !mhgu_sdk::service::on_game_thread() || ctx.kind().0 != GOLD {
        return None;
    }
    let id = ctx.spawn();
    let actor = ctx.actor_address();
    let plan = OWNER.with(|(_, active)| active.as_ref()
        .filter(|h| h.admitted.iter().zip(h.actors).any(|(admitted, address)|
            *admitted == Some(id) && address == Some(actor))||h.late_peers.contains(&Some((id,actor))))
        .map(|h| h.plan))?;
    actual_scene(&plan).then_some(plan.attempt)
}

enum ContactSlot {
    Vacant,
    Ready(crate::native_motion::BodyContactState),
    InCallback,
}

/// The already admitted, actual spawn owns its hit handle. Do not hold OWNER
/// while calling the motion/attack SDK: both paths read admission and native
/// dispatch can re-enter an action callback.
fn with_body_contact<R>(
    ctx: &mut MonsterContext<'_>,
    f: impl FnOnce(&mut MonsterContext<'_>, &mut crate::native_motion::BodyContactState) -> R,
) -> Option<R> {
    let attempt = admitted_attempt(ctx)?;
    let id = ctx.spawn();
    let actor = ctx.actor_address();
    let (index, mut contact) = OWNER.with(|(_, active)| {
        let hunt = active.as_mut().filter(|hunt| hunt.plan.attempt == attempt)?;
        let i = hunt.admitted.iter().zip(hunt.actors)
            .position(|(spawn, address)| *spawn == Some(id) && address == Some(actor))?;
        match &mut hunt.contact[i] {
            ContactSlot::Ready(contact) => {
                let owned = core::mem::take(contact);
                hunt.contact[i] = ContactSlot::InCallback;
                Some((i, owned))
            }
            ContactSlot::Vacant | ContactSlot::InCallback => None,
        }
    })?;
    let result = f(ctx, &mut contact);
    OWNER.with(|(_, active)| {
        if let Some(hunt) = active.as_mut().filter(|hunt| hunt.plan.attempt == attempt)
            && hunt.admitted[index] == Some(id)
            && hunt.actors[index] == Some(actor)
            && matches!(hunt.contact[index], ContactSlot::InCallback)
        {
            hunt.contact[index] = ContactSlot::Ready(contact);
        }
    });
    Some(result)
}

/// Call from the generated action's real callback, not the spawn event. The
/// motion executor still requires both compiled main states, a bound action,
/// live target context and the verified time base supplied by that producer.
pub fn tick_admitted_action<'a>(
    ctx: &mut MonsterContext<'_>,
    action: ActionId,
    clock: impl FnOnce(&MonsterContext<'_>, crate::native_motion::Binding)
        -> Option<crate::native_motion::MotionClock<'a>>,
    registered_body_row: Option<crate::native_motion::BodyAttackBinding>,
    committed_source_run: Option<crate::native_motion::M10RunAdmission>,
) -> bool {
    with_body_contact(ctx, |ctx, contact| {
        crate::native_motion::tick_with_body_contact(ctx, action, clock, registered_body_row, committed_source_run, contact)
    }).unwrap_or(false)
}

/// Original same-species 3:32, with genuine motion and SDT ownership.
pub fn tick_admitted_m21<'a>(
    ctx:&mut MonsterContext<'_>, action:ActionId, clock:crate::native_motion::MotionClock<'a>,
    source:crate::native_motion::M21Admission,
)->crate::native_motion::M20Exit {
    with_body_contact(ctx,|ctx,contact|crate::native_motion::tick_m21(ctx,action,clock,source,contact))
        .unwrap_or(crate::native_motion::M20Exit::AwaitOwner)
}

/// M20's shared source clock, hit allocation and verified exits. The owner
/// still supplies the original recovery request; this callback never rerolls.
pub fn tick_admitted_m20<'a>(
    ctx:&mut MonsterContext<'_>, action:ActionId, clock:crate::native_motion::MotionClock<'a>,
    source:crate::native_motion::M20Admission,
)->crate::native_motion::M20Exit {
    let Some(binding)=crate::native_motion::resolved_binding(action) else {
        return crate::native_motion::M20Exit::AwaitOwner;
    };
    with_body_contact(ctx,|ctx,contact|
        crate::native_motion::tick_m20(ctx,action,binding,clock,source,contact)
    ).unwrap_or(crate::native_motion::M20Exit::AwaitOwner)
}

/// Continue the same authored 3:56 through its M58 and M57 bindings.
pub fn tick_admitted_m57_path<'a>(
    ctx:&mut MonsterContext<'_>,action:ActionId,clock:crate::native_motion::MotionClock<'a>,
    source:crate::native_motion::M57Admission,
)->crate::native_motion::M20Exit {
    let Some(binding)=crate::native_motion::resolved_binding(action) else {
        return crate::native_motion::M20Exit::AwaitOwner;
    };
    with_body_contact(ctx,|ctx,state|
        crate::native_motion::tick_m57_path(ctx,action,binding,clock,source,state)
    ).unwrap_or(crate::native_motion::M20Exit::AwaitOwner)
}

/// Consume a real action-interrupt or despawn callback before admissions are
/// cleared. The native collision handle never crosses to the paired actor.
pub fn retire_admitted_contact(ctx: &mut MonsterContext<'_>) {
    let _ = with_body_contact(ctx, |ctx, contact| {
        #[cfg(feature="source-main")] contact.world.detach(ctx);
        crate::native_motion::cancel_body_contact(ctx, contact);
    });
}

pub fn mounted_trial_pair(plan:&RegisteredHunt)->bool{
    plan.quest_id==crate::short_lane_trial::PAIR_TRIAL_QUEST
        && read_presented_slay_two(plan)==Some(true)
}

// Common 1:5 / 1:6 native action callback adapter using the same spawn lease
// as body contacts, directional admission, and original completion receipts.
pub fn drive_source_turn(
    ctx:&mut MonsterContext<'_>, action:ActionId, mut source:crate::native_motion::SourceTurnAdmission,
)->crate::native_motion::M20Exit {
    let Some(epoch)=source_clock_epoch(ctx) else{return crate::native_motion::M20Exit::AwaitOwner;};
    source.logic_update=epoch;
    with_body_contact(ctx,|ctx, owner|crate::native_motion::tick_source_turn(ctx,action,source,owner))
        .unwrap_or(crate::native_motion::M20Exit::AwaitOwner)
}

/// Keep the original table cursor and prove live same-owner meter values
/// before invoking the ordinary recovery handoff. No fake base branch.
pub fn drive_turn_recovery(
    ctx:&mut MonsterContext<'_>,action:ActionId,source:crate::native_motion::TurnRecoveryInput,
)->crate::native_motion::M20Exit {
    let Some(epoch)=source_clock_epoch(ctx) else {return crate::native_motion::M20Exit::AwaitOwner;};
    if source.selector_reset {
        // Always retire an interrupted turn, including a changed rage state.
        return with_body_contact(ctx,|ctx,owner|
            crate::native_motion::tick_turn_recovery(ctx,action,owner,source,epoch))
            .unwrap_or(crate::native_motion::M20Exit::AwaitOwner);
    }
    if !with_controller(ctx,|h,i,tick|{
        let Some(live)=h.live[i] else {return false};
        live_source_meter(h,i,tick)==Some(source.meter)
            && !h.receipts[i].damage_unknown && source.still_enraged==(live.rage.flag_2726()!=0)
            && Some(source.rage_timer)==live.rage.remaining_exact()
            && Some(source.pending_rage)==live.rage.pending_exact27()
            && Some(source.mode_flags&4!=0)==h.tables[i].known_bit4()
    }).unwrap_or(false) {
        return crate::native_motion::M20Exit::AwaitOwner;
    }
    with_body_contact(ctx,|ctx,owner|crate::native_motion::tick_turn_recovery(ctx,action,owner,source,epoch))
        .unwrap_or(crate::native_motion::M20Exit::AwaitOwner)
}

/// Trial-only action path for the exact compiled source leaf10; no selector or
/// release registration is synthesized for it.
pub fn drive_compiled_m21_leaf(
    ctx:&mut MonsterContext<'_>,action:ActionId,clock:crate::native_motion::MotionClock<'_>,
    source:crate::native_motion::M21Admission,image:crate::native_motion::M21LeafImage,
)->crate::native_motion::M20Exit {
    with_body_contact(ctx,|ctx,owner|crate::native_motion::tick_compiled_m21_leaf(ctx,action,clock,source,image,owner))
        .unwrap_or(crate::native_motion::M20Exit::AwaitOwner)
}

#[derive(Clone,Copy,Default)]
struct SourceClock {
    epoch:u64,
    remaining_scene_frames:f32,
    advanced_this_update:bool,
}

fn with_source_clock<R>(
    ctx:&MonsterContext<'_>, f:impl FnOnce(&mut Option<SourceClock>)->R,
)->Option<R> {
    if !ctx.locally_owned() || !owns_spawn(ctx) {return None;}
    let actor=ctx.actor_address();
    let spawn=ctx.spawn();
    OWNER.with(|(_,active)|{
        let active=active.as_mut()?;
        let i=active.admitted.iter().zip(active.actors).position(|(s,a)|*s==Some(spawn)&&a==Some(actor))?;
        Some(f(&mut active.source_clock[i]))
    })
}

/// CommonLarge has no verified native hold producer. Suppress only the known
/// source front/hold/escape lane; all other sourced motions and selector
/// tickets continue through the original dispatcher.
#[cfg(feature="common-large")]
pub fn common_unavailable_hold_action(a:ActionId)->bool{
    matches!(crate::native_motion::source_key(a),Some((3,6..=8|76..=78)))
}

/// Session-scoped actual root residency for the current source-resource lane.
/// On CommonLarge this is only the eight owned core entries, not the optional
/// donor hold/tail resources. It is not a hunter qualification or sever receipt.
pub fn source_uses_native_predation_front(action:ActionId)->bool{
    matches!(crate::native_motion::source_key(action),Some((3,6|76)))
}
pub fn source_root_receipt(ctx:&MonsterContext<'_>)->Option<core::num::NonZeroU32>{
    with_admitted_controller(ctx,|h,i,_|h.live[i]?.resource_root).flatten()
}
/// Once per actual second of source callback time; do not open the ARC
/// every rendered frame or retry a verified file mismatch.
#[cfg(feature="source-main")]
pub fn root_poll_due(c:&MonsterContext<'_>)->bool{
    owns_spawn(c)&&source_clock_advanced(c)&&source_clock_epoch(c).is_some_and(|t|t%30==0)
        && with_controller(c,|h,i,_|h.live[i].is_some_and(|l|l.resource_root.is_none()||!l.opening.mount_tried)).unwrap_or(false)
}
/// A transient outgoing FNH1/FHL1 issue must not permanently lose the native
/// target attachment at birth. Scope and time are the same admitted actor and
/// original source clock as the mount poll. The strict birth stream remains
/// independent; retrying here never creates a later incoming baseline.
#[cfg(feature="source-main")]
#[inline(never)]
pub fn target_poll_due(c:&MonsterContext<'_>)->bool{
    owns_spawn(c)&&source_clock_advanced(c)&&source_clock_epoch(c).is_some_and(|t|t%30==0)
        && with_controller(c,|h,i,_|h.live[i].is_some()&&h.targets[i].retail_reader().is_none()).unwrap_or(false)
}
pub fn record_source_root_receipt(ctx:&MonsterContext<'_>,receipt:core::num::NonZeroU32)->bool{
    with_admitted_controller(ctx,|h,i,_|h.live[i].as_mut().is_some_and(|v|{
        *v.resource_root.get_or_insert(receipt)==receipt
    })).unwrap_or(false)
}

/// Committed source-clock time, excluding whole pending ticks not yet executed.
#[cfg(feature="source-main")]
pub fn source_native_clock(ctx:&MonsterContext<'_>)->Option<(u32,f32)>{
    with_source_clock(ctx,|slot|{let c=slot.as_ref()?;let n=u32::try_from(c.epoch).ok()?;
        (n<8_388_608 && c.remaining_scene_frames.is_finite() && (0. ..16_777_216.).contains(&c.remaining_scene_frames)).then_some((n,2.*n as f32+c.remaining_scene_frames%2.))}).flatten()
}
pub fn source_clock_epoch(ctx:&MonsterContext<'_>)->Option<u64> {
    with_source_clock(ctx,|clock|clock.map(|clock|clock.epoch)).flatten()
}

pub(crate) fn source_clock_advanced(ctx:&MonsterContext<'_>)->bool {
    with_source_clock(ctx,|clock|clock.is_some_and(|c|c.advanced_this_update)).unwrap_or(false)
}

// SDK runtime calls on_think once per enabled simulation update, in the
// game-thread enemy_update hook before the plugin's action callback. Use the
// same unscaled SDK scene clock as team's Voljang timers. Tailor only the
// phase conversion: Frontier has one source logic update per two 60 Hz frames,
// as documented in mhfz-sdk combat/motion timing.
unsafe extern "C" fn on_native_source_update(ctx:&mut MonsterContext<'_>)->mhgu_sdk::monster::ActionDecision {
    if !ctx.locally_owned(){
        if observed_attempt(ctx).is_some(){crate::ds_sdk::lifecycle::frame(ctx,ctx.current_action());}
        return mhgu_sdk::monster::ActionDecision::Native;
    }
    #[cfg(not(feature="native43-team-probe"))]
    if ctx.health().0!=0 {settled::drain(ctx);} else {settled::forget_actor(ctx.actor_address());}
    if ctx.health().0==0 {
        #[cfg(feature="source-main")] opening::release_food_before_retire(ctx);
        #[cfg(feature="source-main")] opening::flash_fx30::retire(ctx);
        if observed_attempt(ctx).is_some() {crate::ds_sdk::lifecycle::frame(ctx,ctx.current_action());}
        receipts::retire(ctx);
        retire_admitted_contact(ctx);
        return mhgu_sdk::monster::ActionDecision::Native;
    }
    #[cfg(feature="source-main")] opening::slain::observed_living(ctx);
    #[cfg(feature="source-main")] {
        let flash=opening::flash_clear29(ctx);
        let accepted_flash=opening::observe_flash30(ctx);
        let reaction=opening::live_physical29(ctx)||opening::live_timed35(ctx);
        if (flash==Some(false)&&!accepted_flash) || (ctx.emc_table()>1 && !reaction) {
            // Positive flash is a real native field, even if the empty flash
            // event table fell back to main0. Its original duration remains
            // unresolved, so do not reset the unknown source timer to zero.
            opening::invalidate(ctx,false);
        }
        if reaction || ctx.emc_table()>1 || (flash==Some(false)&&!accepted_flash) {
            // On an accepted ordinary physical reaction the action scope has
            // already been cleared by 755B4; do not revoke known B62 again.
            // Cancel attached hits, not independent world objects.
            with_body_contact(ctx,|c,owner|crate::native_motion::cancel_body_contact(c,owner));
        }
        if ctx.emc_table()<=1 {opening::observe_status(ctx);}
    }
    let frames=ctx.character().scene_frames();
    with_source_clock(ctx,|slot|{
        let Some(clock)=slot.as_mut() else {return;};
        clock.advanced_this_update=false;
        // Each real engine callback may commit at most one source prelude.
        // Retain other elapsed source ticks for subsequent actual callbacks:
        // executing several decisions against one unchanged motion receipt
        // would corrupt the original action/prelude interleave.
        // A paused or invalid sample consumes no previously queued tick.
        // It cannot invalidate the clock or claim an unobserved prelude.
        if !frames.is_finite() || frames<=0. {return;}
        let pending=clock.remaining_scene_frames+frames;
        if !pending.is_finite() || pending>=16_777_216. {return;}
        clock.remaining_scene_frames=pending;
        if clock.remaining_scene_frames>=2. {
            let Some(epoch)=clock.epoch.checked_add(1) else {return;};
            clock.epoch=epoch;
            clock.advanced_this_update=true;
            clock.remaining_scene_frames-=2.;
        }
    });
    #[cfg(feature="source-main")] opening::tick_flash30(ctx);
    #[cfg(feature="source-main")] opening::flash_fx30::step(ctx);
    if observed_attempt(ctx).is_some() {
        receipts::observe(ctx);
        crate::ds_sdk::lifecycle::frame(ctx,ctx.current_action());
    }
    advance_controller(ctx);
    // Retail phases can start and finish between source ticks.
    receipts::update_targeting(ctx,frames);
    target_host::observe_predation(ctx);
    target_host::refresh_target(ctx);
    target_host::resume_retail_return(ctx);
    if source_clock_advanced(ctx) {target_host::update(ctx);}
    #[cfg(feature="source-main")]
    if source_clock_advanced(ctx) && let Some(rows)=opening::verified_rows(ctx) {
        with_body_contact(ctx,|ctx,owner|owner.world.world_step(ctx,rows,&crate::world_contact::Providers{source_material:Some(crate::native_motion::field_material20),special:None}));
    }
    let epoch=source_clock_epoch(ctx);
    with_body_contact(ctx,|ctx,owner|{
        crate::native_motion::retire_turn_on_action_change(ctx,owner);
        if let Some(epoch)=epoch {crate::native_motion::step_turn_recovery(ctx,owner,epoch);}
    });
    mhgu_sdk::monster::ActionDecision::Native
}

/// Existing #11954851 one-actor fixture only: real source owner and MSD1 from
/// exact birth. Its private idle/terminal markers do not represent Frontier
/// actions and therefore cannot incur an unknown private move charge.
#[cfg(not(feature="native43-team-probe"))]
pub fn admit_source_leaf10(ctx:&mut MonsterContext<'_>)->bool {
    if !ctx.locally_owned() || ctx.in_battle() || ctx.health().0==0 {return false;}
    let hp=ctx.health(); if hp.0!=hp.1 {return false;}
    let expected=OWNER.with(|(_,a)|a.as_ref().is_some_and(|h|h.plan.native_count==1 && h.plan.quest_id==crate::short_lane_trial::SOLO_QUEST));
    if !expected{return false;}
    admit_native_spawn(ctx,true);
    let Some(key)=with_admitted_controller(ctx,|h,i,n|{
        if n!=0{return None;}let live=h.live[i].as_mut()?; if live.leaf10{return None;}
        live.leaf10=true;
        Some(pending::Instance{quest:u32::try_from(h.plan.attempt.get()).ok()?,epoch:u32::try_from(crate::pair_inputs::native_generation(ctx.spawn())?).ok()?,address:ctx.actor_address()})
    }).flatten() else{return false;};
    if !receipts::bind(ctx,key){return false;}
    // This variant consumes real single-hit settlement. Never start it late
    // or reuse the pre-service preview's assumptions about untouched health.
    settled::birth(ctx)
}
#[cfg(not(feature="native43-team-probe"))]
#[derive(Clone,Copy,PartialEq,Eq)]
pub enum LeafDamageState{Verified,Pending(u64),Lost}
#[cfg(not(feature="native43-team-probe"))]
pub fn leaf10_damage_state(ctx:&MonsterContext<'_>)->LeafDamageState {
    if !receipts::retail_owned(ctx){return LeafDamageState::Lost;}
    let (hp,maximum)=ctx.health();
    with_controller(ctx,|h,i,n|{
        let r=&h.receipts[i];
        if !h.live[i].is_some_and(|c|c.leaf10&&c.epoch==n) || r.damage_unknown ||
            r.damage_watch.is_none() || !r.damage_watch_attempted || hp==0{return LeafDamageState::Lost;}
        match r.settled_hp{
            Some((p,m)) if (p,m)==(hp,maximum)=>LeafDamageState::Verified,
            Some((p,m)) if m==maximum && p>hp=>LeafDamageState::Pending(n),
            _=>LeafDamageState::Lost,
        }
    }).unwrap_or(LeafDamageState::Lost)
}
#[cfg(not(feature="native43-team-probe"))]
pub fn leaf10_recovery(ctx:&MonsterContext<'_>, action:ActionId)->Option<(bool,i16,bool,u8,crate::source_meter::SourceCombatMeter)> {
    if !receipts::retail_owned(ctx) || ctx.current_action()!=action{return None;}
    with_controller(ctx,|h,i,n|{
        let live=h.live[i]?;if !live.leaf10 || live.epoch!=n || h.plan.native_count!=1 {return None;}
        if action==ActionId::new(3,232) && live.paid_action!=Some((action,ctx.action_seed(),ctx.emc_position())){return None;}
        let rage=live.rage;Some((rage.flag_2726()!=0,rage.remaining_exact()?,rage.pending_exact27()?,live.flags|if h.tables[i].known_bit4()?{4}else{0},live_source_meter(h,i,n)?))
    }).flatten()
}

/// Deliberately limited caller for a separately built original Leaf10
/// fixture. Keep release GeneratedPair registration gated.
pub const fn isolated_source_hooks(
    spawn:unsafe extern "C" fn(&mut MonsterContext<'_>),
    tick:unsafe extern "C" fn(&mut MonsterContext<'_>,ActionId),
)->BehaviorHooks {
    BehaviorHooks{on_spawn:Some(spawn),on_action_tick:Some(tick),..HOOKS}
}

pub fn drive_twin_slash_contacts(
    ctx:&mut MonsterContext<'_>,action:ActionId,source:(u8,u8),speed:f32,
    body:crate::native_motion::BodyAttackBinding,
)->bool {
    with_body_contact(ctx,|ctx,owner|crate::native_motion::tick_twin_slash_contacts(ctx,action,source,speed,body,owner))
        .unwrap_or(false)
}

pub fn drive_twin_slash(
    ctx:&mut MonsterContext<'_>,action:ActionId,source:(u8,u8),
    point:crate::directional::HunterPointReceipt,clock:crate::native_motion::MeleePlayback<'_>,
    body:crate::native_motion::BodyAttackBinding,
)->crate::native_motion::M20Exit {
    with_body_contact(ctx,|ctx,owner|crate::native_motion::tick_twin_slash(ctx,action,source,point,clock,body,owner))
        .unwrap_or(crate::native_motion::M20Exit::AwaitOwner)
}

pub fn drive_source_branch(
    ctx:&mut MonsterContext<'_>,action:ActionId,source:(u8,u8),
    input:crate::directional::CommittedDirection,source_idle_music_mode:u8,
    rows:&[crate::directional::NativeBranchRow],
)->crate::native_motion::M20Exit {
    with_body_contact(ctx,|ctx,owner|crate::native_motion::tick_source_branch(ctx,action,source,
          input,source_idle_music_mode,rows,owner)).unwrap_or(crate::native_motion::M20Exit::AwaitOwner)
}

pub fn accept_derived_point(
    ctx:&mut MonsterContext<'_>,action:ActionId,
)->Option<crate::directional::HunterPointReceipt> {
    with_body_contact(ctx,|ctx,owner|crate::native_motion::take_source_branch_point(ctx,action,owner)).flatten()
}

pub fn drive_source_side_step(
    ctx:&mut MonsterContext<'_>,action:ActionId,source:(u8,u8),clock:crate::native_motion::MeleePlayback<'_>,
)->crate::native_motion::M20Exit {
    with_body_contact(ctx,|ctx,owner|crate::native_motion::tick_source_side_step(ctx,action,source,clock,owner))
        .unwrap_or(crate::native_motion::M20Exit::AwaitOwner)
}

pub fn drive_range_family(
    ctx:&mut MonsterContext<'_>,action:ActionId,source:(u8,u8),
    clock:crate::native_motion::MotionClock<'_>,mut input:crate::native_motion::RangeAdmission,
)->crate::native_motion::RangeReceipt {
    input.original_recovery_inhibited=receipts::inhibition(ctx,input.original_recovery_inhibited);
    with_body_contact(ctx,|ctx,owner|crate::native_motion::tick_range_family(ctx,action,source,clock,input,owner))
        .unwrap_or(crate::native_motion::RangeReceipt::Held)
}

/// In leaves 11/22 the next EMC instruction is another request, not
/// a child of the 1:18 controller. Preserve B24 across its native turns.
fn remember_range_continuation(ctx:&MonsterContext<'_>, parent:ActionId,
    point:crate::directional::HunterPointReceipt) {
    let next=(|| {
        let action=ctx.next_emc_action()?;
        let binding=crate::native_motion::resolved_binding(action)?;
        if !matches!(binding.source,(3,33|54)) {return None;}
        let (table,slot,pc)=ctx.emc_position()?;
        Some(RangeContinuation{parent,action,cursor:(table,slot,pc.checked_add(3)?),point})
    })();
    with_band(ctx,|band|if let Some(s)=band {s.continuation=next;});
}

/// 816ABB6C writes the zero-based 0x83 result to +A1A. A new selection
/// replaces the continuation. +AB3 must come from the same source update.
pub fn drive_compiled_range_branch(
    ctx:&mut MonsterContext<'_>,action:ActionId,mut input:crate::directional::CommittedDirection,
    mode_a78:u8, recovery_inhibited:Option<bool>,
)->crate::native_motion::M20Exit {
    use crate::native_motion::{self, M20Exit::AwaitOwner, LeafRangeBranchState};
    use crate::directional::NativeBranchRow;
    let Some(binding)=native_motion::resolved_binding(action) else {return AwaitOwner};
    let start=match binding.source {(3,33)=>62,(3,54)=>65,(3,82)=>83,_=>return AwaitOwner};
    let Some(selected_band)=source_selected_band(ctx) else {return AwaitOwner};
    // Each 0x05 request has its own real B24 commit, including after 1:0 or more
    // than one native subaction. Do not invent a next-PC continuation across a turn.
    let direct = {
        #[cfg(feature="source-main")] {opening::direct_source_site(ctx,action)}
        #[cfg(not(feature="source-main"))] {false}
    };
    if !direct {
       let Some(next)=with_band(ctx,|v|v.as_ref()?.continuation).flatten() else{return AwaitOwner};
       if next.action!=action || Some(next.cursor)!=ctx.emc_position(){return AwaitOwner}
       if ctx.entering_action(){
          let Some(point)=next.point.inherit_accepted(ctx,next.parent,action)else{return AwaitOwner};
          input.point=point;
       }
    }
    if crate::directional::committed_bearing(ctx,input.point).is_none(){return AwaitOwner}
    let mut rows=[NativeBranchRow{source:(0,0),destination:ActionId::new(0,0)};3];
    for (i,row) in rows.iter_mut().enumerate() {
        let key=(3,start+i as u8);
        let Some(&(slot,_,_))=crate::pair_inputs::ACTIONS.iter().find(|(_,src,_)|*src==key)
            else {return AwaitOwner};
        *row=NativeBranchRow{source:key,destination:ActionId::new(3,slot)};
    }
    let phase=receipts::inhibition(ctx,recovery_inhibited).map(|recovery_inhibited|LeafRangeBranchState{selected_band,recovery_inhibited});
    let result=with_body_contact(ctx,|ctx,owner|native_motion::tick_leaf_range_branch(
        ctx,action,binding.source,input,mode_a78,phase,&rows,owner)).unwrap_or(AwaitOwner);
    if matches!(result,native_motion::M20Exit::AwaitDerivative(_)) {
        with_band(ctx,|v|if let Some(s)=v {s.continuation=None;});
    }
    result
}

/// Real binding dispatch for the movement-only destinations reachable from
/// original 1:18. Decisions come from 0x83/B24/source seed; entries here are
/// only the team compiler's registered private action numbers.
pub fn drive_leaf12_direction(
    ctx:&mut MonsterContext<'_>,action:ActionId,source:crate::directional::CommittedDirection,
    mode_a78:u8,
)->crate::native_motion::M20Exit {
    let Some(binding)=crate::native_motion::resolved_binding(action) else{
        return crate::native_motion::M20Exit::AwaitOwner;
    };
    if !matches!(binding.source,(1,15|18)){return crate::native_motion::M20Exit::AwaitOwner;}
    drive_compiled_direction(ctx,action,binding.source,source,mode_a78,None)
}

/// Original 1:0, 1:15, 1:18, 3:33 and 3:54. Source priority still
/// comes from the original dispatcher: we only supply accepted conversion
/// slots and never pick a different child if the source child is missing.
pub fn drive_compiled_direction(
    ctx:&mut MonsterContext<'_>,action:ActionId,origin:(u8,u8),
    mut source:crate::directional::CommittedDirection,mode_a78:u8,
    recovery_inhibited:Option<bool>,
)->crate::native_motion::M20Exit {
    let Some(binding)=crate::native_motion::resolved_binding(action) else{
        return crate::native_motion::M20Exit::AwaitOwner;
    };
    use crate::pair_inputs::{family,Family};
    #[cfg(feature="source-main")]
    if binding.source==origin && origin==(3,82) && family(binding.slot)==Some(Family::Branch) {
        return drive_compiled_range_branch(ctx,action,source,mode_a78,recovery_inhibited)
    }
    if binding.source==origin && matches!(origin,(3,42|79|82)) && family(binding.slot)==Some(Family::Branch) {
        let phase=source_selected_band(ctx).zip(receipts::inhibition(ctx,recovery_inhibited))
            .map(|(selected_band,recovery_inhibited)|crate::native_motion::LeafRangeBranchState{selected_band,recovery_inhibited});
        return with_body_contact(ctx,|ctx,owner|crate::native_motion::tick_leaf_range_branch(
            ctx,action,origin,source,mode_a78,phase,&[],owner)).unwrap_or(crate::native_motion::M20Exit::AwaitOwner);
    }
    if binding.source==origin && family(binding.slot)==Some(Family::RangeChoice) {
        return drive_compiled_range_branch(ctx,action,source,mode_a78,recovery_inhibited);
    }
    if binding.source!=origin || family(binding.slot)!=Some(Family::Directional){
        return crate::native_motion::M20Exit::AwaitOwner;
    }
    if origin==(1,18) && ctx.entering_action() && ctx.current_action()==action {
        remember_range_continuation(ctx,action,source.point);
    }
    if origin==(1,15) && ctx.entering_action() {
        let Some(point)=accept_derived_point(ctx,action) else{return crate::native_motion::M20Exit::AwaitOwner;};
        source.point=point;
    }
    drive_direction_rows(ctx,action,origin,source,mode_a78)
}
/// Shared v50/v65/v68 row resolver. The caller has proved either its native
/// compiled binding, or the form11 v81→v50 direct virtual call on true exit.
#[inline(never)]
fn drive_direction_rows(ctx:&mut MonsterContext<'_>,action:ActionId,origin:(u8,u8),
    source:crate::directional::CommittedDirection,mode_a78:u8)->crate::native_motion::M20Exit{
    use crate::directional::{DESTINATIONS,NativeBranchRow};
    let destinations=DESTINATIONS.into_iter().chain([(1,10),(1,11)]);
    let mut rows=[NativeBranchRow{source:(0,0),destination:ActionId::new(0,0)};12];
    let mut count=0;
    for key in destinations {
        if let Some(&(private,_,_))=crate::pair_inputs::ACTIONS.iter().find(|(_,src,_)|*src==key) {
            rows[count]=NativeBranchRow{source:key,destination:ActionId::new(3,private)};
            count+=1;
        }
    }
    drive_source_branch(ctx,action,origin,source,mode_a78,&rows[..count])
}

pub fn drive_leaf96_run(
    ctx:&mut MonsterContext<'_>,action:ActionId,clock:crate::native_motion::MotionClock<'_>,
    body:crate::native_motion::BodyAttackBinding,source_remaining:Option<f32>,ordinary:Option<crate::native_motion::M10OrdinaryAdmission>,
)->crate::native_motion::M20Exit {
    with_body_contact(ctx,|ctx,owner|crate::native_motion::tick_long_run(ctx,action,(1,16),clock,body,source_remaining,None,ordinary,owner))
        .unwrap_or(crate::native_motion::M20Exit::AwaitOwner)
}

/// Drive the other original M10 uses through the same source clock and hit;
/// unregistered derivative bindings fail closed inside native_motion.
pub fn drive_m10_derivative(
    ctx:&mut MonsterContext<'_>,action:ActionId,source:(u8,u8),clock:crate::native_motion::MotionClock<'_>,
    body:crate::native_motion::BodyAttackBinding,source_remaining:Option<f32>,follow:ActionId,
    ordinary:Option<crate::native_motion::M10OrdinaryAdmission>,
)->crate::native_motion::M20Exit {
    with_body_contact(ctx,|ctx,owner|
        crate::native_motion::tick_long_run(ctx,action,source,clock,body,source_remaining,Some(follow),ordinary,owner))
        .unwrap_or(crate::native_motion::M20Exit::AwaitOwner)
}

pub fn accept_m10_derivative_heading(ctx:&mut MonsterContext<'_>,action:ActionId)->Option<u16>{
    with_body_contact(ctx,|ctx,owner|crate::native_motion::take_long_run_heading(ctx,action,owner)).flatten()
}

/// Call from the producer of a *committed* original 81B488EC invocation.
/// Receipt identifies the pre-immunity signed HP argument, not observed HP
/// delta. Its own meter changes even where the hunter HP input becomes zero.
/// Control, damage, and target qualification are never produced by this API.
#[derive(Clone,Copy)]
pub enum FeedingOrigin {
    /// v160 phase 2; eligibility excludes source cooldown, invalid, or dead targets.
    PhaseTwo{source_token:u16,crossed_row:i16,eligible:bool},
    /// v161/v162; the original target action (not its GU motion clip).
    Release{source_token:u16,crossed_row:i16,target_action:(u8,u8)},
    /// 81800B06: lookup selected this exact owner and human, +790 is nonzero.
    HunterUpdate{global_tick:u16,active_790:bool,owner_match:bool},
}
pub struct FeedingCommit {
    pub actor:pending::Instance,pub hunter:crate::target_action::TargetHunter,
    pub epoch:u64,pub serial:u64,pub origin:FeedingOrigin,
    pub signed_hp_argument:i16,pub call_type:u8,
    pub mode8_counter:Option<(i16,i16)>,
}
pub fn source_feeding_commit(ctx:&MonsterContext<'_>,x:FeedingCommit)->bool {
    use crate::pair_inputs::host_readback::*;
    if x.serial==0 || x.epoch==0 || !receipts::retail_owned(ctx) ||
        receipts::registered_life(ctx,x.hunter).is_none() {return false;}
    let source=crate::native_motion::source_key(ctx.current_action());
    let expected=match x.origin {
        FeedingOrigin::PhaseTwo{source_token:1050,crossed_row,eligible:true}
            if source==Some((3,10)) && crossed_row==TARGET_CROSSING=>
            (-(PREDATION_HUMAN_HIT as i32),0),
        FeedingOrigin::Release{source_token,crossed_row,target_action:(2,157|158)}
            if matches!((source,source_token), (Some((3,11)),1051)|(Some((3,12)),1140))=>{
                let (amount,row)=if source==Some((3,11)){(PREDATION_RELEASE_51,PREDATION_CROSSING_51)}
                    else{(PREDATION_RELEASE_140,PREDATION_CROSSING_140)};
                if crossed_row!=row {return false;} (-(amount as i32),0)
            }
        FeedingOrigin::HunterUpdate{global_tick,active_790:true,owner_match:true}
            if PREDATION_HUNTER_PERIOD>0 && global_tick%(PREDATION_HUNTER_PERIOD as u16)==0=>
            (-(PREDATION_HUNTER_HIT as i32),2),
        _=>return false,
    };
    if (i32::from(x.signed_hp_argument),x.call_type)!=expected {return false;}
    with_controller(ctx,|h,i,now|{
        let Some(c)=h.live[i] else{return false;};
        if c.epoch!=now || now!=x.epoch || h.receipts[i].actor!=Some(x.actor){return false;}
        if !matches!(x.origin,FeedingOrigin::HunterUpdate{..}) &&
           (!h.tables[i].target_observed()||h.tables[i].selected_target()!=Some(x.hunter.address)){return false;}
        let Some(r)=h.source_meter[i].as_mut() else{return false};
        if x.serial<=r.sequence {return false;}
        if matches!(x.origin,FeedingOrigin::PhaseTwo{..}) && !feeding::take_bite(h.targets[i].feed.as_mut(),now,x.hunter) {return false;}
        if r.sequence.checked_add(1)!=Some(x.serial) {r.sequence=x.serial;r.value=None;r.mode8=None;return false;}
        r.sequence=x.serial;
        r.birth_epoch_only=false;
        if let Some(w)=r.mode8.as_mut(){
            if c.flags&8==0||!w.feed(x.mode8_counter,PREDATION_STEP,PREDATION_THRESHOLD,PREDATION_MINIMUM){
                r.value=None;r.mode8=None;return false
            }
            r.value=w.bounds.exact();return true
        }
        r.value=r.value.and_then(|m|m.apply_confirmed_feeding(c.flags&8!=0,
            x.mode8_counter,PREDATION_STEP,PREDATION_THRESHOLD,PREDATION_MINIMUM));
        r.value.is_some()
    }).unwrap_or(false)
}

#[cfg(feature="source-main")]
#[inline(never)]
pub(crate) fn validate_peer_point29(c:&MonsterContext<'_>,actor:u32,spawn:MonsterSpawn,area:u8)->bool{
    let Some((ids,actors,i,reader,removed,attempt))=with_controller(c,|h,i,_|{let (ids,actors,removed)=peer_absent::observed_pair58(h,i);(h.plan.native_count==2).then_some((ids,actors,i,h.targets[i].retail_reader()?,removed,h.plan.attempt))}).flatten()else{return false};
    if area!=c.character().area()||i>=2||ids[1-i]!=Some(spawn){return false}
    if removed[1-i].is_some(){return peer_absent::only_live_member(c,attempt,i,ids,actors,removed)}
    if actors[1-i]!=Some(actor){return false}
    matches!(peer_absent::classify_live_roster(c,reader.0,ids,actors,i),Some(peer_absent::PeerState::Candidate(b))if b.actor==actor&&b.spawn==spawn&&b.area==area)
}


#[cfg(feature="source-main")]pub const CHECKPOINT48_WORDS:usize=105;
#[cfg(feature="source-main")]
#[inline(never)]
pub fn source_checkpoint48(c:&MonsterContext<'_>)->Option<[u32;CHECKPOINT48_WORDS]>{
 if !c.locally_owned()||!c.in_active_area()||c.health().0==0||!receipts::retail_owned(c){return None}
 let spawn=c.spawn();let controller=c.network_controller()?;let (hp,max)=c.health();let action=c.current_action();let (group,slot,pc)=c.emc_position()?;let frame=c.character().motion_frame();let packed=c.character().packed_motion();let idle_unrecognized=receipts::opening_detection(c)==Some((false,None));let roster=roster49();let primary=c.primary_hunter();let battle=c.in_battle();let detected=c.detected_hunters();let native_target=selected_hunter(c);
 if !frame.frame.is_finite()||frame.frame<0.||max==0||hp>max{return None}
 with_admitted_controller(c,|h,i,epoch|{
  let l=h.live[i]?;let clock=h.source_clock[i]?;if l.epoch!=epoch||clock.epoch!=epoch||!clock.remaining_scene_frames.is_finite()||!(0. ..16_777_216.).contains(&clock.remaining_scene_frames){return None}
  // Only a committed original meter is exported; modes with unresolved bounds
  // stay marked as unavailable instead of manufacturing a numeric value.
  let meter=h.source_meter[i]?;let m=meter.value?;if meter.birth_epoch_only||meter.mode8.is_some(){return None}
  let rng=h.source_rng?.checkpoint48();let generation=crate::world_net44::source_generation48(c)?;
  let mut w=[0u32;CHECKPOINT48_WORDS];w[0]=u32::from(spawn.kind)|(u32::from(spawn.set_id)<<16);w[1]=u32::from(spawn.revision)|(u32::from(c.character().area())<<8)|((i as u32)<<16)|(u32::from(controller)<<24);
  w[2]=generation;w[3]=h.plan.quest_id;w[4]=u32::from(action.group)|(u32::from(action.slot)<<8)|(u32::from(c.action_seed())<<16);
  w[5]=u32::from(group)|(u32::from(slot)<<8)|(u32::from(c.emc_table())<<16);w[6]=pc;w[7]=u32::from(packed)|(u32::from(frame.ended)<<16);
  w[8]=frame.frame.to_bits();w[9]=hp;w[10]=max;w[11]=u32::try_from(epoch).ok()?;w[12]=clock.remaining_scene_frames.to_bits();w[13]=m.current_a8c as u32;w[14]=m.limit_a98 as u32;w[15]=rng;w[16]=u32::from(l.flags);w[17]=u32::from(l.rage.flag_2726());
  w[18..26].copy_from_slice(&l.rage.checkpoint48());w[26..34].copy_from_slice(&h.tables[i].checkpoint48());w[34..42].copy_from_slice(&l.opening.checkpoint48());
  w[42]=h.source_word[i].map_or(u32::MAX,|v|u32::from(v.value));w[43]=h.source_word[i].and_then(|v|u32::try_from(v.epoch.get()).ok()).unwrap_or(u32::MAX);
  w[44]=u32::from(h.source_point[i].is_some())|(u32::from(h.source_band[i].is_some())<<1)|(u32::from(l.entry_pending)<<2)|(u32::from(l.mode8_tick.is_some())<<3)|(u32::from(h.targets[i].tracking_open())<<4);
  w[45]=meter.sequence as u32;w[46]=(meter.sequence>>32)as u32;w[47]=u32::from(l.leaf10);w[48]=l.projected_814.map_or(u32::MAX,|v|v[0].to_bits());w[49]=l.projected_814.map_or(u32::MAX,|v|v[1].to_bits());
  let (track,chosen)=h.receipts[i].checkpoint_tracking49();w[60]=u32::from(track.present)|(u32::from(track.in_sight)<<8)|(u32::from(track.pending_hits)<<16)|(u32::from(track.primary.unwrap_or(255))<<24);w[61]=track.delay.to_bits();
  for j in 0..4{w[62+j]=track.score[j].to_bits();w[66+j]=track.recognition[j].to_bits();}
  w[70]=roster.as_ref().map_or(u32::MAX,|r|roster_mask49(r));w[103]=roster.as_ref().and_then(|r|quest_party60(c,r)).filter(|q|q.local_slot==controller).map_or(0,|q|0x51500000|u32::from(q.departed)|(u32::from(q.loaded)<<8)|(u32::from(q.same_area)<<12));w[71]=primary.map_or(u32::MAX,u32::from);w[72]=u32::MAX;w[73]=u32::MAX;w[74]=chosen;
  let stride=if let ContactSlot::Ready(b)=&h.contact[i]{b.checkpoint_stride50(c,epoch,h.plan.attempt)}else{None};let side=if let ContactSlot::Ready(b)=&h.contact[i]{b.checkpoint_side51(c,h.plan.attempt)}else{None};let mut turn=if let ContactSlot::Ready(b)=&h.contact[i]{b.checkpoint_turn54(c,epoch,h.plan.attempt)}else{None};let attack=if let ContactSlot::Ready(b)=&h.contact[i]{b.checkpoint_attack56(c,epoch,h.plan.attempt,u64::from(w[37])|(u64::from(w[38])<<32))}else{None};let mut route_capture=[0u32;4];
  // No target pointer on wire. Only the original ordinary live primary
  // assignment and no committed B24 or continuation can cross this boundary.
  let route=h.source_point[i].map(|v|match v.origin{
   PointOrigin::Source(rule) if rule.kind==1&&rule.mode==0&&rule.hunter_slot<4&&!rule.active_slot_override&&!rule.preserve_previous&&!rule.locomotion_pose_pending&&!rule.feature2_projection&&native_target==Some((v.holder,v.area))&&roster.as_ref().is_some_and(|r|r[v.member.index()]==Some(v.member))&&Some(rule.hunter_slot as u8)==primary=>{
     if let Some(point)=v.committed_b24{if let Some(st)=stride{if point.checkpoint50(c,h.plan.attempt).is_some_and(|(slot,p)|u32::from(slot)==st[7]&&p.map(f32::to_bits)==[st[8],st[9],st[10]]){Some(u32::from(rule.hunter_slot)|0x100)}else{None}}else if let Some(t)=turn.as_mut(){if let Some((slot,pos))=point.checkpoint50(c,h.plan.attempt).filter(|(slot,_)|u16::from(*slot)==rule.hunter_slot){t[12..15].copy_from_slice(&pos.map(f32::to_bits));Some(u32::from(slot)|0x100)}else{None}}else if attack.is_some(){if let Some(v)=point.checkpoint_route56(c,h.plan.attempt){route_capture=v;Some(u32::from(rule.hunter_slot)|0x100)}else{None}}else{None}}else{Some(u32::from(rule.hunter_slot))}
   },
   _=>None});
  let band=h.source_band[i].map(|v|if v.continuation.is_none()&&native_target==Some((v.hunter,v.area))&&roster.as_ref().is_some_and(|r|r[v.member.index()]==Some(v.member))&&v.band<=4{Some(u32::from(v.band))}else{None});
  let battle_safe=battle&&primary.is_some_and(|slot|slot<4&&detected&(1<<slot)!=0)&&native_target.is_some()&&track.primary==primary&&track.pending_hits==0&&roster.as_ref().is_some_and(|r|r[usize::from(primary.unwrap())].is_some())&&route.is_none_or(|v|v.is_some())&&band.is_none_or(|v|v.is_some());
  let idle_safe=!battle&&primary.is_none()&&track.primary.is_none()&&track.pending_hits==0&&idle_unrecognized&&w[44]==16&&roster.is_some();
  let active_stride=stride.is_some()&&battle_safe&&l.paid_action==Some((action,c.action_seed(),c.emc_position()));let active_side=side.is_some()&&battle_safe&&l.paid_action==Some((action,c.action_seed(),c.emc_position()));let active_turn=turn.is_some()&&battle_safe&&l.paid_action==Some((action,c.action_seed(),c.emc_position()));let active_attack=attack.is_some()&&battle_safe&&l.paid_action==Some((action,c.action_seed(),c.emc_position()));
  let quiet=matches!(&h.contact[i],ContactSlot::Ready(b)if b.stable48());let recovery=if let ContactSlot::Ready(b)=&h.contact[i]{b.checkpoint_return55(c,epoch,h.plan.attempt)}else{None};let active_return=recovery.is_some()&&l.paid_action.is_none();
  if let Some(x)=l.opening.stable48(c,h.receipts[i].last_damage,active_stride||active_side||active_turn||active_attack,active_turn,active_attack).filter(|_|(idle_safe||battle_safe)&&w[44]&!3==16&&(active_stride||active_side||active_turn||active_attack||active_return||quiet&&l.paid_action.is_none())&&l.last_entry.is_none()&&l.pursuit_side_effect.is_none()&&h.receipts[i].sampled_owner26()&&!h.receipts[i].damage_unknown&&h.receipts[i].settled_hp==Some((hp,max))&&h.tables[i].selected_target().is_none()&&h.tables[i].target_observed()){
    w[50]=if active_attack{u32::from(attack.unwrap().0)}else if active_return{if battle_safe{6}else{7}}else if active_turn{5}else if active_side{4}else if active_stride{3}else if battle_safe{2}else{1};w[51..57].copy_from_slice(&x);
    if battle_safe{w[72]=route.flatten().unwrap_or(u32::MAX);w[73]=band.flatten().unwrap_or(u32::MAX);}
    if let Some(r)=h.motion_receipt[i].filter(|r|r.action==action&&r.seed==c.action_seed()&&r.clip==packed&255){w[57]=r.sample.to_bits();w[58]=u32::from(r.natural_end);w[59]=1}
    if active_stride{w[59]=2;w[75..90].copy_from_slice(&stride.unwrap());}if active_side{w[59]=3;w[75..90].copy_from_slice(&side.unwrap());}if active_turn{w[59]=4;w[75..90].copy_from_slice(&turn.unwrap());}if active_return&&w[59]==1{w[59]=5;w[75..90].copy_from_slice(&recovery.unwrap());}if active_attack{let (kind,words)=attack.unwrap();w[59]=u32::from(kind)-2;w[75..99].copy_from_slice(&words);w[99..103].copy_from_slice(&route_capture);}
  }
  Some(w)
 }).flatten()
}

#[cfg(feature="source-main")]pub type Roster49=[Option<mhgu_sdk::hunter::party::Member>;4];
#[cfg(feature="source-main")]
pub fn roster49()->Option<Roster49>{
 let r=unsafe{mhgu_sdk::hunter::party::Roster::current()}?;let mut slots=[None;4];
 for i in 0..4{if let Some(m)=r.get(i){if m.generation==0||!m.current()||m.index()!=i||m.role==mhgu_sdk::hunter::party::Role::Simulated||!unsafe{m.hunter()}.is_some_and(|h|h.is_quest()){return None}slots[i]=Some(m);}}
 Some(slots)
}
#[cfg(feature="source-main")]pub fn roster_mask49(r:&Roster49)->u32{r.iter().enumerate().fold(0,|m,(i,s)|m|(u32::from(s.is_some())<<i))}
/// QPV1 is native departed vs attached actor identity. No local generation
/// crosses the wire. An absent non-primary seat may differ only when the
/// original tracker has *no* memory or pending hit for it and both views
/// agree that it is outside this actor's active area.
#[cfg(feature="source-main")]
#[repr(C)]#[derive(Clone,Copy,Default)]
struct QuestParty60{quest:u32,generation:[u32;4],departed:u8,loaded:u8,same_area:u8,simulated:u8,native_count:u8,local_slot:u8,local_area:u8,scene_mode:u8}
#[cfg(feature="source-main")]
#[repr(C)]struct QuestPartyApi60{read:extern "C" fn(&mut QuestParty60)->bool}
#[cfg(feature="source-main")]
const _:()=assert!(core::mem::size_of::<QuestParty60>()==28);
#[cfg(feature="source-main")]
#[inline(never)]fn quest_party60(c:&MonsterContext<'_>,r:&Roster49)->Option<QuestParty60>{
 let a=unsafe{mhgu_sdk::service::find_on_game_thread::<QuestPartyApi60>(c"mhgu::QuestPartyV1",u32::from_le_bytes(*b"QPV1"))}?;
 let mut q=QuestParty60::default();if !(a.read)(&mut q)||q.local_slot>=4||q.local_area!=c.character().area()||q.departed&!15!=0||q.loaded&!q.departed!=0||q.same_area&!q.loaded!=0||q.simulated!=0||u32::from(q.loaded)!=roster_mask49(r)||q.native_count!=q.departed.count_ones()as u8||!matches!(mhgu_sdk::scene::Scene::current(),Some(mhgu_sdk::scene::Scene::Quest(v)) if v.number()==q.quest){return None}
 for i in 0..4{if let Some(m)=r[i]{if q.generation[i]!=m.generation{return None}}}Some(q)
}
#[cfg(feature="source-main")]
#[inline(never)]pub fn roster_compatible60(c:&MonsterContext<'_>,r:&Roster49,w:&[u32;CHECKPOINT48_WORDS])->bool{
 let local=roster_mask49(r);let source=w[70];if source&!15!=0||w[104]!=0{return false}
 if source==local&&w[103]==0{return true}
 let Some(q)=quest_party60(c,r)else{return false};let source_area=(w[103]>>12)&15;if w[103]&!0xf000 != (0x51500000|u32::from(q.departed)|(source<<8))||source&!u32::from(q.departed)!=0||source_area&!source!=0{return false}
 if source==local{return true}let changed=source^local;let source_memory=(w[60]&15)|((w[60]>>8)&15)|((w[60]>>16)&15);
 if changed&(source_memory|source_area|u32::from(q.same_area))!=0{return false}
 let primary=(w[60]>>24)as u8;if primary<4&&changed&(1<<primary)!=0{return false}
 for i in 0..4{if changed&(1<<i)!=0&&(f32::from_bits(w[62+i])!=0.||f32::from_bits(w[66+i])!=0.){return false}}true
}

/// Consume a complete previous-controller checkpoint only at an independently
/// observed source-safe idle boundary, with actual native controller transfer,
/// exact local pose/cursor/HP and local donor/attack bank and damage watch.
#[cfg(feature="source-main")]
#[inline(never)]
pub fn adopt_checkpoint48(c:&mut MonsterContext<'_>,w:[u32;CHECKPOINT48_WORDS],previous:u8,received_roster:Option<Roster49>,donor:core::num::NonZeroU32,rows:crate::world_contact::ArcIdentity,text:u32)->bool{
 if !c.locally_owned()||!crate::world_net44::control_edge48(c,previous)||!c.in_active_area()||!matches!(w[50],1|2|3|4|5|6|7|8|9|10)||(if matches!(w[50],8|9|10){w[59]!=w[50]-2}else if matches!(w[50],6|7){w[59]!=5||c.entering_action()||c.current_action()!=opening::IDLE}else if w[50]==5{w[59]!=4||!c.entering_action()}else if w[50]==4{w[59]!=3||!c.entering_action()}else if w[50]==3{w[59]!=2||c.entering_action()}else{w[59]!=1||c.current_action()!=opening::IDLE||c.entering_action()})||w[44]&!3!=16||!rows.admitted(){return false}
 let Some(attempt)=observed_attempt(c)else{return false};let Some(controller)=c.network_controller()else{return false};let spawn=c.spawn();let actor=c.actor_address();let hp=c.health();let i=((w[1]>>16)&255)as usize;let f=c.character().motion_frame();let action=c.current_action();let active_stride=w[50]==3;let active_side=w[50]==4;let active_turn=w[50]==5;let active_attack=matches!(w[50],8|9|10);let active_motion=active_stride||active_side||active_turn||active_attack;let active_return=matches!(w[50],6|7);
 let Some((g,s,pc))=c.emc_position()else{return false};if i>=2||w[0]!=u32::from(spawn.kind)|(u32::from(spawn.set_id)<<16)||w[1]as u8!=spawn.revision||(w[1]>>8)as u8!=c.character().area()||(w[1]>>24)as u8!=previous||w[2]==0||w[4]!=u32::from(action.group)|(u32::from(action.slot)<<8)|(u32::from(c.action_seed())<<16)||w[5]!=u32::from(g)|(u32::from(s)<<8)|(u32::from(c.emc_table())<<16)||w[6]!=pc||w[7]!=u32::from(c.character().packed_motion())|(u32::from(f.ended)<<16)||w[8]!=f.frame.to_bits()||hp!=(w[9],w[10])||!active_motion&&(w[57]!=w[8]||w[58]!=u32::from(f.ended)){return false}
 let epoch=u64::from(w[11]);let clock=SourceClock{epoch,remaining_scene_frames:f32::from_bits(w[12]),advanced_this_update:false};if !(0. ..16_777_216.).contains(&clock.remaining_scene_frames)||w[14]!=1600||w[16]>255||w[47]>1{return false}
 let Some(rage)=SourceRage::resume48(w[18..26].try_into().unwrap())else{return false};if u32::from(rage.flag_2726())!=w[17]{return false}
 let Some(tables)=crate::controller_route::TableSlots::resume48(w[26..34].try_into().unwrap())else{return false};let Some(rng)=crate::source_random::SourceStreams::resume48(w[15])else{return false};
 let Some(o)=opening::Opening::restore48(w[34..42].try_into().unwrap(),w[51..57].try_into().unwrap(),c,rows,active_motion,active_turn)else{return false};
 let (tracking,chosen_idle,source_point,source_band,body)=if matches!(w[50],2|3|4|5|6|8|9|10){
   let Some(current)=roster49()else{return false};if received_roster!=Some(current)||!roster_compatible60(c,&current,&w)||!c.in_battle(){return false}
   let Some(slot)=c.primary_hunter().filter(|&v|v<4&&u32::from(v)==w[71]&&v==(w[60]>>24)as u8&&c.detected_hunters()&(1<<v)!=0)else{return false};
   let Some(member)=current[usize::from(slot)]else{return false};let Some((holder,area))=selected_hunter(c)else{return false};
   if holder!=member.actor||!member.current()||!unsafe{member.hunter()}.is_some_and(|a|unsafe{a.is_alive()}){return false}
   let t=mhfz_sdk::monster::target::TrackingCheckpoint{present:w[60]as u8,in_sight:(w[60]>>8)as u8,pending_hits:(w[60]>>16)as u8,primary:Some(slot),delay:f32::from_bits(w[61]),score:core::array::from_fn(|j|f32::from_bits(w[62+j])),recognition:core::array::from_fn(|j|f32::from_bits(w[66+j]))};
   if t.pending_hits!=0{return false}let Some(track)=mhfz_sdk::monster::target::Tracking::restore_checkpoint(t,c.hunters_in_area(),Some(slot))else{return false};
   let (body,captured)=if active_stride{if w[76]!=w[11]{return false}let Some((b,p))=crate::native_motion::BodyContactState::restore_stride50(c,attempt,member,w[75..90].try_into().unwrap())else{return false};(b,Some(p))}else if active_side{let Some(b)=crate::native_motion::BodyContactState::restore_side51(c,attempt,w[75..90].try_into().unwrap())else{return false};(b,None)}else if active_turn{if w[76]!=w[11]{return false}let Some(b)=crate::native_motion::BodyContactState::restore_turn54(c,attempt,w[75..90].try_into().unwrap())else{return false};let captured=if w[72]!=u32::MAX&&w[72]&0x100!=0{let Some(point)=crate::directional::HunterPointReceipt::restore50(c,attempt,member,[f32::from_bits(w[87]),f32::from_bits(w[88]),f32::from_bits(w[89])])else{return false};Some(point)}else{if w[87..90]!=[0;3]{return false}None};(b,captured)}else if active_attack{if w[76]!=w[11]||w[104]!=0{return false}let Some(b)=crate::native_motion::BodyContactState::restore_attack56(c,attempt,member,w[50],w[75..99].try_into().unwrap())else{return false};let captured=if w[72]!=u32::MAX&&w[72]&0x100!=0{let Some(point)=crate::directional::HunterPointReceipt::restore_route56(c,attempt,member,w[99..103].try_into().unwrap())else{return false};Some(point)}else{if w[99..103]!=[0;4]{return false}None};(b,captured)}else if active_return{if w[75]!=w[11]{return false}let Some(b)=crate::native_motion::BodyContactState::restore_return55(c,attempt,w[75..90].try_into().unwrap())else{return false};(b,None)}else{(crate::native_motion::BodyContactState::default(),None)};
   let point=if w[72]==u32::MAX{None}else{if w[72]&!0x100!=u32::from(slot)||w[72]&0x100!=0&&captured.is_none(){return false}let rule=crate::directional::SourceHunterPointKind{kind:1,mode:0,hunter_slot:u16::from(slot),active_slot_override:false,preserve_previous:false,locomotion_pose_pending:false,feature2_projection:false};
     if !unsafe{member.hunter()}.is_some_and(|a|a.character().position().iter().all(|v|v.is_finite())){return false}Some(SourcePointRoute{origin:PointOrigin::Source(rule),holder,member,area,committed_b24:if w[72]&0x100!=0{captured}else{None}})};
   let band=if w[73]==u32::MAX{None}else{if w[73]>4{return false}Some(SelectedBand{continuation:None,hunter:holder,member,area,band:w[73]as u8})};
   if point.is_some()!=(w[44]&1!=0)||band.is_some()!=(w[44]&2!=0){return false}
   let chosen=(w[74]!=u32::MAX).then_some((ActionId::new(w[74]as u8,(w[74]>>8)as u8),(w[74]>>16)as u16));
   (track,chosen,point,band,body)
 }else{
   let Some(current)=roster49()else{return false};if received_roster!=Some(current)||!roster_compatible60(c,&current,&w)||c.in_battle()||c.primary_hunter().is_some()||w[44]!=16||w[60]>>24!=255{return false}
   let t=mhfz_sdk::monster::target::TrackingCheckpoint{present:w[60]as u8,in_sight:(w[60]>>8)as u8,pending_hits:(w[60]>>16)as u8,primary:None,delay:f32::from_bits(w[61]),score:core::array::from_fn(|j|f32::from_bits(w[62+j])),recognition:core::array::from_fn(|j|f32::from_bits(w[66+j]))};
   if t.pending_hits!=0{return false}let Some(track)=mhfz_sdk::monster::target::Tracking::restore_checkpoint(t,c.hunters_in_area(),None)else{return false};
   let chosen=(w[74]!=u32::MAX).then_some((ActionId::new(w[74]as u8,(w[74]>>8)as u8),(w[74]>>16)as u16));let body=if active_return{if w[75]!=w[11]{return false}let Some(b)=crate::native_motion::BodyContactState::restore_return55(c,attempt,w[75..90].try_into().unwrap())else{return false};b}else{crate::native_motion::BodyContactState::default()};(track,chosen,None,None,body)
 };
 let projected=projected_actor(c);if [projected.map_or(u32::MAX,|v|v[0].to_bits()),projected.map_or(u32::MAX,|v|v[1].to_bits())]!=[w[48],w[49]]{return false}
 let meter=MeterReceipt{sequence:u64::from(w[45])|(u64::from(w[46])<<32),value:Some(crate::source_meter::SourceCombatMeter{current_a8c:w[13]as i32,limit_a98:w[14]as i32}),birth_epoch_only:false,mode8:None};
 let word=if w[42]==u32::MAX{None}else{let Ok(value)=u16::try_from(w[42])else{return false};let Some(e)=NonZeroU64::new(u64::from(w[43])).filter(|_|w[43]!=u32::MAX)else{return false};Some(SourceWord{epoch:e,value})};
 let Some(driver)=(unsafe{target_host::Driver::adopt48(text)})else{return false};let Some(generation)=crate::pair_inputs::native_generation(spawn).and_then(|v|u32::try_from(v).ok())else{return false};let Ok(q)=u32::try_from(attempt.get())else{return false};let instance=pending::Instance{quest:q,epoch:generation,address:actor};
 // The other local monster may already have consumed its shared RNG. Only
 // restore the incoming stream if no prior stream exists or it is identical;
 // never overwrite a live second actor's different original stream.
 let ready=OWNER.with(|(_,a)|{let Some(h)=a.as_ref().filter(|h|h.plan.attempt==attempt&&h.plan.quest_id==w[3]&&i<h.plan.native_count)else{return false};
  let known=h.admitted[i]==Some(spawn)&&h.actors[i]==Some(actor);let late=h.late_peers.contains(&Some((spawn,actor)))&&h.admitted[i].is_none()&&h.actors[i].is_none();if !known&&!late{return false}
  if h.admitted.iter().enumerate().any(|(j,s)|j!=i&&*s==Some(spawn))||h.actors.iter().enumerate().any(|(j,a)|j!=i&&*a==Some(actor)){return false}
  if h.plan.native_count>1&&h.source_rng.is_some_and(|v|v.checkpoint48()!=w[15]){return false}
  h.hunter_session.is_some_and(|q|q!=0)&&h.receipts[i].damage_watch.is_none()
 });if !ready{return false}
 let Some(watch)=settled::prepare_adopt48(c,instance,w[3],attempt.get())else{return false};
 let ok=OWNER.with(|(_,a)|{let Some(h)=a.as_mut().filter(|h|h.plan.attempt==attempt&&h.plan.quest_id==w[3])else{return false};
  let known=h.admitted[i]==Some(spawn)&&h.actors[i]==Some(actor);let late=h.late_peers.iter().position(|x|*x==Some((spawn,actor))).filter(|_|h.admitted[i].is_none()&&h.actors[i].is_none());if !known&&late.is_none(){return false}
  if h.plan.native_count>1&&h.source_rng.is_some_and(|v|v.checkpoint48()!=w[15])||h.receipts[i].damage_watch.is_some(){return false}
  if (active_side||active_turn||active_attack&&c.entering_action())&&!c.take_action_entry(){return false}
  if let Some(j)=late{h.late_peers[j]=None;h.admitted[i]=Some(spawn);h.actors[i]=Some(actor);}
  h.live[i]=Some(LiveController{opening:o,resource_root:Some(donor),leaf10:w[47]!=0,projected_814:projected,rage,flags:w[16]as u8,epoch,paid_action:active_motion.then_some((action,c.action_seed(),c.emc_position())),..LiveController::BIRTH});
  h.source_clock[i]=Some(clock);h.source_meter[i]=Some(meter);h.tables[i]=tables;h.source_rng=Some(rng);h.source_word[i]=word;h.source_band[i]=source_band;h.source_point[i]=source_point;
  h.motion_receipt[i]=if active_motion{None}else{Some(MotionReceipt{action,seed:c.action_seed(),clip:c.character().packed_motion()&255,sample:f.frame,natural_end:f.ended})};h.flag_2726[i]=Some((epoch,rage.flag_2726()));
  h.contact[i]=ContactSlot::Ready(body);h.targets[i]=driver;h.receipts[i]=receipts::committed_checkpoint48(instance,controller,watch,hp,tracking,chosen_idle);true
 });if !ok{settled::forget(Some(watch));}ok
}

#[cfg(feature="source-main")]
#[inline(never)]pub(crate) fn source_contact_epoch57(c:&MonsterContext<'_>)->Option<u64>{with_admitted_controller(c,|h,i,_|{let w=h.live[i]?.opening.checkpoint48();Some(u64::from(w[3])|(u64::from(w[4])<<32))}).flatten()}

#[cfg(feature="source-main")]pub fn death_ready58(c:&MonsterContext<'_>){if !c.locally_owned()||opening::verified_rows(c).is_some(){opening::slain::ready58(c);}}
#[cfg(feature="source-main")]pub fn death_living58(c:&MonsterContext<'_>){opening::slain::living58(c);}
#[cfg(feature="source-main")]pub fn death_source58(c:&mut MonsterContext<'_>,a:ActionId)->bool{opening::slain::tick(c,a)}
#[cfg(feature="source-main")]pub fn death_visual58(c:&mut MonsterContext<'_>,a:ActionId,text:u32,pose:Option<(f32,bool)>)->bool{opening::slain::local_view58(c,a,text,pose)}
#[cfg(feature="source-main")]pub fn death_forget58(actor:u32){opening::slain::forget58(actor);}

#[cfg(feature="common-large")]
pub fn observe_body_carve68(observer:fn(u32,u8,bool)){opening::slain::set_body_observer68(observer);}
