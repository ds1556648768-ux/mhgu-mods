//! Source-bound actions for the ordinary single/pre-peer local route.
use super::*;use super::action_batch::{Exit,Input};use crate::native_motion::{Binding,M20Exit,BodyAttackBinding,M20Admission,MotionClock};
use crate::pair_inputs::Family;
use crate::world_contact::{ArcIdentity,Inputs as WorldInputs};
// Historical pose-only inventory is retained offline, never an action owner.
pub fn begin_mount(c:&MonsterContext<'_>)->bool {
    with_admitted_controller(c,|h,i,_|{let l=h.live[i].as_mut()?;
        if l.opening.mount_tried{return None} l.opening.mount_tried=true;Some(())
    }).flatten().is_some()
}
/// An inaccessible mount is pending; a proven byte mismatch is terminal for
/// this actor. Do not clear the latch or admit the rows on mismatch.
pub fn mount_pending(c:&MonsterContext<'_>){
    with_admitted_controller(c,|h,i,_|if let Some(l)=h.live[i].as_mut(){if l.opening.rows.is_none(){l.opening.mount_tried=false;}});
}
pub(crate) fn mount_ready(c:&MonsterContext<'_>)->bool {
    with_controller(c,|h,i,_|h.live[i].is_some_and(|l|l.opening.rows.is_some_and(|r|r.admitted()))).unwrap_or(false)
}
pub fn record_mount(c:&MonsterContext<'_>,hde:[u8;32],hts:[u8;32])->bool {
    let v=ArcIdentity{hde,hts};if !v.admitted()||source_root_receipt(c).is_none(){return false}
    with_admitted_controller(c,|h,i,_|{let l=h.live[i].as_mut()?;
        if !l.opening.mount_tried{return None}l.opening.rows=Some(v);Some(())
    }).flatten().is_some()
}
pub(crate) fn verified_rows(c:&MonsterContext<'_>)->Option<ArcIdentity>{
    if !permit(c){return None} with_controller(c,|h,i,_|h.live[i]?.opening.rows).flatten()
}
fn key(c:&MonsterContext<'_>)->(ActionId,u16,Option<(u8,u8,u32)>){(c.current_action(),c.action_seed(),c.emc_position())}
include!("opening_word_sites.rs");
pub(crate) fn direct_source_site(c:&MonsterContext<'_>,a:ActionId)->bool{
    a.group==3&&a==c.current_action()&&source_mode1_site(c.emc_position(),a.slot)
}
#[derive(Clone,Copy)]
pub(super) struct WaitWitness { area:u8, pc:(u8,u8,u32), last_damage:u64, hp:(u32,u32),generation:u64,stamp26:Option<super::receipts::HealthObservation26> }
// The source command interpreter clears C9C before dispatch (816A135C,
// 816AA9F2-816AAA06). Actions observed outside a bound 0x05 site are NOT
// silently assigned zero. An admitted original 1:15 side-step derivative
// may carry its proven parent's same unbroken cursor. Unknown native hits or
// a reaction/area change invalidate this narrow ordinary witness.
fn origin_wait(c:&MonsterContext<'_>,a:ActionId,pc:(u8,u8,u32),mode1:bool,recovery:bool){
    let hp=c.health();let area=c.character().area();
    with_controller(c,|h,i,_|{
        let Some(l)=h.live[i].as_mut()else{return};
        let r=&h.receipts[i];let last_damage=r.last_damage;
        let stamp26=if r.damage_unknown{r.observed26.filter(|s|s.hp==hp)}else{None};
        let inherited=l.opening.wait.filter(|w|w.area==area&&w.pc==pc&&w.last_damage==last_damage&&w.hp==hp&&w.stamp26==stamp26);
        l.opening.wait=if !r.sampled_owner26()||if r.damage_unknown{stamp26.is_none()}else{r.settled_hp!=Some(hp)}{None}
        // Only a later proven mode1 (or original explicit reset handed in by the caller) creates C9C=0.
        else if mode1{Some(WaitWitness{area,pc,last_damage,hp,generation:l.opening.next_admission,stamp26})}
        else if recovery || matches!(crate::native_motion::resolved_binding(a).map(|b|b.source),Some((1,5|6|10|11|21..=23)|(3,31|37|43|44|47|50|56|62..=67|80|81|83..=85))) {
            inherited.map(|mut w|{w.generation=l.opening.next_admission;w})
        } else{None};
    });
}
/// Except for the original native part-threshold notification, the common
/// ordinary health debit doesn't write the script wait. A new action, scene,
/// transfer, area entry or an uncompensated HP jump can never borrow this proof.
#[inline(never)]
pub(crate) fn reject_hurt_wait(c:&MonsterContext<'_>){
    with_admitted_controller(c,|h,i,_|if let Some(l)=h.live[i].as_mut(){l.opening.wait=None;l.opening.rage_owner.reject();});
}
/// Native motion readers which do not pass through action_batch.finish must publish the
/// same scoped acknowledgment. They call this ONLY from a committed playback phase;
/// a submitted action id, an inactive actor or a non-advancing pose is insufficient.
#[inline(never)]
pub(super) fn joined_pose25(c:&MonsterContext<'_>,a:ActionId,clip:u16){
    if c.current_action()!=a||c.entering_action()||!permit(c)||!c.locally_owned()||!c.in_active_area()
        ||verified_rows(c).is_none()||c.character().packed_motion()!=crate::species::motion(clip){return}
    let m=c.character().motion_frame();
    if ![m.frame,m.next,m.end,m.blend].into_iter().all(f32::is_finite)||m.frame<0.||m.next<=m.frame||m.end<=0.||m.ended{return}
    // accepted() cannot manufacture an action admission, a wait token or a damage record.
    accepted(c,a,clip)
}
pub(in crate::pair_spawn_host) type Scope25=(ActionId,u16,(u8,u8,u32),u16,u8,core::num::NonZeroU64,u64);
/// Snapshot before draining a batch, and verify again after it. Source phase, actor, native
/// animation and original cursor must have stayed the same; the pre-existing wait still has
/// to match the first hit's real HP, sequence and admission. No wait is reconstructed.
#[inline(never)]
pub(in crate::pair_spawn_host) fn damage_pose25(c:&MonsterContext<'_>)->Option<Scope25>{
    if c.entering_action()||!permit(c)||!c.in_battle()||!c.in_active_area()||!c.locally_owned()
        ||c.trap_frames()!=0.||c.ailment_frames()!=0.{return None}
    let k=key(c);let pn=k.2?;let actor=super::admitted_attempt(c)?;let area=c.character().area();let motion=c.character().packed_motion();
    with_admitted_controller(c,|h,i,t|{
        let l=h.live[i]?;let (a,seed,pc,clip)=l.opening.joined?;
        if l.epoch!=t||l.opening.last_admission!=Some(k)||!l.opening.entry_consumed||(a,seed,pc)!=k||
            crate::species::motion(clip)!=motion||h.receipts[i].damage_unknown||h.receipts[i].damage_watch.is_none(){return None}
        Some((a,seed,pn,clip,area,actor,l.opening.next_admission))
    }).flatten()
}
#[inline(never)]
pub(crate) fn carry_ordinary_hit(c:&MonsterContext<'_>,epoch:u64,prior:u64,seq:u64,before:u32,after:u32,max:u32){
    if seq<=prior || after==0 || after>=before || before>max || c.health()!=(after,max) ||
       c.entering_action() || !permit(c) || !c.in_battle(){return}
    let k=key(c);let Some(pc)=k.2 else{return};let area=c.character().area();let native=c.character().packed_motion();
    with_admitted_controller(c,|h,i,t|{
        if !matches!((h.plan.quest_id,h.plan.native_count),(crate::short_lane_trial::SOLO_QUEST,1)|(crate::short_lane_trial::PAIR_TRIAL_QUEST,2)) ||
           t!=epoch{return}
        let r=&h.receipts[i];
        let Some(l)=h.live[i].as_mut()else{return};
        if r.last_damage!=seq || r.damage_unknown || r.damage_watch.is_none() ||
           r.settled_hp!=Some((after,max)) || l.epoch!=t || l.opening.last_admission!=Some(k) ||
           !l.opening.entry_consumed || !l.opening.joined.is_some_and(|(a,seed,p,clip)|
             (a,seed,p)==k && crate::species::motion(clip)==native) {return}
        if let Some(w)=l.opening.wait.as_mut()
           && w.stamp26.is_none() && w.generation==l.opening.next_admission && w.area==area && w.pc==pc &&
              w.last_damage==prior && w.hp==(before,max) {
            w.hp=(after,max);w.last_damage=seq;
        }
    });
}
#[inline(never)]
fn ordinary_wait(c:&MonsterContext<'_>,pc:(u8,u8,u32))->Option<i16>{
    let hp=c.health();let area=c.character().area();
    with_controller(c,|h,i,t|{
        let l=h.live[i]?;let r=&h.receipts[i];let w=l.opening.wait?;
        (l.epoch==t&&w.generation==l.opening.next_admission&&w.area==area&&w.pc==pc&&
            r.sampled_owner26()&&r.last_damage==w.last_damage&&hp==w.hp&&
            (if r.damage_unknown{w.stamp26.is_some()&&r.observed26==w.stamp26}else{w.stamp26.is_none()&&r.settled_hp==Some(w.hp)})).then_some(0)
    }).flatten()
}
pub(crate) fn observe_entry(c:&MonsterContext<'_>,a:ActionId){
    if c.current_action()!=a||!c.entering_action()||!permit(c){return}
    let k=key(c);
    let Some(epoch)=with_controller(c,|h,i,_|{
        let g=&mut h.live[i].as_mut()?.opening;
        if g.last_admission==Some(k) && !g.entry_consumed{return None}
        g.last_admission=Some(k);g.next_admission=g.next_admission.checked_add(1)?;
        g.joined=None;g.pending=None;g.sample=None;g.entry_consumed=false;
        NonZeroU64::new(g.next_admission)
    }).flatten() else{return};
    // The actual final Commands cursor and native group/slot jointly establish the
    // ordinary source request, not GU seed bits or polling. Local control and the
    // original asset lease are attested by permit(). The original monster setter
    // does not apply the hunter-only mode1 overwrite. Both the immediate and the
    // deferred source setter commit the one admission-time mode0 sample.
    let handback=with_controller(c,|h,i,_|{
        let Some(o)=h.live[i].as_mut()else{return false};
        let actual=o.opening.handback.take();
        a==super::IDLE&&actual.is_some()&&actual==k.2
    }).unwrap_or(false);
    let certified=super::child23::accepted(c,a);
    let mode4=certified.is_some_and(|(_,mode)|mode==4);
    let linked=certified.map(|(from,_)|from).or_else(||super::carry23::observed_issuer(c,a)).or_else(||super::target24::observed_issuer(c,a)).or_else(||super::peer29::issuer(c,a));
    let tail=tail_child_point(c,a).is_some();
    if !tail {with_controller(c,|h,i,_|if let Some(l)=h.live[i].as_mut(){l.opening.tail20=None;});}
    let hunger=super::hunger::linked(c,a);
    let carry=super::carry23::linked(c,a)||super::target24::linked(c,a);
    let reset=super::rage_exit::linked(c,a)||hunger||super::peer29::linked(c,a);
    let mode1= !carry && !tail && !reset && !handback && a.group==3 && source_mode1_site(k.2,a.slot);
    if let Some(pc)=k.2 {origin_wait(c,a,pc,mode1 || (reset && a==super::rage_exit::ROUTE),handback || reset || tail || carry || linked.is_some());}
    with_admitted_controller(c,|h,i,_|if let Some(l)=h.live[i].as_mut(){l.opening.rage_owner.accepted(a,crate::native_motion::source_key(a),mode1,handback,linked);});
    // A recorded local v655 mode4 admission draws one original action word, whether
    // 816991EC published it immediately or queued it until acceptance. Native kind1
    // does not run 8182BB80's hunter-only stream1 overwrite. No extra draw for an
    // unclassified mode0 merely because a child was observed.
    // Its own controller ownership token is copied out before validating the hunter to avoid a reentrant borrow.
    let fan_admit=k.2.zip(super::admitted_attempt(c)).and_then(|(pc,t)|with_controller(c,|h,i,_|{
      if let ContactSlot::Ready(owner)=&h.contact[i]{crate::native_motion::fan_parent_witness(owner,a,t,pc).or_else(||crate::native_motion::source_run_derivative(owner,a,t,pc))}else{None}
    }).flatten()).and_then(|(parent,point)|point.inherit_accepted(c,parent,a)).is_some();
    if (mode1||mode4||handback||fan_admit||tail||carry||reset||super::rage::accepted_source_input(c,a)) && super::source_rng_draw_admitted(c,a,epoch,true,false).is_some(){return}
    // An unproven native derivative must not leave a previous per-action word
    // available to the next 0x84. Hunt RNG streams are independent of this slot.
    super::with_source_word(c,|s|*s=None);
}
pub(crate) type Entry=(ActionId,u16,Option<(u8,u8,u32)>);
pub(crate) fn entry_witness(c:&MonsterContext<'_>,a:ActionId)->Option<Entry>{
    (c.entering_action() && c.current_action()==a).then(||key(c))
}
pub(crate) fn finish_entry(c:&MonsterContext<'_>,entry:Option<Entry>){
    let Some(k)=entry else{return};
    if c.entering_action() && key(c)==k{return;}
    with_admitted_controller(c,|h,i,_|if let Some(l)=h.live[i].as_mut()
        && l.opening.last_admission==Some(k){l.opening.entry_consumed=true;});
}
fn joined(c:&MonsterContext<'_>,a:ActionId,clip:u16)->bool{
    let k=key(c);with_controller(c,|h,i,_|if let Some(l)=h.live[i].as_ref(){
      l.opening.last_admission==Some(k)&&l.opening.joined==Some((a,k.1,k.2,clip))}else{false}).unwrap_or(false)
}
fn accepted(c:&MonsterContext<'_>,a:ActionId,clip:u16){
    let k=key(c);
    if c.current_action()!=a||c.entering_action()||k.2.is_none(){return}
    with_controller(c,|h,i,_| if let Some(l)=h.live[i].as_mut() && l.opening.last_admission==Some(k){
        l.opening.entry_consumed=true;l.opening.joined=Some((a,k.1,k.2,clip));
    });
}
fn source_flags(c:&MonsterContext<'_>)->Option<u8>{with_controller(c,|h,i,t|{let l=h.live[i]?;(l.epoch==t).then_some(l.flags)}).flatten()}
// Source 8108D538 -> 8108D5FA scans both original quest slots. The other
// same-area, initialized actor must have current HP <= 0 to qualify. This
// uses a fresh GU scene plus the two distinct QDL-admitted identities;
// A dead or living peer in a different known area cannot satisfy the original area comparison.
// Same-area zero HP remains a separate positive corpse branch, never a normal fallback.
#[inline(never)]
pub(super) fn no_dead_peer(c:&MonsterContext<'_>)->bool{
    use crate::short_lane_trial::{SOLO_QUEST,PAIR_TRIAL_QUEST};
    let Some((id,count,us,spawns,actors,attempt,removed))=with_controller(c,|h,i,_|
        {let(ids,actors,removed)=peer_absent::observed_pair58(h,i);(h.plan.quest_id,usize::from(h.plan.native_count),i,ids,actors,h.plan.attempt,removed)}) else{return false};
    if !matches!((id,count),(SOLO_QUEST,1)|(PAIR_TRIAL_QUEST,2)) || us>=count ||
        spawns[us]!=Some(c.spawn()) || actors[us]!=Some(c.actor_address()){return false}
    if count==2 && removed[1-us].is_some(){return peer_absent::only_live_member(c,attempt,us,spawns,actors,removed)}
    if count==2 && (spawns[0].is_none()||spawns[1].is_none()||spawns[0]==spawns[1]||
        actors[0].is_none_or(|p|p==0)||actors[1].is_none_or(|p|p==0)||actors[0]==actors[1]){return false}
    let Some(Scene::Quest(q))=Scene::current() else{return false};
    if q.number()!=id{return false}
    // The public snapshot excludes HP0 by design. It can certify the active
    // survivor, but cannot prove absence of another still-registered corpse.
    let mut seen=0u8;
    for m in q.monsters(){
        let Some(slot)=spawns[..count].iter().position(|s|*s==Some(m.spawn())) else{return false};
        let bit=1u8<<slot;if seen&bit!=0||slot==us&&!m.locally_owned(){return false}
        let (hp,max)=m.health();if hp==0||hp>max{return false}
        if slot==us&&(m.area()!=c.character().area()||(hp,max)!=c.health()){return false}
        seen|=bit;
    }
    if seen&(1u8<<us)==0{return false}
    if count==1{return seen==1}
    if seen==3{return true}
    // Original v688 returns 0 after its own positive corpse-target latch. Do not
    // set the bit without an actual accepted peer source request.
    if source_flags(c).is_some_and(|f|f&0x10!=0){return true}
    let Some(reader)=with_controller(c,|h,i,_|h.targets[i].retail_reader()).flatten()else{return false};
    match peer_absent::classify_live_roster(c,reader.0,spawns,actors,us){
        Some(peer_absent::PeerState::Absent)=>true,
        Some(peer_absent::PeerState::Candidate(body))=>{
            // Exact original v688 source grid early boundary reject, st461
            // coordinates after undoing the actual GU map translation. Never
            // interpret an unresolved surface as negative or delete its body.
            let _identity=(body.spawn,body.actor);
            body.area==1&&q.map_id()==mhgu_sdk::stage::MapId(70)&&{
               let [x,_,z]=body.point;let x=x+8044.;let z=z+8600.;
               x<8.||z<8.||x>=20032.||z>=20032.||crate::native_motion::field_peer_material30(c,body.point).is_some_and(|tag|tag==0||tag&0x8000!=0)
            }
        },
        None=>false,
    }
}
pub(super) fn ordinary_return(c:&MonsterContext<'_>)->bool{
    if !permit(c)||!target_host::can_continue(c)||source_flags(c).is_none()||
        !no_dead_peer(c)||!super::bait32::no_request(c){return false}
    let hunger=super::hunger::recovery(c);
    with_controller(c,|h,i,t|{
        let l=h.live[i]?;if l.epoch!=t||!h.receipts[i].sampled_owner26() || h.tables[i].known_bit4()!=Some(false) ||
            !h.targets[i].tracking_open()||l.opening.b62.is_none(){return None}
        let active=l.rage.flag_2726()!=0;
        Some(if l.flags&8!=0 {!active && hunger==Some(false)}else if active {l.rage.positive_timer()==Some(true)} else {
            !h.receipts[i].damage_unknown&&l.rage.pending_exact27()==Some(false)&&live_source_meter(h,i,t)?.ordinary_recovery_above_half()})
    }).flatten()==Some(true)
}
fn pending(c:&MonsterContext<'_>,a:ActionId,clip:u16)->bool{
    let k=key(c);with_controller(c,|h,i,_|h.live[i]?.opening.pending).flatten()==Some((a,k.1,k.2,clip))
}
fn mark_end(c:&MonsterContext<'_>,a:ActionId,clip:u16){
    if !joined(c,a,clip)||c.character().packed_motion()!=crate::species::motion(clip)||!c.character().motion_ended(){return}
    let k=key(c);with_controller(c,|h,i,_|if let Some(l)=h.live[i].as_mut(){l.opening.pending=Some((a,k.1,k.2,clip));});
}
// The source prioritizer submits 0:1, never runs the next table inline.
// The one shared 30 Hz A29 owner schedules this exact PC, not state zero.
#[inline(never)]
pub(super) fn queue_ordinary(c:&mut MonsterContext<'_>,a:ActionId)->bool{
    if c.current_action()!=a{return false}
    let Some(pc)=c.emc_position()else{return false};
    let Some(wait)=ordinary_wait(c,pc) else{return false};
    let Some(t)=source_clock_epoch(c)else{return false};
    if super::rage_exit::linked(c,a) && super::hunger::queue(c,a,pc,t){super::rage_exit::superseded(c,a);return true}
    if let Some(sent)=super::rage_exit::finish_child(c,a,pc,t,ordinary_return){return sent}
    if super::rage_exit::expiry(c,a,pc,t)||super::rage::queue(c,a,pc,t)||super::hunger::queue(c,a,pc,t){return true}
    if super::peer29::queue(c,a,pc,t){return true}
    if !ordinary_return(c){return false}
    let sent=with_body_contact(c,|c,b|crate::native_motion::post_ordinary_return(c,b,a,super::IDLE,pc,t,wait))==Some(true);
    if sent {with_admitted_controller(c,|h,i,_|if let Some(l)=h.live[i].as_mut(){l.opening.handback=Some(pc);});}
    sent
}
pub(super) fn idle_return(c:&mut MonsterContext<'_>,a:ActionId,clip:u16)->bool{
    if c.entering_action()||!matches!(clip,1|2)||c.character().packed_motion()!=crate::species::motion(clip)||
        !c.character().motion_ended(){return false}
    // Exact live cursor + native ended witness before the request can change state.
    let seen=super::with_motion_receipt(c,|r| r.as_ref().is_some_and(|v|v.action==a&&v.clip==clip&&
        v.seed==c.action_seed()&&v.natural_end)).unwrap_or(false);
    if !seen || !queue_ordinary(c,a){return false}
    super::with_motion_receipt(c,|r|*r=None);true
}
#[inline(never)]
fn close(c:&mut MonsterContext<'_>,a:ActionId,clip:u16){
    if !pending(c,a,clip){return}
    // Finish the very macro PC that yielded this accepted action. If its
    // original bytecode has another action, it runs before the original table
    // returns to selection; never reroll a ticket or start a display-only idle.
    let k=key(c);
    if !queue_ordinary(c,a){return}
    with_admitted_controller(c,|h,i,_|h.live[i].as_mut().is_some_and(|l|{
        if l.opening.pending!=Some((a,k.1,k.2,clip)){return false;}
        l.opening.pending=None;l.opening.joined=None;true
    }));
}
pub(crate) fn input(c:&MonsterContext<'_>,b:Binding,f:Family)->Option<Input>{
    let rows=verified_rows(c)?;
    if b.source.0==3 && b.clip==22 && (f==Family::Range&&(62..=67).contains(&b.source.1) || f==Family::Projectile&&(83..=85).contains(&b.source.1)){
        let a=c.current_action();let t=super::admitted_attempt(c)?;
        if crate::fan55917::form11_ordinary(c,t)!=Some(true) || !super::receipts::retail_owned(c){return None}
        let (flags,rage)=with_controller(c,|h,i,n|{
           let l=h.live[i]?;if l.epoch!=n||!h.receipts[i].sampled_owner26()||l.opening.last_admission!=Some(key(c))||
              !h.targets[i].tracking_open(){return None}
           Some((l.flags,l.rage.flag_2726()!=0))
        }).flatten()?;
        let rate=crate::directional::turn_profile::MODE_RATES[usize::from(flags&8!=0)+2*usize::from(flags&0x20!=0)]*
              if c.in_battle()&&rage{crate::directional::turn_profile::ACTIVE_RAGE_RATE}else{1.};
        if c.entering_action() && !with_controller(c,|h,i,_|{
            let pc=c.emc_position()?;if let ContactSlot::Ready(s)=&h.contact[i]{crate::native_motion::fan_parent_witness(s,a,t,pc)}else{None}
        }).flatten().is_some_and(|(p,q)|q.inherit_accepted(c,p,a).is_some()){return None}
        return Some(Input::Range(MotionClock{speed:rate,blend:0.,markers:&[],walk_motion0_sha256:Some(crate::run_profile::RUN_MOTION)},
         crate::native_motion::RangeAdmission{motion0:crate::run_profile::RUN_MOTION,hde:rows.hde,hts:rows.hts,
           source_mode8:flags&8!=0,authenticated_size_percent:100,original_recovery_inhibited:Some(false),
           original_m22_controller_open:None,special_receipt:None,ordinary_profile_admitted:true,pursuit_floor:crate::native_motion::PursuitFloorProbe::active(flags,rage)}))
    }
    let sweep=matches!((b.source,b.clip),((3,9),142)|((3,74),23)|((3,75),24));
    let fan=matches!((b.source,b.clip),((3,43|80),52)|((3,44|81),41));
    let back=matches!((b.source,b.clip),((3,41),29)|((3,55),57));
    let ground=crate::common_ground20::profile(b.source).is_some_and(|(n,_,_,_)|u16::from(n)==b.clip);
    let lateral=matches!((b.source,b.clip),((3,40),28)|((3,45),42)|((3,46),43));
    if f==Family::Motion || (f==Family::Projectile&&fan)||(f==Family::Contact&&(lateral||back||sweep||ground)){
        // Preserve the independent fixed diagnostic when invoked explicitly; never hand 3:59 to its
        // pose-only fallthrough: its original v209 additionally releases several captor-owned flags.
        if !ground && !fan && !lateral && !back && !sweep && !matches!((b.source,b.clip),((1,8),36)|((1,9),37)|((1,21..=23),34)) {return None}
        let a=c.current_action();let pc=c.emc_position()?;
        let (flags,rage)=with_controller(c,|h,i,t|{
            let l=h.live[i]?;if l.epoch!=t||l.opening.last_admission!=Some(key(c))||
              !h.receipts[i].sampled_owner26()||!h.targets[i].tracking_open(){return None}
            Some((l.flags,l.rage.flag_2726()!=0))
        }).flatten()?;
        let point=if let Some(p)=tail_child_point(c,a){Some(p)}
        else if ground{
          if b.source==(3,0)&&c.entering_action()&&source_mode1_site(Some(pc),a.slot){super::source_yaw_relative(c,true);}
          None // v670 generic plays this clip without a hunter point; only its actual sever derivative needs B24.
        }else if !fan && !lateral && c.entering_action() && !super::rage_exit::linked(c,a) && source_mode1_site(Some(pc),a.slot){
            super::source_yaw_relative(c,true)?;Some(super::original_yaw_point(c)?)
        }else{None};
        let ix=usize::from(flags&8!=0)+2*usize::from(flags&0x20!=0);
        let rate=crate::directional::turn_profile::MODE_RATES[ix]*
           if c.in_battle()&&rage{crate::directional::turn_profile::ACTIVE_RAGE_RATE}else{1.};
        if sweep{return Some(Input::Sweep(rate,point))}
        return Some(Input::Stride(rate,point,flags&8!=0))
    }
    if f==Family::Contact && b.source==(3,56) && b.clip==20&&b.handoff==104 {
        let a=c.current_action();let t=super::admitted_attempt(c)?;let pc=c.emc_position()?;
        let (flags,rage,entry)=with_controller(c,|h,i,epoch|{
           let l=h.live[i]?;if l.epoch!=epoch || !h.receipts[i].sampled_owner26() || !h.targets[i].tracking_open() ||
               l.opening.last_admission!=Some(key(c)){return None}
           let src=if c.entering_action(){
               if let ContactSlot::Ready(owner)=&h.contact[i]{crate::native_motion::source_run_derivative(owner,a,t,pc)}else{return None}
           }else{None};
           Some((l.flags,l.rage.flag_2726()!=0,src))
        }).flatten()?;
        let direct=if let Some((pa,hunter))=entry{let p=hunter.inherit_accepted(c,pa,a)?;crate::directional::committed_bearing(c,p)?;None}
           else if c.entering_action(){Some(super::retained_regular_b24(c)?)}else{None};
        if crate::fan55917::form11_ordinary(c,t)!=Some(true){return None}
        let ix=usize::from(flags&8!=0)+2*usize::from(flags&0x20!=0);
        let rate=crate::directional::turn_profile::MODE_RATES[ix]*if c.in_battle()&&rage{crate::directional::turn_profile::ACTIVE_RAGE_RATE}else{1.};
        return Some(Input::Combo(rate,flags&8!=0,direct))
    }
    if (f==Family::Run&&matches!(b.source,(1,16|19|20))&&b.clip==10) ||
        (f==Family::Melee&&b.source==(3,31)&&b.clip==20) {
        let a=c.current_action();let pc=c.emc_position()?;let attempt=super::admitted_attempt(c)?;
        let stage=c.entering_action();let frame=c.character().motion_frame();
        if !permit(c)||!c.character().scene_frames().is_finite()||c.character().scene_frames()<=0.||
           !frame.frame.is_finite()||!frame.next.is_finite()||!frame.end.is_finite(){return None}
        let (flags,rage,b62,issued)=with_controller(c,|h,i,t|{
            let l=h.live[i]?;if l.epoch!=t||!h.receipts[i].sampled_owner26()||!h.targets[i].tracking_open()||
              l.opening.last_admission!=Some(key(c)) || !matches!(h.plan.quest_id,
                  crate::short_lane_trial::SOLO_QUEST|crate::short_lane_trial::PAIR_TRIAL_QUEST){return None}
            // Admission is guarded by resource identity and the original #55917 plan; its ID differs from the CFF0 special override.
            let child=if b.source==(3,31){if let ContactSlot::Ready(owner)=&h.contact[i]{
              crate::native_motion::original_run_owner_point(owner,stage,a,attempt,pc)
            }else{None}}else{None};
            Some((l.flags,l.rage.flag_2726()!=0,l.opening.b62,child))
        }).flatten()?;
        let mode=usize::from(flags&8!=0)+usize::from(flags&0x20!=0)*2;
        let rate=crate::directional::turn_profile::MODE_RATES[mode]*
            if c.in_battle()&&rage{crate::directional::turn_profile::ACTIVE_RAGE_RATE}else{1.};
        let body=BodyAttackBinding{row:crate::native_motion::range_contact_batch::ATTACK_SDT_147_58.0,
            hde_sha256:rows.hde,hts_sha256:rows.hts,motion0_sha256:crate::run_profile::RUN_MOTION};
        let clock=MotionClock{speed:rate,blend:0.,markers:&[],walk_motion0_sha256:Some(crate::run_profile::RUN_MOTION)};
        if f==Family::Run{
            let (point,distance)=if stage {
                // 0x05 selected hunter B24 before setter 81B49B5E. Never measure again as the target moves.
                if !source_mode1_site(Some(pc),a.slot){return None}
                super::source_yaw_relative(c,true)?;
                let q=super::original_yaw_point(c)?;(Some(q),Some(q.planar_distance(c)?))
            }else{(None,None)};
            return Some(Input::Run(clock,body,distance,Some(crate::native_motion::M10OrdinaryAdmission{
                point,original_bit8:Some(flags&8!=0)})));
        }
        // Only an accepted parent can prove its C8D target and +8D0. A direct unrelated 3:31 cannot use this witness.
        let (mut point,parent)=match issued{Some(x)=>x,None if stage=>(super::retained_regular_b24(c)?,None),_=>return None};
        if let Some(parent)=parent{point=point.inherit_accepted(c,parent,a)?;}
        crate::directional::committed_bearing(c,point)?;
        let (_,blend)=crate::run_profile::clip(20)?;let units=(u64::from(blend)/2+1)*2;
        let clock=MotionClock{speed:rate,blend:units as f32,markers:&[],walk_motion0_sha256:Some(crate::run_profile::RUN_MOTION)};
        return Some(Input::M20(clock,M20Admission{body,original_bit8:Some(flags&8!=0),continuation:None,
            ordinary31:Some(crate::native_motion::M20OrdinaryControl{point,steering_timer:b62?,
                steering_armed:true,steering_inhibited:false,source_motion_finished:frame.ended})}));
    }
    if f==Family::Turn && crate::directional::turn_profile::turn_config(b.source).is_some() {
        let a=c.current_action();
        let scene=c.character().scene_frames();let m=c.character().motion_frame();
        if !scene.is_finite()||scene<=0.||!m.frame.is_finite()||!m.next.is_finite()||
            !m.end.is_finite()||!m.blend.is_finite()||m.blend<0.{return None}
        let (epoch,flags,rage)=with_controller(c,|h,i,t|{
            let l=h.live[i]?;if l.epoch!=t||!h.receipts[i].sampled_owner26()||!h.targets[i].tracking_open(){return None}
            Some((t,l.flags,l.rage.flag_2726()!=0))
        }).flatten()?;
        // The parent direction prelude owns its target. Never recapture a newer coordinate for a child.
        let point=if c.entering_action() && !super::rage_exit::linked(c,a) && source_mode1_site(c.emc_position(),a.slot){
            super::source_yaw_relative(c,true)?;Some(super::original_yaw_point(c)?)
        }else{None};
        let k=usize::from(flags&8!=0)+2*usize::from(flags&0x20!=0);
        let rate=crate::directional::turn_profile::MODE_RATES[k] *
          if c.in_battle()&&rage{crate::directional::turn_profile::ACTIVE_RAGE_RATE}else{1.};
        let contacts=if b.source.0==3{
            Some(crate::native_motion::SourceTurnContactInput{mode8:flags&8!=0,hde_sha256:rows.hde,hts_sha256:rows.hts,special:Some(crate::native_motion::original_defense39)})
        }else{None};
        // These five original local action setters clear B71 on admission, and neither their entry,
        // shared update nor these selected motion callbacks writes it. No network ownership override.
        return Some(Input::Turn(crate::native_motion::SourceTurnAdmission{source:b.source,point,
            logic_update:epoch,source_motion_control_active:!m.ended,source_turn_unblocked:m.blend==0.,
            contacts,source_rate:rate,source_speed_bonus:0,clip_speed:rate,clip_blend:0.,
            motion0_sha256:crate::run_profile::RUN_MOTION}));
    }
    if matches!((b.source,b.clip),((3,32),21)|((3,53),55)){
        let a=c.current_action();let pc=c.emc_position()?;if !source_mode1_site(Some(pc),a.slot){return None}
        let(flags,rage)=with_controller(c,|h,i,t|{let l=h.live[i]?;if l.epoch!=t||l.opening.last_admission!=Some(key(c))||!h.receipts[i].sampled_owner26()||!h.targets[i].tracking_open(){return None}Some((l.flags,l.rage.flag_2726()!=0))}).flatten()?;
        let (base,blend)=crate::native_motion::ordinary22_profile::motion(b.clip)?;
        let rate=crate::directional::turn_profile::MODE_RATES[usize::from(flags&8!=0)+2*usize::from(flags&0x20!=0)]*
            if c.in_battle()&&rage{crate::directional::turn_profile::ACTIVE_RAGE_RATE}else{1.}*base;
        let clock=MotionClock{speed:rate,blend:if blend==0{0.}else{f32::from((blend/2+1)*2)},markers:&[],walk_motion0_sha256:Some(crate::run_profile::RUN_MOTION)};
        if f==Family::Melee && b.source==(3,32) && pc.0==1 && pc.1==crate::native_motion::ordinary22_profile::M21_STATE && matches!(pc.2,3|6){
            let raw=crate::pair_inputs::LEAVES.iter().find(|row|row.0==10)?.1;
            let image=crate::native_motion::M21LeafImage::from_compiled_row(pc.0,pc.1,raw)?;
            return Some(Input::M21(clock,crate::native_motion::M21Admission{body:BodyAttackBinding{row:crate::native_motion::m21_batch::ATTACK_SDT_147_25.0,hde_sha256:rows.hde,hts_sha256:rows.hts,motion0_sha256:crate::run_profile::RUN_MOTION},source_step_rate:rate},image))
        }
        if f!=Family::Contact||b.source!=(3,53){return None}
        return Some(Input::M20(clock,M20Admission{body:BodyAttackBinding{
                row:crate::native_motion::range_contact_batch::ATTACK_SDT_147_58.0,
                hde_sha256:rows.hde,hts_sha256:rows.hts,motion0_sha256:crate::run_profile::RUN_MOTION},
            original_bit8:Some(flags&8!=0),continuation:None,ordinary31:None}));
    }
    // Genuine original attack rows; their GU IDs are translated once by
    // species::attack. The registered original LMT and exact owned clip are
    // checked in the final ARC and by the native playback clock respectively.
    if f==Family::Slash && matches!((b.source,b.clip),((3,35),23)|((3,36),24)) && b.start==0 && b.handoff==0 {
        if c.entering_action(){super::source_yaw_relative(c,true)?;}
        let point=super::original_yaw_point(c)?;
        let first=if b.clip==23{22}else{69};
        let &(_,row,_)=crate::species::ACTIVE_BODY_ROWS.iter().find(|r|r.0==first)?;
        return Some(Input::NativeSlash(point,BodyAttackBinding{row,hde_sha256:rows.hde,hts_sha256:rows.hts,
            motion0_sha256:crate::run_profile::RUN_MOTION}));
    }
    if f==Family::Step && matches!((b.source,b.clip),((1,10),36)|((1,11),37)) && b.start==0 && b.handoff==0{
        // take_source_branch_point inside the owner must prove this was 1:15's actual child.
        return Some(Input::NativeStep);
    }
    if matches!(f,Family::Directional|Family::Branch|Family::RangeChoice) {
        let a=c.current_action();
        let p=match super::rage_exit::child_point(c,a){Some(p)=>p?,None=>{
          if c.entering_action(){super::source_yaw_relative(c,true)?;}super::original_yaw_point(c)?
        }};
        let source_word_epoch=with_controller(c,|h,i,_|h.live[i].and_then(|l|NonZeroU64::new(l.opening.next_admission))).flatten()
            .filter(|epoch|with_source_word(c,|s|s.is_some_and(|t|t.epoch==*epoch))==Some(true));
        // Ordinary locally owned source (no pending controller handoff).
        // An absent original roll is valid only on source branches which never read it.
        let gate=receipts::inhibition(c,Some(false))?;
        if gate||c.current_action()!=a{return None;}
        return Some(Input::Direction(crate::directional::CommittedDirection{point:p,source_word_epoch,
            mode8:source_flags(c)?&8!=0,prelude_committed:false,inhibited:gate},u8::from(c.in_battle()),Some(gate)));
    }
    super::action_batch::read_fixed(c,b,f)
}
pub(crate) fn finish(c:&mut MonsterContext<'_>,a:ActionId,exit:Exit){
    if let Exit::Action(M20Exit::AwaitDerivative(child))=&exit{super::rage_exit::nested(c,a,*child);}
    let Some(b)=crate::native_motion::resolved_binding(a)else{return};
    if b.source.0==3&&matches!(b.source.1,62..=67|83..=85)&&b.clip==22 {
        let last=if b.source.1<=64{48}else if b.source.1<=67{56}else{25};
        if let Exit::Range(ref result)=exit {
            if let Some(clip)=with_body_contact(c,|c,o|crate::native_motion::range_motion_receipt(c,a,o)).flatten(){
                accepted(c,a,clip);if last!=25&&clip==last&&matches!(result,crate::native_motion::RangeReceipt::NaturalRecovery){mark_end(c,a,clip);}
            }
        }
        close(c,a,last);return
    }
    if matches!((b.source,b.clip),((3,9),142)|((3,74),23)|((3,75),24)){
        let terminal=match b.source.1{9=>143,75=>164,_=>149};
        if let Exit::Action(result)=exit && matches!(result,M20Exit::Running|M20Exit::NaturalRecovery){
          if let Some(clip)=with_body_contact(c,|c,s|crate::native_motion::sweep_receipt(c,a,s)).flatten(){
            accepted(c,a,clip);if clip==terminal&&matches!(result,M20Exit::NaturalRecovery){mark_end(c,a,clip);}
          }
        }
        close(c,a,terminal);return
    }
    if b.source==(3,56)&&b.clip==20&&b.handoff==104{
        if let Exit::Action(result)=exit {
          if matches!(result,M20Exit::Running|M20Exit::NaturalRecovery) {
            if let Some(clip)=with_body_contact(c,|c,s|crate::native_motion::source_combo_receipt(c,a,s)).flatten(){
              accepted(c,a,clip);if clip==57&&matches!(result,M20Exit::NaturalRecovery){mark_end(c,a,clip);}
            }
          }
        }
        close(c,a,57);return
    }
    if matches!((b.source,b.clip),((1,8),36)|((1,9),37)|((1,21..=23),34)|((3,43|80),52)|((3,44|81),41)|((3,40),28)|((3,45),42)|((3,46),43)|((3,41),29)|((3,55),57)|((3,0),130)|((3,1),131)){
        if c.character().packed_motion()==crate::species::motion(b.clip) &&
             matches!(exit,Exit::Action(M20Exit::Running|M20Exit::NaturalRecovery)){accepted(c,a,b.clip);}
        if matches!(exit,Exit::Action(M20Exit::NaturalRecovery)){mark_end(c,a,b.clip);}
        close(c,a,b.clip);return;
    }
    if matches!(b.source,(1,16|19|20))&&b.clip==10{
        if let Exit::Action(result)=exit{
            if matches!(result,M20Exit::Running|M20Exit::NaturalRecovery){
                let real=with_body_contact(c,|c,s|crate::native_motion::run_clip_receipt(c,a,s)).flatten();
                if let Some(clip)=real{accepted(c,a,clip); if clip==11&&matches!(result,M20Exit::NaturalRecovery){
                    mark_end(c,a,clip);close(c,a,clip);}}
            }
        }return;
    }
    if crate::directional::turn_profile::turn_config(b.source).is_some(){
        if matches!(exit,Exit::Action(M20Exit::Running|M20Exit::NaturalRecovery|M20Exit::AwaitOwner)) {
            let real=with_body_contact(c,|c,o|crate::native_motion::completed_turn_clip(c,a,o)).flatten();
            if let Some(clip)=real{
                accepted(c,a,clip);mark_end(c,a,clip);close(c,a,clip);
            }
        }
        return
    }
    if matches!((b.source,b.clip),((3,31),20)|((3,32),21)|((3,53),55)|((3,35),23)|((3,36),24)|((1,10),36)|((1,11),37)) {
        if matches!(exit,Exit::Action(M20Exit::Running|M20Exit::NaturalRecovery)){
            accepted(c,a,b.clip);
        }
        if matches!(exit,Exit::Action(M20Exit::NaturalRecovery)){mark_end(c,a,b.clip);}
        close(c,a,b.clip);return;
    }
    super::action_batch::finish_fixed(c,a,exit)
}
fn tail_child_point(c:&MonsterContext<'_>,a:ActionId)->Option<crate::directional::HunterPointReceipt>{
    with_controller(c,|h,i,_|h.live[i]?.opening.tail20).flatten()?.point(c,a)
}
// v150 checks B5C.0 *before* the M130 generic action on every update. Leave the current PC intact
// and inherit the original already-published hunter position across the accepted mode-0 child.
#[inline(never)]
fn tail20_override(c:&mut MonsterContext<'_>,a:ActionId)->bool{
    if !crate::common_ground20::source_tail_detached(c){return false}
    if c.current_action()!=a || !permit(c)||verified_rows(c).is_none(){return true}
    let Some(t)=admitted_attempt(c)else{return true};
    let Some(pc)=c.emc_position()else{return true};
    let Some(&(slot,_,_))=crate::species::ROUTES.iter().find(|r|r.1==(3,41))else{return true};
    let child=ActionId::new(3,slot);
    if c.entering_action() && source_mode1_site(Some(pc),a.slot){super::source_yaw_relative(c,true);}
    let Some(p)=super::original_yaw_point(c)else{return true};
    let area=c.character().area();
    if c.request_action(child,mhgu_sdk::monster::TransitionMode::Normal)&&
       c.current_action()==child&&c.entering_action()&&c.emc_position()==Some(pc)&&c.character().area()==area&&
       admitted_attempt(c)==Some(t)&&let Some(point)=p.inherit_accepted(c,a,child){
       let r=crate::common_ground20::Transfer{area,attempt:t,pc,seed:c.action_seed(),child,point};
       with_controller(c,|h,i,_|{if let Some(l)=h.live[i].as_mut(){l.opening.tail20=Some(r);}});
    }
    true
}

// Fixed-pose fallback retired: all former slots have native functional executors.
// The successful severed-tail diversion must still pre-empt the M130 main handler.
#[inline(never)]
pub(crate) fn step_simple(c:&mut MonsterContext<'_>,a:ActionId)->bool{
    let Some(b)=crate::native_motion::resolved_binding(a)else{return false};
    b.source==(3,0) && b.clip==130 && tail20_override(c,a)
}
pub(crate) fn observe_dispatched(c:&mut MonsterContext<'_>,a:ActionId){
    let Some(b)=crate::native_motion::resolved_binding(a) else{return};
    if !matches!(b.clip,41|52|130|131|132|147) || !joined(c,a,b.clip) ||
        c.character().packed_motion()!=crate::species::motion(b.clip){return}
    world_sample(c,a,b.source,b.clip);
}
pub(super) fn world_sample(c:&mut MonsterContext<'_>,a:ActionId,source:(u8,u8),clip:u16){
    let Some(rows)=verified_rows(c)else{return};
    let m=c.character().motion_frame();
    if !m.frame.is_finite()||!m.next.is_finite()||!m.end.is_finite(){return}
    let Some((n,advanced))=with_controller(c,|h,i,_|{let l=h.live[i].as_mut()?;
        let old=l.opening.sample.replace(m.frame);
        Some((NonZeroU64::new(l.opening.next_admission)?,old.is_some_and(|f|m.frame>f)))
    }).flatten()else{return};
    let controls_open=advanced && m.next>m.frame && !c.character().motion_ended() &&
        c.character().scene_frames()>0.;
    let controls_open=controls_open && (!matches!(clip,41|52|130|131) || source_clock_epoch(c).is_some_and(|t|
      with_body_contact(c,|c,s|crate::native_motion::fan_sampling(c,a,clip,t,s))==Some(true)));
    let data=WorldInputs{actual_row_pair:rows,native_action:a,source_action:ActionId::new(source.0,source.1),
        action_generation:n,clip,controls_open,source_global_tick:None,
        fan_predicate:admitted_attempt(c).and_then(|t|crate::fan55917::ordinary(c,t,clip)),
        source_owner_is_local:Some(c.locally_owned()&&receipts::retail_owned(c)),
        original_owner_floor_708:if clip==147{c.character().floor_at(c.simulation_position()).filter(|v|v.is_finite())}else{None}};
    with_body_contact(c,|c,s|s.world.motion(c,&data,&crate::world_contact::Providers{source_material:Some(crate::native_motion::field_material20),special:None}));
}


/// Original C9C=0 witness can be carried only if the previous native owner
/// had an exact committed local HP stream and identical current action/cursor.
pub(super) fn checkpoint_wait48(c:&MonsterContext<'_>,o:&super::Opening,last_damage:u64)->bool{
 let Some(w)=o.wait else{return false};let Some(pc)=c.emc_position()else{return false};
 w.area==c.character().area()&&w.pc==pc&&w.hp==c.health()&&w.generation==o.next_admission&&w.last_damage==last_damage&&w.stamp26.is_none()
}
pub(super) fn restored_wait48(c:&MonsterContext<'_>,generation:u64)->Option<WaitWitness>{
 let pc=c.emc_position()?;
 // New native watch accepted an exact baseline, sequence zero. This is a
 // rebase of an authenticated existing original wait, not a fabricated hit.
 Some(WaitWitness{area:c.character().area(),pc,last_damage:0,hp:c.health(),generation,stamp26:None})
}
