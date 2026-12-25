//! Original v666 -> B07.8 -> descriptor group 11 -> v223, form 11.
//! The two private GU action numbers are host IDs, not source actions or EMD slots.
use super::*;
use mhgu_sdk::monster::TransitionMode;
include!("rage_quest_data.rs");

pub(super) const NORMAL:ActionId=ActionId::new(3,222);
pub(super) const SPECIAL:ActionId=ActionId::new(3,223);
pub(super) fn mapped(a:ActionId)->Option<(u8,u8)>{
    if a==NORMAL{Some((GROUP11[16],GROUP11[17]))}else if a==SPECIAL{Some((GROUP11[10],GROUP11[11]))}else{None}
}
#[derive(Clone,Copy,PartialEq)]
pub(super) struct Token{
    source:ActionId, where_:(u8,u8,u32), area:u8, attempt:NonZeroU64,
    action:ActionId, seed:u16, at:u64, phase:u8, clip:u8, remain:i16,
}
#[derive(Clone,Copy)]
pub(super) struct Owner{clear:bool,armed:bool,reset_seen:bool,cert_action:Option<ActionId>,job:Option<Token>}
impl Owner{
    pub(super) const BIRTH:Self=Self{clear:true,armed:false,reset_seen:false,cert_action:None,job:None};
    pub(super) fn reject(&mut self){self.clear=false;self.reset_seen=false;self.cert_action=None;}
    pub(super) fn peer_reset29(&mut self){self.clear=true;self.reset_seen=true;}
    pub(super) fn invalidate(&mut self){self.reject();self.job=None;}
    pub(super) fn accepted(&mut self,a:ActionId,src:Option<(u8,u8)>,mode1:bool,handback:bool,linked:Option<ActionId>){
        if self.job.is_some(){return}
        // Only a previously executed original root-reset knows CD8 clear after an
        // interrupt. Seeing a new selection or a GU idle in isolation proves nothing.
        let mapped=src.is_some_and(super::child23::eligible);
        if mapped && mode1 && self.reset_seen {self.clear=true;self.reset_seen=false;}
        let passed=mode1||handback||linked.is_some_and(|p|self.cert_action==Some(p));
        if mapped && passed {self.armed=true;self.cert_action=Some(a)}
        else if !self.armed && a==ActionId::new(0,0){/* initial retail constructor only */}
        else {self.reject();}
    }
}
/// Called on each live source update, including a short native reaction which
/// began/ended between source action callbacks. Never retain a birth-known clear
/// priority across a high-priority native scene, an unobserved actor or a trap.
#[inline(never)]
pub(in crate::pair_spawn_host) fn observe_status(c:&MonsterContext<'_>){
    let unknown= !c.in_active_area() || !c.locally_owned() || c.trap_frames()!=0. || c.ailment_frames()!=0.;
    let a=c.current_action();
    with_admitted_controller(c,|h,i,_|if let Some(l)=h.live[i].as_mut(){
        let o=&mut l.opening.rage_owner;
        if unknown || (o.job.is_none() && (o.armed || a!=ActionId::new(0,0)) && !crate::native_motion::source_key(a).is_some_and(super::child23::eligible)){
            o.reject();
        }
    });
}
fn job(c:&MonsterContext<'_>)->Option<Token>{with_controller(c,|h,i,_|h.live[i]?.opening.rage_owner.job).flatten()}
fn store(c:&MonsterContext<'_>,before:Option<Token>,new:Option<Token>)->bool{
    with_controller(c,|h,i,_|{let Some(l)=h.live[i].as_mut()else{return false};
      if l.opening.rage_owner.job!=before{return false}l.opening.rage_owner.job=new;true}).unwrap_or(false)
}
pub(super) fn invalidate(c:&MonsterContext<'_>){
    with_admitted_controller(c,|h,i,_|if let Some(l)=h.live[i].as_mut(){l.opening.rage_owner.invalidate()});
}
fn actual_scope(c:&MonsterContext<'_>,q:Token)->bool{
    c.locally_owned()&&c.in_active_area()&&c.health().0>0&&receipts::retail_owned(c)
    &&super::admitted_attempt(c)==Some(q.attempt)&&c.character().area()==q.area&&c.emc_position()==Some(q.where_)
}
fn native(c:&mut MonsterContext<'_>,q:Token,to:ActionId)->Option<Token>{
    if !actual_scope(c,q)||c.current_action()!=q.action||c.action_seed()!=q.seed{return None}
    if !c.request_action(to,TransitionMode::Normal)||!actual_scope(c,q)||c.current_action()!=to||!c.entering_action(){return None}
    Some(Token{action:to,seed:c.action_seed(),..q})
}
pub(super) fn accepted_source_input(c:&MonsterContext<'_>,a:ActionId)->bool{
    job(c).is_some_and(|q|q.action==a&&q.seed==c.action_seed()&&actual_scope(c,q)
       && ((q.phase==1 && a==super::IDLE)||(q.phase==2 && a==q.source)||(q.phase==4 && a==super::IDLE)))
}
/// Called at the same completed v666/wait-0 edge as ordinary A29. A queued rage
/// threshold is never itself evidence of an interrupt. Only an uninterrupted
/// birth-known ordinary command family and the actual local actor can establish
/// +AAD=0 / no active priority mask; all external state edges revoke this witness.
#[inline(never)]
pub(super) fn queue(c:&mut MonsterContext<'_>,from:ActionId,pc:(u8,u8,u32),epoch:u64)->bool{
    if !super::permit(c)||!c.in_battle()||c.current_action()!=from||c.entering_action()
       ||c.emc_position()!=Some(pc)||c.trap_frames()!=0.||c.ailment_frames()!=0.
       ||receipts::inhibition(c,Some(false))!=Some(false){return false}
    let Some((src,flags))=with_controller(c,|h,i,t|{
       let l=h.live[i]?;let r=&h.receipts[i];let w=l.opening.rage_owner;
       if t!=epoch||l.epoch!=t||r.damage_unknown||r.settled_hp!=Some(c.health())||r.damage_watch.is_none()
         ||w.job.is_some()||!w.armed||!w.clear||l.opening.b62!=Some(0)
         ||h.tables[i].known_bit4()!=Some(false)||!h.targets[i].tracking_open()||l.flags&8!=0
         ||!l.rage.pending_aa8()||l.rage.flag_2726()!=0{return None}
       let key=crate::native_motion::source_key(from)?;
       (w.cert_action==Some(from) && super::child23::eligible(key)).then_some((key,l.flags))
    }).flatten()else{return false};
    if super::admission::verified_rows(c).is_none(){return false}
    let Some(attempt)=super::admitted_attempt(c)else{return false};
    // v666 has just cleared +410. New-controller v658(0) reads the source
    // 0x40 bit, not GU rage state, HP, the generic legacy species callback or RNG.
    let source=if flags&0x40!=0{SPECIAL}else{NORMAL};
    let q=Token{source,where_:pc,area:c.character().area(),attempt,action:from,seed:c.action_seed(),at:epoch,
        phase:0,clip:0,remain:PRIMARY_HOLD};
    let result=source_controller_event(c,epoch,ControllerEvent::Recovery{
        source_group:src.0,blocked_2733:false,status8:false,inhibited_2739:false});
    if !matches!(result,Some(ControllerResult::ResetAndContinue)){return false}
    if !store(c,None,Some(q)){return false}
    // Submit the preliminary 0:1 at the accepted recovery, not an extra
    // GU or source update later. A declined native request remains pending.
    if let Some(n)=native(c,q,super::IDLE){store(c,Some(q),Some(Token{phase:1,at:epoch,..n}));}
    true
}
/// Exact GU pose record; check the mounted bank and packed primary slot, never a
/// numerical timer in place of an animation's natural end.
fn play(c:&mut MonsterContext<'_>,q:Token,clip:u8,t:u64)->bool{

    if !actual_scope(c,q)||c.current_action()!=q.action||c.action_seed()!=q.seed{return false}
    if !play_record(c,clip){return false}
    let next=Token{phase:3,clip,at:t,..q};store(c,Some(q),Some(next))
}
#[inline(never)]
pub(super) fn play_record(c:&mut MonsterContext<'_>,clip:u8)->bool{
    let Some((rate,incoming,_,_))=record(clip)else{return false};
    let Some(out)=crate::native_motion::previous_source_outgoing36(c)else{return false};
    let weight=if incoming!=0{incoming}else{out};if weight<0{return false}
    let h=weight as u16/2;let blend=if h==0{0.}else{f32::from((h+1)*2)};
    c.play_clip_blended(crate::species::motion(clip.into()),0,blend);c.set_motion_speed(rate);true
}
#[inline(never)]
pub(super) fn advance(c:&mut MonsterContext<'_>,a:ActionId)->bool{
    let Some(q)=job(c)else{return false};
    if !actual_scope(c,q)||c.current_action()!=a||q.action!=a||q.seed!=c.action_seed() {
        invalidate(c);return false
    }
    let Some(t)=source_clock_epoch(c)else{return true};
    match q.phase{
      // v666 also submits ordinary 0:1; its A29 dispatch is pre-empted by
      // actual B07.8 on the next source update, BEFORE the old macro can resume.
      0=>if let Some(n)=native(c,q,super::IDLE){store(c,Some(q),Some(Token{phase:1,at:t,..n}));},
      1 if t>q.at=>if let Some(n)=native(c,q,q.source){store(c,Some(q),Some(Token{phase:2,at:t,..n}));},
      2=>{if c.entering_action(){if !c.take_action_entry(){return true}}
          play(c,q,147,t);},
      3=>{
          let Some((rate,_,_,len))=record(q.clip)else{invalidate(c);return false};
          let mf=c.character().motion_frame();
          if c.character().packed_motion()!=crate::species::motion(q.clip.into())||!mf.frame.is_finite()
             ||!mf.end.is_finite()||mf.frame<0.||mf.frame>len as f32+1. {
              // A lost clip/actor is not an original end. Let real native reactions take priority.
              invalidate(c);return false
          }
          super::admission::joined_pose25(c,a,q.clip.into());
          c.set_motion_speed(rate);
          if q.clip==147 && let Some(src)=mapped(a){super::admission::world_sample(c,a,src,147);}
          if t<=q.at||!c.character().motion_ended(){return true}
          match q.clip{
            147 if q.remain>1=>{store(c,Some(q),Some(Token{at:t,remain:q.remain-1,..q}));},
            147=>{play(c,q,167,t);},167=>{play(c,q,148,t);},
            148=>{
              // Retain all independent v666 branch prerequisites on release. Never
              // claim a target/capture or expire early if the actual owner changed.
              let ok=with_controller(c,|h,i,t|{let l=h.live[i]?;
                Some(h.receipts[i].sampled_owner26() && l.epoch==t&&l.rage.flag_2726()!=0&&l.rage.positive_timer()==Some(true)
                  &&l.flags&8==0&&h.tables[i].known_bit4()==Some(false)&&h.targets[i].tracking_open())}).flatten()==Some(true);
              if !ok||receipts::inhibition(c,Some(false))!=Some(false){return true}
              if super::peer29::queue(c,a,q.where_,t){store(c,Some(q),None);return true}
              if !super::admission::no_dead_peer(c){return true}
              if let Some(n)=native(c,q,super::IDLE){store(c,Some(q),Some(Token{phase:4,at:t,..n}));}
            },_=>{}
          }
      },
      4 if t>q.at=>{
          if !c.entering_action()||c.take_action_entry(){
              // 816A444C cleared both original return stack and previous cursor.
              // Root is the actual linked group 0 state 0, not the moved selector
              // or a resumed position within the now-aborted original macro.
              if super::admission::verified_rows(c).is_none(){return true}
              // SDK resumes the interpreter inline and may already dispatch its first
              // action, so installing/reading a fabricated cursor after that call would
              // either rewind valid progress or spin on a valid non-zero followup PC.
              if !store(c,Some(q),None){return true}
              with_admitted_controller(c,|h,i,_|if let Some(l)=h.live[i].as_mut(){
                let uninterrupted=l.opening.rage_owner.clear;
                l.opening.rage_owner.reject(); // v223 wrote +AAD; next original 05 must actually clear it.
                l.opening.rage_owner.reset_seen=uninterrupted; // initial v666 reset and terminal group11 script return to 0 clear CD8.
              });
              c.resume_emc_at_state(0);
          }
      },_=>{}
    }
    true
}


impl Owner{
 pub(super) fn stable48(self)->Option<u32>{if self.job.is_some(){return None}Some(u32::from(self.clear)|(u32::from(self.armed)<<1)|(u32::from(self.reset_seen)<<2)|self.cert_action.map_or(1<<24,|a|(u32::from(a.group)<<8)|(u32::from(a.slot)<<16)))}
 pub(super) fn restore48(v:u32)->Option<Self>{if v&0xfe0000f8!=0{return None}Some(Self{clear:v&1!=0,armed:v&2!=0,reset_seen:v&4!=0,cert_action:(v&(1<<24)==0).then_some(ActionId::new((v>>8)as u8,(v>>16)as u8)),job:None})}
}
