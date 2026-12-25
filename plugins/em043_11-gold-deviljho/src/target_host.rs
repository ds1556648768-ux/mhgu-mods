//! Source v156/v226 -> v157/v158/v227/v228. No GU target or elapsed-time fallback.
use super::{ControllerEvent, ControllerResult, MonsterContext, ActionId, with_controller,
    receipts, source_controller_event, source_clock_epoch};
use crate::target_action::*;
use super::predation::{Reader,Attempt,Outcome};

use mhgu_sdk::monster::TransitionMode;

/// Source observations/actions supplied by the registered combat owner.
/// Native calls always run outside OWNER. The source mode-4 publisher is
/// distinct from the GU dispatcher and cannot be inferred from GU Sync.
pub struct Hooks {
    /// Resolve the admitted request-service monster identity at spawn.
    pub instance:fn(&MonsterContext<'_>)->Option<super::pending::Instance>,
    /// Return the existing lifecycle owner's born receipt, never synthesize one.
    pub born:fn(&MonsterContext<'_>,TargetHunter)->Option<receipts::Life>,
    pub attached:fn(&MonsterContext<'_>)->Option<receipts::Attached>,
    pub playback:fn(&mut MonsterContext<'_>,u16)->bool,
    pub frame:fn(&MonsterContext<'_>,u64)->Option<TargetFrame>,
    pub playback_event:fn(&mut MonsterContext<'_>,PlaybackEvent)->bool,
    pub turn:fn(&mut MonsterContext<'_>,TargetTurn)->bool,
    pub snapshot:fn(&MonsterContext<'_>)->Option<TargetSnapshot>,
    pub commit_selection:fn(&mut MonsterContext<'_>,TargetSelection)->bool,
    /// 81B4A81C (57/60) or the held check +528 (58). Missing
    /// qualification is distinct from a committed negative result.
    pub ordinary_target:fn(&mut MonsterContext<'_>,(u8,u8),u64)->Option<crate::ordinary_branch::TargetOutcome>,
    pub held:fn(&MonsterContext<'_>,TargetHunter)->Option<HeldTarget>,
    pub prepare:fn(&mut MonsterContext<'_>,TargetHunter)->Option<Option<TargetHunter>>,
    pub inhibited:fn(&MonsterContext<'_>)->Option<bool>,
    pub publish_request:fn(&mut MonsterContext<'_>,u8,u8,u8)->bool,
    /// 81B4A54E calls 81B4A44C(0) again. None = no observation,
    /// Some(None) = actual null lookup, for which v693 is skipped.
    pub lock:fn(&mut MonsterContext<'_>)->Option<Option<TargetHunter>>,
    pub reset:fn(&mut MonsterContext<'_>)->bool,
    pub motion_fence:fn(&MonsterContext<'_>)->Option<bool>,
    pub recovery:fn(&MonsterContext<'_>)->Option<Recovery>,
    pub dispatch_recovery:fn(&mut MonsterContext<'_>,ControllerResult)->bool,
}
pub struct Recovery {pub inhibited_2739:bool,pub blocked_2733:bool,pub status8:bool}

#[derive(Default)]
pub(super) struct Driver {
    hooks:Option<&'static Hooks>,
    entry:Option<(ActionId,u64)>,
    active:Option<((ActionId,u16),Stage)>,
    reader:Option<Reader>,
    pub(super) feed:Option<super::feeding::FeedClock>,
    pub(super) predation:Option<Attempt>,
    // The source controller can retain its target after GU released the
    // hunter. This is never consulted as proof of an ongoing native hold.
    pub(super) locked:Option<TargetHunter>,
    pending_recovery:Option<((ActionId,u16),u64,ControllerResult)>,
    retail_return:Option<(ActionId,u16)>,
}
impl Driver {
    pub(super) fn take_entry(&mut self,action:ActionId,epoch:u64)->bool {
        if self.entry!=Some((action,epoch)) {return false;} self.entry=None;true
    }
    pub(super) fn tracking_open(&self)->bool {
        self.reader.is_some() && self.predation.is_none() && self.locked.is_none()
            && matches!(self.active,None|Some((_,Stage::Done)))
    }
    pub(super) fn retail_reader(&self)->Option<Reader> {
        if self.hooks.is_some() {None} else {self.reader}
    }
    pub(super) fn reset(&mut self) {self.feed=None;self.predation=None;self.locked=None;self.active=None;self.entry=None;self.pending_recovery=None;self.retail_return=None;}
    pub(super) fn clear_lock(&mut self) {
        self.locked=None;
        self.retail_return=None;
    }
    pub(super) fn begin(&mut self,action:ActionId,epoch:u64) {
        self.feed=None;
        self.active=None;
        self.pending_recovery=None;
        self.entry=Some((action,epoch));
    }
}
enum Stage { Ordinary((u8,u8),u8), M49Decision, AwaitRecovery, Acquire(TargetSequence), AwaitPrevious, AwaitEnd, Done }

pub(super) unsafe fn attach(ctx:&MonsterContext<'_>,hooks:&'static Hooks,text:u32)->bool {
    if !super::owns_spawn(ctx) {return false;}
    let Some(actor)=(hooks.instance)(ctx) else {return false};
    if !receipts::bind(ctx,actor) {return false;}
    if let Some(inputs)=(hooks.attached)(ctx) {
        if !receipts::watch(ctx,actor,inputs) {return false;}
    }
    with_controller(ctx,|h,i,_|{
        if h.live[i].is_none() {return false;}
        h.targets[i].reader=Some(unsafe{Reader::new(text)});
        h.targets[i].hooks=Some(hooks);
        true
    }).unwrap_or(false)
}

/// Bind the monster only. Hunter identity is resolved on the attack edge,
/// since the primary slot can change between spawn and a later request.
pub(super) unsafe fn attach_retail(ctx:&MonsterContext<'_>,text:u32)->bool {
    let Some(attempt)=super::admitted_attempt(ctx) else {return false};
    let Some(epoch)=crate::pair_inputs::native_generation(ctx.spawn()) else {return false};
    let Ok(quest)=u32::try_from(attempt.get()) else {return false};
    let actor=super::pending::Instance{quest,epoch:epoch as u32,address:ctx.actor_address()};
    if text==0 || !receipts::bind(ctx,actor) {return false;}
    // Native incoming-damage attribution starts at this admitted birth, not
    // after optional outgoing-hunter receipt providers load/register watches.
    // The birth helper is deliberately one-shot at original epoch zero; no
    // retry on a later HP baseline and no fabrication of prior hits.
    #[cfg(not(feature="native43-team-probe"))]
    {super::settled::birth(ctx);}
    if receipts::start_session(ctx,actor).is_none(){return false;}
    super::with_admitted_controller(ctx,|h,i,_|{
        if h.live[i].is_none() {return false;}
        h.targets[i].reader=Some(unsafe{Reader::new(text)});
        true
    }).unwrap_or(false)
}

struct Native<'a,'c> {
    ctx:&'a mut MonsterContext<'c>,
    hooks:&'static Hooks,
    epoch:u64,
}
impl TargetActionIo for Native<'_,'_> {
    fn turn(&mut self,turn:TargetTurn)->Option<()> {(self.hooks.turn)(self.ctx,turn).then_some(())}
    fn target_snapshot(&mut self)->Option<TargetSnapshot> {
        let mut snapshot=(self.hooks.snapshot)(self.ctx)?;
        snapshot.inhibited=receipts::inhibition(self.ctx,Some(snapshot.inhibited))?;
        Some(snapshot)
    }
    fn select_target(&mut self,s:TargetSelection)->Option<()> {
        if let Some(target)=s.target {
            let actor=with_controller(self.ctx,|h,i,_|h.receipts[i].actor).flatten()?;
            let born=(self.hooks.born)(self.ctx,target)?;
            let who=super::pending::Instance{quest:actor.quest,epoch:u32::try_from(target.generation).ok()?,
                                            address:target.address};
            receipts::bind_hunter(self.ctx,who,born).then_some(())?;
        }
        if !(self.hooks.commit_selection)(self.ctx,s) {return None;}
        // This method runs only with source Hooks and an already accepted
        // 81B4A632 selection. A GU read-only observation is not a veto:
        // attach() also installs that reader for every source-backed actor.
        // v156 and v221 both write +520 and the sticky CC4 bit here. No
        // 248/249/250 table is published until v157/v227 actually re-lock.
        source_controller_event(self.ctx,self.epoch,
            ControllerEvent::TargetSelected(s.target.map(|t|t.address)))?;
        Some(())
    }
    fn held_target(&mut self,h:TargetHunter)->Option<HeldTarget> {
        receipts::live_target(self.ctx,h).then_some(())?;
        (self.hooks.held)(self.ctx,h)
    }
    fn prepare_hold(&mut self,h:TargetHunter)->Option<Option<TargetHunter>> {
        receipts::live_target(self.ctx,h).then_some(())?;
        (self.hooks.prepare)(self.ctx,h)
    }
    fn transition_open(&mut self)->Option<bool> {
        receipts::inhibition(self.ctx,(self.hooks.inhibited)(self.ctx)).map(|v|!v)
    }
    fn request_followup(&mut self,g:u8,s:u8,mode:u8)->bool {
        let Some(parent)=crate::native_motion::source_key(self.ctx.current_action()) else {return false};
        let verified=crate::species::DERIVATIVES.contains(&(parent,(g,s),mode));
        #[cfg(feature="source-main")] let verified=verified||crate::native_motion::pursuit_derivative(parent,(g,s),mode);
        if !verified{return false;}
        let Some(&(slot,_,_))=crate::species::ROUTES.iter().find(|(_,src,_)|*src==(g,s)) else {return false};
        let dest=ActionId::new(3,slot);
        if crate::native_motion::source_key(dest)!=Some((g,s)) {return false;}
        if let Some(start)=crate::ordinary_branch::opening((g,s)) {
            if !crate::native_motion::resolved_binding(dest).is_some_and(|r|r.clip==start.clip) {return false;}
        }
        (self.hooks.publish_request)(self.ctx,g,s,mode) &&
            self.ctx.request_action(dest,TransitionMode::Interrupt)
    }
}

impl Native<'_,'_> {
    fn recover(&mut self,source_group:u8,fence:Option<(ActionId,u16)>)->Option<bool> {
        let action=self.ctx.current_action();
        let seed=self.ctx.action_seed();
        let pending=with_controller(self.ctx,|h,i,_|h.targets[i].pending_recovery)?;
        if let Some((old,last,result))=pending {
            if old!=(action,seed) || last>=self.epoch {return Some(false);}
            return Some(self.dispatch_recovery((action,seed),result));
        }
        let r=(self.hooks.recovery)(self.ctx)?;
        let inhibited_2739=receipts::inhibition(self.ctx,Some(r.inhibited_2739))?;
        if let Some((action,clip))=fence {
            super::take_source_motion_end(self.ctx,action,clip).then_some(())?;
        }
        let result=source_controller_event(self.ctx,self.epoch,ControllerEvent::Recovery{
            inhibited_2739,blocked_2733:r.blocked_2733,status8:r.status8,source_group})?;
        Some(self.dispatch_recovery((action,seed),result))
    }

    // A rejected request retries the same v666 decision on the same action
    // instance. Do not reapply rage entry, change counters or consume a fence.
    fn dispatch_recovery(&mut self,edge:(ActionId,u16),result:ControllerResult)->bool {
        let sent=(self.hooks.dispatch_recovery)(self.ctx,result);
        if (self.ctx.current_action(),self.ctx.action_seed())==edge {
            with_controller(self.ctx,|h,i,_|h.targets[i].pending_recovery=
                (!sent).then_some((edge,self.epoch,result)));
        }
        sent
    }

    fn enter(&mut self,action:ActionId,source:u8)->Option<Stage> {
        if let Some(kind)=TargetAction::from_slot(action.slot) {
            // Source-backed acquisition must play the source motion, follow
            // its own turn/events, then decide at the observed source frame.
            // update() owns the separate, feature-gated donor diagnostic.
            // The presence of a GU observation reader does not authorize a
            // donor attack or the original miss derivative at phase zero.
            let point=if kind==TargetAction::M137 {
                let p=super::original_yaw_point(self.ctx)?;
                Some((crate::directional::committed_bearing(self.ctx,p)?,self.ctx.yaw()))
            } else {None};
            let sequence=TargetSequence::new(kind,point)?;
            (self.hooks.playback)(self.ctx,crate::species::motion(kind.motion().into())).then_some(Stage::Acquire(sequence))
        } else if matches!(source,7|77) {
            // 81B4A600 writes CC4 |= 6. Publish before 816A444C, while
            // the original M137/M165 is still playing.
            let locked=(self.hooks.lock)(self.ctx)?;
            if locked.is_some_and(|h|!receipts::live_target(self.ctx,h)) {return None;}
            source_controller_event(self.ctx,self.epoch,ControllerEvent::TargetLock(locked.map(|h|h.address)))?;
            if locked.is_some() {
                (self.hooks.reset)(self.ctx).then_some(())?;
            }
            Some(Stage::AwaitPrevious)
        } else {
            source_controller_event(self.ctx,self.epoch,ControllerEvent::ClearAndPublish)?;
            (self.hooks.reset)(self.ctx).then_some(())?;
            (self.hooks.playback)(self.ctx,crate::species::motion(139)).then_some(Stage::AwaitEnd)
        }
    }

    // Once the native end fence has fired, a delayed target answer must
    // neither replay M49 nor consume its end event a second time.
    fn m49_decision(&mut self)->Option<Stage> {
        if self.ctx.character().packed_motion()!=crate::species::motion(49) {return None;}
        if self.transition_open()!=Some(true) {return Some(Stage::M49Decision);}
        let Some(target)=(self.hooks.ordinary_target)(self.ctx,(3,58),self.epoch) else {
            return Some(Stage::M49Decision);
        };
        let (g,s,mode)=crate::ordinary_branch::m49_continuation(1,false,true,Some(target))?;
        if self.request_followup(g,s,mode) {Some(Stage::Done)}
        else if s==10 {Some(Stage::Ordinary((3,58),2))}
        else {None}
    }

    fn advance(&mut self,action:ActionId,stage:Stage)->Option<Stage> {
        match stage {
            Stage::Acquire(mut seq)=>{
                let Some(frame)=(self.hooks.frame)(self.ctx,self.epoch) else {
                    // No observation yet: no action or FX, and no permanent
                    // transition to Done while awaiting this same action.
                    return Some(Stage::Acquire(seq));
                };
                let kind=TargetAction::from_slot(action.slot)?;
                if frame.epoch<self.epoch {return Some(Stage::Acquire(seq));}
                if frame.epoch!=self.epoch || frame.motion!=kind.motion() ||
                    !frame.valid() {return None;}
                // GU can sample twice per source update. Guard the complete
                // native playback event batch, not just the AI half below.
                if !seq.fresh_epoch(frame.epoch) {return Some(Stage::Acquire(seq));}
                for event in kind.playback_events(frame).into_iter().flatten() {
                    (self.hooks.playback_event)(self.ctx,event).then_some(())?;
                }
                seq.step(frame,self)?;
                Some(Stage::Acquire(seq))
            }
            Stage::M49Decision=>self.m49_decision(),
            Stage::Ordinary(key,phase)=>{
                use crate::ordinary_branch::{target_continuation,m49_continuation};
                let retry=Stage::Ordinary(key,phase);
                let m49=key==(3,58);
                let mut sample=None;
                if phase==1 {
                    if m49 {
                        if self.ctx.character().packed_motion()!=crate::species::motion(49) {return None;}
                        if (self.hooks.motion_fence)(self.ctx)!=Some(true) {return Some(retry);}
                        return self.m49_decision();
                    } else {
                        let Some(frame)=(self.hooks.frame)(self.ctx,self.epoch) else {return Some(retry)};
                        if frame.epoch!=self.epoch || crate::species::motion(frame.motion.into())!=self.ctx.character().packed_motion() {return None;}
                        sample=Some(frame.current);
                        if !frame.controls_open || !frame.current.is_finite() || frame.current<160. {return Some(retry);}
                    }
                }
                if self.transition_open()!=Some(true) {return Some(retry);}
                let target=if m49 {None} else {
                    let Some(target)=(self.hooks.ordinary_target)(self.ctx,key,self.epoch) else {return Some(retry)};
                    Some(target)
                };
                let request=if m49 {m49_continuation(phase,false,true,target)}
                            else {target_continuation(key,phase,sample.is_some(),sample.unwrap_or_default(),false,target)};
                let (g,s,mode)=request?;
                if self.request_followup(g,s,mode) {Some(Stage::Done)}
                else {Some(Stage::Ordinary(key,2))}
            }
            Stage::Done=>Some(Stage::Done),
            Stage::AwaitRecovery=>Some(if self.recover(3,None)==Some(true) {Stage::Done} else {Stage::AwaitRecovery}),
            other if (self.hooks.motion_fence)(self.ctx)!=Some(true)=>Some(other),
            Stage::AwaitPrevious=>(self.hooks.playback)(self.ctx,crate::species::motion(138)).then_some(Stage::AwaitEnd),
            Stage::AwaitEnd=>{
                Some(if self.recover(3,None)==Some(true) {Stage::Done} else {Stage::AwaitRecovery})
            }
        }
    }
}

fn active_hooks(ctx:&MonsterContext<'_>)->Option<(&'static Hooks,u64)> {
    with_controller(ctx,|h,i,epoch|{
        if h.live[i]?.epoch!=epoch {return None;}
        Some((h.targets[i].hooks?,epoch))
    })?
}

/// Genuine source +520 selection, original 5000-unit qualifier and commit for the M25 owner.
#[cfg(feature="source-main")]
pub(super) fn original_pursuit_target(c:&mut MonsterContext<'_>,src:(u8,u8),tick:u64,refresh:bool)->Option<crate::ordinary_branch::TargetOutcome>{
    if !matches!(src,(3,83..=85)) || crate::native_motion::source_key(c.current_action())!=Some(src){return None}
    let (hooks,now)=active_hooks(c)?;if now!=tick{return None}
    if refresh {
        let mut ss=(hooks.snapshot)(c)?;ss.inhibited=receipts::inhibition(c,Some(ss.inhibited))?;
        let selected=ss.select();
        if let Some(hunter)=selected.target{
            let a=with_controller(c,|h,i,_|h.receipts[i].actor).flatten()?;
            let who=super::pending::Instance{quest:a.quest,epoch:u32::try_from(hunter.generation).ok()?,address:hunter.address};
            receipts::bind_hunter(c,who,(hooks.born)(c,hunter)?).then_some(())?;
        }
        // Unlike v156, this source path does not set persistent CC4.4 just for choosing a hunter.
        if !(hooks.commit_selection)(c,selected){return None}
    }
    (hooks.ordinary_target)(c,src,now)
}
#[cfg(feature="source-main")]
pub(super) fn target_hooks24(c:&MonsterContext<'_>)->bool{active_hooks(c).is_some()}
pub(crate) fn branch_request(ctx:&mut MonsterContext<'_>,request:(u8,u8,u8))->Option<ActionId> {
    let (hooks,epoch)=active_hooks(ctx)?;
    let (g,s,mode)=request;
    let slot=crate::species::ROUTES.iter().find(|(_,key,_)|*key==(g,s))?.0;
    let mut io=Native{ctx,hooks,epoch};
    io.request_followup(g,s,mode).then_some(ActionId::new(3,slot))
}

pub(super) fn attached(ctx:&MonsterContext<'_>)->bool {
    with_controller(ctx,|h,i,epoch|h.live[i].is_some_and(|v|v.epoch==epoch) &&
        h.targets[i].reader.is_some() && h.receipts[i].actor.is_some()).unwrap_or(false)
}

pub(super) fn finish_fixed(ctx:&mut MonsterContext<'_>,action:ActionId,row:crate::native_motion::Binding) {
    let Some((hooks,epoch))=active_hooks(ctx) else {
        if attached(ctx) && can_continue(ctx) &&
           super::take_source_motion_end(ctx,action,row.clip) {
            // Resume the exact call site (including a remaining macro).
            ctx.resume_emc();
        }
        return;
    };
    let mut io=Native{ctx,hooks,epoch};
    let _=io.recover(row.source.0,Some((action,row.clip)));
}

// Only the ordinary fall-through is executable without the original
// mode-4 publisher. Do not consume a fence on a pending transition.
pub(super) fn can_continue(ctx:&MonsterContext<'_>)->bool {
    if !receipts::retail_owned(ctx) {return false;}
    with_controller(ctx,|h,i,epoch|{
        let live=h.live[i]?;
        let r=&h.receipts[i];let active=live.rage.flag_2726()!=0;
        if !r.sampled_owner26()||live.epoch!=epoch||
            (!active&&live.flags&8==0&&(r.damage_unknown||live.rage.pending_exact27()!=Some(false)))||
            (active&&live.rage.positive_timer()!=Some(true)){return None;}
        let slots=&h.tables[i];
        if !slots.known_bit4()? {return Some(true);}
        Some(!crate::controller_route::target_recovery_due(slots.known_bit4()?,slots.target_count()?,
            crate::pair_inputs::host_readback::TARGET_RECOVERY_LIMIT))
    }).flatten()==Some(true)
}

pub(super) fn observe_predation(ctx:&mut MonsterContext<'_>) {
    let Some((mut attempt,reader,hooks,epoch))=with_controller(ctx,|h,i,epoch|{
        let d=&mut h.targets[i];
        Some((d.predation.take()?,d.reader?,d.hooks,epoch))
    }).flatten() else {return};
    // No GU call under the owner lock. Native completion, interruption and
    // release never enqueue a replacement monster or hunter animation.
    let outcome=attempt.sample(ctx,reader);
    match outcome {
        Outcome::Locked(hunter)=>{
            // Track GU release independently. Only the second source scan
            // (81B4A54E) can publish the target tables for this hunter Life.
            with_controller(ctx,|h,i,_|h.targets[i].locked=Some(hunter));
            if let Some(hooks)=hooks && let Some(result)=(hooks.lock)(ctx)
                && result.is_none_or(|v|v==hunter && receipts::live_target(ctx,v)) {
                let event=ControllerEvent::TargetLock(result.map(|v|v.address));
                if source_controller_event(ctx,epoch,event).is_some() && result.is_some() {
                    (hooks.reset)(ctx);
                }
            }
        }
        Outcome::NativeEnd=>{
            // Preserve the source bit as observed. GU owns release.
            // Only resume the selector
            // at the proven idle edge, never replace a new action.
            let edge=(ctx.current_action(),ctx.action_seed());
            with_controller(ctx,|h,i,_|h.targets[i].retail_return=Some(edge));
            return;
        }
        Outcome::Miss|Outcome::Interrupted=>{
            with_controller(ctx,|h,i,_|h.targets[i].clear_lock());
            source_controller_event(ctx,epoch,ControllerEvent::ClearAndPublish);
            return;
        }
        Outcome::Waiting=>{}
    }
    with_controller(ctx,|h,i,_|h.targets[i].predation=Some(attempt));
}

/// Restrict the native ordinary route to an actual same-area GU detection
/// and matching FHL1 slot. No cached coordinate or hold inference.
pub(super) fn refresh_target(ctx:&MonsterContext<'_>) {
    let Some((reader,lock))=with_controller(ctx,|h,i,_|{
        let d=&h.targets[i];
        if d.hooks.is_some() || d.predation.is_some() {return None;}
        Some((d.reader?,d.locked))
    }).flatten() else {return};
    let target=if ctx.in_battle() && receipts::retail_owned(ctx) {
        receipts::candidate(ctx,reader.0)
    } else {None};
    if let Some(old)=lock && (!receipts::live_target(ctx,old) || target!=Some(old)) {
        with_controller(ctx,|h,i,_|{
            h.targets[i].clear_lock();
            h.tables[i].clear_target_and_publish(false);
        });
    }
    let actual=crate::directional::live_primary_member(ctx);
    super::with_source_point(ctx,|route|{
        use super::PointOrigin::*;
        // A source assignment belongs to that exact hunter generation. Before
        // R66 even a new native primary could never replace it, so later
        // range/yaw queries failed permanently against the old holder.
        if route.is_some_and(|v|matches!(v.origin,Source(_))&&actual==Some((v.member,v.area))) {return;}
        let (Some(target),Some((member,area)))=(target,actual) else {*route=None;return};
        if member.actor!=target.address{*route=None;return}
        let slot=member.slot;
        if route.is_some_and(|v|v.member==member&&v.area==area &&
            matches!(v.origin,Retail(old,s) if old==target && s==slot)) {return;}
        // Actual GU primary fallback already exists: never forge a second
        // original publisher, or move the old actor's B24 to the new target.
        *route=Some(super::SourcePointRoute{origin:Retail(target,slot),
            holder:target.address,member,area,committed_b24:None});
    });
}

/// Commit on the same native return edge, after the live target has been
/// refreshed. Loss of this action or a different hunter retires the receipt.
pub(super) fn resume_retail_return(ctx:&mut MonsterContext<'_>) {
    let current=(ctx.current_action(),ctx.action_seed());
    let Some((lock,route,source))=with_controller(ctx,|h,i,_|{
        let driver=&mut h.targets[i];
        if driver.retail_return?!=current {
            driver.clear_lock();
            driver.pending_recovery=None;
            return None;
        }
        Some((driver.locked?,h.source_point[i],driver.hooks.is_some()))
    }).flatten() else {return};
    // A different hunter can occupy the same GU slot while the recover
    // request is waiting. Do not replay the previous hunter's decision.
    let same=route.is_some_and(|r|r.area==ctx.character().area() && match r.origin {
        super::PointOrigin::Source(_)=>source && r.holder==lock.address,
        super::PointOrigin::Retail(target,_)=>cfg!(feature="native43-team-probe") && target==lock,
    });
    if !same || !receipts::live_target(ctx,lock)
        || ctx.primary_hunter_actor().is_some_and(|v|v.actor_address()!=lock.address) {
        with_controller(ctx,|h,i,_|{
            let driver=&mut h.targets[i];
            driver.clear_lock();
            driver.pending_recovery=None;
            h.tables[i].clear_target_and_publish(false);
            if h.source_point[i].is_some_and(|r|r.holder==lock.address) {
                h.source_point[i]=None;
            }
        });
        return;
    }
    if let Some((hooks,epoch))=active_hooks(ctx) {
        // Both source follow-ups (3:7 and 3:77) return through v666.
        // GU's idle edge proves release, not the recovery decision.
        let mut io=Native{ctx,hooks,epoch};
        if io.recover(3,None)==Some(true) {
            with_controller(ctx,|h,i,_|h.targets[i].clear_lock());
        }
        return;
    }
    if !cfg!(feature="native43-team-probe") || !can_continue(ctx) || super::state3_case(ctx)==0 ||
        super::source_yaw_relative(ctx,false).is_none() {return;}
    // GU release receipt is single-use. Original bit 4 and counter live
    // separately in TableSlots; never let a stale GU lock freeze tracking.
    with_controller(ctx,|h,i,_|h.targets[i].clear_lock());
    ctx.resume_emc_at_state(crate::species::STATE3_ENTRY);
}

pub(super) fn update(ctx:&mut MonsterContext<'_>) {
    if super::feeding::update(ctx) {return;}
    let action=ctx.current_action();
    let retail=with_controller(ctx,|h,i,epoch|{
        let d=&mut h.targets[i];
        if !cfg!(feature="native43-team-probe") || d.hooks.is_some()
            || d.predation.is_some() || d.entry!=Some((action,epoch))
            || action.group!=3 || TargetAction::from_slot(action.slot).is_none() {return None;}
        d.entry=None;
        d.reader
    }).flatten();
    if let Some(reader)=retail {
        if !receipts::retail_owned(ctx) {return;}
        let Some(target)=receipts::candidate(ctx,reader.0) else {return};
        let Some(attempt)=Attempt::issue(ctx,action,target,reader) else {return};
        with_controller(ctx,|h,i,_|h.targets[i].predation=Some(attempt));
        return;
    }
    let Some((hooks,epoch,active,entry))=with_controller(ctx,|h,i,epoch|{
        let d=&mut h.targets[i];
        Some((d.hooks?,epoch,d.active.take(),d.entry.take()))
    }).flatten() else {return};
    let Some(key)=crate::native_motion::source_key(action) else {return};
    let ordinary=matches!(key,(3,57|58|60));
    if !ordinary && crate::pair_inputs::family(action.slot)!=Some(crate::pair_inputs::Family::Target) {return;}
    let mut io=Native{ctx,hooks,epoch};
    let edge=(action,io.ctx.action_seed());
    let next=match active {
        Some((old,stage)) if old==edge=>io.advance(action,stage),
        _ if entry==Some((action,epoch)) && ordinary=>{
            // 57/60 preserve the current clip. Only 58 starts M49.
            if key==(3,58) {
                if !(io.hooks.playback)(io.ctx,crate::species::motion(49)) {return;}
            } else if io.ctx.entering_action() && !io.ctx.take_action_entry() {return;}
            Some(Stage::Ordinary(key,1))
        }
        _ if entry==Some((action,epoch))=>io.enter(action,key.1),
        _=>return,
    };
    if (ctx.current_action(),ctx.action_seed())!=edge || source_clock_epoch(ctx)!=Some(epoch) {return;}
    with_controller(ctx,|h,i,_|{
        h.targets[i].active=Some((edge,next.unwrap_or(Stage::Done)));
    });
}

/// Source +AB3 and the native end fence are distinct; the timeout branch
/// v160 phase 4 does not read +AB3. No presumed completion on missing data.
pub(super) fn feed_end(ctx:&MonsterContext<'_>,check_inhibition:bool)->Option<bool> {
    let (hooks,_)=active_hooks(ctx)?;
    if check_inhibition && receipts::inhibition(ctx,(hooks.inhibited)(ctx))? {return Some(false);}
    (hooks.motion_fence)(ctx)
}
pub(super) fn recover_feed(ctx:&mut MonsterContext<'_>)->Option<bool>{
    let (hooks,epoch)=active_hooks(ctx)?;
    Native{ctx,hooks,epoch}.recover(3,None)
}

#[cfg(feature="source-main")]impl Driver{
 pub(super) unsafe fn adopt48(text:u32)->Option<Self>{
 if text==0||text&3!=0{return None}Some(Self{reader:Some(unsafe{Reader::new(text)}),..Self::default()})
}}
