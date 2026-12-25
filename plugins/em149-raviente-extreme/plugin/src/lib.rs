#![no_std]
extern crate alloc;
mod ai;
mod appearance;
mod attacks;
mod camera;
mod directional;
mod encounter;
mod network;
mod parts;
mod support;
mod revive;
mod visual_units;
mod actor { include!("../../R21/bindings.rs"); }
use mhgu_sdk::sound::Bank;
static BASE:Bank=Bank::new(actor::SOUND_BASE);
static PLUS:Bank=Bank::new(actor::SOUND_PLUS);
#[path="../../local/dongshu-Frontier-SDK/src/mod.rs"]
mod ds_sdk;
#[path="../../fx/bindings.rs"]
pub mod fx;
use mhgu_sdk::{
    geometry::Angle, sync::Shared,
    monster::{self,MonsterDefinition,MonsterEntity,ActionId,BehaviorEvent,
        behavior::BehaviorHooks,context::MonsterContext,
        species::{SpeciesDefinition,SpeciesName,SpeciesIcon,MonsterBase}},
};
use raviente_surfaces::{Back,BODY_ORIGIN,END_ORIGIN};
use monster::{Replication,TransitionMode};
use raviente_stage::{StageGround,DEFAULT_GROUPS};
use mhfz_sdk::effects::MotionClock;
use forge::log::prelude::{info,error};

static SPECIES: SpeciesDefinition=SpeciesDefinition {
    base:MonsterBase::CommonLargeNoTerrain,alerts_hunters:Some(true),on_create:Some(created),
    ..SpeciesDefinition::custom(actor::SPECIES,actor::RESOURCES,SpeciesName::Single(c"大岩龙猛狂期【极】"),
        SpeciesIcon::Texture{code:10149,path:cr"GUI\frontier\species\em149_00"})
};
static HOOKS:BehaviorHooks=BehaviorHooks{
    on_spawn:Some(spawned),on_action_tick:Some(tick),on_event:Some(event),
    on_action_request:Some(request),
    ..BehaviorHooks::EMPTY
};
static DEFINITION:MonsterDefinition=MonsterDefinition{
    entities:&[MonsterEntity{
        hooks:Some(&HOOKS), on_damage_queued:Some(encounter::damage),
        attack_rate_bonus:Some(encounter::bonus),
        ailments:Some(&support::RULES),
        replication:Some(Replication::Checked(&network::CODEC)),
        ..MonsterEntity::new(&SPECIES)
    }],
    on_destroy:Some(destroy)
};
static DS_PORT:ds_sdk::monster::Registration=ds_sdk::monster::Registration::new(0);

#[forge::entry]
fn start(){
    directional::install();
    mhgu_sdk::stage::when_ready(bind_stage);
    monster::when_ready(bind);
}
extern "C" fn bind_stage(){
    if let Err(err)=raviente_stage::register(mhgu_sdk::stage::MapId(73)){
        error!("em149 m73 registration {err:?}");
    }
}

extern "C" fn bind(){
    if let Some(reason)=ds_sdk::runtime::startup(bind){
        info!("DS140 {} FRT1 {}",env!("CARGO_PKG_NAME"),reason);
        return;
    }
    if !ds_sdk::monster::accepts_variant(DEFINITION.entities){return;}
    if let Err(err)=DS_PORT.register(&DEFINITION,mhfz_sdk::monster::register_port){
        error!("em149 combat registration {err:?}");
        return;
    }
    info!("DS140 register {} R22 {}",env!("CARGO_PKG_NAME"),env!("CARGO_PKG_VERSION"));
}

// Single large actor. Local resources never enter the network payload.
struct State {
    owner:u32,
    fight:encounter::Fight,
    back:Back,
    stage:StageGround,
    groups:u16,
    attacks:attacks::Attacks,
    delayed:alloc::vec::Vec<DelayedFx>,
    counts:((u8,u8),(u8,u8)),
    clock:MotionClock,
    sequence:Option<network::Sequence>,
    rage_clock:network::RageClock,
    interval:u8,
    dirty:bool,
    frame:u16,
    seek:Option<u16>,
    correcting:bool,
    crystal:u16,
    apply_balance:bool,
    loaded_phase:u8,
    body_breaks:u8,
    flinch:bool,
    aid:support::Aid,
    authority:bool,
    last_angry:bool,
    terminal:bool,
    clear_phase:bool,
    slain_started:bool,
    slain_finished:bool,
    // Owner-local uncommitted choice; actor lifecycle clears the entire State.
    planned:Option<encounter::Fight>,
    accepted:Option<(u8,u8,u16)>,
    last_sample:f32,
    last_window_end:f32,
    resume_floor:Option<f32>,
    ai_remainder:f32,
    entry_wait_logged:bool,
}
static STATE:Shared<State>=Shared::new(State::EMPTY);
impl State {
    const EMPTY:Self=Self{
        owner:0,fight:encounter::Fight::NEW,back:Back::EMPTY,stage:StageGround::EMPTY,
        aid:support::Aid::NEW,authority:false,last_angry:false,rage_clock:network::RageClock::NEW,
        flinch:false,
        groups:DEFAULT_GROUPS,attacks:attacks::Attacks::EMPTY,delayed:alloc::vec::Vec::new(),counts:((0,0),(0,0)),
        clock:MotionClock::new(),sequence:None,interval:0,dirty:true,frame:0,seek:Some(0),correcting:false,
        crystal:1500,apply_balance:false,loaded_phase:0,body_breaks:0,terminal:false,slain_started:false,clear_phase:false,slain_finished:false,planned:None,accepted:None,last_sample:0.,last_window_end:0.,resume_floor:None,ai_remainder:0.,entry_wait_logged:false,
    };
    fn accepted_pose(&self)->bool {
        self.accepted==Some((self.fight.phase,self.fight.epoch,self.fight.pose().clip))
    }
    fn release(&mut self){
        self.delayed.clear();
        visual_units::retire(self.owner);
        self.back.teardown();
        self.stage.teardown();
        self.counts=((0,0),(0,0));
    }
    fn clear(&mut self){
        encounter::mirror(0,false);
        self.release();
        *self=Self::EMPTY;
    }

    fn collect_breaks(&mut self,ctx:&MonsterContext<'_>){
        if ctx.locally_owned(){
            let bits=self.body_breaks|appearance::breaks(ctx);
            if bits!=self.body_breaks{
                self.flinch=true;
                self.body_breaks=bits;
                self.dirty=true;
                info!("em149 phase={} body breaks={bits}",self.fight.phase);
            }
        }
    }
    fn update_appearance(&mut self,ctx:&mut MonsterContext<'_>){
        appearance::apply(ctx,self.fight.phase,self.fight.broken,self.body_breaks,self.aid.flags());
    }
    fn update_parts(&mut self,ctx:&mut MonsterContext<'_>,frame:f32,running:bool){
        let f=&self.fight;
        let p=f.pose();
        let reset=self.loaded_phase!=f.phase;
        let selected=parts::select(f.phase,p.mode,p.action,p.clip,frame,running,f.broken,encounter::angry(ctx));
        if !parts::apply(ctx,selected,reset){return}
        self.loaded_phase=f.phase;
        if self.apply_balance{
            if !parts::reset_crystal(ctx,self.crystal){return}
            self.apply_balance=false;
        }
        if ctx.locally_owned(){
            if f.broken{self.crystal=0;}
            else if let Some(n)=parts::crystal(ctx){self.crystal=n.min(if f.phase==5{600}else{1500});}
        }
    }
}

extern "C" fn created(ctx:&mut MonsterContext<'_>){
    camera::preload();
    STATE.with(|s|{s.clear();s.owner=ctx.actor_address();s.attacks.born();});
    unsafe {Back::preload();StageGround::preload();fx::EFFECTS.preload();visual_units::preload();BASE.preload();PLUS.preload();}
}
extern "C" fn destroy(actor:u32){
    STATE.with(|s|if s.owner==actor{s.clear()});
}
unsafe extern "C" fn event(ctx:&mut MonsterContext<'_>,event:BehaviorEvent){
    STATE.with(|s|{
        if s.owner!=ctx.actor_address(){return}
        match event{
            BehaviorEvent::AreaChanged{..}=>{
                s.release();
                s.attacks.clear(ctx);
                appearance::apply(ctx,s.fight.phase,s.fight.broken,s.body_breaks,s.aid.flags());
            }
            BehaviorEvent::PartThresholdCrossed{part:7} if ctx.locally_owned()=>{
                s.fight.threshold();
                if !s.fight.cracking && !s.fight.broken && !s.fight.dead(){
                    parts::reset_crystal(ctx,1);
                }
            }
            _=>{}
        }
    });
}
unsafe extern "C" fn request(ctx:&mut MonsterContext<'_>,id:ActionId,_:TransitionMode)->monster::ActionDecision{
    if id.group==11 && ctx.locally_owned() &&
        STATE.with(|s|s.owner==ctx.actor_address() && !s.fight.dead()){
        return monster::ActionDecision::Block
    }
    monster::ActionDecision::Native
}
unsafe extern "C" fn spawned(ctx:&mut MonsterContext<'_>){
    encounter::defense(ctx);
    ctx.set_motion_pose(BODY_ORIGIN,Angle::from_units(0));
    let (_,max)=ctx.health();
    if max<18060{
        error!("em149 quest HP {max} below largest phase budget 18060");
    }
    STATE.with(|s|{
        s.update_appearance(ctx);
        s.update_parts(ctx,0.,true);
    });
}

fn pose_receipt(ctx:&MonsterContext<'_>,action:ActionId,clip:u16,frame:u16)->bool {
    let ch=ctx.character();
    let read=ch.motion_frame();
    let requested=f32::from(frame);
    ctx.current_action()==action && ch.packed_motion()==clip
        && read.frame==requested && read.next==requested && read.end>=requested
}

fn death(ctx:&mut MonsterContext<'_>,action:ActionId){
    STATE.with(|s|{
        s.aid.settle();
        s.update_appearance(ctx);
        if s.terminal{return}
        s.terminal=true;
        s.release();
        s.groups=DEFAULT_GROUPS;
        s.attacks.clear(ctx);
        s.planned=None;
        if ctx.locally_owned(){s.frame=0;s.seek=Some(0);}
        s.accepted=None;
        s.resume_floor=None;
        s.dirty=true;
    });
    if ctx.locally_owned(){
        network::publish(ctx);
        ctx.set_health(0);
        if action.group!=11{
            ctx.request_action(ActionId::new(11,0),TransitionMode::Interrupt);
            return
        }
    }
    if action.group!=11{return}
    let start=STATE.with(|s|{
        if s.slain_finished{return None}
        let target=s.seek.unwrap_or(s.frame).min(actor::LAST_FRAME[ai::DEATH.clip as usize]);
        let matching=ctx.character().packed_motion()==ai::DEATH.clip;
        if s.slain_started && matching && (ctx.locally_owned() ||
            target.saturating_sub(ctx.character().motion_frame().frame as u16)<=30){
            s.seek=None;
            return None
        }
        Some(target)
    });
    if let Some(frame)=start{
        ctx.take_action_entry();
        ctx.set_motion_pose(END_ORIGIN,Angle::from_units(0));
        ctx.play_clip_blended(ai::DEATH.clip,u32::from(frame),0.);
        if pose_receipt(ctx,action,ai::DEATH.clip,frame){
            STATE.with(|s|{
                if !s.slain_started{s.clock.seek(ai::DEATH.clip,f32::from(frame));s.last_sample=f32::from(frame);}
                else{s.resume_floor=Some(s.last_sample);}
                s.slain_started=true;
                s.seek=None;
                s.frame=frame;
            });
            info!("em149 actual death pose accepted at {}",frame);
        }
    }else if ctx.character().packed_motion()==ai::DEATH.clip{
        let sample=ctx.character().motion_frame();
        let (window,finish)=STATE.with(|s|{
            if !s.slain_started || s.slain_finished{return (0.0..0.0,false)}
            if s.resume_floor.is_some_and(|floor|sample.frame<floor){
                return (0.0..0.0,false)
            }
            s.resume_floor=None;
            s.last_sample=sample.frame;
            s.frame=(sample.frame as u16).min(actor::LAST_FRAME[ai::DEATH.clip as usize]);
            let range=s.clock.window(ai::DEATH.clip,sample);
            s.attacks.advance(ctx,ai::DEATH.clip,range.clone(),s.fight.phase,ai::DEATH.action);
            if sample.ended{s.attacks.clear(ctx);}
            (range,sample.ended)
        });
        emit(ctx,ai::DEATH.clip,window);
        if finish{
            ctx.finish_slain_motion();
            if encounter::slain_finished(ctx){
                STATE.with(|s|s.slain_finished=true);
            }
        }
    }
}

unsafe extern "C" fn tick(ctx:&mut MonsterContext<'_>,action:ActionId){
    if DS_PORT.first_tick(){info!("DS140 tick {}",env!("CARGO_PKG_NAME"));}
    ctx.suppress_monster_push();
    let local=ctx.locally_owned();
    let (owner,hp)=STATE.with(|s|(s.owner,s.fight.actor_hp()));
    if owner!=ctx.actor_address(){return}
    if hp==0{return death(ctx,action)}
    if !local{STATE.with(|s|s.rage_clock.tick(ctx));}
    if local && let Some(active)=encounter::take_mirror(ctx){
        let sync=STATE.with(|s|s.rage_clock.take());
        let left=if active{sync.unwrap_or_else(||ctx.enrage_frames())}else{0.};
        encounter::restore_rage(ctx,left);
        info!("em149 handoff active={} timer={:?} native={}",active,sync,ctx.enrage_frames());
        STATE.with(|s|{s.dirty=true;s.aid.resend();});
    }
    support::tick(ctx);
    if STATE.with(|s|s.fight.dead()){return death(ctx,action)}
    if local && !ctx.is_enraged() && STATE.with(|s|s.fight.rage>=1000 && !s.fight.crossed())
        && ctx.start_enrage(18000.){
        STATE.with(|s|{s.fight.rage=0;s.dirty=true;});
    }
    let mot=ctx.character().packed_motion();
    let sample=ctx.character().motion_frame();
    let running=sample.blend<=0. && sample.next!=sample.frame;
    let mut window=None;
    let play=STATE.with(|s|{
        s.collect_breaks(ctx);
        let f=&mut s.fight;
        f.pending=0;
        if !local{s.planned=None;}
        let pose=f.pose();
        let resumed=s.resume_floor.is_some();
        let valid=s.seek.is_none() && s.accepted==Some((f.phase,f.epoch,pose.clip)) && pose.clip==mot
            && sample.frame.is_finite() && sample.next.is_finite()
            && s.resume_floor.is_none_or(|floor|sample.frame>=floor);
        if valid{s.resume_floor=None;}
        // A real damage/crystal event can supersede an unadmitted proposal.
        if s.planned.is_some_and(|p|p.phase==f.phase &&
            (f.crossed() && !p.crossed() || f.cracking && !p.broken && !f.crossed())){
            s.planned=None;
        }
        if local && s.planned.is_none() && (valid || f.cracking){
            if valid && running{
                f.ai.frame(sample.frame);
                s.dirty|=pose.mode!=f.ai.pose().mode;
            }
            if valid && f.cracking && !f.crossed(){f.ai.hold_yaw(sample.frame);}
            let terminal=sample.ended && sample.end>0. && sample.frame>=sample.end;
            let end=valid && (terminal || (!f.crossed() && running && f.ai.cut(sample.frame)));
            let mut planned=*f;
            let interrupted=s.flinch && valid && !f.crossed() && !f.cracking && planned.ai.flinch(sample.frame);
            if interrupted{
                info!("em149 break reaction 4/0 mot=64");
                s.flinch=false;
                planned.epoch=planned.epoch.wrapping_add(1);
            }else if valid{s.flinch=false;}
            let steps=if valid && running {
                ds_sdk::runtime::get().map_or(0,|api|(api.steps)(&mut s.ai_remainder,
                    mhgu_sdk::combat::collision::scene_frames()))
            }else{0};
            if interrupted || planned.advance(end,steps,ctx.action_roll(u32::from(f.epoch)),ctx.is_enraged()){
                s.planned=Some(planned);
            }else{
                f.ai=planned.ai;
            }
        }
        s.update_appearance(ctx);
        let pose=s.fight.pose();
        if s.clear_phase || s.fight.crossed(){
            s.release();
            s.attacks.clear(ctx);
            if s.clear_phase && local && ctx.is_enraged(){ctx.end_enrage();}
            s.clear_phase=false;
            if s.fight.crossed(){s.groups=DEFAULT_GROUPS;}
        }
        encounter::defense(ctx);
        if local && s.last_angry!=ctx.is_enraged(){
            s.last_angry=ctx.is_enraged();
            s.dirty=true;
        }
        let request=s.planned.map(|p|(p.pose().clip,0,true,false))
            .or_else(||s.seek.map(|frame|(pose.clip,frame,!s.accepted_pose(),s.correcting)))
            .or_else(||(!s.accepted_pose()).then_some((pose.clip,0,true,false)))
            .or_else(||(mot!=pose.clip).then_some((pose.clip,s.last_sample as u16,false,true)));
        if let Some((clip,frame,new_epoch,correction))=request{
            // Consume the outgoing *evaluated* pose before the accepted
            // replacement can change its joints. Pending retries use the
            // monotonic per-epoch window high-water, not the requested clip.
            if s.accepted_pose() && !s.fight.crossed() {
                let from=if resumed {s.last_window_end.max(sample.frame)}else{s.last_window_end};
                let range=if valid && new_epoch && sample.blend<=0.{
                    let last=f32::from(actor::LAST_FRAME[mot as usize]);
                    let cutoff=s.fight.ai.cutoff().unwrap_or(last);
                    let terminal=sample.ended && sample.frame>=sample.end && sample.frame>=last
                        && sample.end>=last && cutoff>=last;
                    // Normal source intervals are half open: stop at the
                    // evaluated frame/cutoff, never at a predicted next
                    // after interruption. Only the witnessed final source
                    // sample admits its exact terminal marker (MOT73 F368).
                    let stop=if terminal{last+1.}else{sample.frame.min(cutoff)};
                    from..stop.max(from)
                }else{s.last_window_end..s.last_window_end};
                if !range.is_empty(){
                    s.last_window_end=range.end;
                    s.clock.seek(mot,range.end);
                    window=Some(range.clone());
                }
                s.attacks.advance(ctx,pose.clip,range,s.fight.phase,pose.action);
            }
            return Some((clip,frame,new_epoch,correction))
        }
        ctx.set_yaw(Angle::from_units(s.fight.ai.yaw(sample.frame)));
        if !valid{return None}
        s.last_sample=sample.frame;
        s.frame=(sample.frame as u16).min(actor::LAST_FRAME[pose.clip as usize]);
        if s.fight.crossed(){return None}
        s.update_parts(ctx,sample.frame,sample.blend<=0.);
        if local{
            let groups=raviente_stage::advance(s.groups,pose.mode,pose.action,mot,sample.frame,sample.next,sample.blend<=0.);
            s.dirty|=s.groups!=groups;
            s.groups=groups;
        }
        let counts=(s.stage.update(ctx,s.groups),s.back.update(ctx,pose.mode,pose.action,sample.blend<=0.,false));
        if counts!=s.counts{
            info!("em149 mot={mot} groups={} stage/back requested-live {counts:?}",s.groups);
            s.counts=counts;
        }
        let mut bounded=sample;
        if let Some(cutoff)=s.fight.ai.cutoff(){bounded.next=bounded.next.min(cutoff);}
        let mut range=s.clock.window(mot,bounded);
        let last=f32::from(actor::LAST_FRAME[mot as usize]);
        if sample.blend<=0. && sample.ended && sample.frame>=sample.end &&
            sample.frame>=last && sample.end>=last && s.fight.ai.cutoff().is_none_or(|cutoff|cutoff>=last){
            // A remote peer may naturally finish before the next epoch
            // arrives. Same terminal event, one emission by the high-water.
            let from=range.start.max(s.last_window_end);
            range=from..(last+1.).max(from);
        }
        s.last_window_end=range.end;
        s.attacks.advance(ctx,mot,range.clone(),s.fight.phase,pose.action);
        window=Some(range);
        None
    });
    let outgoing_emitted=play.is_some() && window.is_some();
    if outgoing_emitted{
        emit(ctx,mot,window.take().unwrap_or(0.0..0.0));
    }
    if let Some((clip,frame,new_epoch,_correction))=play{
        // Existing authored blends; same-slot seek explicitly requests no blend.
        let blend=if frame==0 && !matches!(clip,37|71) && mot!=clip && mot!=0 && new_epoch {4.}else{0.};
        ctx.play_clip_blended(clip,u32::from(frame),blend);
        if pose_receipt(ctx,action,clip,frame){
            STATE.with(|s|{
                if let Some(proposed)=s.planned.take(){
                    let phase=s.fight.phase;
                    let broken=s.fight.broken;
                    s.fight.admit(proposed);
                    if s.fight.phase!=phase{
                        s.apply_balance=false;
                        s.clear_phase=true;
                        s.groups=DEFAULT_GROUPS;
                        s.ai_remainder=0.;
                    }
                    if !broken && s.fight.broken{info!("em149 phase {} crystal broken",phase);}
                    s.dirty=true;
                }
                s.seek=None;
                s.correcting=false;
                s.entry_wait_logged=false;
                if new_epoch{
                    // Late/remote new epoch only consumes markers at or after
                    // its actually accepted authoritative sample.
                    s.attacks.end_clip(ctx);
                    s.clock.seek(clip,f32::from(frame));
                    s.resume_floor=None;
                    s.last_sample=f32::from(frame);
                    s.last_window_end=f32::from(frame);
                }else{
                    // Same epoch repair/correction: no hit, sound or FX reset.
                    s.resume_floor=Some(s.last_sample);
                }
                s.accepted=Some((s.fight.phase,s.fight.epoch,clip));
                s.frame=frame;
                ctx.set_yaw(Angle::from_units(s.fight.ai.yaw(f32::from(frame))));
                s.update_parts(ctx,f32::from(frame),true);
                info!("em149 accepted phase={} spent={} epoch={} clip={} frame={}",s.fight.phase,s.fight.spent,s.fight.epoch,clip,frame);
            });
        }else{
            STATE.with(|s|if !s.entry_wait_logged{
                s.entry_wait_logged=true;
                info!("em149 pose pending requested={} frame={} native={} sample={}",clip,frame,
                    ctx.character().packed_motion(),ctx.character().motion_frame().frame);
            });
        }
    }
    let turning=STATE.with(|s|matches!(s.accepted,Some((_,_,3..=10))));
    ctx.set_motion_speed(if turning {ai::Ai::TURN_SPEED} else if encounter::angry(ctx){0.8}else{1.});
    if !outgoing_emitted{emit(ctx,mot,window.unwrap_or(0.0..0.0));}
    if local{
        ctx.set_health(STATE.with(|s|s.fight.actor_hp()));
        network::publish(ctx);
    }
}
struct DelayedFx {
    remaining:f32,
    joint:u16,
    flags:u16,
    route:usize,
    offset:[f32;3],
}
fn emit(ctx:&MonsterContext<'_>,mot:u16,window:core::ops::Range<f32>){
    if !visual_units::active(ctx){
        STATE.with(|s|s.delayed.clear());
        visual_units::retire(ctx.actor_address());
        return
    }
    visual_units::prune(ctx.actor_address());
    // Advance independently of the current MOT, including blends and enrage.
    let mut pending=STATE.with(|s|core::mem::take(&mut s.delayed));
    let dt=mhgu_sdk::combat::collision::scene_frames();
    pending.retain_mut(|e|{
        if !dt.is_finite() || dt<0. {return true;}
        e.remaining-=dt;
        if e.remaining>0. {return true}
        layer(ctx,e.joint,e.flags,e.route,e.offset);
        false
    });
    for &event in actor::motion_sounds(mot){
        if window.contains(&f32::from(event.0)){
            mhfz_sdk::sound::play_monster_event(ctx,event,&BASE,&PLUS);
        }
    }
    for &(at,joint,flags,route,offset) in fx::events(mot){
        if !window.contains(&f32::from(at)){continue}
        layer(ctx,joint,flags,route,offset);
        for &(delay,sub) in fx::delayed(route){
            pending.push(DelayedFx{remaining:f32::from(delay),joint,flags,route:sub,offset});
        }
    }
    STATE.with(|s|s.delayed=pending);
}
fn layer(ctx:&MonsterContext<'_>,joint:u16,flags:u16,route:usize,offset:[f32;3]){
    use mhgu_sdk::particle::{Anchor,transform_offset};
    let ch=ctx.character();
    let anchor=if flags&2!=0{
        let Some(parent)=ch.particle_parent() else{return};
        // All 0x02 rows have zero offset. 0x03 offsets are joint-local.
        Anchor::JointYaw{parent,joint:joint as i16,offset:(flags&1!=0).then_some(offset),yaw:0}
    }else{
        let Some(m)=ch.joint_transform(joint) else{return};
        let mut pos=if flags&1!=0 {transform_offset(&m,offset)}
            else {core::array::from_fn(|i|m[12+i]+offset[i])};
        if flags&8!=0 {pos[1]=ch.floor_at(pos).unwrap_or_else(||ctx.ground_height());}
        if flags&32!=0 {
            // 113CD260 / 81F48AF8: forward column, no inherited roll.
            let pitch=libm::atan2f(-m[9],libm::sqrtf(m[8]*m[8]+m[10]*m[10]));
            let yaw=libm::atan2f(m[8],m[10]);
            Anchor::RotatedWorld(pos,[pitch,yaw,0.].map(|r|Angle::from_radians(r).units()))
        }else{Anchor::World(pos,0)}
    };
    visual_units::emit(ctx.actor_address(),route,anchor);
}
