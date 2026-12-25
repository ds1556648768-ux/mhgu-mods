//! Native source main0..6: queries reached by the Commands image, never a replacement selector.
//! Recognized physical reactions retain a proven source zero B62. Native flash
//! invalidates even when an empty event table falls back to main0.
use super::*;
pub const IDLE:ActionId=ActionId::new(3,203);
pub fn mapped(action:ActionId)->Option<(u8,u8)> {
    #[cfg(feature="source-main")] if let Some(k)=peer29::mapped(action){return Some(k);}
    #[cfg(feature="source-main")] if let Some(k)=hunger::mapped(action){return Some(k);}
    #[cfg(feature="source-main")] if action==rage_exit::ROUTE{return Some((1,31));}
    #[cfg(feature="source-main")] if let Some(k)=rage::mapped(action){return Some(k);}
    if action.group!=3{return None;}
    match action.slot {203=>Some((0,1)),204..=207=>Some((3,action.slot-183)),_=>None}
}
pub const fn claims(id:u8)->bool {(201<=id)&&(id<=208)}

// 76154 has committed action/seed before SDK 755B4's accepted-reaction callback.
// Only the ordinary ground-damage slots recognized in the team's Voljang handler
// are admitted; 10:37 (air fall) and all timed controls remain separate.
#[cfg(feature="source-main")] #[derive(Clone,Copy,PartialEq,Eq)]
struct Physical29{action:ActionId,seed:u16,area:u8,attempt:NonZeroU64}
#[cfg(feature="source-main")]
fn physical29(c:&MonsterContext<'_>)->Option<Physical29>{
    let a=c.current_action();
    (a.group==10 && matches!(a.slot,0|1|7|8|14|15|20|21) &&
        c.health().0>0 && c.in_active_area() && receipts::retail_owned(c) &&
        c.trap_frames()==0.&&c.ailment_frames()==0.&&flash_route_valid30(c))
        .then_some(Physical29{action:a,seed:c.action_seed(),area:c.character().area(),attempt:admitted_attempt(c)?})
}
// Table13 is another timed native response (not evidence of a real flash bomb).
// GU C3144 checks source item visibility/eligibility before A1B44(actor,1);
// A1B44 stores status+1436 and +1440=1. Remote snapshots use a2=0.
// No write to native timers or native reaction is made here.
#[cfg(feature="source-main")] #[inline(never)]
pub(super) fn flash_clear29(c:&MonsterContext<'_>)->Option<bool>{
    if !receipts::retail_owned(c){return None}
    // The pinned SDK's Object is private; perform the same read-only field
    // observation on the already generation-validated live MonsterContext.
    // This is the GU 1.4 ARM32 field proven by 8282C and B1AEC above.
    let addr=c.actor_address().checked_add(30092)?;
    if c.actor_address()==0||addr&3!=0{return None}
    let flash=unsafe{core::ptr::read(addr as *const f32)};
    let q=sample_flash30(c)?;
    (flash.is_finite()&&flash>=0.).then_some(flash==0. && q.timer==0. && q.other==0.)
}
#[cfg(feature="source-main")]
#[derive(Clone,Copy)]
struct NativeFlash30 { timer:f32,local:u8,count:u8,other:f32 }
#[cfg(feature="source-main")]
fn sample_flash30(c:&MonsterContext<'_>)->Option<NativeFlash30>{
    if !c.locally_owned()||!receipts::retail_owned(c){return None}
    let addr=c.actor_address().checked_add(5160)?;
    if addr&3!=0{return None}
    let status=unsafe{core::ptr::read(addr as *const u32)};
    if status==0||status&3!=0{return None}
    let timer=unsafe{core::ptr::read(status.checked_add(1436)? as *const f32)};
    let local=unsafe{core::ptr::read(status.checked_add(1440)? as *const u8)};
    let count=unsafe{core::ptr::read(status.checked_add(1441)? as *const u8)};
    let other=unsafe{core::ptr::read(status.checked_add(1444)? as *const f32)};
    (timer.is_finite()&&timer>=0.&&other.is_finite()&&other>=0.&&local<=1&&count<=3)
        .then_some(NativeFlash30{timer,local,count,other})
}
#[cfg(feature="source-main")]
#[derive(Clone,Copy)]
struct Flash30 { seen_zero:bool, accepted:bool, started:bool, serial:u16, phase:Option<u16> }
#[cfg(feature="source-main")]
impl Flash30 {const BIRTH:Self=Self{seen_zero:false,accepted:false,started:false,serial:0,phase:None};}
#[cfg(feature="source-main")]
fn flash_route_valid30(c:&MonsterContext<'_>)->bool{
    if flash_clear29(c)==Some(true){return true}
    let Some(q)=sample_flash30(c)else{return false};
    if q.other!=0. || q.local!=1 || q.count==0{return false}
    let Some(a)=c.actor_address().checked_add(30092)else{return false};
    if unsafe{core::ptr::read(a as *const f32)}!=0.{return false}
    with_admitted_controller(c,|h,i,_|h.live[i].is_some_and(|l|l.opening.flash30.accepted&&l.opening.b62.is_some())).unwrap_or(false)
}
#[cfg(feature="source-main")]
#[inline(never)]
pub(super) fn observe_flash30(c:&MonsterContext<'_>)->bool{
    if !permit(c){return false}
    let Some(q)=sample_flash30(c)else{return false};
    let Some(a)=c.actor_address().checked_add(30092)else{return false};
    if q.other!=0.||unsafe{core::ptr::read(a as *const f32)}!=0.{return false}
    with_admitted_controller(c,|h,i,_|{
        let Some(l)=h.live[i].as_mut()else{return false};
        let f=&mut l.opening.flash30;
        if q.timer==0. {f.seen_zero=true;if l.opening.b62==Some(0){f.accepted=false;}}
        else if f.seen_zero && q.local==1 && q.count>0 {
            // Actual native acceptance, not the visual particle or request status.
            // Source em155 #54849, both monsters mode11, source EMD row+42=150;
            // original 81B480D2 / 81687738 no mode3 doubling or map override.
            l.opening.b62=Some(150);f.accepted=true;f.started=true;f.seen_zero=false;
            // Original controller 81FB49FA initializes its orbit with RNG 818FE0BE(1).
            // Use the existing hunt stream without publishing an action word.
            f.serial=f.serial.wrapping_add(1);
            let rng=h.source_rng.get_or_insert_with(||crate::source_random::SourceStreams::new(c.action_seed() as u8));
            f.phase=rng.admitted_original_word(false,true);
        } else if q.timer>0. {f.seen_zero=false;}
        f.accepted&&l.opening.b62.is_some()
    }).unwrap_or(false)
}
#[cfg(feature="source-main")]
#[path="flash_fx30.rs"] pub(super) mod flash_fx30;
#[cfg(feature="source-main")]
#[path="native_food32.rs"] pub(crate) mod bait32;
#[cfg(feature="source-main")]
fn flash_visual_inputs30(c:&MonsterContext<'_>)->Option<(u16,u16,u16)>{
    if !permit(c){return None}
    let group=crate::native_motion::source_key(c.current_action()).or_else(||mapped(c.current_action())).map(|q|q.0)
        .or_else(||live_physical29(c).then_some(4))?;
    if group==5{return None}
    with_admitted_controller(c,|h,i,_|{
        let l=h.live[i]?;let f=l.opening.flash30;let r=u16::try_from(l.opening.b62?).ok()?;
        (f.accepted&&r>0&&r<150).then_some((f.serial,f.phase?,r))
    }).flatten()
}
#[cfg(feature="source-main")]
#[inline(never)]
pub(super) fn tick_flash30(c:&MonsterContext<'_>){
    if !source_clock_advanced(c)||!permit(c){return}
    let group=crate::native_motion::source_key(c.current_action()).or_else(||mapped(c.current_action())).map(|q|q.0)
        .or_else(|| live_physical29(c).then_some(4));
    let Some(group)=group else{return};
    with_admitted_controller(c,|h,i,_|{
        let Some(l)=h.live[i].as_mut()else{return};
        let f=&mut l.opening.flash30;
        if !f.accepted{return}
        if f.started{f.started=false;return}
        // 816B4C12: source group5 skips this counter. 816B4C24/34:
        // one source update, decrement, clamp to zero. The FX/visual
        // side effects remain separate from this source selector value.
        if group!=5&&let Some(t)=l.opening.b62.as_mut(){if *t>0 {*t-=1;}}
    });
}
#[cfg(feature="source-main")]
pub(super) fn live_physical29(c:&MonsterContext<'_>)->bool{
    let key=physical29(c);
    with_admitted_controller(c,|h,i,_|{
        let Some(l)=h.live[i].as_mut()else{return false};
        let live=key.is_some()&&l.opening.physical29==key;
        if !live{l.opening.physical29=None;}
        live
    }).unwrap_or(false)
}
// Real native timed group-10 control owns its own timer and animation. Preserve
// the previously-proven *zero* source flash field through ordinary sleep/para/KO
// only; the original group4 callbacks clear per-action scope, not B62. This
// is not an adapter for any source-specific hunter reaction or restraint.
#[cfg(feature="source-main")]
fn timed35(c:&MonsterContext<'_>)->Option<Physical29>{
    let a=c.current_action();let frames=c.ailment_frames();
    (a.group==10 && matches!(a.slot,29|30|31|32|69) && frames.is_finite() && frames>=0.
        && c.health().0>0 && c.in_active_area() && c.trap_frames()==0.
        && flash_clear29(c)==Some(true) && permit(c))
        .then_some(Physical29{action:a,seed:c.action_seed(),area:c.character().area(),attempt:admitted_attempt(c)?})
}
#[cfg(feature="source-main")]
#[inline(never)]
pub(super) fn live_timed35(c:&MonsterContext<'_>)->bool{
    let key=timed35(c);
    with_admitted_controller(c,|h,i,_|{
        let Some(l)=h.live[i].as_mut()else{return false};
        let same=key.is_some()&&l.opening.timed35==key;
        if !same{l.opening.timed35=None;}
        same
    }).unwrap_or(false)
}
#[cfg(feature="source-main")]
#[inline(never)]
fn enter_timed35(c:&MonsterContext<'_>)->bool{
    let Some(q)=timed35(c)else{return false};
    let prior=c.previous_action();
    let known=with_admitted_controller(c,|h,i,_|{
        let Some(l)=h.live[i]else{return false};
        if l.opening.b62!=Some(0){return false}
        let matches_prior=|old:Physical29|old.action==prior&&old.area==q.area&&old.attempt==q.attempt;
        let from_control=l.opening.timed35.is_some_and(matches_prior);
        let from_source=crate::native_motion::source_key(prior).is_some()||mapped(prior).is_some()||l.opening.physical29.is_some_and(matches_prior);
        match q.action.slot{
            30=>from_control&&prior.group==10&&matches!(prior.slot,29|30),
            69=>from_control&&prior.group==10&&matches!(prior.slot,29|30|69),
            // 755B4 has initialized a true positive native status timer. Wake,
            // by contrast, legitimately has zero duration and requires ancestry.
            29|31|32=>c.ailment_frames()>0.&&(from_source||from_control),
            _=>false
        }
    }).unwrap_or(false);
    if !known{return false}
    invalidate_known_scope(c,true,false);
    with_admitted_controller(c,|h,i,_|if let Some(l)=h.live[i].as_mut(){l.opening.timed35=Some(q);l.opening.reaction_predecessor36=Some(q);});
    true
}
/// The source common group4 reaction records and their 0:15/17/22 recovery
/// records all have outgoing=0 and edge=0 in the original descriptor. GU may
/// leave its own bank playing when its genuine accepted reaction dispatches
/// the next source action. This receipt only bridges that actual predecessor;
/// it never labels a GU clip as an em155 motion or manufactures a completion.
#[cfg(feature="source-main")]
#[inline(never)]
pub(crate) fn source_reaction_outgoing36(c:&MonsterContext<'_>)->Option<i8>{
    if !c.locally_owned()||!c.in_active_area()||!receipts::retail_owned(c){return None}
    let a=c.current_action();let prev=c.previous_action();
    let normal=c.health().0>0&&c.emc_table()<=1&&
        (crate::native_motion::source_key(a).is_some()||mapped(a).is_some());
    let death=c.health().0==0&&a.group==11;
    if !(normal||death)||prev.group!=10{return None}
    let attempt=admitted_attempt(c)?;let area=c.character().area();
    with_admitted_controller(c,|h,i,_|{
       let q=h.live[i]?.opening.reaction_predecessor36?;
       (q.action==prev&&q.attempt==attempt&&q.area==area).then_some(0)
    }).flatten()
}
// Neutral AilmentRules: precisely preserve the no-registration status behavior.
// The team's existing reaction callback is used; no new hook or timer is installed.
#[cfg(feature="source-main")]
pub(super) static REACTIONS29:mhgu_sdk::monster::ailments::AilmentRules=mhgu_sdk::monster::ailments::AilmentRules{
    buildup:None,base_thresholds:false,allow_ground_hold:true,allow_capture:true,
    first_poison_tick:0,hold_poison_threshold:false,on_reaction_enter:Some(reaction_enter29),
};
#[cfg(feature="source-main")] #[inline(never)]
extern "C" fn reaction_enter29(c:&mut MonsterContext<'_>,a:ActionId){
    if c.current_action()!=a||!permit(c){return}
    if enter_timed35(c){return}
    let Some(q)=physical29(c)else{
        // Do not extend the previous physical receipt to status, trap, or air reactions.
        with_admitted_controller(c,|h,i,_|if let Some(l)=h.live[i].as_mut(){l.opening.physical29=None;l.opening.timed35=None;l.opening.reaction_predecessor36=None;});
        return
    };
    let known=with_admitted_controller(c,|h,i,_|{
        let Some(l)=h.live[i]else{return false};
        // An unknown flash is never promoted to source B62=0. Genuine ordinary
        // group4 callbacks run 816A444C on entry, which clears action receipt
        // scope but does not write B62. Their native GU counterparts also reset
        // the command cursor (8282C); leave the original root to native dispatch.
        l.opening.b62.is_some() && (crate::native_motion::source_key(c.previous_action()).is_some() || mapped(c.previous_action()).is_some() ||
            l.opening.physical29.or(l.opening.timed35).is_some_and(|old|old.action==c.previous_action()&&old.area==q.area&&old.attempt==q.attempt))
    }).unwrap_or(false);
    if !known{return}
    invalidate_known_scope(c,true,true);
    with_admitted_controller(c,|h,i,_|if let Some(l)=h.live[i].as_mut(){l.opening.physical29=Some(q);l.opening.reaction_predecessor36=Some(q);});
    // The next on_think update retires the attached contact lane. Do not
    // cancel a GU volume inside the engine's accepted-action callback.
}
#[derive(Clone,Copy)]
pub(super) struct Opening {
    #[cfg(feature="source-main")] physical29:Option<Physical29>,
    #[cfg(feature="source-main")] timed35:Option<Physical29>,
    #[cfg(feature="source-main")] reaction_predecessor36:Option<Physical29>,
    #[cfg(feature="source-main")] flash30:Flash30,
    b62:Option<i16>, node:Option<(u8,u8,u16)>, last_selected:Option<u8>,
    entry_consumed:bool, sample:Option<f32>, next_admission:u64, last_admission:Option<(ActionId,u16,Option<(u8,u8,u32)>)>,
    #[cfg(feature="source-main")] rows:Option<crate::world_contact::ArcIdentity>,
    #[cfg(feature="source-main")] pub(super) mount_tried:bool,
    #[cfg(feature="source-main")] joined:Option<(ActionId,u16,Option<(u8,u8,u32)>,u16)>,
    #[cfg(feature="source-main")] pending:Option<(ActionId,u16,Option<(u8,u8,u32)>,u16)>,
    #[cfg(feature="source-main")] wait:Option<admission::WaitWitness>,
    #[cfg(feature="source-main")] carry23:Option<carry23::Job>,
    #[cfg(feature="source-main")] outside26:[Option<carry23::AreaWitness26>;4],
    #[cfg(feature="source-main")] target24:Option<target24::Job>,
    #[cfg(feature="source-main")] tail20:Option<crate::common_ground20::Transfer>,
    #[cfg(feature="source-main")] child23:Option<child23::Transfer>,
    #[cfg(feature="source-main")] handback:Option<(u8,u8,u32)>,
    #[cfg(feature="source-main")] rage_owner:rage::Owner,
    #[cfg(feature="source-main")] exit_path:Option<rage_exit::Path>,
    #[cfg(feature="source-main")] hunger:Option<hunger::Path>,
    #[cfg(feature="source-main")] peer29:Option<peer29::Path>,
    #[cfg(feature="source-main")] pub(super) no_meat29:bool,
    #[cfg(feature="source-main")] slain:slain::State,
    idle:Option<(ActionId,u16,u16)>,
}
impl Opening{pub(super) const BIRTH:Self=Self{
    #[cfg(feature="source-main")] physical29:None,
    #[cfg(feature="source-main")] timed35:None,
    #[cfg(feature="source-main")] reaction_predecessor36:None,
    #[cfg(feature="source-main")] flash30:Flash30::BIRTH,
    #[cfg(feature="source-main")] rows:None,#[cfg(feature="source-main")] mount_tried:false,
    #[cfg(feature="source-main")] joined:None,#[cfg(feature="source-main")] pending:None,
    #[cfg(feature="source-main")] outside26:[None;4],
    #[cfg(feature="source-main")] carry23:None,#[cfg(feature="source-main")] target24:None,#[cfg(feature="source-main")] tail20:None,#[cfg(feature="source-main")] wait:None,#[cfg(feature="source-main")] child23:None,#[cfg(feature="source-main")] handback:None,
    #[cfg(feature="source-main")] rage_owner:rage::Owner::BIRTH,
    #[cfg(feature="source-main")] exit_path:None,#[cfg(feature="source-main")] hunger:None,
    #[cfg(feature="source-main")] peer29:None,
    #[cfg(feature="source-main")] no_meat29:true,
    #[cfg(feature="source-main")] slain:slain::State::BIRTH,
    entry_consumed:false,sample:None,b62:Some(0),node:None,last_selected:None,next_admission:0,last_admission:None,idle:None};}

// A scene boundary cannot transfer action-local receipts or cached points.
// Keep a previously known-zero B62 only for a genuine area event in the
// understood native tables: 816A444C clears scope, not B62. No event can
// manufacture zero after an opaque script (including the source flash writer).
fn clear_action_scope(o:&mut Opening, keep_known_zero:bool, keep_positive:bool){
    if !keep_known_zero || (!keep_positive&&o.b62!=Some(0)) {o.b62=None;#[cfg(feature="source-main")] {o.flash30=Flash30::BIRTH;}}
    o.last_selected=None;o.node=None;o.idle=None;
    o.entry_consumed=false;o.last_admission=None;o.sample=None;
    #[cfg(feature="source-main")] {o.physical29=None;o.timed35=None;o.reaction_predecessor36=None;o.joined=None;o.pending=None;o.wait=None;o.tail20=None;o.carry23=None;o.outside26=[None;4];o.target24=None;o.child23=None;o.handback=None;o.rage_owner.invalidate();o.exit_path=None;o.hunger=None;o.peer29=None;if !keep_known_zero{o.no_meat29=false;}}
}
pub(super) fn invalidate(ctx:&MonsterContext<'_>, keep_known_zero:bool){invalidate_known_scope(ctx,keep_known_zero,false)}
fn invalidate_known_scope(ctx:&MonsterContext<'_>, keep_known_zero:bool, keep_positive:bool){
    #[cfg(feature="source-main")] peer29::release_active(ctx);
    // Invalidation is an identity operation, not a source-clock update. The
    // actor can already have left the active area or lost a native tick.
    let Some(attempt)=observed_attempt(ctx) else{return};
    let actor=ctx.actor_address();let spawn=ctx.spawn();
    OWNER.with(|(_,active)|{
        let Some(h)=active.as_mut().filter(|h|h.plan.attempt==attempt)else{return};
        let Some(i)=h.admitted.iter().zip(h.actors).position(|(s,a)|*s==Some(spawn)&&a==Some(actor))else{return};
        h.source_word[i]=None;h.source_band[i]=None;h.source_point[i]=None;h.motion_receipt[i]=None;
        if let Some(l)=h.live[i].as_mut(){
            clear_action_scope(&mut l.opening,keep_known_zero,keep_positive);
            l.paid_action=None;l.projected_814=None;l.entry_pending=false;l.last_entry=None;
            #[cfg(feature="source-main")] {l.pursuit_side_effect=None;}
        }
    });
}
fn source_mount_ready(ctx:&MonsterContext<'_>)->bool{
    #[cfg(feature="source-main")] {admission::mount_ready(ctx)}
    #[cfg(not(feature="source-main"))] {let _=ctx;true}
}
fn permit(ctx:&MonsterContext<'_>)->bool {
    ctx.health().0>0 && ctx.in_active_area() && ctx.locally_owned() && receipts::retail_owned(ctx)
        && source_root_receipt(ctx).is_some() && target_host::attached(ctx)
        && (!cfg!(feature="source-main") || source_mount_ready(ctx))
}
fn check_chosen(ctx:&MonsterContext<'_>)->Option<u8> {
    let (_,slot)=receipts::opening_detection(ctx)?;
    let chosen=u8::try_from(slot?).ok()?;
    if ctx.primary_hunter()!=Some(chosen) || selected_hunter(ctx).is_none(){return None;}
    let hunter=ctx.primary_hunter_actor()?;
    (unsafe{hunter.is_alive()}).then_some(chosen)
}
pub fn query(ctx:&MonsterContext<'_>,id:u8)->i32{
    if !permit(ctx){return 0;}
    match id {
        201=>{
            // The native interpreter may run before the next on_think callback.
            // Never advertise a clear source flag over a contemporaneous flash.
            #[cfg(feature="source-main")] if !flash_route_valid30(ctx){return 0}
            with_controller(ctx,|h,i,e| {
                let l=h.live[i]?; if l.epoch!=e{return None;}
                l.opening.b62.map(|v|if v==0{1}else{2})
            }).flatten().unwrap_or(0)
        },
        // SDK engage_hunter calls GU C4194 then BCB9C(1); no target range guessed.
        202=>if ctx.in_battle(){2}else{1},
        203=>match receipts::opening_detection(ctx){
            Some((true,_))=>2,Some((false,_))=>{
                clear_source_hunter_route(ctx);1
            },None=>0},
        204=>{
            // Recognized but the team chooser has not published a slot yet != known dead/other zone.
            let Some((true,Some(slot)))=receipts::opening_detection(ctx) else{return 0;};
            if ctx.primary_hunter().map(usize::from)!=Some(slot) {return 0;}
            let Some(hunter)=ctx.primary_hunter_actor() else{return 0;};
            if !hunter.is_quest() || hunter.area()!=ctx.character().area() || !unsafe{hunter.is_alive()}{return 1;}
            if check_chosen(ctx).is_some(){2}else{0}
        }
        205=>{
            // Real source 06: kind2/mode1/0 then 4D. Preserve typed node request.
            // 0:1's v686 consumes A78 only. No synthetic world coordinate is published;
            // a future move actually consuming this map-node point must resolve it first.
            clear_source_hunter_route(ctx);
            with_controller(ctx,|h,i,_|h.live[i].as_mut().map(|l|{
                l.opening.node=Some((2,1,0));l.opening.last_selected=None;1
            })).flatten().unwrap_or(0)
        }
        206=>{
            let Some(slot)=check_chosen(ctx)else{return 0;};
            let req=crate::directional::SourceHunterPointKind{kind:1,mode:0,hunter_slot:u16::from(slot),
                active_slot_override:false,preserve_previous:false,locomotion_pose_pending:false,feature2_projection:false};
            if !source_hunter_route_accepted(ctx,req){return 0;}
            with_controller(ctx,|h,i,_|h.live[i].as_mut().map(|l|{
                l.opening.node=None;l.opening.last_selected=Some(slot);1
            })).flatten().unwrap_or(0)
        }
        207=>with_controller(ctx,|h,i,e|{
            let (_,v)=h.flag_2726[i].filter(|(t,_)|*t==e)?;
            if v==0{Some(1)}else{Some(if live_source_meter(h,i,e)?.condition_9a(50)==1{2}else{3})}
        }).flatten().unwrap_or(0),
        208=>{
            // Admission of the local preactive route, not a scan hit. Its successor
            // immediately overwrites the preliminary target tuple with 06/4D.
            i32::from(!ctx.in_battle())
        },_=>0
    }
}
pub fn tick(ctx:&mut MonsterContext<'_>,action:ActionId)->bool{
    #[cfg(feature="source-main")] if peer29::advance(ctx,action)||target24::advance(ctx,action)||carry23::advance(ctx,action)||hunger::advance(ctx,action)||rage_exit::advance(ctx,action)||rage::advance(ctx,action){return true;}
    if action!=IDLE{return false;}
    if ctx.current_action()!=action || !permit(ctx){return true;}
    let seed=ctx.action_seed();
    let entering=ctx.entering_action();
    if entering {
        // The original handler samples stance only at action entry, and never
        // restarts the same motion. v670(slot,0,0), not an invented blend.
        let clip=if ctx.in_battle(){2}else{1};
        let packed=crate::species::motion(clip);
        let current=ctx.character().packed_motion();
        let frame=if current==packed{ctx.character().motion_frame().frame}else{0.};
        if !frame.is_finite() || !super::reset_motion_receipt(ctx,action,clip,frame){return true;}
        if !with_controller(ctx,|h,i,_|h.live[i].as_mut().map(|l|l.opening.idle=Some((action,seed,clip)))).flatten().is_some(){return true;}
        if ctx.take_action_entry() && current!=packed {ctx.play_clip_blended(packed,0,6.);}
    }
    let Some((a,s,clip))=with_controller(ctx,|h,i,_|h.live[i]?.opening.idle).flatten()else{return true;};
    if (a,s)!=(action,seed)||ctx.character().packed_motion()!=crate::species::motion(clip){return true;}
    let mf=ctx.character().motion_frame();let end=ctx.character().motion_ended();
    let advanced_receipt=super::acknowledge_motion_receipt(ctx,action,clip,mf.frame,end);
    #[cfg(feature="source-main")] if advanced_receipt{admission::joined_pose25(ctx,action,clip);}
    #[cfg(not(feature="source-main"))] let _=advanced_receipt;
    if end && (cfg!(feature="source-main") || target_host::can_continue(ctx)) {
        #[cfg(feature="source-main")]
        {
            if admission::idle_return(ctx,action,clip) {
                with_controller(ctx,|h,i,_|if let Some(l)=h.live[i].as_mut(){l.opening.idle=None;});
            }
        }
        #[cfg(not(feature="source-main"))]
        if take_source_motion_end(ctx,action,clip){
            with_controller(ctx,|h,i,_|if let Some(l)=h.live[i].as_mut(){l.opening.idle=None;});
            ctx.resume_emc();
        }
    }
    true
}

#[cfg(feature="source-main")] #[path="slain18.rs"] pub(super) mod slain;
#[cfg(feature="source-main")] #[path="hunger_child.rs"] mod hunger;
#[cfg(feature="source-main")] #[path="peer_route29.rs"] mod peer29;
#[cfg(feature="source-main")] pub(crate) use peer29::{owns_peer_turn29,owns_peer_run29};
#[cfg(feature="source-main")] pub(super) use peer29::release_active as release_food_before_retire;
#[cfg(feature="source-main")] impl Opening{pub(super) fn active_food(&self)->Option<bait32::Food>{self.peer29.and_then(peer29::Path::active_food)}}
#[cfg(feature="source-main")] #[path="ordinary_carry23.rs"] mod carry23;
#[cfg(feature="source-main")] #[path="ordinary_target24.rs"] mod target24;
#[cfg(feature="source-main")] pub(crate) use hunger::owns_turn;
#[cfg(feature="source-main")] #[path="rage_exit.rs"] mod rage_exit;
#[cfg(feature="source-main")] #[path="ordinary_child23.rs"] pub(crate) mod child23;
#[cfg(feature="source-main")] #[path="rage_quest.rs"] mod rage;
#[cfg(feature="source-main")] pub(super) use rage::observe_status;
#[cfg(feature="source-main")] #[path="opening_admission.rs"] mod admission;
#[cfg(feature="source-main")] pub use admission::{begin_mount,record_mount,mount_pending};
#[cfg(feature="source-main")] pub(crate) use admission::{direct_source_site,carry_ordinary_hit,reject_hurt_wait,entry_witness,finish_entry,observe_entry,observe_dispatched,verified_rows,step_simple,input,finish};

#[cfg(feature="source-main")] pub(crate) use carry23::pursuit_miss24;

#[cfg(feature="source-main")] pub(in crate::pair_spawn_host) use admission::damage_pose25;

#[cfg(feature="source-main")]
pub(super) fn clear_native_wait26(state:&mut Opening){state.wait=None}
#[cfg(feature="source-main")]
pub(crate) fn low_back_turn25(c:&MonsterContext<'_>)->Option<bool>{
    if !permit(c) || c.entering_action() || crate::native_motion::source_key(c.current_action())!=Some((3,40)){return None}
    with_admitted_controller(c,|h,i,t|{
        let l=h.live[i]?; (l.epoch==t && h.receipts[i].sampled_owner26() && h.targets[i].tracking_open())
            .then_some(l.opening.b62?).map(|v|v<=0)
    }).flatten()
}

#[cfg(feature="source-main")]impl Opening{
 pub(super) fn checkpoint48(&self)->[u32;8]{
  let b62=self.b62.map_or(u32::MAX,|v|u32::from(v as u16));
  let node=self.node.map_or(u32::MAX,|(k,m,s)|u32::from(k)|(u32::from(m)<<8)|(u32::from(s)<<16));
  let idle=self.idle.map_or(u32::MAX,|(a,s,_)|u32::from(a.group)|(u32::from(a.slot)<<8)|(u32::from(s)<<16));
  let jobs=[self.physical29.is_some(),self.timed35.is_some(),self.reaction_predecessor36.is_some(),self.flash30.accepted,self.joined.is_some(),self.pending.is_some(),self.wait.is_some(),self.carry23.is_some(),self.outside26.iter().any(Option::is_some),self.target24.is_some(),self.tail20.is_some(),self.child23.is_some(),self.handback.is_some(),self.exit_path.is_some(),self.hunger.is_some(),self.peer29.is_some()];
  let bits=jobs.into_iter().enumerate().fold(0u32,|r,(i,v)|r|(u32::from(v)<<i));
  [b62,node,self.last_selected.map_or(u32::MAX,u32::from),self.next_admission as u32,(self.next_admission>>32)as u32,idle,self.sample.map_or(u32::MAX,f32::to_bits),bits|(u32::from(self.entry_consumed)<<16)|(u32::from(self.no_meat29)<<17)]
 }
}
#[cfg(feature="source-main")]impl Opening{
 pub(super) fn stable48(&self,c:&MonsterContext<'_>,last_damage:u64,active_stride:bool,active_turn:bool,active_attack:bool)->Option<[u32;6]>{
  if (!active_stride&&c.current_action()!=IDLE)||self.checkpoint48()[7]&(0xffff&!((1<<4)|(1<<6)))!=0||self.flash30.started||!self.slain.stable48(c.character().area())||!self.mount_tried||!self.rows.is_some_and(|r|r.admitted()){return None}
  let (a,seed,clip)=if active_stride{if self.idle.is_some(){return None}let a=c.current_action();let b=crate::native_motion::resolved_binding(a)?;if active_attack{let clip=c.character().packed_motion()&255;if !matches!((b.source,clip),((3,62..=67|83..=85),22|48|56)|((3,9),142|143)|((3,74),23|149)|((3,75),24|164)|((3,43|80),52)|((3,44|81),41)|((3,40),28)|((3,41),29)|((3,55),57)|((3,0),130)){return None}(a,c.action_seed(),clip)}else if active_turn{let clip=c.character().packed_motion()&255;let (clips,_,_,_,_)=crate::directional::turn_profile::turn_config(b.source)?;if !matches!(b.source,(0,5|10)|(1,5|6|12|32))||!clips.contains(&(clip as u8)){return None}(a,c.action_seed(),clip)}else{if !matches!((b.source,b.clip),((1,8|10),36)|((1,9|11),37)|((1,21..=23),34)){return None}(a,c.action_seed(),b.clip)}}else{let (a,seed,clip)=self.idle?;if a!=IDLE||seed!=c.action_seed()||!matches!(clip,1|2){return None}(a,seed,clip)};
  if c.character().packed_motion()!=crate::species::motion(clip){return None}
  let k=(a,seed,c.emc_position());if !self.entry_consumed||self.last_admission!=Some(k)||(if active_turn{self.joined.is_some()}else{self.joined!=Some((a,seed,k.2,clip))})||!admission::checkpoint_wait48(c,self,last_damage){return None}
  let (last,pc,offset)=match self.last_admission{None=>(u32::MAX,u32::MAX,u32::MAX),Some((a,s,pc))=>(u32::from(a.group)|(u32::from(a.slot)<<8)|(u32::from(s)<<16),pc.map_or(u32::MAX,|(g,v,_)|u32::from(g)|(u32::from(v)<<8)),pc.map_or(u32::MAX,|(_,_,x)|x))};
  Some([self.rage_owner.stable48()?,last,pc,offset,u32::from(self.flash30.seen_zero)|(u32::from(self.flash30.serial)<<1),self.flash30.phase.map_or(u32::MAX,u32::from)])
 }
 pub(super) fn restore48(w:[u32;8],x:[u32;6],c:&MonsterContext<'_>,rows:crate::world_contact::ArcIdentity,active_stride:bool,active_turn:bool)->Option<Self>{
  if !rows.admitted()||w[7]&0xffff!=(if active_turn{1<<6}else{(1<<4)|(1<<6)})||w[7]&!0x30050!=0{return None}
  let b62=if w[0]==u32::MAX{None}else{Some(u16::try_from(w[0]).ok()? as i16)};
  let node=(w[1]!=u32::MAX).then_some((w[1]as u8,(w[1]>>8)as u8,(w[1]>>16)as u16));let last_selected=if w[2]==u32::MAX{None}else{Some(u8::try_from(w[2]).ok()?)};
  let idle=if active_stride{if w[5]!=u32::MAX{return None}None}else{let x=(ActionId::new(w[5]as u8,(w[5]>>8)as u8),(w[5]>>16)as u16,c.character().packed_motion()&255);if x.0!=IDLE||x.1!=c.action_seed()||!matches!(x.2,1|2){return None}Some(x)};
  let sample=if w[6]==u32::MAX{None}else{let v=f32::from_bits(w[6]);if !v.is_finite()||v<0.{return None}Some(v)};
  let last_admission=if x[1]==u32::MAX{None}else{Some((ActionId::new(x[1]as u8,(x[1]>>8)as u8),(x[1]>>16)as u16,if x[2]==u32::MAX{None}else{if x[2]>65535{return None}Some((x[2]as u8,(x[2]>>8)as u8,x[3]))}))};
  let phase=if x[5]==u32::MAX{None}else{Some(u16::try_from(x[5]).ok()?)};
  if x[4]>0x1ffff{return None}
  let next_admission=u64::from(w[3])|(u64::from(w[4])<<32);let (a,seed,clip)=idle.unwrap_or((c.current_action(),c.action_seed(),c.character().packed_motion()&255));let pc=c.emc_position();if last_admission!=Some((a,seed,pc))||!pc.is_some()||w[7]&(1<<16)==0{return None}
  Some(Self{b62,node,last_selected,next_admission,idle,sample,last_admission,joined:(!active_turn).then_some((a,seed,pc,clip)),wait:Some(admission::restored_wait48(c,next_admission)?),entry_consumed:w[7]&(1<<16)!=0,no_meat29:w[7]&(1<<17)!=0,rows:Some(rows),mount_tried:true,rage_owner:rage::Owner::restore48(x[0])?,flash30:Flash30{seen_zero:x[4]&1!=0,serial:(x[4]>>1)as u16,phase,..Flash30::BIRTH},slain:slain::State::restore48(c.character().area()),..Self::BIRTH})
 }
}
