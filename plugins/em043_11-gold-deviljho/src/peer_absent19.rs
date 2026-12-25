//! Negative source v688: after a real native corpse has been removed, it is no
//! longer one of the two selectable source bodies. Not a kill-count producer.
use super::*;
#[derive(Clone,Copy,PartialEq)]
pub(super) struct Tomb{attempt:NonZeroU64,pub(super) spawn:MonsterSpawn,actor:u32}
#[inline(never)]
pub(super) fn on_destroy(h:&mut ActiveHunt,i:usize,actual:u32){
 if h.plan.native_count!=2||h.plan.quest_id!=crate::short_lane_trial::PAIR_TRIAL_QUEST||i>=2||actual==0||h.actors[i]!=Some(actual){return}
 let Some(spawn)=h.admitted[i]else{return};
 if !h.live[i].is_some_and(|l|opening::slain::normal_terminal(&l.opening,h.plan.attempt))&&!opening::slain::terminal58(actual,spawn,h.plan.attempt){return}
 h.removed_body[i]=Some(Tomb{attempt:h.plan.attempt,spawn,actor:actual});
}
/// Identity-only view for this source owner's dual quest. Late remote actors
/// do not become the local AI controller or consume its admitted source slot.
#[inline(never)]pub(super) fn observed_pair58(h:&ActiveHunt,us:usize)->([Option<MonsterSpawn>;2],[Option<u32>;2],[Option<Tomb>;2]){
 let mut ids=h.admitted;let mut actors=h.actors;let removed=h.removed_body;
 if h.plan.native_count==2&&us<2{let peer=1-us;
   if ids[peer].is_none()&&actors[peer].is_none(){if let Some(t)=removed[peer]{if t.attempt==h.plan.attempt{ids[peer]=Some(t.spawn);}}
     else{let mut late=h.late_peers.iter().flatten();if let Some(&(spawn,actor))=late.next(){if late.next().is_none()&&ids[us]!=Some(spawn)&&actors[us]!=Some(actor){ids[peer]=Some(spawn);actors[peer]=Some(actor);}}}
   }
 }(ids,actors,removed)
}
#[inline(never)]pub(super) fn late_destroy58(h:&mut ActiveHunt,spawn:MonsterSpawn,actor:u32){
 if h.plan.native_count!=2||h.plan.quest_id!=crate::short_lane_trial::PAIR_TRIAL_QUEST||!opening::slain::terminal58(actor,spawn,h.plan.attempt){return}
 let mut peers=h.actors.iter().enumerate().filter(|(_,a)|a.is_some());let Some((us,other))=peers.next()else{return};if peers.next().is_some()||*other==Some(actor)||h.admitted[us]==Some(spawn){return}
 let peer=1-us;if h.admitted[peer].is_none()&&h.removed_body[peer].is_none(){h.removed_body[peer]=Some(Tomb{attempt:h.plan.attempt,spawn,actor});}
}
#[inline(never)]
pub(super) fn only_live_member(c:&MonsterContext<'_>,attempt:NonZeroU64,us:usize,
    ids:[Option<MonsterSpawn>;2],bind:[Option<u32>;2],removed:[Option<Tomb>;2])->bool{
 let peer=1-us;
 let Some(dead)=removed[peer]else{return false};
 if removed[us].is_some()||dead.attempt!=attempt||bind[peer].is_some()||dead.actor==0||dead.actor==c.actor_address()||
       bind[us]!=Some(c.actor_address())||ids[us]!=Some(c.spawn())||ids[peer]!=Some(dead.spawn)||dead.spawn==c.spawn(){return false}
 let Some(Scene::Quest(q))=Scene::current()else{return false};
 if q.number()!=crate::short_lane_trial::PAIR_TRIAL_QUEST || q.monsters().len()!=1{return false}
 // Require actual complete pool enumeration: never infer a corpse has vanished
 // merely from despawning outside the local region or an empty current target.
 let mut seen=false;
 for m in q.monsters(){
    if seen||m.spawn()!=c.spawn()||!m.locally_owned()||m.area()!=c.character().area()||m.health()!=c.health(){return false}
    let (hp,max)=m.health();if hp==0||hp>max{return false} seen=true;
 }seen
}

// Scene::Quest::monsters is deliberately a *living-only* snapshot in team aa659e2
// (entity/roster.rs::sample). Read the same verified GU 1.4 roster on the game
// thread to retain real dying/corpse actors. No write, no raw pointer cached.
// A known different-area death is negative; a same-area corpse remains positive
// pending its original grid/feeding path. The roster's lifetime fence is mandatory.
#[derive(Clone,Copy)]
pub(super) struct PeerBody{pub(super) point:[f32;3],pub(super) area:u8,pub(super) spawn:MonsterSpawn,pub(super) actor:u32}
pub(super) enum PeerState{Absent,Candidate(PeerBody)}
#[inline(never)]
pub(super) fn classify_live_roster(c:&MonsterContext<'_>,base:u32,ids:[Option<MonsterSpawn>;2],actors:[Option<u32>;2],us:usize)->Option<PeerState>{
 if !mhgu_sdk::service::on_game_thread()||base==0||base&3!=0||us>=2{return None}
 let own=actors[us]?;let other=actors[1-us]?;let peer_id=ids[1-us]?;
 if own!=c.actor_address()||ids[us]!=Some(c.spawn())||own==other||other==0||own&3!=0||other&3!=0||peer_id==c.spawn(){return None}
 unsafe fn word(addr:u32)->u32{unsafe{(addr as *const u32).read_volatile()}}
 unsafe fn byte(addr:u32)->u8{unsafe{(addr as *const u8).read_volatile()}}
 let r=unsafe{
    // Independent from the living snapshot; verified against 5CE64/8C/B4 in GU1.4 main ELF.
    if word(base.checked_add(0x5ce78)?)!=0xe3020514||word(base.checked_add(0x5ce80)?)!=0xe3800001||word(base.checked_add(0x5cea8)?)!=0xe7c0001f||word(base.checked_add(0x5cec8)?)!=0xe590001c{return None}
    let r=word(base.checked_add(0x1851fe0)?);if r==0||r&3!=0||byte(r.checked_add(9492)?)&1==0{return None}
    let mut seen=0u8;
    for k in 0..10 {let x=word(r.checked_add(28+4*k)?);if x==0{continue}
       let bit=if x==own{1}else if x==other{2}else{return None};
       if seen&bit!=0{return None} seen|=bit;
    }
    if seen!=3{return None}
    if byte(other.checked_add(46585)?)==0||byte(other.checked_add(30290)?)!=1{return None}
    MonsterContext::from_raw(other)?
 };
 if r.actor_address()!=other||r.spawn()!=peer_id||r.character().area()==u8::MAX{return None}
 let(hp,max)=r.health();if max==0||hp>max{return None}
 if hp>0||r.character().area()!=c.character().area(){return Some(PeerState::Absent)}
 if r.current_action().group!=11{return None}
 let p=r.simulation_position();if !p.iter().all(|v|v.is_finite()){return None}
 Some(PeerState::Candidate(PeerBody{point:p,area:r.character().area(),spawn:peer_id,actor:other}))
}
