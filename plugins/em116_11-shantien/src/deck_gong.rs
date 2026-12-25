//! st343 station 9/type7: accepted hunter action 415/515, original F48 marker.
//! ControllerManagerV1 owns the input and action; no post-monster-tick mutation.
use core::sync::atomic::{AtomicBool, Ordering};
use mhgu_sdk::{archive, hunter::Hunter, service::on_game_thread, sync::Shared,
    weapon::{controller::{self,ControllerGroup,HunterController,ExitReason},
    style::{Input,action,movement,input::{Buttons,PadButton,commands_enabled,item_selector_active}}}};
use crate::{binder,formal_deck,private_host};
const A:u16=PadButton::A as u16;
const STATION:[f32;3]=[7568.,18.,10483.];
pub(super) const STRIKE:f32=48.; // Vita 817DE98C -> 81733410, not motion terminal.
pub(super) const SOURCE_LEN:f32=163.; // readable plcom groups 4/5 slot 15; LMT67 slot 0/128.
pub(super) static MOTIONS:action::MotionBanks<1>=action::MotionBanks::new([cr"player\mot\dongshu_shantien_gong\body"]);
static READY:AtomicBool=AtomicBool::new(false);
static GROUP:ControllerGroup=ControllerGroup{
    matches:Some(matches_owner),select:Some(select),..ControllerGroup::new(u32::from_le_bytes(*b"SHG5"),5)
};
pub(super) static MODE:HunterController=HunterController{
    slot:0x81d6,packet_group:0x81d6,enter:Some(enter),receive:Some(receive),suspend:Some(suspend),resume:Some(no_resume),
    ..HunterController::new(&GROUP,1,update,exit)
};
#[derive(Clone,Copy,PartialEq)]
struct Owner{session:(u32,u32,u32),hunter:u32,lease:u32}
#[derive(Clone,Copy,PartialEq)]
enum Run{Idle,Playing}
#[derive(Clone,Copy)]
struct State{owner:Option<Owner>,run:Run,packed:u16,previous:f32,struck:bool,prompt:bool}
const EMPTY:State=State{owner:None,run:Run::Idle,packed:0,previous:0.,struck:false,prompt:false};
static STATE:Shared<State>=Shared::new(EMPTY);

fn scope(lease:u32)->Option<(Owner,Hunter<'static>)>{
    if !on_game_thread()||lease==0||!formal_deck::actual_hunt(Some(1)){return None}
    let session=private_host::ambient_session()?;
    let h=unsafe{Hunter::local()}?;
    if h.area()!=1||!h.in_displayed_area()||!h.is_quest()||h.airborne()
        ||unsafe{!h.is_alive()||h.is_restrained()||action::forced(h.actor_address())}{return None}
    Some((Owner{session,hunter:h.actor_address(),lease},h))
}
pub(super) fn station(h:Hunter<'_>)->bool{
    let [x,y,z]=h.character().position();
    let dx=x-STATION[0];let dz=z-STATION[2];
    // Original 23585d0/n0 row9 at 0x5f8 confirms radius150 and y18.
    // HD 10A95650 vertical half-open interval uses float50 at 1163DDE8.
    dx*dx+dz*dz<=150.*150.&&y>=STATION[1]-50.&&y<STATION[1]+50.
}
fn live(actor:u32)->Option<(Owner,Hunter<'static>)>{
    let owner=STATE.with(|s|s.owner)?;
    if owner.hunter!=actor{return None}
    scope(owner.lease).filter(|(a,h)|*a==owner&&(STATE.with(|s|s.run)==Run::Playing||station(*h)))
}
pub(super) fn available(actor:u32,h:Hunter<'_>)->bool{
    let a=h.current_action();
    READY.load(Ordering::Acquire)
        &&(movement::ground_idle(a)||movement::sheathed_movement(a))
        &&!binder::aiming(actor)
        &&unsafe{!action::weapon_drawn(actor)&&commands_enabled(actor)&&!item_selector_active(actor)}
}
unsafe extern "C" fn matches_owner(actor:u32)->bool{crate::gong_network::matches(actor).unwrap_or_else(||live(actor).is_some())}
unsafe extern "C" fn select(actor:u32,value:&mut u16)->u32{
    if let Some(result)=crate::gong_network::select(actor,value){return result}
    let Some((_,h))=live(actor)else{return 0};
    let run=STATE.with(|s|s.run);
    if run==Run::Playing{return 1}
    if run!=Run::Idle||!available(actor,h){return 0}
    // HCM1 calls select in before_dispatch, before GU's regular A command
    // changes a sheathed movement to another action. Native pressed is an edge.
    if unsafe{Buttons::native(actor)}.pressed&A==0{return 0}

    *value=1;
    1
}
unsafe extern "C" fn enter(actor:u32,peer:bool,value:u16)->bool{
    if let Some(result)=crate::gong_network::enter(actor,peer,value){return result}
    let Some((owner,_))=live(actor)else{return false};
    if peer||value!=1||STATE.with(|s|s.run)!=Run::Idle{return false}
    let Some(packed)=(unsafe{MOTIONS.encode(actor,0,0)})else{
        failed(actor,"original LMT unavailable");return false
    };
    let request=u32::from(packed>>8)*1000+u32::from(packed&255);
    if unsafe{action::play_motion(actor,request,0.,0.)}!=Some(packed){
        failed(actor,"original action415 playback refused");return false
    }
    if unsafe{MOTIONS.group(actor,packed)}!=Some(0){failed(actor,"original bank mismatch");return false}
    unsafe{action::start_weapon_state(actor)};
    STATE.with(|s|{
        if s.owner!=Some(owner){return false}
        s.run=Run::Playing;s.packed=packed;s.previous=0.;s.struck=false;
        forge::log::prelude::info!("T156 R61 station9 original 415/515 accepted packed={}",packed);
        true
    })
}
fn failed(actor:u32,why:&str){
    STATE.with(|s|if s.owner.is_some_and(|o|o.hunter==actor){s.run=Run::Idle;s.packed=0;s.prompt=false});
    forge::log::prelude::error!("T156 R61 gong action rejected: {}",why);
}
unsafe extern "C" fn update(actor:u32,_:&Input)->u32{
    if let Some(result)=crate::gong_network::update(actor){return result}
    let Some((owner,h))=live(actor)else{return controller::FINISH};
    let s=STATE.with(|s|*s);
    if s.run!=Run::Playing||h.current_action()!=(16,MODE.slot)
        ||h.character().packed_motion()!=s.packed||unsafe{MOTIONS.group(actor,s.packed)}!=Some(0){return controller::FINISH}
    let q=h.character().motion_frame();
    if !(q.frame.is_finite()&&q.next.is_finite()&&q.end.is_finite()&&q.frame>=s.previous
        &&q.next>=q.frame&&q.end>=STRIKE&&q.end<=SOURCE_LEN+1.){return controller::FINISH}
    // Source event at F48 belongs to a genuinely running clip; a one-shot
    // terminal, interrupt, wrong bank, arbitrary timer or A press never emits it.
    let hit=!s.struck&&s.previous<=STRIKE&&q.frame>=STRIKE;
    STATE.with(|p|{if p.owner==Some(owner){p.previous=q.frame;p.struck|=hit;}});
    if hit{
        start_pulse(owner);
        #[cfg(feature="gong-native-slot")]
        let visual=crate::deck_gong_slot::start(owner.session,owner.lease,actor);
        #[cfg(not(feature="gong-native-slot"))]
        let visual=false;
        let sent=crate::deck_scene_audio::gong_cue(h,39,[7585.,93.,10455.]);
        let strike=crate::deck_scene_audio::gong_cue(h,14,[7975.7,526.9,10554.6]); // class22/sub17 init cue14
        forge::log::prelude::info!("T156 R61 source F48 event5 stamp={} animated={} cue39={} cue14={}",q.frame,visual,sent,strike);
    }
    if q.complete(){controller::FINISH}else{0}
}
unsafe extern "C" fn receive(actor:u32,value:u16){crate::gong_network::receive(actor,value)}
unsafe extern "C" fn no_resume(_:u32,_:bool,_:u16)->bool{false}
unsafe extern "C" fn suspend(actor:u32){unsafe{exit(actor,ExitReason::Interrupted)}}
unsafe extern "C" fn exit(actor:u32,why:ExitReason){
    crate::gong_network::exit(actor);
    STATE.with(|s|if s.owner.is_some_and(|o|o.hunter==actor){
        s.run=Run::Idle;s.packed=0;s.previous=0.;s.struck=false;s.prompt=false;
        forge::log::prelude::info!("T156 R61 gong action exited {:?}",why);
    });
}
extern "C" fn register(){
    let route=archive::bind(archive::Route{namespace:c"dongshu_shantien_gong",
        archive:cr"arc\dongshu\shantien_gong_body",dependency:None});
    let ready=route&&unsafe{MODE.register()};
    READY.store(ready,Ordering::Release);
    forge::log::prelude::info!("T156 R61 gong archive={} HCM1={}",route,ready);
}
pub(super) fn install(){controller::when_ready(register)}
pub(super) fn clear(lease:u32){
    STATE.with(|s|if s.owner.is_some_and(|o|o.lease==lease){*s=EMPTY});
}
pub(super) fn prompt(actor:u32)->Option<&'static core::ffi::CStr>{
    if crate::gong_network::prompt(actor){return Some(c"A  敲锣")}
    STATE.with(|s|(s.prompt&&s.owner.is_some_and(|o|o.hunter==actor)).then_some(c"A  鏁查敚"))
}
pub(super) fn step(lease:u32)->bool{
    let Some((owner,h))=scope(lease)else{clear(lease);return false};
    let near=station(h);
    let can=near&&available(owner.hunter,h);
    let busy=STATE.with(|s|{
        let new=s.owner!=Some(owner);
        if new{*s=State{owner:Some(owner),..EMPTY};}
        s.prompt=can&&s.run==Run::Idle;
        s.run!=Run::Idle
    });
    busy||can
}



// Source class22/subtype17. The 40-byte row at 8272F934 is separate
// from the cosmetic NSO event5. Initializer halves 34/99 to delay17,
// active49 source logical updates. Source geometric row25 at 8272F524
// is one 2000-radius sphere centred at the gong's actual striking point.
const WAVE_CENTER:[f32;3]=[7975.7002,526.9000,10554.5996];
const WAVE_RADIUS:f32=2000.;
const FIRST:f32=17.;
const LAST:f32=66.;
const TTL:f32=200.;
const PENDING:f32=30.;
const COOLDOWN:f32=1800.;
#[derive(Clone,Copy)]
enum Recovery{None,Stagger,Descent,Reverse(crate::original_turn::Turn)}
#[derive(Clone,Copy)]
struct Battle {
    lease:u32,actor:u32,owner:Option<Owner>,net_owner:Option<crate::gong_network::Receipt>,age:f32,hit:bool,
    pending:f32,cooldown:f32,source_sub:f32,source_tick:bool,recovery:Recovery,last_gate:Option<&'static str>,
}
const EMPTY_BATTLE:Battle=Battle{lease:0,actor:0,owner:None,net_owner:None,age:TTL,hit:false,
    pending:0.,cooldown:0.,source_sub:0.,source_tick:false,recovery:Recovery::None,last_gate:None};
static BATTLE:Shared<Battle>=Shared::new(EMPTY_BATTLE);

fn start_pulse(owner:Owner){
    BATTLE.with(|s|{
        if s.lease!=owner.lease{*s=Battle{lease:owner.lease,..EMPTY_BATTLE};}
        s.owner=Some(owner);s.net_owner=None;s.age=0.;s.hit=false;
    });
}
pub(super) fn retire(lease:u32){
    BATTLE.with(|s|if s.lease==lease{*s=EMPTY_BATTLE;});
    clear(lease);
}
pub(super) fn interrupt(lease:u32){
    BATTLE.with(|s|if s.lease==lease{s.recovery=Recovery::None});
}
/// A native 10:7 hit may coexist with the still visibly running original
/// M63. Never mask HP/hit accounting or confiscate a new native motion.
pub(super) fn same_ground_follow(ctx:&MonsterContext<'_>,lease:u32)->bool{
 let a=ctx.actor_address();
 BATTLE.with(|s|s.lease==lease&&s.actor==a&&matches!(s.recovery,Recovery::Descent))&&
   unsafe{runtime::recovery::observe_ground_follow(a,lease)}
}
pub(super) fn holding(lease:u32)->bool{
    BATTLE.with(|s|s.lease==lease&&!matches!(s.recovery,Recovery::None))
}
use mhgu_sdk::{combat::collision::hurt::HurtScene,geometry::Angle,
    monster::{ActionId,context::MonsterContext}};
use crate::{landing,native,rd,runtime,original_turn::{Turn,Delta}};
/// The actual monster actor once-per-tick owner advances the authored timers;
/// it samples the SDK's real, active native hurt volumes, not actor root distance.
pub(super) fn pulse_tick(ctx:&MonsterContext<'_>,lease:u32){
    let mut p=BATTLE.with(|s|*s);
    if let Some(receipt)=crate::gong_network::take_authority(ctx,lease){
       if p.lease!=lease{p=Battle{lease,..EMPTY_BATTLE};}
       // One physical gong wave at a time; never restart the original live
       // class22 object for a nearly simultaneous second hunter strike.
       if p.age>=TTL{
         p.actor=ctx.actor_address();p.owner=None;p.net_owner=Some(receipt);p.age=0.;p.hit=false;
       }
    }
    if p.lease!=lease||lease==0{return}
    if p.actor==0{p.actor=ctx.actor_address()}
    if p.actor!=ctx.actor_address(){return}
    p.source_tick=false;
    let dt=ctx.character().scene_frames()*0.5;
    if !dt.is_finite()||dt<=0.||dt>2.{BATTLE.with(|s|*s=p);return}
    // Source class22 and reaction96 are logical (30Hz), not GU render
    // frames. Advance the same actor clock in whole source updates.
    p.source_sub+=dt;
    let steps=libm::floorf(p.source_sub);
    if steps<=0.{BATTLE.with(|s|*s=p);return}
    p.source_sub-=steps;
    p.source_tick=true;
    let dt=steps;
    let old_pending=p.pending;
    p.pending=(p.pending-dt).max(0.);
    if old_pending>0.&&p.pending==0. {
        forge::log::prelude::info!("T156 R62 gong pending expired last_gate={:?}",p.last_gate);
        p.last_gate=None;
    }
    p.cooldown=(p.cooldown-dt).max(0.);
    let old=p.age;
    p.age=(p.age+dt).min(TTL);
    let contact_age=(old+1.).max(FIRST);
    if !p.hit&&contact_age<LAST&&contact_age<=p.age&&ctx.character().area()==1&&ctx.in_active_area()&&ctx.locally_owned(){
        let source=if let Some(event)=p.net_owner{
            crate::gong_network::pulse_scope(ctx,lease,event).then(||unsafe{Hunter::local()}).flatten()
        }else{p.owner.filter(|owner|private_host::ambient_session()==Some(owner.session))
          .and_then(|owner|unsafe{Hunter::local()}.filter(|h|h.actor_address()==owner.hunter))};
        if let Some(hunter)=source.filter(|h|h.is_quest()&&h.area()==1) {
            {
                // Unlike proximity to the monster root, this uses the team's
                // active-row native part volumes in the actual quest roster.
                let contact=unsafe{HurtScene::from_raw(hunter.actor_address())}
                    .and_then(|scene|scene.monster_at(ctx.roster_slot()?.try_into().ok()?).map(|m|
                        m.character().actor_address()==ctx.actor_address()&&m.locally_owned()
                        &&m.overlaps(WAVE_CENTER,WAVE_RADIUS))).unwrap_or(false);
                if contact {
                    p.hit=true;
                    // 81A44D5C reaction96: only an actual contact when +584 is
                    // zero writes +590=30. No fabricated HP damage.
                    if p.cooldown==0.{p.pending=PENDING;p.last_gate=None;}
                    forge::log::prelude::info!("T156 R61 gong reaction96 geometric contact age={} pending={} cooldown={}",p.age,p.pending,p.cooldown);
                }
            }
        }
    }
    if p.age>=TTL{p.owner=None;p.net_owner=None;}
    if p.pending>0. {
        let st=unsafe{rd::<u32>(ctx.actor_address()+0x1428)};
        let mode=if st==0{255}else{unsafe{rd::<u8>(st+442)}};
        let phase=native::source_phase(ctx.actor_address(),lease,st).unwrap_or(255);
        let prior=if ctx.current_action().group==10{Some("native_reaction")}
          else if crate::binder_pull::running(ctx.actor_address(),lease){Some("source_binder_priority")}
          else if crate::handoff::hold_deck_logic(ctx.actor_address()){Some("source_stage_transfer")}
          else{None};
        if let Some(reason)=prior{blocked(&mut p,reason,ctx,phase,mode);}
    }
    BATTLE.with(|s|*s=p);
}
fn blocked(p:&mut Battle,reason:&'static str,ctx:&MonsterContext<'_>,phase:u8,mode:u8){
    if p.last_gate!=Some(reason){
        forge::log::prelude::info!("T156 R62 gong pending gate={} phase={} fly={} clip={} hp={:?} pos={:?}",
           reason,phase,mode,ctx.character().packed_motion(),ctx.health(),ctx.simulation_position());
        p.last_gate=Some(reason);BATTLE.with(|s|*s=*p);
    }
}
/// Called after original class95's higher-priority binder branch.
pub(super) fn react(ctx:&mut MonsterContext<'_>,lease:u32,phase:u8)->bool{
    let mut p=BATTLE.with(|s|*s);
    if p.lease!=lease||p.actor!=ctx.actor_address()||ctx.health().0==0{return false}
    let actor=ctx.actor_address();
    let clip=ctx.character().packed_motion();
    match p.recovery {
        Recovery::Stagger=>{
            if !landing::stagger_running(lease) {
                p.recovery=Recovery::None;BATTLE.with(|s|*s=p);
            }
            return false // existing stagger owner runs below
        }
        Recovery::Descent=>{
            if clip==64&&ctx.character().motion_ended(){
                // Source 10D14E69 -> 2:11 -> 1085E930 reads the source
                // target vector B24/B28/B2C, not the player who struck the gong
                // and not the authority's local hunter (solo hid the distinction).
                // Stay on the accepted M64 endpoint until a real native target
                // is available. An unrelated native action is not ours to replace.
                if !native::source_actor_scope(ctx,lease)||
                    !native::same_driver(ctx.current_action(),ActionId::new(0,0)){
                    p.recovery=Recovery::None;BATTLE.with(|s|*s=p);return false
                }
                let Some(seat)=native::select_live_hunter(ctx)else{return true};
                let Some(h)=native::selected_hunter(ctx).and_then(|a|unsafe{Hunter::from_raw(a)})else{return true};
                let q=h.character().position();let at=ctx.simulation_position();
                let dx=q[0]-at[0];let dz=q[2]-at[2];
                if !dx.is_finite()||!dz.is_finite()||(dx==0.&&dz==0.){return true}
                if !native::same_driver(ctx.current_action(),ActionId::new(0,0)){
                    p.recovery=Recovery::None;BATTLE.with(|s|*s=p);return false
                }
                let face=runtime::heading(dx,dz).wrapping_add(0x8000);
                let bank=unsafe{rd::<u32>(actor+0xf04)};
                let turn=Turn::new(face,ctx.yaw(),1.,0); // 10D214A0(0xb,4) -> 2:11.
                let st=unsafe{rd::<u32>(actor+0x1428)};
                if !runtime::deck_air_bank(actor,bank,11,true)||!landing::native_mode_transition(ctx,st,true){
                    p.recovery=Recovery::None;BATTLE.with(|s|*s=p);
                    let _=landing::return_to_native_mode(ctx,lease,st,&[64]);
                    forge::log::prelude::warn!("T156 R71 gong reverse mode rejected; no successful flight receipt");
                    return false
                }
                ctx.play_clip(turn.clip,0);
                if ctx.character().packed_motion()!=turn.clip{
                    p.recovery=Recovery::None;BATTLE.with(|s|*s=p);
                    let _=landing::return_to_native_mode(ctx,lease,st,&[64]);
                    forge::log::prelude::warn!("T156 R71 gong reverse clip rejected; no successful reverse receipt");
                    return false
                }
                p.recovery=Recovery::Reverse(turn);BATTLE.with(|s|*s=p);
                forge::log::prelude::info!("T156 R141 gong 4:23 accepted recovery -> original 2:11 target seat={} face={}",seat,face);
                return true
            }
            if clip==152{
                let Some(slot)=ctx.roster_slot()else{return false};
                // Observe the accepted airborne end marker, then drive
                // the same source landing owner and bind accepted M153.
                unsafe{crate::shantien_pilot_after_selection(actor,lease,slot as u32)};
                if landing::step(ctx,lease){
                    let result=unsafe{crate::shantien_pilot_after_selection(actor,lease,slot as u32)};
                    forge::log::prelude::info!("T156 R62 gong M153 ground accepted recovery={}",result);
                }
                if landing::busy(lease)||ctx.character().packed_motion()==153{return true}
            }else if matches!(clip,153|63){
                let Some(slot)=ctx.roster_slot()else{return false};
                unsafe{crate::shantien_pilot_after_selection(actor,lease,slot as u32)};
                if runtime::recovery_running()||ctx.character().packed_motion()==64{return true}
                forge::log::prelude::warn!("T156 R62 gong native recovery retired early clip={}",clip);
            }else if clip==64{return true}
            p.recovery=Recovery::None;BATTLE.with(|s|*s=p);return false
        }
        Recovery::Reverse(mut turn)=>{
            if clip!=turn.clip||!native::same_driver(ctx.current_action(),ActionId::new(0,0)){
                p.recovery=Recovery::None;BATTLE.with(|s|*s=p);return false
            }
            let q=ctx.character().motion_frame();
            match turn.step(ctx.yaw(),q.frame,q.ended){
                Delta::Facing(y)=>ctx.set_yaw(Angle::from_units(y)),
                Delta::Play(k)=>{
                    ctx.play_clip(k,0);
                    let now=ctx.character().packed_motion();let next=ctx.character().motion_frame();
                    // AFF40 may refuse a native motion request (AFDA4 guard),
                    // so matching the old packed slot alone is NOT a fresh
                    // receipt for same-clip repeat. Keep the previous source
                    // cursor/end owner, retry only while its real clip remains.
                    if now!=k||k==clip&&q.ended&&next.ended&&next.frame>=q.frame{
                        if now==clip{return true}
                        p.recovery=Recovery::None;BATTLE.with(|s|*s=p);return false
                    }
                },
                Delta::Complete=>{
                    ctx.play_clip(11,0); // 10D0FB9A -> original 2:2.
                    let now=ctx.character().packed_motion();
                    if now!=11{
                        // No selector queue and no recovery retirement while
                        // the same, actually ended turn is still the owner.
                        if now==clip{return true}
                        p.recovery=Recovery::None;BATTLE.with(|s|*s=p);return false
                    }
                    p.recovery=Recovery::None;BATTLE.with(|s|*s=p);
                    native::queue_deck(ctx);
                    forge::log::prelude::info!("T156 R141 gong original 2:11 -> 2:2 native M11 accepted");
                    return true
                }
                Delta::Reject=>{p.recovery=Recovery::None;BATTLE.with(|s|*s=p);return false}
                Delta::Wait=>{}
            }
            p.recovery=Recovery::Reverse(turn);BATTLE.with(|s|*s=p);return true
        }
        Recovery::None=>{}
    }
    if p.pending<=0.||!p.source_tick{return false}
    let (hp,max)=ctx.health();
    let st=unsafe{rd::<u32>(actor+0x1428)};
    let mode=if st==0{255}else{unsafe{rd::<u8>(st+442)}};
    // Original integer HP percent and real flight/state gates.
    let reason=if p.cooldown>0.{Some("cooldown")}
      else if max==0||100*u64::from(hp)/u64::from(max)<=40{Some("original_hp_le_40")}
      else if phase==0||phase>2{Some("original_phase")}
      else if mode!=1{Some("original_flight_mode")}
      else if ctx.character().area()!=1||!ctx.in_active_area()||!ctx.locally_owned(){Some("actual_deck_owner")}
      else if ctx.current_action().group==10{Some("native_reaction")}
      else if crate::phase::running(actor,lease){Some("source_phase_transition")}
      else if landing::busy(lease){Some("prior_landing_owner")}
      else if crate::binder_pull::running(actor,lease){Some("source_binder_priority")}
      else{None};
    if let Some(reason)=reason{blocked(&mut p,reason,ctx,phase,mode);return false}
    let [x,_,z]=ctx.simulation_position();
    let inner=x>7008.&&x<8937.&&z>8012.&&z<9773.;
    if inner&&!runtime::descent_shape(actor){blocked(&mut p,"M152/153/63/64_bank",ctx,phase,mode);return false}
    if !inner&&!runtime::stagger_shape(actor){blocked(&mut p,"M92/M11_bank",ctx,phase,mode);return false}
    // Request/accept first. An unadmitted source reaction must not cancel
    // the currently playing attack or spend its cooldown. After real
    // acceptance retire every previous combat driver (not just macro19).
    if let Err(reason)=landing::gong_start(ctx,lease,inner){
        blocked(&mut p,reason,ctx,phase,mode);return false
    }
    unsafe{runtime::shantien_reaction(actor,lease)};
    crate::midphase_live::cancel(ctx,lease);
    crate::presentation::release(false);
    p.pending=0.;p.cooldown=COOLDOWN;p.last_gate=None;
    p.recovery=if inner{Recovery::Descent}else{Recovery::Stagger};
    BATTLE.with(|s|*s=p);
    forge::log::prelude::info!("T156 R62 gong original reaction96 accepted source4:{} cooldown=1800 pos={:?}",if inner{23}else{5},ctx.simulation_position());
    true
}


pub(super) fn checkpoint_idle()->bool{
 STATE.with(|s|s.run==Run::Idle)&&BATTLE.with(|s|s.owner.is_none()&&s.net_owner.is_none()&&s.cooldown==0.&&s.pending==0.&&matches!(s.recovery,Recovery::None))
}


#[cfg(feature="formal-original-deck")]
pub(super) fn settled_checkpoint(actor:u32,lease:u32)->Option<[u32;2]>{
 if !STATE.with(|s|s.run==Run::Idle){return None}
 BATTLE.with(|s|{
  if s.lease==0{return Some([0,0])}
  (s.lease==lease&&s.actor==actor&&s.age>=TTL&&s.pending==0.&&matches!(s.recovery,Recovery::None)&&
  (0. ..=COOLDOWN).contains(&s.cooldown)&&(0. ..1.).contains(&s.source_sub)).then_some([s.cooldown.to_bits(),s.source_sub.to_bits()])
 })
}
#[cfg(feature="formal-original-deck")]
pub(super) fn settled_resume(actor:u32,lease:u32,w:[u32;2],serial:u32)->bool{
 let [cooldown,source_sub]=w.map(f32::from_bits);
 if !(0. ..=COOLDOWN).contains(&cooldown)||!(0. ..1.).contains(&source_sub)||!STATE.with(|s|s.run==Run::Idle){return false}
 BATTLE.with(|s|*s=if serial==0&&w==[0,0]{EMPTY_BATTLE}else{Battle{actor,lease,cooldown,source_sub,..EMPTY_BATTLE}});true
}
