use core::{arch::global_asm, mem::transmute, ptr::{null_mut,read_volatile,write_volatile}};
#[path = "source_ai.rs"] mod source_ai;
use crate::original_turn;
use mhgu_sdk::monster::context::{MonsterContext,AttackChannel};
include!("class77_identity.rs");
include!("flight_hit_identity.rs");
include!("volcano_hit_identity.rs");
include!("volcano_routes_identity.rs");
include!("volcano_final_identity.rs");
include!("volcano_high_identity.rs");
include!("volcano_higher_identity.rs");
include!("recovery.rs");
include!("observer.rs");
const STATUS:u32=0x1428;
const ACTOR_AREA:u32=0x1054;
const ACTION_GROUP:u32=29664;
const AUTHORITY:u32=29728;
const CLIP:u32=1204;
const FRAME:u32=1280;
const ST_POS:u32=64;
const ST_YAW:u32=84;
const ST_MOVE:u32=442;
const GU_LOCAL_ROSTER:u32=0x1885b58;
const GU_GAME_SCENE:u32=0x188ca48;
const SRC_ARM:u32=0x73;
// The presently locked fixture pins the earliest original challenge tier.
// A future team-provided extreme-rank source must supply the actual level, not EMD rank.
const PRIVATE_ORIGINAL_LEVEL:u16=1;
const MOVE1:u16=101;
const MOVE2:u16=103;
const TAKEOFF:u16=151;
const FLIGHT:u16=11;
const SOURCE_RETURN_LAND:u16=150;
const SOURCE_RETURN_AIR_STATE:u32=5;
const SOURCE_RETURN_LAND_STATE:u32=6;
const CLASS77_STATE:u32=7;
const CLASS77_TURN:u32=8;
#[cfg(feature="original-collapse-development")]
const DECK_GROUND:u32=9;
#[cfg(feature="formal-original-deck")]
const DECK_FIELD:u32=10;
#[repr(C)]
pub struct Instance {
   owner:u32, state_cookie:u32, serial:u32, phase:u32, actor_area:u32,
   action_hunter:u32, action_status:u32, observed_band:u32, observed_rng:u32,
   observed_macro:u32, observed_abs_yaw:u32, decision:u32,
   previous:f32, opening_done:u32, retirement:u32, turn:original_turn::Turn,
   class77_clip:u16, class77_next:u8, class77_serial:u16, air_phase:u8, class77_slot:u8, class77_yaw:u16, class77_steer:f32,
   #[cfg(feature="original-collapse-development")]
   deck:crate::deck_ground::Ground,
   #[cfg(feature="formal-original-deck")]
   field:Option<crate::volcano_opening::Deck>,
   #[cfg(feature="formal-original-deck")]
   await_ground:Option<u16>,
}
pub(crate) static mut CURRENT:*mut Instance=null_mut(); // one isolated registered Shantien test instance; not a multiplayer registry.
unsafe extern "C" {fn play_clip_abi(a:u32,clip:u32,target:u32); fn angle_call(x:u32,z:u32,target:u32)->u32;}
global_asm!(".syntax unified\n.arm\n.text\n.global play_clip_abi\n.hidden play_clip_abi\n.type play_clip_abi,%function\nplay_clip_abi:\n push {{r4,lr}}\n mov r4,#0\n vmov s0,r4\n vmov s1,r4\n mov r4,r2\n blx r4\n pop {{r4,pc}}");
global_asm!(".arm\n.text\n.global angle_call\n.hidden angle_call\n.type angle_call,%function\nangle_call:\n push {{r4,lr}}\n vmov s0,r0\n vmov s1,r1\n mov r4,r2\n blx r4\n vmov r0,s0\n pop {{r4,pc}}");
#[inline] unsafe fn rd<T:Copy>(a:u32)->T {unsafe{read_volatile(a as *const T)}}
#[inline] unsafe fn stock2(a:u32,x:u32,y:u32)->u32 { unsafe { transmute::<u32,extern "C" fn(u32,u32)->u32>(entry(a))(x,y)}}
#[inline] pub(super) unsafe fn stock1(a:u32,x:u32)->u32 { unsafe { transmute::<u32,extern "C" fn(u32)->u32>(entry(a))(x)}}
#[inline] unsafe fn rng()->u32 {unsafe { transmute::<u32,extern "C" fn()->u32>(entry(0x496f0))()}}
#[cfg(not(feature="formal-original-deck"))]
#[inline] unsafe fn open(a:u32)->bool {unsafe{transmute::<u32,extern "C" fn(u32,u32,u32,u32)->u32>(entry(0x7dc2c))(a,0,0,0x802)==1}}
#[inline] pub(super) fn heading(x:f32,z:f32)->u16 {
  // Original angle conversion (+0.5 then truncation).
  // atan2 via GU's stock math import, VFP ABI bridged to soft-float types.
  let bits=unsafe{angle_call(x.to_bits(),z.to_bits(),entry(0x13efd70))};
  ((f32::from_bits(bits)*(65536.0*0.15915493667125702)+0.5) as i32) as u16
}
fn turn_assets(actor:u32)->bool {
  let bank=unsafe{rd::<u32>(actor+0xf04)};
  unsafe{recovery::clip_shape(bank,49,58,113)&&recovery::clip_shape(bank,50,59,113)&&
         recovery::clip_shape(bank,56,58,51)}
}
fn attack_assets(actor:u32,st:u32)->bool {
  // Read-only checks through the same native HDE/HTS selectors used at
  // 7DC2C. Missing/empty private attack tables must not play the windup.
  // Class18 only knows row zero from the historical one-row body bank;
  // this validity gate is not a claim to restore the old asset bytes.
  #[cfg(feature="formal-original-deck")]
  if !flight_hit_asset(actor,0){return false}
  let bank=unsafe{rd::<u32>(actor+0xf04)};
  unsafe{recovery::clip_shape(bank,MOVE1.into(),58,147)&&recovery::clip_shape(bank,MOVE2.into(),58,369)&&
         stock2(0x70ffc,actor,0)!=0&&stock2(0x7105c,actor,0)!=0&&rd::<u8>(st+2456+5)==0}
}
// A sustained approach and Class77 share Primary. Never read the old
// contact before the actor's current status pointer has been checked.
fn primary_owns(s:&Instance,st:u32)->bool{
 s.opening_done==1&&s.action_status==st&&
 crate::flight_contact::Contact::owned_serial(s.owner,st)==Some(s.class77_serial)
}
fn close_primary(s:&mut Instance)->bool{
 if s.opening_done!=1{return false}
 let st=s.action_status;
 let owned=if cfg!(feature="formal-original-deck"){primary_owns(s,st)}else{
    st!=0&&unsafe{rd::<u32>(s.owner+STATUS)==st&&rd::<u8>(st+2461)!=0&&
       (s.phase!=CLASS77_STATE||rd::<u16>(st+2508)==s.class77_serial)}
 };
 s.opening_done=2;
 if !owned{return false}
 let Some(mut ctx)=(unsafe{MonsterContext::from_raw(s.owner)})else{return false};
 ctx.close_attack_channel(AttackChannel::Primary);
 true
}
unsafe fn area_valid(a:u32)->bool {
 unsafe {a<255 && rd::<u32>(entry(GU_GAME_SCENE))!=0 && stock2(0x4df890,0,a)==1}
}
pub(crate) unsafe fn retire(s:&mut Instance, reason:u32){
 if s.phase!=0 {
  #[cfg(feature="formal-original-deck")]
  if s.actor_area==1{forge::log::prelude::info!("T156 R47 retire phase={} reason={} clip={}",s.phase,reason,unsafe{rd::<u16>(s.owner+CLIP)});}
  #[cfg(feature="formal-original-deck")]
  if let Some(mut field)=s.field.take(){field.close(s.owner)}
  #[cfg(feature="original-collapse-development")]
  if s.phase==DECK_GROUND{s.deck.retire(s.owner,s.action_status);}
  close_primary(s);
  s.phase=0;s.retirement=reason;
 }
}
pub(crate) unsafe extern "C" fn shantien_bind(state:*mut Instance, a:u32, cookie:u32)->u32 {
 if state.is_null() || unsafe{recovery::busy()} || a==0 || cookie==0 {return 0}
 let prev=unsafe{CURRENT};
 if let Some(x)=unsafe{prev.as_mut()} {if x.phase!=0 {return 0}}
 unsafe{write_volatile(state,Instance{owner:a,state_cookie:cookie,serial:0,phase:0,actor_area:255, action_hunter:0,action_status:0,
   observed_band:255,observed_rng:255,observed_macro:255,observed_abs_yaw:65535,decision:0,previous:0.,opening_done:0,retirement:0,turn:original_turn::Turn::EMPTY,class77_clip:0,class77_next:0,class77_serial:0,air_phase:0,class77_slot:0,class77_yaw:0,class77_steer:0.,
   #[cfg(feature="original-collapse-development")]
   deck:crate::deck_ground::Ground::EMPTY,
   #[cfg(feature="formal-original-deck")] field:None,#[cfg(feature="formal-original-deck")] await_ground:None});CURRENT=state;}
 1
}
#[cfg(feature="formal-original-deck")]
const WAIT_UNBOUND:u32=30;
fn unbound_deck(s:&mut Instance,movement:u8,phase:u8,room:u32)->u32{
 s.decision=4;
 #[cfg(feature="formal-original-deck")]
 if room==1&&phase<=2&&crate::landing::profile_scope(room as u8,s.state_cookie)&&
    !crate::landing::busy(s.state_cookie){
   let Some(mut ctx)=(unsafe{MonsterContext::from_raw(s.owner)})else{return 0};
   let idle=if movement==0{1}else{FLIGHT};
   if ctx.current_action().group!=0||ctx.character().packed_motion()!=idle{return 0}
   // No substitute attack or new RNG draw. Restart the existing neutral
   // motion once, and let the original EMC cursor resume at its end.
   ctx.play_clip(idle,0);
   if ctx.character().packed_motion()==idle{s.decision=WAIT_UNBOUND;return 1}
 }
 0
}
#[cfg(feature="formal-original-deck")]
pub(super) fn retired_ground_ended(ctx:&MonsterContext<'_>,lease:u32)->bool{
 let Some(s)=(unsafe{CURRENT.as_mut()})else{return false};
 if (s.owner,s.state_cookie)!=(ctx.actor_address(),lease){return false}
 let Some(expected)=s.await_ground.take() else{return false};
 if s.phase!=0{return false}
 let actual=ctx.character().packed_motion();
 if actual==expected {
   if ctx.character().motion_ended(){return true}
   s.await_ground=Some(expected);return false
 }
 // Native recovery may already have accepted the real neutral clip after
 // retirement. Do not discard the only pending return on that legal edge.
 if ctx.current_action().group==0&&matches!(actual,1|FLIGHT)&&crate::native::selector_ready(ctx){
   forge::log::prelude::info!("T156 R63 native neutral after retired ground expected={} actual={}",expected,actual);
   return true
 }
 false
}
#[cfg(feature="formal-original-deck")]
pub(super) fn unbound_ended(ctx:&MonsterContext<'_>,lease:u32)->bool{
 let Some(s)=(unsafe{CURRENT.as_mut()})else{return false};
 if (s.owner,s.state_cookie,s.phase,s.decision)!=(ctx.actor_address(),lease,0,WAIT_UNBOUND)||
    !matches!(ctx.character().packed_motion(),1|FLIGHT)||!ctx.character().motion_ended()||
    !crate::native::selector_ready(ctx){return false}
 s.decision=4;true
}
#[cfg(feature="formal-original-deck")]
pub(super) unsafe fn deck_selector(actor:u32,ctx:&mut MonsterContext<'_>)->bool{
 let result=unsafe{shantien_command(actor,SRC_ARM,255)};
 let Some(s)=(unsafe{CURRENT.as_ref()})else{return false};
 let started=s.phase!=0||s.decision==WAIT_UNBOUND;
 // A rejected leaf already spent its ticket. Allow GU to finish idle
 // before the next selection instead of drawing again each frame.
 let spent=s.observed_rng!=255;
 if !started&&spent {
   let st=unsafe{rd::<u32>(actor+STATUS)};
   let idle=if st!=0&&unsafe{rd::<u8>(st+ST_MOVE)}==1{FLIGHT}else{1};
   // A normal ground return has already accepted M1. Restarting that
   // same 301-sample pose here loses its consumed native clock. Keep it,
   // while still respecting the original rejection/neutral recovery gate.
   let already_idle=ctx.character().packed_motion()==idle;
   if !already_idle {ctx.play_clip_blended(idle,0,0.);}
   if ctx.character().packed_motion()==idle {
     forge::log::prelude::info!("T156 R63 selection rejected macro={} rng={} band={} angle={} gate={} retirement={} idle={} retained={} sample={}",s.observed_macro,s.observed_rng,s.observed_band,s.observed_abs_yaw,s.decision,s.retirement,idle,already_idle,ctx.character().motion_frame().frame);
     unsafe{(*CURRENT).decision=WAIT_UNBOUND;}
     return true
   }
 }
 if started||crate::native::trace_attach(){
    forge::log::prelude::info!("T156 R47 select result={} phase={} decision={} macro={} band={}",result,s.phase,s.decision,s.observed_macro,s.observed_band);
 }
 started
}
pub(crate) unsafe extern "C" fn shantien_command(a:u32, opcode:u32, encoded_band:u32) -> u32 {
 let Some(s)= (unsafe{CURRENT.as_mut()}) else{return 0};
 if a!=s.owner || unsafe{recovery::busy()} || opcode!=SRC_ARM || s.phase!=0 || encoded_band>4&&encoded_band!=255 || unsafe{rd::<u8>(a+ACTION_GROUP)}==10 {return 0}
 #[cfg(feature="formal-original-deck")]
 if s.decision==WAIT_UNBOUND&&matches!(unsafe{rd::<u16>(a+CLIP)},1|FLIGHT){return 0}
 s.decision=0;
 s.observed_band=255;s.observed_rng=255;s.observed_macro=255;s.observed_abs_yaw=65535;
 let arena=crate::private_host::arena_mode();
 let Some((st,h,a_room,xyz,yaw))=(unsafe{
   let st=rd::<u32>(a+STATUS);
   if st==0 || rd::<u8>(a+AUTHORITY)==0 || rd::<u8>(st+ST_MOVE)>1 {None}
   else {
     let room=rd::<u8>(a+ACTOR_AREA) as u32;
     if !area_valid(room) {None}
     else {
      let h=MonsterContext::from_raw(a).and_then(|ctx|crate::native::selected_hunter(&ctx)).unwrap_or(0);
      if h==0 || h==a || u32::from(rd::<u8>(h+ACTOR_AREA))!=room || stock1(0x27bcd0,h)!=1 {None}
      else {
       let p=rd::<[f32;3]>(st+ST_POS);let t=rd::<[f32;3]>(h+ST_POS);
       Some((st,h,room,[t[0]-p[0],t[1]-p[1],t[2]-p[2]],rd::<u16>(st+ST_YAW)))
      }
     }
   }
 }) else {s.decision=1;return 0};
 let [x,y,z]=xyz;
 let d=x*x+y*y+z*z;
 if !d.is_finite() || x*x+z*z==0. {s.decision=2;return 0}
 let band=source_band(d);
 s.observed_band=band;
 if encoded_band!=255&&band!=encoded_band {s.decision=3;return 0} // stale or unrelated native target position; do not spend RNG.
 let movement=unsafe{rd::<u8>(st+ST_MOVE)};
 let Some(phase)=crate::native::source_phase(a,s.state_cookie,st).filter(|&phase|phase<=2)else{return 0};
 // The native-arena body trial has no original ship geometry. Do not
 // start an authored flight, use its coordinates, or replace that roll.
 if arena&&movement!=0{return 0}
 // Each numbered host sees the same real local hunter slot before rolling.
 #[cfg(any(feature="native-arena-local",feature="formal-original-deck"))]
 {
   // The selected real target must remain the admitted native hunter
   // before spending an original ticket. Never substitute the local seat.
   let Some(ctx)=(unsafe{MonsterContext::from_raw(a)}) else{return 0};
   if ctx.health().0==0 || !ctx.primary_hunter().is_some_and(|slot|slot<4&&ctx.detected_hunters()&(1<<slot)!=0)||
      !ctx.primary_hunter_actor().is_some_and(|target|target.actor_address()==h){return 0}
   #[cfg(feature="formal-original-deck")]
   if phase==1&&movement==1 {
     // A large hit may cross both thresholds while M158/M57 owns the
     // actor. Give formation the next free tick before spending a ticket.
     let (hp,max)=ctx.health();
     if crate::midphase_core::target_phase(hp,max).is_some_and(|p|p>=2)&&
        midphase_bank(unsafe{rd::<u32>(a+0xf04)}){return 0}
   }
 }
 #[cfg(feature="formal-original-deck")]
 let Some(source_level)=crate::private_host::extreme_level(a)else{return 0};
 #[cfg(not(feature="formal-original-deck"))]
 let source_level=PRIVATE_ORIGINAL_LEVEL;
 #[cfg(all(feature="original-collapse-development",not(feature="formal-original-deck")))]
 let source_level=if movement==0&&a_room==1{
   crate::private_host::extreme_level(a).unwrap_or(source_level)
 }else{source_level};
 // The actual formal source level above must be known before the first RNG
 // call, including airborne selections. Phase-0 flight remains unconditional.
 let bucket=if phase==0&&movement==1 {0}else{(unsafe{rng()})&31};
 let (bin,key)=(band as usize,bucket as usize);
 let Some(class)=source_ai::original_macro(phase,movement,source_level,bin,key) else{return 0};
 let picked=source_ai::proven_macro(class);
 // 0x1181030c is shared by the unconditional opening and the weighted
 // post-80% deck table. Only the latter consumes a source ticket.
 if movement==1&&matches!(picked,Some(source_ai::ProvenMacro::DeckAirExit))&&
    (phase==0||cfg!(feature="formal-original-deck")&&phase==1&&a_room==1){
   return unsafe{arm_deck_air_exit(s,st,h,a_room,phase,bucket)};
 }
 if movement==0 {
  #[cfg(feature="original-collapse-development")]
  if a_room==1{
    let target=heading(x,z);
    let angle=i32::from(target.wrapping_sub(yaw) as i16).unsigned_abs();
    // The generated leaf owns the action sequence and its angle gate;
    // the existing Ground driver owns accepted motion and native contacts.
    let ground=resolve_leaf(class,angle).and_then(|(lead,action)|{
      use source_ai::Action;
      let Action(3,slot)=action else{return None};
      let turn=match lead{Some(Action(1,8))=>true,None=>false,_=>return None};
      let (clip,frames)=crate::action_batch::ground_clip(slot.into())?;
      Some((clip,frames,turn))
    });
    if let Some((clip,frames,turn))=ground{
      s.observed_rng=bucket;s.observed_macro=class.into();
      s.observed_abs_yaw=angle;
      let Some(ctx)=(unsafe{MonsterContext::from_raw(a)})else{return 0};
      if !crate::deck_ground::scope(&ctx,s.state_cookie){return 0}
      // The turn is an independent original action. Charge initialization
      // belongs to the accepted 3:4/3:7 startup, not the earlier 1:8 request.
      // In the turn path Ground::tick obtains the real target/size at handoff.
      let charge=if matches!(clip,83|89)&&!turn{
          let Some(ch)=crate::deck_charge::Charge::from_live(&ctx,h)else{
             let size=ctx.character().scale();
             forge::log::prelude::info!("T156 R63 charge input clip={} size={:?} model={}",clip,size,ctx.character().has_model());
             s.decision=31;return 0
          };
          Some(ch)
      }else{None};
      if !deck_ground_assets(a, clip, frames,turn){s.decision=32;return 0}
      #[cfg(feature="formal-original-deck")]
      if clip==26&&!crate::world_special::ready(&ctx,clip){s.decision=36;return 0}
      #[cfg(feature="formal-original-deck")]
      if clip==26{forge::log::prelude::info!("T156 R68 source macro12 admitted M26 via native HG roar readiness");}
      if turn&&!crate::deck_ground::default_turn(&ctx,band){s.decision=33;return 0}
      if matches!(clip,133|144)&&crate::deck_charge::source_size(&ctx).is_none(){s.decision=34;return 0}
      if clip==133&&ctx.character().joint_position(55).is_none(){s.decision=35;return 0}
      s.phase=DECK_GROUND;s.action_hunter=h;s.action_status=st;s.actor_area=a_room;
      s.previous=0.;s.opening_done=0;s.retirement=0;s.decision=28;
      s.deck=crate::deck_ground::Ground::new(clip,yaw,ctx.current_action(),turn.then_some(target),charge,phase);
      let first=s.deck.expected_clip();
      unsafe{clip0(a,first.into())};
      if ctx.character().packed_motion()!=first{unsafe{retire(s,7)};return 0}
      return 1
    }
  }
  // Original ground takeoff (leaf macro14) requires the ship; never fake it in m16.
  if arena{return 0}
  s.observed_rng=bucket;
  if !matches!(picked,Some(source_ai::ProvenMacro::GroundTakeoff)){s.observed_macro=class.into();return unbound_deck(s,movement,phase,a_room)}
  let dtb=unsafe{rd::<u32>(a+30184)};
  if dtb==0||unsafe{rd::<u32>(dtb+132)}==0||usize::from(unsafe{rd::<u8>(dtb+197)})<=usize::from(unsafe{rd::<u8>(st+23734)}==103) {s.decision=7;return 0}
  s.phase=3;s.action_hunter=h;s.action_status=st;s.actor_area=a_room;s.opening_done=0;s.observed_macro=14;s.decision=10;s.retirement=0;s.previous=0.;
  unsafe{clip0(a,TAKEOFF as u32)};
  if unsafe{rd::<u16>(a+CLIP)}&0xff!=TAKEOFF {unsafe{retire(s,7)};return 0}
  return 1
 }
 s.observed_rng=bucket;s.observed_macro=u32::from(class);
 if movement==1 {
   #[cfg(feature="formal-original-deck")]
   if a_room==1&&let Some(rule)=crate::action_batch::field(phase,class){
     if !crate::landing::profile_scope(1,s.state_cookie){return 0}
     let Some(mut ctx)=(unsafe{MonsterContext::from_raw(a)})else{return 0};
     let target=heading(x,z);
     let diff=i32::from(target.wrapping_sub(yaw)as i16).unsigned_abs();
     let Some((lead,_))=resolve_leaf(class,diff)else{return 0};
     s.observed_abs_yaw=diff;
     let turn=lead.map(|source_ai::Action(g,v)|(g,v));
     let Some(field)=crate::volcano_opening::Deck::start(&mut ctx,st,h,s.state_cookie,class,rule,target,turn)else{s.decision=27;return 0};
     s.field=Some(field);s.actor_area=1;s.action_hunter=h;s.action_status=st;
     s.phase=DECK_FIELD;s.air_phase=phase;s.opening_done=0;s.retirement=0;s.decision=29;
     s.serial=s.serial.wrapping_add(1).max(1);return 1
   }
   if let Some((slot,_))=source_air_action(class){
     let clip=crate::action_batch::deck_air(slot.into()).or_else(||
       if cfg!(feature="formal-original-deck"){source_shared_air_clip(slot)}else{None});
     if let Some(clip)=clip {
       // A positive original ticket may use already bound deck motions
       // shared across alpha phases; neither draw nor target is replaced.
       let common_deck=cfg!(feature="formal-original-deck")&&crate::action_batch::later_air(clip);
       if phase==1 || phase==2&&(matches!(clip,119|120)||common_deck) {
         return unsafe{arm_class77(s,st,h,a_room,slot,clip,[x,y,z],yaw,phase,class)};
       }
     }
   }
 }
 if phase!=1||!matches!(picked,Some(source_ai::ProvenMacro::BodyApproachAttack)){return unbound_deck(s,movement,phase,a_room)}
 if !attack_assets(a,st){s.decision=26;return 0}
 let target=heading(x,z);
 let diff=i32::from(target.wrapping_sub(yaw) as i16).unsigned_abs();
 s.observed_abs_yaw=diff;
 let mut clip=MOVE1;
 // Original macro18's 14/20-degree condition runs source 2:4 and then
 // resumes source 3:16; it does not discard the selected bucket.
 let must_turn=matches!(resolve_leaf(class,diff),Some((Some(source_ai::Action(2,4)),_)));
 if must_turn && !turn_assets(a){s.decision=5;return 0}
 s.serial=s.serial.wrapping_add(1);
 if s.serial==0 {s.serial=1}
 s.phase=1;s.actor_area=a_room;s.action_hunter=h;s.action_status=st;s.opening_done=0;s.previous=0.;s.decision=6;s.retirement=0;
 if must_turn {
   // The guarded R32 phase-1 startup set FZ B20=1 at 10D18BAF.
   // Source 2:4 has no species B71 override. No phase-2 or alternate
   // original modifier is implied by this same low-level actor bank.
   s.turn=original_turn::Turn::new(target,yaw,1.,0);
   s.phase=4;s.decision=12;clip=s.turn.clip;
 }
 unsafe{clip0(a,clip.into())};
 if unsafe{rd::<u16>(a+CLIP)}&0xff!=clip {unsafe{retire(s,7)};return 0}
 1
}
pub(crate) unsafe extern "C" fn shantien_tick(a:u32,cookie:u32)->u32 {
 if let Some(v)=unsafe{recovery::tick(a,cookie)} {return v}
 let Some(s)= (unsafe{CURRENT.as_mut()}) else{return 0};
 if a!=s.owner || s.phase==0 || cookie!=s.state_cookie {return 0}
 if unsafe{rd::<u8>(a+ACTION_GROUP)}==10 {unsafe{retire(s,8)};return 0}
 let st=unsafe{rd::<u32>(a+STATUS)};
 let same=st==s.action_status && unsafe{
    let roster=rd::<u32>(entry(GU_LOCAL_ROSTER));
    let room=rd::<u8>(a+ACTOR_AREA) as u32;
    roster!=0 && rd::<u8>(a+AUTHORITY)!=0 && room==s.actor_area && area_valid(room) &&
    s.action_hunter!=0&&(0..4).any(|slot|stock2(0x276748,roster,slot)==s.action_hunter) &&
    rd::<u8>(s.action_hunter+ACTOR_AREA) as u32==room &&
    stock1(0x27bcd0,s.action_hunter)==1
 };
 if !same {unsafe{retire(s,1)};return 0}
 #[cfg(feature="formal-original-deck")]
 if s.phase==DECK_FIELD{
    if crate::native::source_phase(a,cookie,st)!=Some(s.air_phase)||!crate::landing::profile_scope(1,cookie){
       unsafe{retire(s,10)};return 0
    }
    return match s.field.as_mut().and_then(|v|v.tick(a)){
      Some(false)=>0,Some(true)=>{unsafe{retire(s,6)};10},None=>{unsafe{retire(s,7)};0}
    }
 }
 #[cfg(feature="original-collapse-development")]
 if s.phase==DECK_GROUND{
   if unsafe{rd::<u8>(st+ST_MOVE)}!=0||
        crate::native::source_phase(a,cookie,st)!=Some(s.deck.battle_phase)||
        unsafe{rd::<u16>(a+CLIP)}!=s.deck.expected_clip() {
      let actual=unsafe{rd::<u16>(a+CLIP)};
      unsafe{retire(s,10)};
      #[cfg(feature="formal-original-deck")]
      if matches!(actual,1|FLIGHT){s.await_ground=Some(actual);}
      return 0
   }
   return match s.deck.tick(a,st,cookie,s.action_hunter){
      Ok(false)=>0,Ok(true)=>{unsafe{retire(s,6)};10},Err(())=>{
         #[cfg(feature="formal-original-deck")]
         let expected=s.deck.expected_clip();
         unsafe{retire(s,7)};
         #[cfg(feature="formal-original-deck")]
         if unsafe{rd::<u16>(a+CLIP)}==expected{s.await_ground=Some(expected);}
         0
      }
   }
 }
 let expected=match s.phase{1=>MOVE1,2=>MOVE2,3=>TAKEOFF,4|CLASS77_TURN=>s.turn.clip,CLASS77_STATE=>s.class77_clip,SOURCE_RETURN_AIR_STATE=>FLIGHT,SOURCE_RETURN_LAND_STATE=>SOURCE_RETURN_LAND,_=>0xffff};
 if unsafe{rd::<u16>(a+CLIP)}&255!=expected {
  unsafe{retire(s,2)};return 0
 }
 let cur=unsafe{rd::<f32>(a+FRAME)};
 if !cur.is_finite() || cur<s.previous {unsafe{retire(s,3)};return 0}
 let ended=unsafe{stock1(0xb0a84,a)}!=0;
 if matches!(s.phase,SOURCE_RETURN_AIR_STATE|SOURCE_RETURN_LAND_STATE) {
    return unsafe{step_deck_air_exit(s,st,cur,ended)};
 }
 if s.phase==CLASS77_STATE {
   return unsafe{step_class77(s,st,cur,ended)};
 }
 if matches!(s.phase,4|CLASS77_TURN) {
  if unsafe{rd::<u8>(st+ST_MOVE)}!=1||crate::native::source_phase(a,cookie,st)!=Some(if s.phase==CLASS77_TURN{s.air_phase}else{1}) {
     unsafe{retire(s,10)};return 0
  }
  if s.turn.ready {
    // Keep the original turn's final simulation tick distinct from clip101.
    // No raw target/position or contact writes during this hand-off.
    let new=s.phase==CLASS77_TURN;
    let next=if new{s.class77_clip}else{MOVE1};
    unsafe{clip0(a,next.into())};
    if unsafe{rd::<u16>(a+CLIP)}&255!=next{unsafe{retire(s,7)};return 0}
    if new{s.class77_yaw=unsafe{rd(st+ST_YAW)};}
    s.phase=if new{CLASS77_STATE}else{1};s.previous=0.;return 6
  }
  let yaw=unsafe{rd::<u16>(st+ST_YAW)};
  let Some(mut ctx)=(unsafe{mhgu_sdk::monster::context::MonsterContext::from_raw(a)}) else {
    unsafe{retire(s,7)};return 0
  };
  let delta=ctx.character().scene_frames();
  if !delta.is_finite()||delta<=0. {return 0}
  match s.turn.step(yaw,cur,ended){
   original_turn::Delta::Facing(yaw)=>ctx.set_yaw(mhgu_sdk::geometry::Angle::from_units(yaw)),
   original_turn::Delta::Play(clip)=>{
      unsafe{clip0(a,clip.into())};
      if unsafe{rd::<u16>(a+CLIP)}&255!=clip{unsafe{retire(s,7)};return 0}
      s.previous=0.;return 0
   },
   original_turn::Delta::Reject=>{unsafe{retire(s,7)};return 0},
   // Consumed the end only; the real source macro then resumes the attack.
   original_turn::Delta::Complete|original_turn::Delta::Wait=>{}
  }
  s.previous=cur;return 0
 }
 if s.phase==3 {
  // 151 authored samples 0..134. GU emits its ended bit on the interval
  // that reaches 134. Keep the final sampled ground pose distinct from
  // the next 11 entry, matching original active-motion completion.
  if unsafe{rd::<u8>(st+ST_MOVE)}!=0 {unsafe{retire(s,10)};return 0}
  if ended && cur>=134. {
   unsafe{stock2(0xbc8b0,a,1);clip0(a,FLIGHT as u32);}
   if unsafe{rd::<u16>(a+CLIP)}&0xff!=FLIGHT||unsafe{rd::<u8>(st+ST_MOVE)}!=1 {unsafe{retire(s,7)};return 0}
   s.phase=0;s.previous=0.;s.retirement=11;
   return 5
  }
  s.previous=cur;
  return 0
 }
 if s.phase==1 {
  if ended {
    unsafe{clip0(a,MOVE2 as u32)};
    if unsafe{rd::<u16>(a+CLIP)}&255!=MOVE2 {unsafe{retire(s,7)};return 0}
    s.phase=2;s.previous=0.;return 2
  }
 } else {
  if cur>=190. {
    let closed=close_primary(s);
    if ended {
      #[cfg(feature="formal-original-deck")]
      {
        // HD 3:16 10D10A5F/A96 requests original 2:2 once M103 ends.
        // 2:2 at 10D0FA92/A9B binds M11, then original selector resumes.
        // R61 dropped this edge (retire=6, return 0), leaving clip103 at 368
        // until a hunter caused an independent flinch. Close contact first.
        unsafe{retire(s,6);clip0(a,FLIGHT.into())};
        let accepted=unsafe{rd::<u16>(a+CLIP)}&255==FLIGHT;
        forge::log::prelude::info!("T156 R62 source 3:16 M103->M11 accepted={}",accepted);
        // A native refusal does not grant the 2:2 completion receipt.
        // Keep the ended 103 owner for the next native observation.
        if !accepted && unsafe{rd::<u16>(a+CLIP)}&255==MOVE2 {
          s.phase=2;s.previous=cur;
        }
        return if accepted{10}else{0};
      }
      #[cfg(not(feature="formal-original-deck"))]
      unsafe{retire(s,6)};
    }
    return if closed {4}else{0};
  }
  if s.opening_done==0 && s.previous<=62. && cur>62. {
    if !attack_assets(a,st){unsafe{retire(s,5)};return 0}
    #[cfg(feature="formal-original-deck")]
    {
      let Some(mut ctx)=(unsafe{MonsterContext::from_raw(a)})else{unsafe{retire(s,5)};return 0};
      crate::primary_contact_network::sustained_open(&mut ctx);
      let Some(serial)=crate::flight_contact::Contact::owned_serial(a,st)else{
        if crate::native::solo().is_some(){unsafe{retire(s,5)};return 0}
        // Admission refused, consume that source marker without inventing a
        // receipt or restarting the actual native action.
        s.opening_done=2;s.previous=cur;return 0
      };
      s.class77_serial=serial;
    }
    #[cfg(not(feature="formal-original-deck"))]
    if !unsafe{open(a)}{unsafe{retire(s,5)};return 0}
    s.opening_done=1;s.previous=cur;return 3
  }
 }
 s.previous=cur;
 0
}
/// To be bound only to the dedicated test actor's accepted damage-reaction entry.
pub(crate) unsafe extern "C" fn shantien_reaction(a:u32,cookie:u32)->u32 {
 if unsafe{recovery::interrupt(a,cookie)}==1 {return 1}
 let Some(s)=(unsafe{CURRENT.as_mut()}) else{return 0};
 if s.owner!=a || s.state_cookie!=cookie {return 0}
 #[cfg(feature="formal-original-deck")]
 if s.decision==WAIT_UNBOUND{s.decision=4;}
 if s.phase==0{return 0}
 unsafe{retire(s,4)};1
}
pub(super) use crate::action_batch::class77_pattern;
// The source emits one leaf per draw. Resolve its conditional prefix before
// admission. The accepted native controllers still own turns and successors.
fn resolve_leaf(id:u8,angle:u32)->Option<(Option<source_ai::Action>,source_ai::Action)>{
 use crate::ds_sdk::ai::{self,Op,Exit};
 use source_ai::Plan::*;
 let plan=source_ai::plan(id)?;
 let (mut script,mut pc,mut roll)=(id,0,0);
 let result=ai::execute(&mut script,&mut pc,&mut roll,|_,at,_|match (at,plan){
   (0,Direct(a))=>Op::Request((None,a),3),
   (0,Sequence(a,b))=>Op::Request((Some(a),b),3),
   (0,TurnThen(d,_,_)|AngleChoice(d,_,_))=>Op::Branch(angle*360>=u32::from(d)*65536,1,2),
   (1,TurnThen(_,a,b))=>Op::Request((Some(a),b),3),
   (1,AngleChoice(_,a,_))=>Op::Request((None,a),3),
   (2,TurnThen(_,_,b)|AngleChoice(_,_,b))=>Op::Request((None,b),3),
   _=>Op::Return,
 });
 match result{Exit::Requested(ticket)=>Some(ticket),_=>None}
}

// Same half-open source clock for independent and primary hit channels.
// The SDK checks action identity after every callback. A clip change inside
// the same action also ends the batch. Repeated timestamps keep row order.
pub(super) fn dispatch_hits(ctx:&mut mhgu_sdk::monster::context::MonsterContext<'_>,
 clip:u16,next:f32,events:&[(f32,u16)],mut emit:impl FnMut(&mut mhgu_sdk::monster::context::MonsterContext<'_>,usize,f32,u16)->bool)->bool {
 use core::cell::Cell;
 if events.is_empty(){return true}
 let mut stamps=[0u32;8];
 for (slot,event) in stamps.iter_mut().zip(events){*slot=event.0 as u32;}
 let index=Cell::new(0usize);
 let ok=Cell::new(true);
 let action=ctx.current_action();
 crate::ds_sdk::ai::dispatch(ctx,clip,next,u32::MAX,&stamps[..events.len()],
   |ctx,rows,limit|{
     if !ok.get()||ctx.character().packed_motion()!=clip{return None}
     let i=index.get();
     let &at=rows.get(i)?;
     if at as f32>=limit{return None}
     index.set(i+1);
     Some(at)
   },
   |ctx,_,_,_|{
     let i=index.get()-1;
     let (at,row)=events[i];
     ok.set(emit(ctx,i,at,row));
   });
 ok.get()&&ctx.current_action()==action&&ctx.character().packed_motion()==clip
}

pub(super) fn class77_assets(a:u32,clip:u16)->bool {
    let Some((frames,events))=class77_pattern(clip) else {
        // Retain all three real route clocks without substituting another
        // clip for the six null PAC entries (primary 114/117/118 + paired).
        // Resource/asset preflight must be developed only for an authentic
        // bank that contains those slots; these retail HD PACs do not.
        return false
    };
    unsafe {
        let bank=rd::<u32>(a+0xf04);
        let tracks=if matches!(clip,53|57|175|176|179|182..=189){57}else{58};
        let shape=if clip==175||crate::action_batch::counted_loop(clip).is_some(){
          if bank==0{return false}
          let c=stock2(0xb49e54,bank,clip.into());
          c!=0&&rd::<u32>(c)!=0&&rd::<u32>(c+4)==tracks&&rd::<u32>(c+8)==frames&&
                rd::<u32>(c+12)==if clip==175{56}else{u32::from(crate::action_batch::counted_loop(clip).unwrap().0)}
        }else{recovery::clip_shape(bank,clip.into(),tracks,frames)};
        if !shape||
           !recovery::clip_shape(bank,FLIGHT.into(),57,295){return false}
        // Vita 57/58 fall through the original hit table. They are complete
        // recovery maneuvers, not attacks using row zero as a placeholder.
        if events.is_empty(){return true}
        let Some(rows)=air_bank(a)else{return false};
        events.iter().all(|&(_,row)|u32::from(row)<rows&&stock2(0x70ffc,a,row.into())!=0)
    }
}
unsafe fn air_bank(a:u32)->Option<u32>{
 unsafe{
  let hde=rd::<u32>(a+30164);
  if hde==0{return None}
  let rows=combat_bank(hde,rd::<u32>(hde+100))?;
  let res=stock2(0x7105c,a,0);
  if res==0{return None}
  #[cfg(feature="formal-original-deck")]
  {
   use crate::deck_ground::*;
   if !hts_matches(res,DECK_R26_HTS_GROUPS,DECK_R26_HTS_BYTES,DECK_R26_HTS_FNV){return None}
  }
  Some(rows)
 }
}
unsafe fn combat_bank(hde:u32,raw:u32)->Option<u32>{
    if hde==0||raw==0||unsafe{rd::<u32>(raw)}!=0x00454448||
       unsafe{rd::<u32>(hde+104)}!=raw+16{return None}
    let count=unsafe{rd::<u32>(raw+8)};
    #[cfg(feature="formal-original-deck")]
    if count!=64{return None}
    let (length,expected)=match count{
     #[cfg(feature="original-collapse-development")]
     53=>(1712,crate::deck_ground::DECK_HDE_FNV),
     #[cfg(feature="original-collapse-development")]
     56=>(1808,crate::deck_ground::DECK_R26_HDE_FNV),
     #[cfg(feature="original-collapse-development")]
     58=>(1872,crate::deck_charge::CHARGE_HDE_FNV),
     #[cfg(feature="original-collapse-development")]
     60=>(1936,crate::deck_later::LATER_DECK_HDE_FNV),
     #[cfg(feature="original-collapse-development")]
     64=>(2064,4090826447),
     #[cfg(feature="original-collapse-development")]
     63=>(2032,585763869),
     #[cfg(feature="original-collapse-development")]
     61=>(1968,crate::deck_later::BURST_DECK_HDE_FNV),
     CLASS77_HDE_ROWS=>(CLASS77_HDE_BYTES,CLASS77_HDE_FNV),11=>(368,FLIGHT_HDE_FNV),16=>(528,VOLCANO_HDE_FNV),19=>(624,VOLCANO_ROUTES_FNV),28=>(912,VOLCANO_FINAL_FNV),31=>(1008,VOLCANO_HIGH_FNV),46=>(1488,VOLCANO_HIGHER_FNV),_=>return None,
    };
    let mut hash=2166136261u32;
    for i in 0..length{hash=(hash^u32::from(unsafe{rd::<u8>(raw+i)})).wrapping_mul(16777619);}
    (hash==expected).then_some(count)
}
#[cfg(feature="original-collapse-development")]
fn deck_ground_assets(a:u32,clip:u16,len:u32,turn:bool)->bool{
 unsafe {
  let bank=rd::<u32>(a+0xf04);
  if !recovery::clip_shape(bank,1,58,301){return false}
  let authored:&[(u32,u32,u32)]=match clip{
     83=>&[(83,105,u32::MAX),(84,31,0),(85,195,u32::MAX)],
     89=>&[(89,95,56)],
     133=>&[(133,533,u32::MAX)],
     144=>&[(144,413,u32::MAX)],
     _=>&[]
  };
  if !authored.is_empty() {
     if bank==0{return false}
     for &(slot,samples,restart) in authored{
        let desc=stock2(0xb49e54,bank,slot);
        if desc==0||rd::<u32>(desc)==0||rd::<u32>(desc+4)!=57||rd::<u32>(desc+8)!=samples||
           rd::<u32>(desc+12)!=restart||rd::<[u32;3]>(desc+16)!=[0;3]{return false}
        let tracks=rd::<u32>(desc);
        if rd::<u32>(tracks+36)!=0x01000101{return false}
     }
  }else if !recovery::clip_shape(bank,clip.into(),58,len){return false}
  if turn&&![(22,61),(24,99),(25,103)].into_iter().all(|(i,n)|recovery::clip_shape(bank,i,58,n)){
    return false
  }
  let hde=rd::<u32>(a+30164);
  if hde==0{return false}
  use crate::deck_ground::*;
  let rows=combat_bank(hde,rd::<u32>(hde+100));
  if clip==145&&(!matches!(rows,Some(61|63|64))||stock2(0x70ffc,a,60)==0){return false}
  let (groups,bytes,hash)=match rows{
      Some(53) if !matches!(clip,83|88|89|132|133|144)=>(DECK_HTS_GROUPS,DECK_HTS_BYTES,DECK_HTS_FNV),
      Some(56) if !matches!(clip,83|89|133|144)=>(DECK_R26_HTS_GROUPS,DECK_R26_HTS_BYTES,DECK_R26_HTS_FNV),
      Some(58) if !matches!(clip,89|133|144)=>(DECK_R26_HTS_GROUPS,DECK_R26_HTS_BYTES,DECK_R26_HTS_FNV),
      Some(60|61|63|64)=>(DECK_R26_HTS_GROUPS,DECK_R26_HTS_BYTES,DECK_R26_HTS_FNV),
      _=>return false,
  };
  let res=stock2(0x7105c,a,0);
  if res==0||clip==133&&stock2(0x70ffc,a,45)==0{return false}
  hts_matches(res,groups,bytes,hash)
 }
}
#[cfg(feature="original-collapse-development")]
unsafe fn hts_matches(res:u32,groups:u32,bytes:u32,hash:u32)->bool{
 unsafe {
  let raw=rd::<u32>(res+100);
  if raw==0||rd::<u32>(raw)!=0x00535448||rd::<u32>(raw+8)!=groups{return false}
  let mut f=2166136261;
  for i in 0..bytes {f=(f^u32::from(rd::<u8>(raw+i))).wrapping_mul(16777619);}
  f==hash
 }
}
#[cfg(feature="formal-original-deck")]
pub(super) fn special_world_hts(actor:u32)->Option<u32>{
 use crate::deck_ground::*;
 unsafe{
  let res=stock2(0x7105c,actor,0);
  (res!=0&&rd::<u32>(res+80)&0x51==1&&hts_matches(res,DECK_R26_HTS_GROUPS,DECK_R26_HTS_BYTES,DECK_R26_HTS_FNV)).then_some(res)
 }
}
pub(super) fn flight_hit_asset(a:u32,row:u16)->bool{
 if row>=46&&!matches!(row,61..=63){return false}
 unsafe {
  air_bank(a).is_some_and(|n|n>u32::from(row))&&stock2(0x70ffc,a,row.into())!=0
 }
}
// Source leaf identifiers, not a replacement macro selector. The generated
// plan preserves direct and genuine 2:4 turn routes for both scene consumers.
fn source_air_action(macro_id:u8)->Option<(u8,Option<u8>)>{
 use source_ai::{Action,Plan};
 match source_ai::plan(macro_id)? {
   Plan::Direct(Action(3,slot))=>Some((slot,None)),
   Plan::TurnThen(degrees,Action(2,4),Action(3,slot))=>Some((slot,Some(degrees))),
   _=>None,
 }
}
pub(super) fn source_air_slot(macro_id:u8)->Option<u8>{
 source_air_action(macro_id).map(|(slot,_)|slot)
}
pub(super) fn source_shared_air_clip(slot:u8)->Option<u16>{
 crate::action_batch::shared_air(slot.into())
}
fn class77_followup_clips(slot:u8)->&'static [u16]{
 crate::action_batch::successors(slot)
}
pub(super) fn source_air_next(slot:u8,clip:u16,frame:f32,next:f32,ended:bool)->Option<u16>{
 let chain=class77_followup_clips(slot);
 match (slot,clip) {
   (13,55) if ended=>chain.first().copied(),
   (13,k) if ended&&chain.first()==Some(&k)=>chain.get(1).copied(),
   (22,113) if frame<=170.&&next>170.=>chain.first().copied(),
   _=>None,
 }
}
fn source_half_turn(ctx:&mut MonsterContext<'_>,entry:u16,from:f32,to:f32,now:f32,previous:f32){
 // Source 1084D3C0: one positive half-turn on the authored pose window.
 if now>=from&&previous<to&&now>previous{
   let u=((now-from)/(to-from)).clamp(0.,1.);
   ctx.set_yaw(mhgu_sdk::geometry::Angle::from_units(entry.wrapping_add((32768.*u)as u16)));
 }
}
pub(super) fn source_air_facing(ctx:&mut MonsterContext<'_>,slot:u8,clip:u16,
   entry:u16,now:f32,previous:f32,dt:f32,steer:&mut f32,hunter:impl FnOnce()->Option<[f32;3]>)->Option<()>{
 if now<=previous{return Some(())}
 match (slot,clip){
   (1,112) if previous<50.=>{
     // 10D100BF steers toward the current real hunter at <=0x40 per
     // source turn tick until F50. A sub-frame advance does not double turn.
     *steer+=dt*0.5*((now.min(50.)-previous)/(now-previous));
     if *steer>=1. {
       let h=hunter()?;
       let p=ctx.simulation_position();
       if !h.into_iter().chain(p).all(f32::is_finite){return None}
       let target=heading(h[0]-p[0],h[2]-p[2]);
       let yaw=ctx.yaw();let error=target.wrapping_sub(yaw)as i16;
       let ticks=libm::floorf(*steer);
       let limit=(64.*ticks).min(32767.) as i16;*steer-=ticks;
       ctx.set_yaw(mhgu_sdk::geometry::Angle::from_units(yaw.wrapping_add_signed(error.clamp(-limit,limit))));
     }
   }
   (13,37)=>source_half_turn(ctx,entry,158.,228.,now,previous),
   (37,143)=>source_half_turn(ctx,entry,400.,420.,now,previous),
   _=>{},
 }
 Some(())
}
unsafe fn arm_class77(s:&mut Instance,st:u32,h:u32,room:u32,slot:u8,clip:u16,delta:[f32;3],yaw:u16,phase:u8,class:u8)->u32 {
 let a=s.owner;
 // M57/M58 have no hit or damage-producing follower. Airborne movement
 // requires no Primary slot in that case; it will never mutate one.
 let bypass_primary=cfg!(feature="formal-original-deck")&&
    matches!((slot,clip),(14,57)|(15,58));
 if !crate::landing::profile_scope(room as u8,s.state_cookie)||!class77_assets(a,clip)||
    !bypass_primary&&unsafe{rd::<u8>(st+2456+5)}!=0||
    !class77_followup_clips(slot).iter().all(|&k|class77_assets(a,k)){s.decision=27;return 0}
 let target=heading(delta[0],delta[2]);
 let diff=i32::from(target.wrapping_sub(yaw)as i16).unsigned_abs();
 s.observed_abs_yaw=diff;
 let must_turn=match resolve_leaf(class,diff){
   Some((Some(source_ai::Action(2,4)),_))=>true,
   Some((None,_))=>false,
   _=>return 0
 };
 if must_turn&&!turn_assets(a){s.decision=5;return 0}
 s.serial=s.serial.wrapping_add(1).max(1);s.class77_next=0;s.class77_serial=0;s.class77_clip=clip;s.air_phase=phase;
 s.class77_slot=slot;s.class77_yaw=yaw;s.class77_steer=0.;
 s.actor_area=room;s.action_hunter=h;s.action_status=st;s.previous=0.;s.opening_done=0;s.retirement=0;
 s.phase=if must_turn{CLASS77_TURN}else{CLASS77_STATE};s.decision=28;
 if must_turn{s.turn=original_turn::Turn::new(target,yaw,1.,0);}
 let first=if must_turn{s.turn.clip}else{clip};
 unsafe{clip0(a,first.into())};
 if unsafe{rd::<u16>(a+CLIP)}&255!=first{unsafe{retire(s,7)};return 0}
 1
}
unsafe fn step_class77(s:&mut Instance,st:u32,cur:f32,ended:bool)->u32 {
 let a=s.owner;
 if unsafe{rd::<u8>(st+ST_MOVE)}!=1||crate::native::source_phase(a,s.state_cookie,st)!=Some(s.air_phase)||
    !crate::landing::profile_scope(s.actor_area as u8,s.state_cookie){unsafe{retire(s,10)};return 0}
 let events=class77_pattern(s.class77_clip).map(|p|p.1).unwrap_or(&[]);
 let shell_frame=match s.class77_clip {114=>Some(54.),117=>Some(104.),118=>Some(80.),_=>None};
 if shell_frame.is_none()&&class77_pattern(s.class77_clip).is_none(){unsafe{retire(s,7)};return 0}
 let Some(mut ctx)=(unsafe{MonsterContext::from_raw(a)}) else {unsafe{retire(s,7)};return 0};
 let c=ctx.character();let d=c.scene_frames();let m=c.motion_frame();
 if !d.is_finite()||d<=0.||!m.next.is_finite()||m.next<cur{return 0}
 // Formal deck successors and the return to 2:2 share a real terminal.
 // A GU ended bit on the final advancing interval cannot skip M35/M37.
 let terminal=ended&&m.frame==m.end&&m.next==m.frame;
 let finished=if cfg!(feature="formal-original-deck"){terminal}else{ended};
 // 3:14/15/18/19/20/22 all call the same original 10D0DDD0 deck-height helper.
 // Move the authoritative body first so its bound hit volumes follow.
 let mut position=ctx.simulation_position();
 if !finished&&crate::landing::in_box(position)&&cur>s.previous {
    let Some(floor)=crate::landing::floor(&ctx,position) else {unsafe{retire(s,25)};return 0};
    position[1]=(position[1]-10.*(cur-s.previous)).max(floor);
    ctx.set_motion_position(position);
 }
 // Source 3:13 continues on the natural terminal; 3:22 uses a
 // frame-crossing successor instead. Retire only the old clip's contacts.
 if let Some(next)=source_air_next(s.class77_slot,s.class77_clip,cur,m.next,terminal) {
    if !class77_assets(a,next){unsafe{retire(s,5)};return 0}
    if if cfg!(feature="formal-original-deck"){primary_owns(s,st)}else{
       s.opening_done==1&&unsafe{rd::<u8>(st+2456+5)}!=0&&
       unsafe{rd::<u16>(st+2456+52)}==s.class77_serial
    } {
       ctx.close_attack_channel(AttackChannel::Primary);
    }
    s.opening_done=0;s.class77_next=0;s.class77_serial=0;s.class77_clip=next;
    s.class77_yaw=ctx.yaw();s.class77_steer=0.;s.previous=0.;
    unsafe{clip0(a,next.into())};
    if unsafe{rd::<u16>(a+CLIP)}!=next{unsafe{retire(s,7)};return 0}
    return 6;
 }
 if finished{
    // Normal source 2:2 (Vita FZ/HD 10D0FA30) restores clip 11;
    // interruption never restarts or forces the neutral clip.
    unsafe{retire(s,6);clip0(a,FLIGHT.into())};
    return if unsafe{rd::<u16>(a+CLIP)}&255==FLIGHT {10}else{0};
 }
 let hunter=s.action_hunter;
 if source_air_facing(&mut ctx,s.class77_slot,s.class77_clip,s.class77_yaw,cur,s.previous,d,
    &mut s.class77_steer,|| (hunter!=0).then(|| unsafe{rd(hunter+ST_POS)})).is_none(){
    unsafe{retire(s,25)};return 0
 }
 // The original player's 81733142 treats a key as [current,next).
 // Each row consumes one cursor entry; freezing or repeating a pose
 // cannot create a new strike. Native scene time expires the channel.
 if let Some(at)=shell_frame.filter(|&f|s.class77_next==0&&cur<=f&&m.next>f) {
    s.class77_next=1;
    let advance=m.next-cur;
    let elapsed=((m.next-at)/advance).clamp(0.,1.)*d;
    if !crate::projectile::start(&mut ctx,s.state_cookie,elapsed) {
       // A missed projectile admission is not a rejected actor motion.
       // Do not retry the consumed source frame or invent a hit. Keep the
       // numbered deck clip alive through the existing native terminal.
       if !cfg!(feature="formal-original-deck"){unsafe{retire(s,5)};return 0}
       forge::log::prelude::info!("T156 deck projectile admission declined clip={} frame={}",s.class77_clip,at);
    }
 }
 let clip=s.class77_clip;
 if !dispatch_hits(&mut ctx,clip,m.next,events,|ctx,i,at,row|{
    if i<usize::from(s.class77_next){return true}
    s.class77_next+=1;
    if at<s.previous{return true}
    if !class77_assets(a,s.class77_clip){return false}
    if unsafe{rd::<u8>(st+2456+5)}!=0 {
       if cfg!(feature="formal-original-deck"){
          if !primary_owns(s,st){return true}
       }else if s.opening_done!=1||unsafe{rd::<u16>(st+2456+52)}!=s.class77_serial{
          return false
       }
       ctx.close_attack_channel(AttackChannel::Primary);
       // No new hit or animation failure if the native channel did not
       // become free. The already-consumed source marker is not retried.
       if cfg!(feature="formal-original-deck")&&unsafe{rd::<u8>(st+2456+5)}!=0{return true}
    }
    let advance=m.next-cur;
    let elapsed=if advance>0.{((m.next-at)/advance).clamp(0.,1.)*d}else{0.};
    #[cfg(not(feature="formal-original-deck"))]
    ctx.open_attack_channel_scene_clock(AttackChannel::Primary,row,0,elapsed);
    #[cfg(feature="formal-original-deck")]
    crate::primary_contact_network::open(ctx,row,elapsed);
    if cfg!(feature="formal-original-deck"){
       if let Some(serial)=crate::flight_contact::Contact::owned_serial(a,st){
          s.class77_serial=serial;s.opening_done=1;
       }else{s.opening_done=2;}
    }else if unsafe{rd::<u8>(st+2456+5)}!=0{
       s.class77_serial=unsafe{rd::<u16>(st+2456+52)};s.opening_done=1;
    }
     true
 }){unsafe{retire(s,5)};return 0}
 s.previous=cur;
 0
}
unsafe fn arm_deck_air_exit(s:&mut Instance,st:u32,h:u32,room:u32,phase:u8,bucket:u32)->u32 {
 let a=s.owner;
 if !crate::landing::profile_scope(room as u8,s.state_cookie){s.decision=20;return 0}
 let bank=unsafe{rd::<u32>(a+0xf04)};
 let Some(ctx)=(unsafe{mhgu_sdk::monster::context::MonsterContext::from_raw(a)}) else {return 0};
 let at=ctx.simulation_position();
 if !at.into_iter().all(f32::is_finite)||crate::landing::floor(&ctx,at).is_none(){s.decision=21;return 0}
 let inside=crate::landing::in_box(at);
 let (chosen,tracks,frames)=if inside{(FLIGHT,57,295)}else{(SOURCE_RETURN_LAND,58,143)};
 if !unsafe{recovery::clip_shape(bank,u32::from(chosen),tracks,frames)}{s.decision=22;return 0}
 let already=inside&&ctx.character().packed_motion()==FLIGHT;
 let from=if already{ctx.character().motion_frame().frame}else{0.};
 if !from.is_finite()||from<0.||from>=frames as f32{s.decision=23;return 0}
 s.phase=if inside{SOURCE_RETURN_AIR_STATE}else{SOURCE_RETURN_LAND_STATE};
 s.actor_area=room;s.action_hunter=h;s.action_status=st;s.opening_done=0;s.previous=from;
 s.air_phase=phase;s.observed_rng=if phase==0{255}else{bucket};s.observed_macro=13;s.decision=24;s.retirement=0;
 // PC 10D0FA92 do not restart an already playing 11.
 // These branches are movement/recovery: no call to the single old attack row.
 if !already{unsafe{clip0(a,u32::from(chosen))};}
 if unsafe{rd::<u16>(a+CLIP)}!=chosen{unsafe{retire(s,7)};return 0}
 1
}
unsafe fn step_deck_air_exit(s:&mut Instance,st:u32,cur:f32,ended:bool)->u32 {
 let a=s.owner;
 if unsafe{rd::<u8>(st+ST_MOVE)}!=1||crate::native::source_phase(a,s.state_cookie,st)!=Some(s.air_phase)||
    !crate::landing::profile_scope(s.actor_area as u8,s.state_cookie){unsafe{retire(s,10)};return 0}
 let Some(mut ctx)=(unsafe{mhgu_sdk::monster::context::MonsterContext::from_raw(a)}) else{
    unsafe{retire(s,7)};return 0
 };
 let m=ctx.character().motion_frame();
 let ended=ended&&(!cfg!(feature="formal-original-deck")||m.frame==m.end&&m.next==m.frame);
 let dt=ctx.character().scene_frames();
 if !dt.is_finite()||dt<=0.{return 0}
 if s.phase==SOURCE_RETURN_AIR_STATE {
   // 10D0DDD0 lowers Y by 10 toward the real floor only within the source
   // st343 rectangle; never fake floor or touch a character outside it.
   let mut p=ctx.simulation_position();
   if !crate::landing::in_box(p){unsafe{retire(s,25)};return 0}
   let Some(y)=crate::landing::floor(&ctx,p) else{unsafe{retire(s,25)};return 0};
   if cur>s.previous {p[1]=(p[1]-10.*(cur-s.previous)).max(y);ctx.set_motion_position(p);}
 } else if ended {
   let mut p=ctx.simulation_position();
   let Some(y)=crate::landing::floor(&ctx,p) else{unsafe{retire(s,25)};return 0};
   if !ctx.set_flying(false){unsafe{retire(s,7)};return 0}
   p[1]=y; ctx.set_motion_position(p);
 }
 s.previous=cur;
 if ended{unsafe{retire(s,6)};return 10}
 0
}
unsafe fn clip0(a:u32,c:u32){unsafe{play_clip_abi(a,c,entry(0xaff40))}}

#[inline] pub(crate) fn entry(rva:u32)->u32 {forge::mem::text_addr().wrapping_add(rva)}
impl Instance { pub(crate) const ZERO: Self = Self{owner:0,state_cookie:0,serial:0,phase:0,actor_area:255,action_hunter:0,action_status:0,observed_band:255,observed_rng:255,observed_macro:255,observed_abs_yaw:65535,decision:0,previous:0.,opening_done:0,retirement:0,turn:original_turn::Turn::EMPTY,class77_clip:0,class77_next:0,class77_serial:0,air_phase:0,class77_slot:0,class77_yaw:0,class77_steer:0.,
    #[cfg(feature="original-collapse-development")]
    deck:crate::deck_ground::Ground::EMPTY,
   #[cfg(feature="formal-original-deck")] field:None,#[cfg(feature="formal-original-deck")] await_ground:None}; }

#[cfg(feature="native-arena-local")]
pub(super) fn arena_ground_active(owner:u32,lease:u32)->bool{
 unsafe{CURRENT.as_ref()}.is_some_and(|s|s.owner==owner&&s.state_cookie==lease&&s.phase==DECK_GROUND)
}

pub(crate) fn is_exact_attack(owner:u32,lease:u32)->bool {
  if let Some(s)=unsafe{CURRENT.as_ref()} {
    s.owner==owner&&s.state_cookie==lease&&s.phase==2&&s.observed_macro==18
  }else{false}
}

pub(crate) fn recovery_running()->bool{unsafe{recovery::busy()}}
pub(crate) fn descent_shape(actor:u32)->bool{
 let bank=unsafe{rd::<u32>(actor+0xf04)};
 // Starting 152 switches collision and eventually transfers to 153.
 // Admit the chain only if all four original legs are actually present;
 // source 153 carrier has 207 positions; the final key is explicitly
 // clamped by the original HD sampler, not an extra resource sample.
 unsafe{recovery::clip_shape(bank,152,58,105)&&recovery::accepts_153(bank)&&
        recovery::clip_shape(bank,63,57,123)&&recovery::clip_shape(bank,64,57,279)}
}
pub(crate) unsafe fn descent_root(a:u32,first:f32,last:f32,yaw:u16){
 let p=(a+0x4fc)as *mut [f32;2];
 let saved=unsafe{read_volatile(p)};
 unsafe{write_volatile(p,[last,first])};
 let axis=[1.,0.,1.,0.];
 let sample:unsafe extern "C" fn(u32,u32,u32,*const f32)=unsafe{transmute(entry(0xb0eb0))};
 unsafe{sample(a,152,yaw.into(),axis.as_ptr());write_volatile(p,saved)};
}

pub(crate) fn phase_resources(actor:u32)->bool{
 let bank=unsafe{rd::<u32>(actor+0xf04)};
 if !unsafe{recovery::clip_shape(bank,158,62,401)&&recovery::clip_shape(bank,57,57,161)&&recovery::clip_shape(bank,11,57,295)}{return false}
 let c=unsafe{stock2(0xb49e54,bank,57)};
 let p=unsafe{rd::<u32>(c)};
 unsafe{rd::<u32>(p+36)==0x01000101&&rd::<[u32;3]>(p+36+16)==[0;3]}
}

pub(crate) fn stagger_shape(actor:u32)->bool{
 let bank=unsafe{rd::<u32>(actor+0xf04)};
 if !unsafe{recovery::clip_shape(bank,92,57,249)&&recovery::clip_shape(bank,11,57,295)}{return false}
 let c=unsafe{stock2(0xb49e54,bank,92)};
 let p=unsafe{rd::<u32>(c)};
 unsafe{rd::<u32>(p+36)==0x01000101&&rd::<[u32;3]>(p+36+16)==[0;3]}
}

#[cfg(feature="original-collapse-development")]
pub(super) fn cancel_deck_action(actor:u32,lease:u32){
 let Some(s)=(unsafe{CURRENT.as_mut()})else{return};
 if s.owner!=actor||s.state_cookie!=lease{return}
 #[cfg(feature="formal-original-deck")]
 if s.decision==WAIT_UNBOUND{s.decision=4;}
 #[cfg(feature="formal-original-deck")]
 let active=matches!(s.phase,DECK_GROUND|DECK_FIELD);
 #[cfg(not(feature="formal-original-deck"))]
 let active=s.phase==DECK_GROUND;
 if active{
    unsafe{retire(s,4);}
 }
}
#[cfg(feature="formal-original-deck")]
pub(super) fn pause_for_camp(actor:u32,lease:u32){
 if let Some(s)=unsafe{CURRENT.as_mut()}&&s.owner==actor&&s.state_cookie==lease{
   if s.decision==WAIT_UNBOUND{s.decision=4;}
   unsafe{retire(s,4);}
 }
}
#[cfg(feature="formal-original-deck")]
pub(super) fn owns_deck_action(actor:u32,lease:u32)->bool{
 unsafe{CURRENT.as_ref()}.is_some_and(|s|s.owner==actor&&s.state_cookie==lease&&s.phase!=0)
}
pub(super) fn phase_lease_busy(actor:u32,lease:u32)->bool{
 unsafe{recovery::busy() || CURRENT.as_ref().is_none_or(|s|s.owner!=actor||s.state_cookie!=lease||s.phase!=0)}
}
pub(super) fn midphase_pose(bank:u32,clip:u16)->bool{
 let (tracks,frames)=match clip{49=>(58,113),50=>(59,113),56=>(58,51),151=>(58,135),
      165=>(58,59),168=>(58,121),171=>(58,161),166|106=>(57,61),
      53=>(57,331),105=>(57,107),107=>(57,253),_=>return false};
 if !matches!(clip,106|166){return unsafe{recovery::clip_shape(bank,clip.into(),tracks,frames)}}
 // 106 and 166's original authored automatic loop starts exactly at 0.
 if bank==0{return false}
 let a=unsafe{stock2(0xb49e54,bank,clip.into())};
 a!=0&&unsafe{rd::<u32>(a)!=0&&rd::<u32>(a+4)==tracks&&rd::<u32>(a+8)==frames&&rd::<u32>(a+12)==0}
}
pub(super) fn midphase_bank(bank:u32)->bool{
 [49,50,56,151,165,166,171].into_iter().all(|clip|midphase_pose(bank,clip))
}

#[cfg(feature="original-collapse-development")]
#[cfg(feature="formal-original-deck")]
pub(super) fn deck_air_bank(a:u32,bank:u32,k:u16,turn:bool)->bool{
 if turn&&!turn_assets(a){return false}
 if k==105&&![105,106,107].into_iter().all(|n|midphase_pose(bank,n)){return false}
 if matches!(k,139|175)&&!midphase_pose(bank,151){return false}
 unsafe{recovery::clip_shape(bank,11,57,295)}
}
#[cfg(feature="original-collapse-development")]
pub(super) fn volcano_opening_bank(bank:u32)->bool {
 [49,50,53,56,105,106,107,151,165,166,171].into_iter().all(|k|midphase_pose(bank,k))&&
 unsafe{recovery::clip_shape(bank,11,57,295)}
}
pub(super) fn final_pose(bank:u32)->bool{
 unsafe{recovery::clip_shape(bank,160,69,1002)}
}


// Private source-equivalent lanes. Native GU entropy is consumed only at
// the first independently gated midphase entry; later source branches
// advance their own original residues, not the shared GU action RNG.
fn source_band(squared:f32)->u32{
 crate::ds_sdk::ai::band(squared,&crate::action_batch::LIMITS) as u32
}
#[cfg(feature="original-collapse-development")]
pub(super) fn source_final_ground_takeoff(source_level:u16)->Option<u16>{
 if source_level==0{return None}
 // Every original level dispatches its actual ground 1:11, not an
 // airborne weighted roll or a fallback for a missing attack.
 let chosen=source_ai::original_macro(3,0,source_level,0,0)?;
 match source_ai::plan(chosen)? {
   source_ai::Plan::Direct(source_ai::Action(1,11))=>Some(TAKEOFF),
   _=>None,
 }
}
#[cfg(feature="original-collapse-development")]
pub(super) fn source_final_choice(squared:f32,source_level:u16)->Option<(u8,u8,u8)>{
 if !squared.is_finite()||squared<0.||source_level==0{return None}
 let band=source_band(squared);
 // Same GU private adapter as other source phases. Source weights
 // and table are preserved; no second draw for an unavailable leaf.
 let bucket=unsafe{rng()}&31;
 source_ai::original_macro(3,1,source_level,band as usize,bucket as usize)
   .map(|m|(m,band as u8,bucket as u8))
}
pub(super) fn source_phase_seed()->[u16;2]{
 let r=unsafe{rng()};
 [(r%0xff53)as u16,((r>>16)%0xff53)as u16]
}


// Existing single-writer private ground controller owns its accepted audio only,
// not the preceding turn animation and never a different actor/lease.
#[cfg(feature="formal-original-deck")]
pub(super) fn deck_private_voice_owns(owner:u32,lease:u32,clip:u16)->bool{
 unsafe{CURRENT.as_ref()}.is_some_and(|s|s.owner==owner&&s.state_cookie==lease&&
   s.phase==DECK_GROUND&&s.deck.owns_voice(clip))
}
// Read the actual GU primary LMT header; do not turn a source-only slot into
// a selected motion or a substituted donor clip. Stock lookup is read-only.
#[cfg(feature="formal-original-deck")]
pub(super) fn primary_voice_shape(bank:u32,clip:u16,nt:u16,samples:u16,restart:u16)->bool{
 if bank==0||samples==0||nt==0{return false}
 let head=unsafe{stock2(0xb49e54,bank,clip.into())};
 let expect=if restart==u16::MAX{u32::MAX}else{u32::from(restart)};
 head!=0&&unsafe{rd::<u32>(head)!=0&&rd::<u32>(head+4)==u32::from(nt)
   &&rd::<u32>(head+8)==u32::from(samples)&&rd::<u32>(head+12)==expect}
}


/// Original ambient uses group6:0's separate actor clock. Restrict this
/// bridge to actually accepted ordinary source-owner paths (groups1/2/3);
/// an unknown phase/arrival/recovery is not equivalent to those groups.
#[cfg(feature="formal-original-deck")]
#[inline(never)]
pub(super) fn ordinary_fx_owns(ctx:&MonsterContext<'_>,lease:u32)->bool{
 let actor=ctx.actor_address();let c=ctx.character();let clip=c.packed_motion();
 if ctx.current_action().group>=10||!ctx.in_active_area(){return false}
 if crate::volcano_opening::ordinary_fx_owns(ctx,lease){return true}
 let Some(s)=(unsafe{CURRENT.as_ref()})else{return false};
 if (s.owner,s.state_cookie)!=(actor,lease)||s.actor_area!=u32::from(c.area())
    ||s.action_status==0||s.action_status!=unsafe{rd::<u32>(actor+STATUS)}{return false}
 match s.phase{
  DECK_FIELD=>s.field.as_ref().is_some_and(|f|f.ordinary_fx_owns(ctx,lease)),
  DECK_GROUND=>s.deck.expected_clip()==clip,
  1=>clip==MOVE1,2=>clip==MOVE2,
  4|CLASS77_TURN=>clip==s.turn.clip,
  CLASS77_STATE=>clip==s.class77_clip,
  SOURCE_RETURN_AIR_STATE=>clip==FLIGHT,
  SOURCE_RETURN_LAND_STATE=>clip==SOURCE_RETURN_LAND,
  _=>false
 }
}


#[cfg(feature="formal-original-deck")]
pub(super) fn checkpoint_idle(actor:u32,lease:u32)->bool{
 unsafe{!recovery::busy()&&CURRENT.as_ref().is_some_and(|s|s.owner==actor&&s.state_cookie==lease&&s.phase==0&&
   s.decision!=WAIT_UNBOUND&&s.field.is_none()&&s.await_ground.is_none()&&s.opening_done==0)}
}

#[cfg(feature="formal-original-deck")]
pub(super) fn formation_checkpoint_idle(actor:u32,lease:u32)->bool{
 unsafe{!recovery::busy()&&CURRENT.as_ref().is_some_and(|s|s.owner==actor&&s.state_cookie==lease&&s.phase==0&&s.decision!=WAIT_UNBOUND&&s.field.is_none()&&s.await_ground.is_none()&&s.opening_done!=1)}
}

#[cfg(feature="formal-original-deck")]
fn ground_target(ctx:&MonsterContext<'_>,slot:u8)->Option<u32>{
 let party=crate::quest_party::network_hunt()?;
 let roster=unsafe{mhgu_sdk::hunter::party::Roster::current()}?;
 let m=roster.iter().find(|m|m.slot==slot&&party.member(*m,true))?;
 let actor=m.actor;
 (ctx.hunters_in_area()[slot as usize].is_some()&&actor!=0&&
  unsafe{rd::<u8>(actor+ACTOR_AREA)}==ctx.character().area()&&unsafe{stock1(0x27bcd0,actor)}==1).then_some(actor)
}
#[cfg(feature="formal-original-deck")]
pub(super) fn ground_checkpoint(ctx:&MonsterContext<'_>,lease:u32,phase:u8)->Option<[u32;18]>{
 let actor=ctx.actor_address();let st=unsafe{rd::<u32>(actor+STATUS)};
 let s=unsafe{CURRENT.as_ref()}?;
 if phase>2||recovery_running()||s.owner!=actor||s.state_cookie!=lease||s.phase!=DECK_GROUND||
  s.action_status!=st||s.actor_area!=1||st==0||unsafe{rd::<u8>(st+ST_MOVE)}!=0||
  s.opening_done!=0||s.retirement!=0||s.decision!=28||s.field.is_some()||s.await_ground.is_some()||s.deck.battle_phase!=phase{return None}
 let slot=(0..4).find(|&i|ground_target(ctx,i)==Some(s.action_hunter))?;
 let mut w=[0;18];w[..13].copy_from_slice(&s.deck.checkpoint(ctx,st)?);
 if s.observed_band>=5||s.observed_rng>=32||s.observed_macro>255{return None}
 w[13]=u32::from(slot)|(s.observed_band<<8)|(s.observed_rng<<16)|(s.observed_macro<<24);
 w[14]=s.observed_abs_yaw;let pos=ctx.simulation_position();if !pos.into_iter().all(f32::is_finite){return None}
 w[15..18].copy_from_slice(&pos.map(f32::to_bits));
 ground_matches(ctx,phase,&w).then_some(w)
}
#[cfg(feature="formal-original-deck")]
pub(super) fn ground_matches(ctx:&MonsterContext<'_>,phase:u8,w:&[u32;18])->bool{
 let st=unsafe{rd::<u32>(ctx.actor_address()+STATUS)};
 let slot=w[13]as u8;let band=(w[13]>>8)as u8;let bucket=(w[13]>>16)as u8;let mac=(w[13]>>24)as u8;
 let pos=[w[15],w[16],w[17]].map(f32::from_bits);
 if phase>2||slot>=4||band>=5||bucket>=32||w[14]>32768||st==0||!pos.into_iter().all(f32::is_finite)||ctx.simulation_position()!=pos||
   unsafe{rd::<u8>(st+ST_MOVE)}!=0||ground_target(ctx,slot).is_none(){return false}
 let Some(g)=crate::deck_ground::Ground::restore(ctx,w[..13].try_into().unwrap(),phase)else{return false};
 let Some(level)=crate::quest_party::network_hunt().and_then(|p|crate::formal_deck::quest_level(p.quest))else{return false};
 if source_ai::original_macro(phase,0,level,band as usize,bucket as usize)!=Some(mac){return false}
 // Confirm transferred macro/angle is the actual source leaf; rolling is forbidden.
 let Some((lead,source_ai::Action(3,slot)))=resolve_leaf(mac,w[14])else{return false};
 let Some((original,_))=crate::action_batch::ground_clip(slot.into())else{return false};
 let clip=w[0]as u16;
 let family=clip==original||original==83&&matches!(clip,84|85);
 family&&g.expected_clip()==ctx.character().packed_motion()&&(w[5]==0||matches!(lead,Some(source_ai::Action(1,8))))
}
#[cfg(feature="formal-original-deck")]
pub(super) fn ground_resume(ctx:&MonsterContext<'_>,lease:u32,phase:u8,w:[u32;18])->bool{
 if !ground_matches(ctx,phase,&w){return false}
 let actor=ctx.actor_address();let st=unsafe{rd::<u32>(actor+STATUS)};
 let Some(h)=ground_target(ctx,w[13]as u8)else{return false};
 let Some(g)=crate::deck_ground::Ground::restore(ctx,w[..13].try_into().unwrap(),phase)else{return false};
 let Some(s)=(unsafe{CURRENT.as_mut()})else{return false};
 if s.owner!=actor||s.state_cookie!=lease||s.phase!=0||s.field.is_some()||s.await_ground.is_some(){return false}
 s.phase=DECK_GROUND;s.actor_area=1;s.action_hunter=h;s.action_status=st;s.deck=g;
 s.observed_band=(w[13]>>8)&255;s.observed_rng=(w[13]>>16)&255;s.observed_macro=w[13]>>24;s.observed_abs_yaw=w[14];
 s.previous=0.;s.opening_done=0;s.retirement=0;s.decision=28;true
}


#[cfg(feature="formal-original-deck")]
pub(super) fn m82_primary_asset(actor:u32)->bool{
 deck_ground_assets(actor,82,323,false)&&unsafe{stock2(0x70ffc,actor,52)!=0&&stock2(0x7105c,actor,52)!=0}
}

#[cfg(feature="formal-original-deck")]
pub(super) fn air_checkpoint_clip(clip:u16)->bool{
 matches!(clip,MOVE1|MOVE2|TAKEOFF|FLIGHT|SOURCE_RETURN_LAND|49|50|56|105|106|107)||class77_pattern(clip).is_some()
}
#[cfg(feature="formal-original-deck")]
pub(super) fn air_source_checkpoint(ctx:&MonsterContext<'_>,lease:u32,battle:u8)->Option<[u32;18]>{
 let actor=ctx.actor_address();let st=unsafe{rd::<u32>(actor+STATUS)};
 let s=unsafe{CURRENT.as_ref()}?;
 if battle>2||recovery_running()||s.owner!=actor||s.state_cookie!=lease||!matches!(s.phase,1..=8)||
  s.action_status!=st||s.actor_area!=1||st==0||s.retirement!=0||s.field.is_some()||s.await_ground.is_some()||
  crate::flight_contact::Contact::owned_serial(actor,st).is_some()||!crate::primary_contact_network::checkpoint_idle(){return None}
 let target=(0..4).find(|&i|ground_target(ctx,i)==Some(s.action_hunter))?;
 let is_class=matches!(s.phase,CLASS77_STATE|CLASS77_TURN);
 if matches!(s.phase,SOURCE_RETURN_AIR_STATE|SOURCE_RETURN_LAND_STATE|CLASS77_STATE|CLASS77_TURN)&&s.air_phase!=battle{return None}
 let mode=s.phase;let open=if s.opening_done==1{2}else{s.opening_done};
 if s.observed_band>=5||s.observed_rng>255||s.observed_macro>255||s.observed_abs_yaw>65535||open>2{return None}
 let mut w=[0;18];
 w[0]=mode|(s.decision<<8)|(u32::from(target)<<16)|(u32::from(battle)<<24);
 w[1]=s.observed_band|(s.observed_rng<<8)|(s.observed_macro<<16)|(open<<24);
 w[2]=s.observed_abs_yaw|if is_class{u32::from(s.class77_clip)<<16}else{0};
 w[3]=s.previous.to_bits();
 if is_class{w[4]=u32::from(s.class77_next)|(u32::from(s.class77_slot)<<8)|(u32::from(s.class77_yaw)<<16);w[5]=s.class77_steer.to_bits();}
 if matches!(mode,4|CLASS77_TURN){w[6]=1;w[8..11].copy_from_slice(&s.turn.formation_checkpoint()?);}
 w[7]=s.serial;
 let pos=ctx.simulation_position();if !pos.into_iter().all(f32::is_finite){return None}w[11..14].copy_from_slice(&pos.map(f32::to_bits));
 let a=ctx.current_action();w[14]=u32::from(a.group)|(u32::from(a.slot)<<8);
 air_source_matches(ctx,battle,&w).then_some(w)
}
#[cfg(feature="formal-original-deck")]
#[inline(never)]
fn air_terminal_boundary(ctx:&MonsterContext<'_>,mode:u32,opened:u32,clip:u16,slot:u8,consumed:u8,cursor:f32)->bool{
 // A terminal flag may become visible on the same clamped native frame
 // between a fresh clean source publication and a real controller change.
 // This resumes only the existing original terminal owner, not an attack.
 let q=ctx.character().motion_frame();
 if q.frame!=q.end||q.next!=q.frame||cursor!=q.frame||!q.frame.is_finite()||!q.end.is_finite()||q.frame<0.||
    !crate::primary_contact_network::checkpoint_idle()||!crate::stationary_world_network::checkpoint_idle()||
    !crate::projectile::checkpoint_idle()||!crate::world_special::checkpoint_idle(){return false}
 match mode{
  1=>clip==MOVE1&&opened==0,
  2=>clip==MOVE2&&opened==2&&q.frame>=190.,
  3=>clip==TAKEOFF&&opened==0&&q.frame>=134.,
  SOURCE_RETURN_AIR_STATE=>clip==FLIGHT&&opened==0,
  SOURCE_RETURN_LAND_STATE=>clip==SOURCE_RETURN_LAND&&opened==0,
  CLASS77_STATE=>{
    // A sequence's source F170 forced successor must not be mistaken for
    // a natural terminal. Other terminal successors stay in step_class77.
    if slot==22&&clip==113{return false}
    let Some((_,events))=class77_pattern(clip)else{return false};
    !matches!(clip,114|117|118)&&usize::from(consumed)==events.len()&&events.iter().all(|(f,_)|cursor>=*f)
  },
  _=>false,
 }
}
#[cfg(feature="formal-original-deck")]
pub(super) fn air_source_matches(ctx:&MonsterContext<'_>,battle:u8,w:&[u32;18])->bool{
 let actor=ctx.actor_address();let st=unsafe{rd::<u32>(actor+STATUS)};
 let mode=w[0]&255;let decision=(w[0]>>8)&255;let target=(w[0]>>16)as u8;
 let band=(w[1]&255)as usize;let bucket=((w[1]>>8)&255)as usize;let mac=(w[1]>>16)as u8;let opened=w[1]>>24;
 let angle=w[2]&65535;let class_clip=(w[2]>>16)as u16;let cursor=f32::from_bits(w[3]);let steer=f32::from_bits(w[5]);let phase=(w[0]>>24)as u8;
 let pos=[w[11],w[12],w[13]].map(f32::from_bits);let a=ctx.current_action();let q=ctx.character().motion_frame();
 let is_class=matches!(mode,CLASS77_STATE|CLASS77_TURN);
 if phase!=battle||battle>2||target>=4||band>=5||!matches!(mode,1..=8)||st==0||opened>2||opened==1||
  !cursor.is_finite()||cursor<0.||!q.frame.is_finite()||!q.end.is_finite()||q.frame<cursor||q.frame>q.end||
  (q.ended||q.frame==q.end)&&!air_terminal_boundary(ctx,mode,opened,ctx.character().packed_motion(),(w[4]>>8)as u8,w[4]as u8,cursor)||
  !q.blend.is_finite()||q.blend>0.||!pos.into_iter().all(f32::is_finite)||ctx.simulation_position()!=pos||
  w[14]!=(u32::from(a.group)|(u32::from(a.slot)<<8))||w[15..].iter().any(|&x|x!=0)||
  ground_target(ctx,target).is_none()||crate::flight_contact::Contact::owned_serial(actor,st).is_some(){return false}
 let movement=u8::from(mode!=3);
 if unsafe{rd::<u8>(st+ST_MOVE)}!=movement{return false}
 let turn=match w[6]{0 if w[8..11]==[0;3]=>None,1=>match original_turn::Turn::formation_restore(w[8..11].try_into().unwrap()){Some(v)=>Some(v),None=>return false},_=>return false};
 if turn.is_some()!=matches!(mode,4|CLASS77_TURN){return false}
 let Some(level)=crate::quest_party::network_hunt().and_then(|p|crate::formal_deck::quest_level(p.quest))else{return false};
 if battle==0&&movement==1{
  if !matches!(mode,SOURCE_RETURN_AIR_STATE|SOURCE_RETURN_LAND_STATE)||bucket!=255||mac!=13{return false}
 }else if source_ai::original_macro(battle,movement,level,band,bucket)!=Some(mac){return false}
 let clip=ctx.character().packed_motion();
 if !is_class&&(w[4]!=0||w[5]!=0||class_clip!=0){return false}
 match mode{
  1|2|4=>{
   if battle!=1||mac!=18||!matches!(decision,6|12)||angle>32768||opened!=0&&mode!=2{return false}
   let Some((lead,source_ai::Action(3,16)))=resolve_leaf(mac,angle)else{return false};
   if matches!(mode,4)&&!matches!(lead,Some(source_ai::Action(2,4))){return false}
   if matches!(decision,12)!=matches!(lead,Some(source_ai::Action(2,4))){return false}
   let expect=turn.map_or(if mode==1{MOVE1}else{MOVE2},|t|t.clip);
   clip==expect&&attack_assets(actor,st)&&(!matches!(mode,4)||turn_assets(actor))
  },
  3=>mac==14&&decision==10&&opened==0&&clip==TAKEOFF&&unsafe{recovery::clip_shape(rd::<u32>(actor+0xf04),TAKEOFF.into(),58,135)},
  SOURCE_RETURN_AIR_STATE|SOURCE_RETURN_LAND_STATE=>{
    let expect=if mode==SOURCE_RETURN_AIR_STATE{FLIGHT}else{SOURCE_RETURN_LAND};
    let (tracks,frames)=if mode==SOURCE_RETURN_AIR_STATE{(57,295)}else{(58,143)};
    battle<=1&&mac==13&&decision==24&&opened==0&&clip==expect&&unsafe{recovery::clip_shape(rd::<u32>(actor+0xf04),expect.into(),tracks,frames)}
  },
  CLASS77_STATE|CLASS77_TURN=>{
    if !matches!(battle,1|2)||decision!=28||crate::action_batch::field(battle,mac).is_some()||angle>32768||!steer.is_finite()||!(0. ..1.).contains(&steer){return false}
    let Some((lead,source_ai::Action(3,slot)))=resolve_leaf(mac,angle)else{return false};
    if slot!=(w[4]>>8)as u8||matches!(mode,CLASS77_TURN)&&!matches!(lead,Some(source_ai::Action(2,4))){return false}
    let Some(initial)=crate::action_batch::deck_air(slot.into()).or_else(||source_shared_air_clip(slot))else{return false};
    if battle==2&&!matches!(initial,119|120)&&!crate::action_batch::later_air(initial){return false}
    let Some((_,events))=class77_pattern(class_clip)else{return false};
    if usize::from(w[4]as u8)>events.len()+(if matches!(class_clip,114|117|118){1}else{0})||
       mode==CLASS77_TURN&&(w[4]as u8!=0||opened!=0||class_clip!=initial||!turn_assets(actor)){return false}
    (class_clip==initial||class77_followup_clips(slot).contains(&class_clip))&&class77_assets(actor,class_clip)&&
       class77_followup_clips(slot).iter().all(|&c|class77_assets(actor,c))&&clip==turn.map_or(class_clip,|t|t.clip)
  },
  _=>false
 }
}
#[cfg(feature="formal-original-deck")]
pub(super) fn air_source_resume(ctx:&MonsterContext<'_>,lease:u32,battle:u8,w:[u32;18])->bool{
 if !air_source_matches(ctx,battle,&w){return false}
 let target=(w[0]>>16)as u8;let actor=ctx.actor_address();let st=unsafe{rd::<u32>(actor+STATUS)};
 let Some(h)=ground_target(ctx,target)else{return false};
 let Some(s)=(unsafe{CURRENT.as_mut()})else{return false};
 if s.owner!=actor||s.state_cookie!=lease||s.phase!=0||s.field.is_some()||s.await_ground.is_some(){return false}
 let mode=w[0]&255;s.phase=mode;s.actor_area=1;s.action_hunter=h;s.action_status=st;
 s.observed_band=w[1]&255;s.observed_rng=(w[1]>>8)&255;s.observed_macro=(w[1]>>16)&255;s.observed_abs_yaw=w[2]&65535;
 s.decision=(w[0]>>8)&255;s.previous=f32::from_bits(w[3]);s.opening_done=w[1]>>24;s.retirement=0;s.serial=w[7];
 s.air_phase=battle;s.class77_serial=0;s.class77_clip=(w[2]>>16)as u16;s.class77_next=w[4]as u8;s.class77_slot=(w[4]>>8)as u8;s.class77_yaw=(w[4]>>16)as u16;s.class77_steer=f32::from_bits(w[5]);
 if w[6]==1{let Some(turn)=original_turn::Turn::formation_restore(w[8..11].try_into().unwrap())else{return false};s.turn=turn;}true
}

#[cfg(feature="formal-original-deck")]
#[inline(never)]
pub(super) fn field_checkpoint(ctx:&MonsterContext<'_>,lease:u32,phase:u8)->Option<[u32;18]>{
 let actor=ctx.actor_address();let st=unsafe{rd::<u32>(actor+STATUS)};let s=unsafe{CURRENT.as_ref()}?;
 if !matches!(phase,1|2)||recovery_running()||s.owner!=actor||s.state_cookie!=lease||s.phase!=DECK_FIELD||
   s.action_status!=st||s.actor_area!=1||st==0||s.air_phase!=phase||s.opening_done!=0||s.retirement!=0||s.decision!=29||
   s.await_ground.is_some()||s.observed_band>=5||s.observed_rng>=32||s.observed_macro>255||s.observed_abs_yaw>32768{return None}
 let target=(0..4).find(|&i|ground_target(ctx,i)==Some(s.action_hunter))?;
 let mut w=[0;18];w[0]=u32::from(target)|(s.observed_band<<8)|(s.observed_rng<<16)|(s.observed_macro<<24);
 w[1]=s.observed_abs_yaw;w[2..14].copy_from_slice(&s.field.as_ref()?.field_checkpoint(ctx,lease)?);
 let pos=ctx.simulation_position();if !pos.into_iter().all(f32::is_finite){return None}
 w[14..17].copy_from_slice(&pos.map(f32::to_bits));w[17]=s.serial;
 field_matches(ctx,phase,&w).then_some(w)
}
#[cfg(feature="formal-original-deck")]
#[inline(never)]
fn field_decode(ctx:&MonsterContext<'_>,lease:u32,phase:u8,w:&[u32;18])->Option<(crate::volcano_opening::Deck,u32)>{
 let target=w[0]as u8;let band=(w[0]>>8)as u8;let bucket=(w[0]>>16)as u8;let mac=(w[0]>>24)as u8;
 let pos=[w[14],w[15],w[16]].map(f32::from_bits);
 if !matches!(phase,1|2)||target>=4||band>=5||bucket>=32||w[1]>32768||w[17]==0||!pos.into_iter().all(f32::is_finite)||ctx.simulation_position()!=pos{return None}
 let h=ground_target(ctx,target)?;
 let level=crate::quest_party::network_hunt().and_then(|p|crate::formal_deck::quest_level(p.quest))?;
 if source_ai::original_macro(phase,1,level,band.into(),bucket.into())!=Some(mac){return None}
 let (lead,_)=resolve_leaf(mac,w[1])?;let rule=crate::action_batch::field(phase,mac)?;
 let field=crate::volcano_opening::Deck::field_restore(ctx,lease,h,mac,rule,lead.map(|source_ai::Action(g,v)|(g,v)),w[2..14].try_into().ok()?)?;
 Some((field,h))
}
#[cfg(feature="formal-original-deck")]
#[inline(never)]
pub(super) fn field_matches(ctx:&MonsterContext<'_>,phase:u8,w:&[u32;18])->bool{field_decode(ctx,0,phase,w).is_some()}
#[cfg(feature="formal-original-deck")]
#[inline(never)]
pub(super) fn field_resume(ctx:&MonsterContext<'_>,lease:u32,phase:u8,w:[u32;18])->bool{
 let actor=ctx.actor_address();let st=unsafe{rd::<u32>(actor+STATUS)};
 let Some((field,h))=field_decode(ctx,lease,phase,&w)else{return false};
 let Some(s)=(unsafe{CURRENT.as_mut()})else{return false};
 if lease==0||s.owner!=actor||s.state_cookie!=lease||s.phase!=0||s.field.is_some()||s.await_ground.is_some(){return false}
 s.phase=DECK_FIELD;s.actor_area=1;s.action_hunter=h;s.action_status=st;s.field=Some(field);
 s.observed_band=(w[0]>>8)&255;s.observed_rng=(w[0]>>16)&255;s.observed_macro=w[0]>>24;s.observed_abs_yaw=w[1];
 s.previous=0.;s.opening_done=0;s.retirement=0;s.decision=29;s.serial=w[17];s.air_phase=phase;true
}
