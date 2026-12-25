//! Per admitted monster. Callbacks carry copied native identities, never pointers.
use super::{MonsterContext, OWNER, observed_attempt, pending::*};
use alloc::vec::Vec;
use mhfz_sdk::monster::target::{Perception, Targeting, Tracking};
use crate::ds_sdk::hunter;
pub use crate::ds_sdk::hunter::Life;
use crate::ds_sdk::hit_receipt;
pub use crate::ds_sdk::hit_receipt::Report;
use crate::target_action::TargetHunter;
use crate::native_motion::RangeSpecialEvent;

/// Current health and *stream position*, NOT a per-hit amount/rage or a GU receipt for an original reaction.
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub(super) struct HealthObservation26 {pub(super) gaps:u32,pub(super) sequence:u64,pub(super) hp:(u32,u32)}
struct Stream { hunter:Instance, reaction:Reaction, lane:Lane<Hit> }
#[derive(Default)]
pub(super) struct ActorReceipts {
    pub(super) actor:Option<Instance>,
    pub(super) last_damage:u64,
    /// Sticky loss of the exact *per-hit sum*. Does not erase a previously committed active flag.
    pub(super) damage_unknown:bool,
    pub(super) observed26:Option<HealthObservation26>,
    pub(super) stream_sequence26:u64,
    /// Last genuine *contribution* sequence observed in a committed MSB1 batch.
    /// Not a hunter hit count, not an HP-write index.
    pub(super) batch_parts27:u64,
    /// Absolute provider loss count at the last real original complete accumulator reset.
    pub(super) settled_base_gaps26:u32,
    #[cfg(not(feature="native43-team-probe"))]
    pub(super) damage_watch_attempted:bool,
    #[cfg(not(feature="native43-team-probe"))]
    pub(super) settled_hp:Option<(u32,u32)>,
    #[cfg(not(feature="native43-team-probe"))]
    pub(super) damage_watch:Option<super::settled::Watch>,
    targeting:Tracking,
    chosen_idle:Option<(mhgu_sdk::monster::ActionId,u16)>,
    controller_at_bind:Option<u8>,
    transfer:Option<Lane<Control>>,
    handoff:Option<State>,
    destination:Option<u8>,
    hits:Vec<Stream>,
    hunters:Vec<(Instance,Life)>,
    next_hunter:u32,
    reports:Vec<Report>,
}

impl ActorReceipts {
    #[inline(never)]
    pub(super) fn sampled_owner26(&self)->bool{
        #[cfg(feature="native43-team-probe")] {return !self.damage_unknown}
        #[cfg(not(feature="native43-team-probe"))] {self.damage_watch.is_some() && self.observed26.is_some()}
    }
    pub(super) fn invalidate(&mut self) {
        self.observed26=None;
        if let Some(lane)=&mut self.transfer {
            lane.invalidate();
            self.handoff=Some(State::Invalidated);
        }
        self.reports.clear();
        for stream in &mut self.hits {stream.lane.invalidate();}
    }
}

fn with_actor<T>(ctx:&MonsterContext<'_>, f:impl FnOnce(&mut ActorReceipts)->T)->Option<T> {
    with_optional_actor(ctx,|state|state.map(f))
}

fn with_optional_actor<T>(ctx:&MonsterContext<'_>, f:impl FnOnce(Option<&mut ActorReceipts>)->T)->T {
    let Some(attempt)=observed_attempt(ctx) else {return f(None)};
    let actor=ctx.actor_address();
    let spawn=ctx.spawn();
    OWNER.with(|(_,active)|{
        let state=active.as_mut().filter(|h|h.plan.attempt==attempt).and_then(|h|{
            let i=h.admitted.iter().zip(h.actors).position(|(s,a)|*s==Some(spawn)&&a==Some(actor))?;
            Some(&mut h.receipts[i])
        });
        f(state)
    })
}

struct FrontierTarget;
impl Targeting for FrontierTarget {
    // No em155 proximity override established. The SDK compares nonnegative
    // distance <= close_range. Require a real DTB recognition timer below.
    const PERCEPTION:Perception=Perception{close_range:-1.,missing_timer:0.};

    fn with_tracking<R>(ctx:&MonsterContext<'_>,f:impl FnOnce(&mut Tracking)->R)->R {
        with_optional_actor(ctx,|state|match state {
            Some(r)=>f(&mut r.targeting),
            None=>f(&mut Tracking::default()),
        })
    }
}

// Damage credit identifies a roster slot, never a settled damage amount.
pub(super) extern "C" fn credit_damage(ctx:&MonsterContext<'_>,slot:u8) {
    if slot<4 && ctx.health().0>0 && retail_owned(ctx) {
        with_actor(ctx,|r|r.targeting.credit_hit(slot));
    }
}

pub(super) fn update_targeting(ctx:&mut MonsterContext<'_>,frames:f32) {
    if !(frames>0. && frames<=2.) || !retail_owned(ctx)
        || !ctx.hunter_recognition_frames().is_some_and(|v|v>0)
        || !super::with_controller(ctx,|h,i,_|{
            let d=&h.targets[i];
            d.tracking_open()
                && h.tables[i].known_bit4()==Some(false)
        }).unwrap_or(false) {return;}
    FrontierTarget::update(ctx,frames);
    // Never retarget an in-flight macro, turn, or GU capture. Only choose
    // on an idle edge or after loss. Failed choices during SDK delay retry.
    let action=ctx.current_action();
    if (action.group!=0 || action.slot>2) && !(cfg!(feature="source-main") && action==super::opening::IDLE){return;}
    let edge=(action,ctx.action_seed());
    let current=ctx.primary_hunter();
    if with_actor(ctx,|r|r.targeting.has_recognized_hunter() &&
        (r.chosen_idle!=Some(edge) || current.is_none() ||
         r.targeting.primary_slot().is_none()))==Some(true)
        && FrontierTarget::choose(ctx).is_some() {
        with_actor(ctx,|r|r.chosen_idle=Some(edge));
    }
}

pub(super) fn opening_detection(ctx:&MonsterContext<'_>)->Option<(bool,Option<usize>)>{
    with_actor(ctx,|r|(r.targeting.has_recognized_hunter(),r.targeting.primary_slot()))
}

/// Called only at verified native instance admission. Quest is a generation.
pub fn bind(ctx:&MonsterContext<'_>, key:Instance)->bool {
    if ctx.health().0==0 || key.address!=ctx.actor_address() || key.epoch==0 || key.quest==0 {return false;}
    let controller=ctx.network_controller();
    with_actor(ctx,|r|{
        if r.actor.is_none() {r.controller_at_bind=controller;}
        *r.actor.get_or_insert(key)==key
    }).unwrap_or(false)
}

// The lifecycle owner supplies the original born receipt alongside the
// pending identity. FHL1 and the request service have distinct epoch domains.
fn current(life:Life)->bool {
    life.quest!=0 && life.hunter!=0 && life.actor!=0 &&
        hunter::lifecycle().is_some_and(|api|(api.current)(life.quest,life.hunter)==life)
}
pub fn bind_hunter(ctx:&MonsterContext<'_>,who:Instance,born:Life)->bool {
    if who.address!=born.hunter || who.epoch==0 || !current(born) {return false;}
    with_actor(ctx,|r|{
        if !r.actor.is_some_and(|a|a.quest==who.quest) {return false;}
        if let Some((_,old))=r.hunters.iter().find(|(key,_)|*key==who) {return *old==born;}
        r.reports.retain(|old|old.life.hunter!=who.address);
        r.hunters.retain(|(key,_)|key.address!=who.address);
        r.hits.retain(|s|s.hunter.address!=who.address);
        r.hunters.push((who,born));
        true
    }).unwrap_or(false)
}
fn live_hunter(ctx:&MonsterContext<'_>,who:Instance)->bool {
    let born=with_actor(ctx,|r|r.hunters.iter().find(|(k,_)|*k==who).map(|(_,life)|*life)).flatten();
    born.is_some_and(current)
}
pub(super) fn registered_life(ctx:&MonsterContext<'_>,target:TargetHunter)->Option<Life> {
    let generation=u32::try_from(target.generation).ok()?;
    let life=with_actor(ctx,|r|{
        let key=Instance{quest:r.actor?.quest,epoch:generation,address:target.address};
        r.hunters.iter().find(|(id,_)|*id==key).map(|(_,life)|*life)
    })??;
    current(life).then_some(life)
}

pub(super) fn live_target(ctx:&MonsterContext<'_>,target:TargetHunter)->bool {
    // TargetHunter carries the bound request generation, not an FHL1 epoch.
    let Some(actor)=with_actor(ctx,|r|r.actor).flatten() else {return false};
    let Ok(epoch)=u32::try_from(target.generation) else {return false};
    live_hunter(ctx,Instance{quest:actor.quest,epoch,address:target.address})
}

pub enum Transfer { Sent(bool), Commit(Option<bool>) }
pub fn control(ctx:&MonsterContext<'_>, key:Control, event:Transfer)->State {
    if ctx.health().0==0 {return State::Ignored;}
    let observed=ctx.network_controller();
    with_actor(ctx,|r|{
        if r.actor!=Some(key.actor) {return State::Ignored;}
        let state=match event {
            Transfer::Sent(sent)=>r.transfer.get_or_insert(Lane::EMPTY).begin(key,||sent),
            Transfer::Commit(result)=>match &mut r.transfer {
                Some(lane)=>lane.controller(key,observed,result),
                None=>State::Ignored,
            },
        };
        if state!=State::Ignored {
            r.handoff=Some(state);
            r.destination=Some(key.destination);
        }
        state
    }).unwrap_or(State::Ignored)
}

/// FRT1 observes changes. It cannot positively acknowledge a handoff.
pub(super) fn on_lifecycle(event:&crate::ds_sdk::lifecycle::Event) {
    use crate::ds_sdk::lifecycle::{CONTROL,DEATH,DESTROY,AREA};
    if !event.has(CONTROL|DEATH|DESTROY|AREA) {return;}
    let sample=event.current;
    OWNER.with(|(_,active)|{
        let Some(h)=active.as_mut() else {return};
        let Some(i)=h.actors.iter().position(|&v|v==Some(sample.actor)) else {return};
        let Some(id)=h.admitted[i] else {return};
        if id.kind!=sample.kind || id.set_id!=sample.set_id || id.revision!=sample.revision {return;}
        let r=&mut h.receipts[i];
        r.targeting=Tracking::default();
        r.chosen_idle=None;
        h.targets[i].reset();
        h.tables[i].clear_target_and_publish(false);
        h.source_point[i]=None;
        h.source_band[i]=None;
        h.motion_receipt[i]=None;
        if event.has(DEATH|DESTROY|AREA) {
            r.invalidate();
        } else if r.handoff.is_none() || (r.handoff==Some(State::Committed) &&
                  (sample.local==0 || r.destination.map(u16::from)!=Some(sample.controller))) {
            // An unsolicited CONTROL edge ends the spawn lease even if the
            // same controller returns. A pending transaction still needs Commit.
            r.handoff=Some(State::Invalidated);
        }
    });
    #[cfg(all(feature="source-main",not(feature="native43-team-probe")))]
    if event.has(CONTROL)&&event.previous.local==1&&sample.local==0{super::settled::forget_actor(sample.actor);}
}

pub(super) fn retire(ctx:&MonsterContext<'_>) {
    with_actor(ctx,ActorReceipts::invalidate);
}

pub(super) fn observe(ctx:&MonsterContext<'_>) {
    let observed=ctx.network_controller();
    with_actor(ctx,|r|{
        if (r.handoff.is_none() && r.actor.is_some() && observed!=r.controller_at_bind) ||
           (r.handoff==Some(State::Committed) && observed!=r.destination) {
            r.handoff=Some(State::Invalidated);
        }
    });
}

/// No request in progress and an unchanged native owner, or a proven
/// transfer. This only gates the GU lane; it never commits a transfer.
pub(super) fn retail_owned(ctx:&MonsterContext<'_>)->bool {
    let observed=ctx.network_controller();
    ctx.locally_owned() && with_actor(ctx,|r|match r.handoff {
        None=>r.actor.is_some() && observed==r.controller_at_bind,
        Some(State::Committed)=>r.destination.is_some() && observed==r.destination,
        _=>false,
    }).unwrap_or(false)
}

pub(super) fn inhibition(ctx:&MonsterContext<'_>, original:Option<bool>)->Option<bool> {
    let observed=ctx.network_controller();
    with_actor(ctx,|r|match r.handoff {
        None=>original,
        Some(State::Started|State::Pending)=>Some(true),
        Some(State::Committed) if observed==r.destination=>original.or(Some(false)),
        _=>None,
    }).flatten()
}

/// Start at actual contact with the hunter. A constructed volume is not a hit.
pub fn contact(ctx:&MonsterContext<'_>, source:&RangeSpecialEvent, key:Hit, sent:bool)->State {
    if ctx.health().0==0 {return State::Ignored;}
    if !live_hunter(ctx,key.actors.hunter) {return State::Ignored;}
    match (source.source_row,source.original_reaction,key.reaction,key.attack) {
        (20|41,3,Reaction::Three,Attack::Attached(_)) if source.floor_point.is_none()=>{},
        (28,26,Reaction::TwentySix,Attack::World{..}) if source.floor_point.is_some()=>{},
        _=>return State::Ignored,
    }
    with_actor(ctx,|r|{
        if r.actor!=Some(key.actors.monster) || !key.valid() {return State::Ignored;}
        let hunter=key.actors.hunter;
        if let Some(s)=r.hits.iter_mut().find(|s|s.hunter==hunter && s.reaction==key.reaction) {
            return s.lane.begin(key,||sent);
        }
        let mut lane=Lane::EMPTY;
        let state=lane.begin(key,||sent);
        if state!=State::Ignored {r.hits.push(Stream{hunter,reaction:key.reaction,lane});}
        state
    }).unwrap_or(State::Ignored)
}

pub fn conclude(ctx:&MonsterContext<'_>, key:Hit, outcome:Outcome)->State {
    let outcome=if live_hunter(ctx,key.actors.hunter) {outcome} else {Outcome::Refused};
    with_actor(ctx,|r|{
        if r.actor!=Some(key.actors.monster) {return State::Ignored;}
        r.hits.iter_mut().find(|s|s.hunter==key.actors.hunter && s.reaction==key.reaction)
            .map_or(State::Ignored,|s|s.lane.conclude(key,outcome))
    }).unwrap_or(State::Ignored)
}


/// FNH1 watches only the installed attached HDE rows confirmed by the owner.
/// FHL quest generation is independent of the monster's request generation.
pub struct Attached {
    pub quest:u32,
    /// Installed HDE indices. Convert a Frontier row once with species::attack.
    pub rows:&'static [u16],
    pub hunters:[Option<(Instance,Life)>;4],
}
fn attached_row(src:u8)->bool {
    !matches!(src,20|83) && crate::species::CONTACTS.iter().any(|&(_,n,_)|n==src)
}
pub(super) fn watch(ctx:&MonsterContext<'_>,actor:Instance,inputs:Attached)->bool {
    let Some(api)=hit_receipt::api() else {return false};
    for (key,life) in inputs.hunters.into_iter().flatten() {
        if life.quest!=inputs.quest || !bind_hunter(ctx,key,life) {return false;}
    }
    // SDT147:83 uses independent world placement. Row 20 is a held
    // normalized placeholder; the body has no certified reaction-3 encoder.
    inputs.rows.iter().all(|&row|crate::species::ACTIVE_BODY_ROWS.iter().any(|&(src,native,_)|
        crate::species::attack(native)==row && attached_row(src))
        && (api.watch)(inputs.quest,actor.address,actor.epoch,row.into(),settled))
}

pub(super) fn capture(ctx:&MonsterContext<'_>,hit:&mhgu_sdk::monster::hit::HunterHit<'_>)->bool {
    let player=hit.hunter();
    let address=player.actor_address();
    // A collateral hit can precede detection as the primary target.
    if let Some((reader,q))=super::with_controller(ctx,|h,i,_|{
        Some((h.targets[i].retail_reader()?,h.hunter_session?))
    }).flatten() {
        if !player.is_quest() || !unsafe{player.is_alive()} ||
           player.area()!=ctx.character().area() {return false;}
        let Some(bus)=hunter::lifecycle() else {return false};
        let mut life=(bus.current)(q,address);
        if life.actor==0 {life=(bus.born)(q,address);}
        if !(0..4).any(|slot|unsafe{crate::ds_sdk::predation::life_at(reader.0,q,slot)}==Some(life))
            || bind_registered(ctx,life).is_none() {return false;}
        return hit_receipt::capture(life,ctx,hit);
    }
    let born=with_actor(ctx,|r|r.hunters.iter().find(|(k,_)|k.address==address)
        .map(|(_,life)|*life)).flatten();
    born.is_some_and(|life|current(life) && hit_receipt::capture(life,ctx,hit))
}

// Settlement callbacks only copy the report. No SDK calls under the actor lock.
extern "C" fn settled(report:&Report) {
    OWNER.with(|(_,active)|{
        let Some(h)=active.as_mut() else {return};
        let Some(i)=h.actors.iter().position(|&a|a==Some(report.owner)) else {return};
        let r=&mut h.receipts[i];
        if !r.actor.is_some_and(|a|a.epoch==report.owner_epoch) ||
            !r.hunters.iter().any(|(_,life)|*life==report.life) {return;}
        r.reports.retain(|v|v.life!=report.life || v.attack_generation!=report.attack_generation ||
                           v.row!=report.row || v.serial!=report.serial);
        r.reports.push(*report);
    });
}

/// Only the exact native attack can consume this observation. A GU recoil
/// is not evidence of an executed source reaction 3 or 26.
pub fn take_report(ctx:&MonsterContext<'_>,hunter:Instance,row:u16,serial:u16,generation:u32)->Option<Report> {
    if !live_hunter(ctx,hunter) {return None;}
    with_actor(ctx,|r|{
        let (_,life)=r.hunters.iter().find(|(key,_)|*key==hunter)?;
        let i=r.reports.iter().position(|v|v.life==*life && v.attack_generation==generation &&
            v.row==u32::from(row) && v.serial==u32::from(serial))?;
        Some(r.reports.swap_remove(i))
    }).flatten()
}

pub(super) fn end_session(session:Option<u32>) {
    if let (Some(q),Some(bus))=(session.filter(|&q|q!=0),hunter::states()) {(bus.end)(q);}
}

/// Called only by the formal QDL host, after the real spawn is admitted.
/// Never use the QDL number or the request epoch as an FHL1 quest.
#[cfg(feature="source-main")]
#[repr(C)]
struct LaunchRule{quest:u32,owner:u32,epoch:u32,native_row:u32,source_row:u16,source_family:u16}
#[cfg(feature="source-main")]
#[repr(C)]
struct LaunchApi{bind:extern "C" fn(&LaunchRule)->bool,ready:extern "C" fn(&LaunchRule)->bool}
#[cfg(feature="source-main")]
fn launch_api()->Option<&'static LaunchApi>{unsafe{mhgu_sdk::service::find_on_game_thread(c"dongshu::FrontierLaunchReactionV1",u32::from_le_bytes(*b"FLA1"))}}
#[cfg(feature="source-main")]
const LAUNCH40_ROWS:[(u16,u32);4]=[(10,158),(78,159),(79,160),(85,161)];
#[cfg(feature="source-main")]
pub(crate) fn current_hunter_session(c:&MonsterContext<'_>)->Option<u32>{super::with_observed_hunt(c,|h|h.hunter_session).flatten().filter(|&q|q!=0)}

#[cfg(feature="source-main")]
#[inline(never)]
pub(crate) fn launch_ready(ctx:&MonsterContext<'_>,source:u16)->bool{
 let Some((_,row))=LAUNCH40_ROWS.iter().find(|x|x.0==source)else{return false};
 let Some((a,q))=super::with_admitted_controller(ctx,|h,i,_|Some((h.receipts[i].actor?,h.hunter_session?))).flatten()else{return false};
 let r=LaunchRule{quest:q,owner:a.address,epoch:a.epoch,native_row:*row,source_row:source,source_family:147};
 launch_api().is_some_and(|api|(api.ready)(&r))
}
#[cfg(feature="source-main")]
pub(crate) fn launch_peer_ready(ctx:&MonsterContext<'_>,row:u16)->bool{
 if ctx.locally_owned(){return false}let Some((src,_))=LAUNCH40_ROWS.iter().find(|x|x.1==u32::from(row))else{return false};
 let Some(q)=super::with_observed_hunt(ctx,|h|h.hunter_session).flatten().filter(|&q|q!=0)else{return false};let Some(epoch)=crate::pair_inputs::native_generation(ctx.spawn()).and_then(|x|u32::try_from(x).ok())else{return false};
 launch_api().is_some_and(|api|(api.ready)(&LaunchRule{quest:q,owner:ctx.actor_address(),epoch,native_row:u32::from(row),source_row:*src,source_family:147}))
}
pub(super) fn start_session(ctx:&MonsterContext<'_>,actor:Instance)->Option<u32> {
    let bus=hunter::lifecycle()?;
    hunter::states()?;
    let previous=super::with_observed_hunt(ctx,|h|h.hunter_session)?;
    let q=match previous {
        Some(q)=>q,
        None=>{
            let q=(bus.begin)();
            // FHL1 returns zero for unavailable/refused begin. Never cache
            // that as a real session; the same identity may retry, but it
            // may not borrow, close, or claim another host's live session.
            if q==0{return None}
            if super::with_observed_hunt(ctx,|h|h.hunter_session=Some(q)).is_none() {
                end_session(Some(q));
                return None;
            }
            q
        }
    };
    if q==0 {return None;}
    let api=hit_receipt::api()?;
    for &(src,row,_) in crate::species::ACTIVE_BODY_ROWS {
        if attached_row(src) &&
           !(api.watch)(q,actor.address,actor.epoch,crate::species::attack(row).into(),settled) {
            return None;
        }
    }
    #[cfg(feature="source-main")] if let Some(launch)=launch_api(){
        for &(source,row) in &LAUNCH40_ROWS{
           // Receipt must be registered BEFORE native HDE construction. Missing
           // launch owner never blocks unrelated ordinary AI.
           if (api.watch)(q,actor.address,actor.epoch,row,settled){
             let _=(launch.bind)(&LaunchRule{quest:q,owner:actor.address,epoch:actor.epoch,native_row:row,source_row:source,source_family:147});
           }
        }
    }
    Some(q)
}

/// Remote monster identity only. Actual FNH watches are attached before
/// a genuine local hunter receives a native hit; never issue remote AI or attack.
#[cfg(feature="source-main")]
pub(super) fn start_peer(ctx:&MonsterContext<'_>)->bool{
    if ctx.locally_owned()||ctx.health().0==0{return false}
    let Some(attempt)=observed_attempt(ctx)else{return false};
    let Some(epoch)=crate::pair_inputs::native_generation(ctx.spawn()).and_then(|v|u32::try_from(v).ok()).filter(|v|*v!=0)else{return false};
    let Ok(quest)=u32::try_from(attempt.get())else{return false};let actor=Instance{quest,epoch,address:ctx.actor_address()};
    // A late observed peer has no QDL ordinal, so no ActorReceipts lane. FNH1
    // validates the real raw owner/epoch independently and still feeds FLA1.
    (super::with_observed_slot(ctx,|_,_|()).is_none()||bind(ctx,actor))&&start_session(ctx,actor).is_some()
}

/// Actual local player hit from a remote-owned monster. The roster member
/// and native generation must both be live. Never consume remote player HP.
#[cfg(feature="source-main")]
pub fn capture_peer(ctx:&MonsterContext<'_>,hit:&mhgu_sdk::monster::hit::HunterHit<'_>,base:u32)->bool{
    if ctx.locally_owned(){return false}
    let player=hit.hunter();let address=player.actor_address();
    let Some(m)=player.member().filter(|m|m.role==mhgu_sdk::hunter::party::Role::Player&&m.current()&&m.generation!=0)else{return false};
    if unsafe{mhgu_sdk::hunter::Hunter::local()}.is_none_or(|h|h.actor_address()!=address)||!player.is_quest()||!unsafe{player.is_alive()}||player.area()!=ctx.character().area(){return false}
    let Some(q)=super::with_observed_hunt(ctx,|h|h.hunter_session).flatten().filter(|&q|q!=0)else{return false};
    let Some(saved)=super::with_observed_hunt(ctx,|h|h.census_members26.get(m.index()).copied()).flatten()else{return false};
    let first=saved.is_none_or(|(old,_)|old!=m);
    let Some(life)=(unsafe{crate::ds_sdk::predation::controlled_life_at(base,q,m,first)})else{return false};
    if saved.is_some_and(|(old,l)|old!=m&&old.actor==m.actor&&l==life){return false}
    if super::with_observed_hunt(ctx,|h|{let Some(v)=h.census_members26.get_mut(m.index())else{return false};if h.hunter_session!=Some(q)||*v!=saved{return false}*v=Some((m,life));true})!=Some(true){return false}
    if super::with_observed_slot(ctx,|_,_|()).is_some()&&bind_registered(ctx,life).is_none(){return false}
    hit_receipt::capture(life,ctx,hit)
}

/// Only a live primary roster member can be proposed to retail. The
/// collision and hold are evaluated by GU after the front actually starts.
pub(super) fn candidate(ctx:&MonsterContext<'_>,base:u32)->Option<TargetHunter> {
    let q=super::with_controller(ctx,|h,_,_|h.hunter_session)??;
    let (address,_)=super::selected_hunter(ctx)?;
    let slot=ctx.primary_hunter()?;
    let player=ctx.primary_hunter_actor()?;
    if q==0 || !unsafe{player.is_alive()} {return None;}
    let bus=hunter::lifecycle()?;
    let mut life=(bus.current)(q,address);
    if life.actor==0 {life=(bus.born)(q,address);}
    if unsafe{crate::ds_sdk::predation::life_at(base,q,slot)}!=Some(life) {return None;}
    bind_registered(ctx,life)
}

fn bind_registered(ctx:&MonsterContext<'_>, life:Life)->Option<TargetHunter> {
    let address=life.hunter;
    let who=with_actor(ctx,|r|{
        if let Some((key,_))=r.hunters.iter().find(|(_,born)|*born==life) {return Some(*key);}
        r.next_hunter=r.next_hunter.checked_add(1)?;
        Some(Instance{quest:r.actor?.quest,epoch:r.next_hunter,address})
    })??;
    bind_hunter(ctx,who,life).then_some(TargetHunter{address,generation:who.epoch.into()})
}


#[cfg(feature="source-main")]
pub(super) fn committed_checkpoint48(actor:Instance,controller:u8,watch:super::settled::Watch,hp:(u32,u32),tracking:Tracking,chosen_idle:Option<(mhgu_sdk::monster::ActionId,u16)>)->ActorReceipts{
 // Local native damage watch has independently accepted the exact current HP.
 // No remote generation/sequence or synthetic settled hit is imported.
 ActorReceipts{actor:Some(actor),targeting:tracking,chosen_idle,controller_at_bind:Some(controller),handoff:Some(State::Committed),destination:Some(controller),damage_watch_attempted:true,damage_watch:Some(watch),settled_hp:Some(hp),observed26:Some(HealthObservation26{gaps:0,sequence:0,hp}),..Default::default()}
}
#[cfg(feature="source-main")]impl ActorReceipts{
 pub(super) fn checkpoint_tracking49(&self)->(mhfz_sdk::monster::target::TrackingCheckpoint,u32){
 let chosen=self.chosen_idle.map_or(u32::MAX,|(a,seed)|u32::from(a.group)|(u32::from(a.slot)<<8)|(u32::from(seed)<<16));(self.targeting.checkpoint(),chosen)
 }
}
