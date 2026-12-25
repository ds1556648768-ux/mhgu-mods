//! Original 6:3 -> st344 -> 2:10 -> 3:48/49/50 -> 2:2. The default
//! build never compiles this route. Stock GU loading, not this private
//! actor controller, owns all Pending/Ready, commits and cancellation.
use mhgu_sdk::{geometry::{Angle,world_offset},monster::{ActionId,TransitionMode,context::MonsterContext,world::WorldAttack},sync::Shared};
use crate::{flight_contact::Contact,handoff::{self,AuditScope},landing,midphase_core,midphase_live,original_turn::{Delta,Turn},rd,runtime,volcano_shell,volcano_beam::{Beam,Volley}};
const ARRIVAL:[f32;3]=crate::stage_transition::ROUTE.actor;
const CENTER:[f32;3]=[8177.6181640625,-96.,8972.0830078125];
const NEUTRAL:ActionId=ActionId::new(0,0);
#[derive(Clone,Copy)]
enum Leg {
 Dormant,Arrival,Start48,Turn48(Turn),Entry48,Cruise48,End48,Next49,
 Turn49(Turn),Next50,Entry50,Cruise50,End50,NextReturn,Return,Selector,
 CombatTurn(Turn,u16),ReverseTurn(Turn),Combat(u16),Retakeoff,Unbound,Interrupted,RecoveringNative,CampReturn,
}
#[derive(Clone,Copy)]
struct DeckScope{hunter:u32,lease:u32,action:ActionId,inset:f32,forward:f32}
#[derive(Clone,Copy)]
struct State{
 deck:Option<DeckScope>,
 id:Option<AuditScope>,bank:u32,status:u32,clip:u16,frame:f32,step:Leg,
 forward:f32,inside_inner:bool,seed:u16,fx_rng:u16,contact:Contact,roll:[u8;3],
 storm_armed:bool,world_hit:u32,impact_attempted:bool,drop_rate:f32,
 takeoff_origin:[f32;3],takeoff_yaw:u16,lifted:bool,
 authored_yaw:u16,steer_ticks:f32,emitter_ticks:u16,emit_carry:f32,storm_rng:u32,original_level:u16,beam:Beam,volley:Volley,keys:u8,loops:u8,source_body_percent:u8,voice_until:f32,

}
const EMPTY:State=State{deck:None,id:None,bank:0,status:0,clip:u16::MAX,frame:0.,step:Leg::Dormant,
 forward:0.,inside_inner:false,seed:0,fx_rng:0,contact:Contact::EMPTY,roll:[0;3],
 storm_armed:false,world_hit:0,impact_attempted:false,drop_rate:0.,
 takeoff_origin:[0.;3],takeoff_yaw:0,lifted:false,authored_yaw:0,steer_ticks:0.,emitter_ticks:0,emit_carry:0.,storm_rng:0,original_level:1,beam:Beam::EMPTY,volley:Volley::EMPTY,keys:0,loops:0,source_body_percent:0,voice_until:0.};
static STATE:Shared<State>=Shared::new(EMPTY);
fn save(s:State){STATE.with(|x|*x=s)}
pub(super) fn reset(actor:u32){
 let mut previous=STATE.with(|s|if s.id.is_some_and(|id|id.actor==actor){
   core::mem::replace(s,EMPTY)
 }else{EMPTY});
 if previous.id.is_some(){crate::volcano_fx::reset();}
 if previous.id.is_some()&&let Some(mut ctx)=unsafe{MonsterContext::from_raw(actor)}{
   close(&mut previous,&mut ctx);
   if let Some(id)=previous.id{volcano_shell::clear(&ctx,id.lease);}
 }
}
fn close(s:&mut State,ctx:&mut MonsterContext<'_>){
 #[cfg(feature="formal-original-deck")]
 if s.clip==188 {
   if let Some(lease)=s.id.map(|id|id.lease).or_else(||s.deck.map(|d|d.lease)){
     crate::world_special::clear(ctx.actor_address(),lease);
   }
 }
 s.contact.close(ctx);s.beam.close(ctx);s.volley.close(ctx);
 if s.world_hit!=0 {
   #[cfg(feature="formal-original-deck")]
   let keep=crate::stationary_world_network::stationary_relinquished(ctx,s.world_hit);
   #[cfg(not(feature="formal-original-deck"))] let keep=false;
   if !keep{crate::ds_sdk::world::cancel_world_attack(ctx,s.world_hit);}s.world_hit=0
 }
}
fn select(s:&mut State,ctx:&mut MonsterContext<'_>,step:Leg,k:u16)->bool{
 close(s,ctx);
 ctx.play_clip(k,0);
 if ctx.character().packed_motion()!=k {s.step=Leg::Interrupted;return false}
 s.step=step;s.clip=k;s.frame=0.;s.authored_yaw=ctx.yaw();s.steer_ticks=0.;
 s.emit_carry=0.;s.emitter_ticks=0;s.keys=0;s.voice_until=0.;
 if k==134 {s.storm_armed=false;s.storm_rng=0;}
 true
}
fn pulse(s:&mut State,index:usize,start:f32,next:f32,mark:f32)->bool{
 let bit=1u8<<index;
 if s.keys&bit!=0||start>mark||next<=mark||next<=start{return false}
 s.keys|=bit;true
}
fn ring_target(seed:u16)->[f32;3]{
 // Source 10D12153 uses original B64 %180 and round-to-u16 plus 0.5,
 // then rotates the [5358,0] vector about the actual map center.
 let a=(f32::from(seed%180)*65536.*0.0027777778450399637+0.5)as u16;
 world_offset(CENTER,Angle::from_units(a),[5358.,0.,0.])
}
fn target_hunter(s:State,ctx:&MonsterContext<'_>,at:[f32;3],extrapolate:bool)->Option<[f32;3]>{
 let hunter=if let Some(d)=s.deck{d.hunter}else{crate::native::selected_hunter(ctx)?};
 let h=unsafe{rd::<[f32;3]>(hunter+0x40)};
 if !h.into_iter().all(f32::is_finite)||!at.into_iter().all(f32::is_finite){return None}
 if !extrapolate{return Some(h)}
 // Source 10D12056 independently normalizes XZ and truncates length.
 // For a sole hunter in the room, no random choice or fixed center fallback.
 let v=[h[0]-at[0],h[2]-at[2]];
 let len=libm::hypotf(v[0],v[1]);
 if len==0.{return Some(at)}
 let rounded=libm::truncf(len);
 Some([at[0]+(v[0]/len)*rounded,at[1],at[2]+(v[1]/len)*rounded])
}
fn origin_radius(p:[f32;3])->f32{libm::hypotf(p[0]-CENTER[0],p[2]-CENTER[2])}
fn cap(p:[f32;3],radius:f32)->[f32;3]{
 let d=origin_radius(p);
 if d>radius{[CENTER[0]+(p[0]-CENTER[0])*(radius/d),CENTER[1],
              CENTER[2]+(p[2]-CENTER[2])*(radius/d)]}else{p}
}
fn begin_turn(s:&mut State,ctx:&mut MonsterContext<'_>,toward:[f32;3],second:bool)->bool{
 let p=ctx.simulation_position();
 let d=[toward[0]-p[0],toward[2]-p[2]];
 let yaw=ctx.yaw();let t=Turn::new(runtime::heading(d[0],d[1]),yaw,1.,0);
 s.forward=libm::hypotf(d[0],d[1]);
 select(s,ctx,if second{Leg::Turn49(t)}else{Leg::Turn48(t)},t.clip)
}
fn enter_selected(s:&mut State,ctx:&mut MonsterContext<'_>,k:u16,at:[f32;3])->bool{
 // 10D11700 / 10D129B0 / 10D142E0 are post-turn requests.
 // A failed positional gate consumes this request and returns to 2:2.
 if let Some(d)=s.deck{
   if d.inset!=0.||d.forward!=0.{
     let scale=ctx.character().scale()[0];
     if !scale.is_finite()||scale<=0.{return false}
     let point=world_offset(at,Angle::from_units(ctx.yaw()),[0.,0.,d.forward*scale]);
     if !crate::ds_sdk::arena::inside_xz(point,crate::action_batch::DECK_BOUNDS,d.inset){
       return select(s,ctx,Leg::Return,11)
     }
   }
   #[cfg(feature="formal-original-deck")]
   if matches!(k,105|175){
     let [mut seed,_]=midphase_live::physical_seed(ctx.actor_address(),d.lease);
     s.source_body_percent=100+(midphase_core::selection_step(&mut seed)%26)as u8;
   }
 }
 if k==48{return select(s,ctx,Leg::Start48,11)}
 if crate::action_batch::counted_loop(k).is_some(){s.loops=0;}
 if k==188 {
   #[cfg(feature="formal-original-deck")]
   if !crate::world_special::ready(ctx,188){return false}
   // Original 3:69 clears the source storm flag at entry; no new RNG draw.
   s.storm_armed=false;
 }
 if matches!(k,105|175){
  let Some(h)=target_hunter(*s,ctx,at,false)else{return false};
  if !(100..=125).contains(&s.source_body_percent){return false}
  // 10D220CA solo target mode1/CA0=0 and live target: clamp
  // original C94=max(0, current target XZ distance - C86*0.01*500).
  s.forward=(libm::hypotf(h[0]-at[0],h[2]-at[2])-5.*f32::from(s.source_body_percent)).max(0.);
 }
 if k==105{return select(s,ctx,Leg::Entry48,105)}
 if k==139 {
  let Some(y)=landing::floor(ctx,at)else{return false};
  s.drop_rate=(y-at[1])*0.2;s.impact_attempted=false;
 }
 select(s,ctx,Leg::Combat(k),k)
}
fn begin_retakeoff(s:&mut State,ctx:&mut MonsterContext<'_>,clip:u16,authored_ground:bool)->bool{
 let mode=unsafe{rd::<u8>(s.status+442)};
 if !runtime::midphase_pose(s.bank,clip){return false}
 if authored_ground {
   if mode!=0||landing::floor(ctx,ctx.simulation_position()).is_none(){return false}
 }else if mode>1||(mode==1&&!ctx.check_landing(0.))||!ctx.set_flying(false){
   return false
 }
 s.takeoff_origin=ctx.simulation_position();s.takeoff_yaw=ctx.yaw();s.lifted=false;
 select(s,ctx,Leg::Retakeoff,clip)
}
fn combat_assets(ctx:&MonsterContext<'_>,m:u8,k:u16,deck:bool)->bool{
 if deck&&m==19{return k==105&&runtime::flight_hit_asset(ctx.actor_address(),0)}
 if m==52{
   // Missing original non-damage reaction45 qualification is an explicit gate.
   // A known HDS shape or readable native clip never admits the attack alone.
   #[cfg(feature="formal-original-deck")]
   if !crate::world_special::ready(ctx,188)||!runtime::class77_assets(ctx.actor_address(),189){return false}
   #[cfg(not(feature="formal-original-deck"))]
   return false;
 }
 !(!volcano_shell::assets(ctx,k)||(k!=48&&!runtime::class77_assets(ctx.actor_address(),k))||
    (k==139&&!runtime::flight_hit_asset(ctx.actor_address(),if deck{61}else{17}))||
    (m==24&&!runtime::class77_assets(ctx.actor_address(),115))||
    (m==45&&!runtime::class77_assets(ctx.actor_address(),174))||
    (m==46&&(!runtime::class77_assets(ctx.actor_address(),176)||!runtime::flight_hit_asset(ctx.actor_address(),if deck{62}else{33})))||
    (m==49&&![182,183].into_iter().all(|n|runtime::class77_assets(ctx.actor_address(),n)))||
    (m==50&&(!runtime::flight_hit_asset(ctx.actor_address(),34)||
      ![184,185].into_iter().all(|n|runtime::class77_assets(ctx.actor_address(),n))))||
    (m==51&&(!runtime::flight_hit_asset(ctx.actor_address(),43)||
      !runtime::class77_assets(ctx.actor_address(),187)||ctx.character().joint_position(55).is_none()))||
    (m==54&&(!runtime::class77_assets(ctx.actor_address(),191)||!volcano_shell::assets(ctx,191)))||
    (m==15&&![35,37].into_iter().all(|k|runtime::class77_assets(ctx.actor_address(),k))))
}
// Keep the failed ticket visible as status 91. On the formal host
// spend a whole neutral flight cycle before the next normal selection.
fn unbound(s:&mut State,ctx:&mut MonsterContext<'_>)->Option<()>{
 if cfg!(feature="formal-original-deck"){
   return select(s,ctx,Leg::Unbound,11).then_some(())
 }
 s.step=Leg::Unbound;Some(())
}
fn combat(s:&mut State,ctx:&mut MonsterContext<'_>,at:[f32;3])->Option<()> {
 if cfg!(feature="formal-original-deck") {
   match unsafe{rd::<u8>(s.status+442)}{
    0=>return begin_retakeoff(s,ctx,runtime::source_final_ground_takeoff(s.original_level)?,true).then_some(()),
    1=>{},
    _=>return None,
   }
 }
 let h=target_hunter(*s,ctx,at,false)?;
 let [dx,dz]=[h[0]-at[0],h[2]-at[2]];
 let (m,b,r)=runtime::source_final_choice(dx*dx+dz*dz,s.original_level)?;
 s.roll=[m,b,r];
 forge::log::prelude::info!("T156 R47 volcano choice macro={} band={} roll={}",m,b,r);
 // Do not substitute an offensive leaf when the weighted result has
 // no proven route on this exact private bank.
 let k=if let Some(clip)=runtime::source_air_slot(m).and_then(runtime::source_shared_air_clip){clip}
 else if m==30 {if s.storm_armed{134}else{48}}
 else if let Some(clip)=crate::action_batch::volcano_macros(m.into()){clip}
 else{return unbound(s,ctx)};
 if !combat_assets(ctx,m,k,false){return unbound(s,ctx)}
 // Original 3:72/3:60 and direct 3:70 begin without the common
 // 20-degree wait: preserve preexisting directional context of the draw.
 if matches!(m,45|46|48|49|50|53|54){
   return (ctx.set_flying(true)&&enter_selected(s,ctx,k,at)).then_some(())
 }
 let face=runtime::heading(dx,dz);
 if m==51 {
   // 1085EA00 mode3 / 118142CC chooses the pose towards hunter minus 90°.
   if !ctx.set_flying(true){return None}
   let t=Turn::new(face.wrapping_sub(0x4000),ctx.yaw(),1.5,0);
   return select(s,ctx,Leg::CombatTurn(t,k),t.clip).then_some(())
 }
 if m==38 {
   // Original 2:11 config invokes 1085E930 and adds 0x8000 to
   // the selected hunter angle. It does not use the 20-degree skip.
   let t=Turn::new(face.wrapping_add(0x8000),ctx.yaw(),1.,0);
   return select(s,ctx,Leg::ReverseTurn(t),t.clip).then_some(())
 }
 let diff=i32::from(face.wrapping_sub(ctx.yaw())as i16).unsigned_abs();
 if diff>=3641 {
   let t=Turn::new(face,ctx.yaw(),1.,0);select(s,ctx,Leg::CombatTurn(t,k),t.clip);
 }else if !enter_selected(s,ctx,k,at){return None}
 Some(())
}
fn steer(s:&mut State,ctx:&mut MonsterContext<'_>,at:[f32;3],now:f32,old:f32,dt:f32,
         ranges:&[(f32,f32)],step:u16,yaw_offset:u16)->Option<()>{
 if now<=old{return Some(())}
 let inside=ranges.iter().map(|&(a,b)|(now.min(b)-old.max(a)).max(0.)).sum::<f32>();
 s.steer_ticks+=0.5*dt*inside/(now-old);
 let ticks=libm::floorf(s.steer_ticks);if ticks<=0.{return Some(())}
 s.steer_ticks-=ticks;
 let h=target_hunter(*s,ctx,at,false)?;
 let want=runtime::heading(h[0]-at[0],h[2]-at[2]).wrapping_add(yaw_offset);
 let yaw=ctx.yaw();let left=want.wrapping_sub(yaw)as i16;
 let limit=(f32::from(step)*ticks).min(32767.)as i16;
 ctx.set_yaw(Angle::from_units(yaw.wrapping_add_signed(left.clamp(-limit,limit))));
 Some(())
}
fn ground(s:&State,ctx:&mut MonsterContext<'_>)->bool{
 (unsafe{rd::<u8>(s.status+442)})==0||ctx.check_landing(0.)&&ctx.set_flying(false)
}
fn update(s:&mut State,ctx:&mut MonsterContext<'_>,action:ActionId)->Option<()>{
 if !crate::native::same_driver(action,s.deck.map_or(NEUTRAL,|d|d.action))||s.clip!=ctx.character().packed_motion(){return None}
 let c=ctx.character();let q=c.motion_frame();let dt=c.scene_frames();
 if !q.frame.is_finite()||!q.next.is_finite()||!dt.is_finite(){return None}
 if dt<=0.{return Some(())}
 let frame=q.frame;
 #[cfg(feature="formal-original-deck")]
 // An original stationary impact root may expire without contact. Clear the
 // stale local handle only after both actual native readers and its registry
 // agree it retired. All consumed source marker state remains intact.
 if s.world_hit!=0&&crate::stationary_world_network::approved_stationary_retired(ctx,s.world_hit){s.world_hit=0;}
 let counted=crate::action_batch::counted_loop(s.clip);
 let wrap=frame<s.frame&&(matches!(s.clip,106|166)&&q.restart==0.||
    s.clip==175&&q.restart==56.&&frame>=56.||
    counted.is_some_and(|(restart,_,_)|q.restart==f32::from(restart)&&frame>=f32::from(restart)));
 if wrap&&counted.is_some(){s.loops=s.loops.saturating_add(1);}
 let counted_next=counted.filter(|&(_,limit,_)|wrap&&s.loops>=limit).map(|(_,_,next)|next);
 if frame<s.frame&&!wrap{return None}
 let advanced=frame>s.frame||wrap;
 let ended=q.ended&&q.next==frame&&unsafe{rd::<u8>(ctx.actor_address()+0x4b8)}&4!=0;
 let mut at=ctx.simulation_position();
 if !at.into_iter().all(f32::is_finite){return None}
 let source_motion=matches!(s.step,Leg::Combat(53|175|176|179|182..=189));
 if source_motion&&advanced{
  // Only these high routes strip the native root marker and own the
  // exact source carrier once. Per-motion transformations keep yaw live.
  let root=midphase_core::volcano_root(s.clip,s.frame,frame,wrap)?;
  let scale=ctx.character().scale()[0];
  if !scale.is_finite()||scale<=0.{return None}
  if s.clip==175{s.forward-=root[2]*scale;}
  at=world_offset(at,Angle::from_units(ctx.yaw()),root.map(|v|v*scale));
 }
 let delta=if matches!(s.step,Leg::Start48|Leg::Return|Leg::Unbound|Leg::Selector|Leg::Combat(_)|Leg::Retakeoff){[0.;3]}else{
   midphase_core::source_local_delta(s.clip,s.frame,frame,wrap)?
 };
 if advanced&&!matches!(s.step,Leg::Start48|Leg::Return|Leg::Unbound|Leg::Selector|Leg::Combat(_)|Leg::Retakeoff){
  at=world_offset(at,Angle::from_units(ctx.yaw()),delta);
 }
 match s.step{
  Leg::Entry48|Leg::Cruise48|Leg::End48 if s.deck.is_some()=>{
    if advanced&&landing::in_box(at){at[1]=(at[1]-10.*dt).max(landing::floor(ctx,at)?);}
  }
  Leg::Turn48(_)|Leg::Entry48|Leg::Cruise48|Leg::End48|Leg::Next49=>at=cap(at,6358.),
  Leg::Entry50|Leg::Cruise50|Leg::End50=>{
    if origin_radius(at)<4358.{s.inside_inner=true}
    at=cap(at,if s.inside_inner{4358.}else{6358.});
  }
  Leg::Combat(139)=>{
   let y=landing::floor(ctx,at)?;
   // Frontier 3:33 frame interval [176,186) uses the vertical
   // velocity sampled once on entry; the true floor clamps each tick.
   let overlap=(frame.min(186.)-s.frame.max(176.)).max(0.);
   at[1]=(at[1]+s.drop_rate*overlap).max(y);
  }
  Leg::Combat(140)=>{}
  Leg::Retakeoff=>{
   at=midphase_core::recorded_151_root(s.takeoff_origin,s.takeoff_yaw,frame,ended&&frame==134.)?;
   if !s.lifted&&frame>=74. {
     if !ctx.set_flying(true){return None}
     s.lifted=true;
   }
  }
  Leg::Arrival|Leg::Return|Leg::Unbound|Leg::Combat(_)|Leg::CombatTurn(_,_)|Leg::ReverseTurn(_)=>{
   // 10D0DDD0 true map floor, 10 original units downward each logic tick,
   // clamped to actual geometry; no fixed hunter height or forged ground.
   if s.deck.is_some(){
     if landing::in_box(at)&&advanced{at[1]=(at[1]-10.*dt).max(landing::floor(ctx,at)?);}
   }else{
     if let Some(y)=landing::floor(ctx,at){at[1]=(at[1]-10.*dt).max(y);}
     if !matches!(s.step,Leg::Arrival)&&!source_motion{at=cap(at,3858.)}
   }
  }
  _=>{},
 }
 let previous=s.frame;ctx.set_motion_position(at);s.frame=frame;
 if wrap{s.voice_until=frame;}
 // Both counted source loops leave only on the actual final wrap.
 // Don't play a stale cue from the retiring clip at the new start.
 if s.deck.is_none()&&counted_next.is_none(){
   crate::volcano_voice::tick(ctx,s.clip,&q,&mut s.voice_until);
 }
 s.contact.sample(ctx,s.clip,frame,q.next,dt);
 if let Some(id)=s.id {
  let extent=match s.step{
   Leg::Turn49(_)|Leg::Next50=>1400.,
   Leg::Entry50|Leg::Cruise50|Leg::End50|Leg::NextReturn=>2200.,
   _=>0.,
  };
  if extent>0.&&let Some(h)=crate::native::selected_hunter(ctx){crate::flight_fx::burst(ctx,id.lease,h,at,extent,&mut s.fx_rng);}
 }
 match s.step{
  Leg::Arrival if ended&&frame==330.=>{select(s,ctx,Leg::Start48,11);}
  Leg::Start48=>{let p=ring_target(s.seed);if !begin_turn(s,ctx,p,false){return None}}
  Leg::Turn48(mut t)|Leg::Turn49(mut t)=>{
   let second=matches!(s.step,Leg::Turn49(_));
   let change=t.step(ctx.yaw(),frame,ended);
   s.step=if second{Leg::Turn49(t)}else{Leg::Turn48(t)};
   match change{
    Delta::Wait=>{},
    Delta::Facing(y)=>ctx.set_yaw(Angle::from_units(y)),
    Delta::Play(k)=>{select(s,ctx,s.step,k);},
    Delta::Complete=>if second{s.step=Leg::Next50}else{select(s,ctx,Leg::Entry48,105);},
    Delta::Reject=>return None,
   }
  }
  Leg::Entry48=>{
   // HD 10D10B3E switches to 106 on terminal. Only the st344
   // patrol subtracts 105's carrier from the remaining distance.
   if s.deck.is_none()&&advanced{s.forward-=delta[2]}
   if ended&&frame==106.{select(s,ctx,Leg::Cruise48,106);}
  }
  Leg::Cruise48=>{
   // 3:17 mode 1, live solo hunter, CA0=0. 10D22104 arms C8D,
   // 10D10B76 steers by 0x40 and 10D10BA9 loops only while C94>0.
   if s.deck.is_some()&&advanced{
     let old=if wrap{previous-60.}else{previous};
     steer(s,ctx,at,frame,old,dt,&[(-60.,60.)],0x40,0)?;
   }
   if advanced{s.forward-=delta[2]}
   if s.forward<0.||s.deck.is_some()&&s.forward==0.{select(s,ctx,Leg::End48,107);}
  }
  Leg::End48 if ended&&frame==252.=>{
     if s.deck.is_some(){select(s,ctx,Leg::Return,11);}else{s.step=Leg::Next49}
  }
  Leg::Next49=>{
   let target=target_hunter(*s,ctx,at,true)?;if !begin_turn(s,ctx,target,true){return None}
   s.storm_armed=true; // 10D21D90 case 3:49 writes the original nonzero flag.
  }
  Leg::Next50=>{
   let h=target_hunter(*s,ctx,at,false)?;
   s.forward=libm::hypotf(h[0]-at[0],h[2]-at[2]);
   s.inside_inner=false;select(s,ctx,Leg::Entry50,165);
  }
  Leg::Entry50=>{
   if advanced{s.forward-=delta[2]}
   if ended&&frame==58.{select(s,ctx,Leg::Cruise50,166);}
  }
  Leg::Cruise50=>{
   if advanced{s.forward-=delta[2]}
   if s.forward<0.{select(s,ctx,Leg::End50,171);}
  }
  Leg::End50=>{
   if advanced&&(40. ..80.).contains(&frame){ctx.set_yaw(Angle::from_units(ctx.yaw().wrapping_add(0x666)))}
   if ended&&frame==160.{s.step=Leg::NextReturn}
  }
  Leg::NextReturn=>{select(s,ctx,Leg::Return,11);}
  Leg::Return|Leg::Unbound if ended&&frame==294.=>s.step=Leg::Selector,
  Leg::Selector=>combat(s,ctx,at)?,
  Leg::CombatTurn(mut t,k)=>{
   let cue=t.step(ctx.yaw(),frame,ended);s.step=Leg::CombatTurn(t,k);
   match cue{
    Delta::Facing(y)=>ctx.set_yaw(Angle::from_units(y)),
    Delta::Play(c)=>{select(s,ctx,s.step,c);},
    Delta::Complete=>{if !enter_selected(s,ctx,k,at){return None}},
    Delta::Reject=>return None,
    Delta::Wait=>{},
   }
  }
  Leg::ReverseTurn(mut t)=>{
   let cue=t.step(ctx.yaw(),frame,ended);s.step=Leg::ReverseTurn(t);
   match cue{
    Delta::Facing(y)=>ctx.set_yaw(Angle::from_units(y)),
    Delta::Play(k)=>{select(s,ctx,s.step,k);},
    Delta::Complete=>{if !enter_selected(s,ctx,142,at){return None}},
    Delta::Reject=>return None,
    Delta::Wait=>{},
   }
  }
  Leg::Combat(k)=>{
   let (frames,keys)=runtime::class77_pattern(k)?;
   if let Some(slot)=runtime::source_air_slot(s.roll[0]){
     let sample=target_hunter(*s,ctx,at,false);
     runtime::source_air_facing(ctx,slot,k,s.authored_yaw,frame,previous,dt,&mut s.steer_ticks,
         || sample)?;
   }
   if k==175{
    steer(s,ctx,at,frame,previous,dt,&[(0.,188.)],0x80,0)?;
    // Source 10D13903 uses real forward carrier delta, never clip end.
    if s.forward<=0.{select(s,ctx,Leg::Combat(176),176);return Some(())}
   }
   if k==176 {
    if s.deck.is_none()&&pulse(s,2,frame,q.next,160.){
      // Original st344-only, scene PAC 0x42f:7 at 10D201BB,
      // zero rotation and unit scale. This does not set storm or HP.
      crate::volcano_fx::storm_46(at);
    }
    if pulse(s,0,frame,q.next,170.){
      // 10D20164: st343 uses 85; only 94 arms the st344 storm.
      if s.deck.is_none(){s.storm_armed=true;}
      let spawn=if s.deck.is_some(){crate::stationary_world_network::spawn_body}else{crate::stationary_world_network::spawn};
      s.world_hit=spawn(ctx,&WorldAttack{row:if s.deck.is_some(){62}else{33},yaw:0,position:at,scale:5.,delay:0.,
            elapsed:(q.next-170.)/(q.next-frame)*dt,damage_flags:0}).unwrap_or(0);
    }
    if pulse(s,1,frame,q.next,300.)&&!ground(s,ctx){return None}
   }
   if k==179 {
    steer(s,ctx,at,frame,previous,dt,&[(370.,400.)],0x71c,0)?;
    if pulse(s,0,frame,q.next,460.)&&!ground(s,ctx){return None}
   }
   if k==183 {
    if frame==0.&&!ctx.set_flying(true){return None}
    steer(s,ctx,at,frame,previous,dt,&[(0.,30.)],0x71c,0)?;
   }
   if k==184 {
    steer(s,ctx,at,frame,previous,dt,&[(4.,34.),(200.,230.)],0x38e,0)?;
    for (i,mark,new_mode) in [(0,76.,false),(1,82.,false),(2,144.,true),(3,250.,false),(4,258.,false)]{
     if !pulse(s,i,frame,q.next,mark){continue}
     if i==1||i==4 {
      if s.world_hit!=0{crate::ds_sdk::world::cancel_world_attack(ctx,s.world_hit);}
      // Original 112F7330 passes scale 15 and Class77 row88 keeps it
      // (112F7593 sets flags, unlike Class77 81 initializer's rescale).
      s.world_hit=crate::stationary_world_network::spawn(ctx,&WorldAttack{row:34,yaw:0,position:at,scale:15.,delay:0.,
                elapsed:(q.next-mark)/(q.next-frame)*dt,damage_flags:0}).unwrap_or(0);
     }else if new_mode{if !ctx.set_flying(true){return None}}
     else if !ground(s,ctx){return None}
    }
   }
   if k==185&&pulse(s,0,frame,q.next,66.)&&!ctx.set_flying(true){return None}
   if let Some(next)=counted_next{
    // Retain one actual loop owner, and require native acceptance of the
    // exact next clip. No elapsed timer or pose polling substitutes a wrap.
    return select(s,ctx,Leg::Combat(next),next).then_some(())
   }
   if k==186{steer(s,ctx,at,frame,previous,dt,&[(296.,414.)],0xb6,0xc000)?;}
   if k==173&&q.next>frame {
    if frame<=190.&&q.next>190.&&unsafe{rd::<u8>(s.status+442)}==1{
     if !ctx.check_landing(0.)||!ctx.set_flying(false){return None}
    }
    if pulse(s,0,frame,q.next,304.){
     volcano_shell::original_274(ctx,s.deck.map(|d|d.lease).or_else(||s.id.map(|id|id.lease))?,(q.next-304.)/(q.next-frame)*dt);
    }
   }
   if k==174&&q.next>frame&&frame<=64.&&q.next>64.&&!ctx.set_flying(true){return None}
   if matches!(k,186|190|191){s.volley.update(ctx,k,frame,q.next,dt,s.id.map(|id|id.lease).or_else(||s.deck.map(|d|d.lease)).unwrap_or(0));}
   if k==178&&q.next>frame {
    let elapsed=|mark:f32|(q.next-mark)/(q.next-frame)*dt;
    let lease=s.id?.lease;
    if frame<=70.&&q.next>70.&&unsafe{rd::<u8>(s.status+442)}==1{
     if !ctx.check_landing(0.)||!ctx.set_flying(false){return None}
    }
    if pulse(s,0,frame,q.next,248.){volcano_shell::rise_277(ctx,lease,elapsed(248.));}
    // Original 10D1BEB0: independent [frame,local X,Y,Z] entries.
    // World Y is actual actor Y plus 3000, never six fake floor hits.
    for (i,(mark,offset)) in [(300.,[0.,3000.,500.]),(308.,[1550.,3000.,-400.]),
         (316.,[-1500.,3000.,2000.]),(324.,[2300.,3000.,500.]),
         (332.,[-1900.,3000.,-1600.]),(336.,[0.,3000.,-2300.])].into_iter().enumerate(){
      if pulse(s,i+1,frame,q.next,mark){
        let p=world_offset(at,Angle::from_units(ctx.yaw()),offset);
        volcano_shell::fall_278(ctx,lease,p,elapsed(mark));
      }
    }
    if frame<=600.&&q.next>600.&&!ctx.set_flying(true){return None}
   }
   if k==191&&q.next>frame{
    if frame<=530.&&q.next>530.&&unsafe{rd::<u8>(s.status+442)}==1{
     if !ctx.check_landing(0.)||!ctx.set_flying(false){return None}
    }
    if frame<=772.&&q.next>772.&&!ctx.set_flying(true){return None}
   }
   if k==135{s.beam.update(ctx,frame,q.next,dt);}
   if k==177&&q.next>frame {
    let lease=s.id?.lease;
    // Original 11814460, seven world snapshots rotated about the same
    // actor. Source Y is actual owner Y at birth; do not forge floor.
    for (i,(mark,offset)) in [
      (130.,[0.,0.,0.]),(190.,[300.,0.,1700.]),(210.,[-1000.,0.,0.]),
      (260.,[1000.,0.,0.]),(368.,[0.,0.,0.]),(390.,[500.,0.,-1000.]),(420.,[-1200.,0.,500.])
    ].into_iter().enumerate(){
      if pulse(s,i,frame,q.next,mark) {
        let p=world_offset(at,Angle::from_units(ctx.yaw()),offset);
        volcano_shell::anchored_276(ctx,lease,p,(q.next-mark)/(q.next-frame)*dt);
      }
    }
    if frame<=482.&&q.next>482.&&unsafe{rd::<u8>(s.status+442)}==1 {
      if !ctx.check_landing(0.)||!ctx.set_flying(false){return None}
    }
   }
   if k==131&&q.next>frame {
    let lease=s.deck.map(|d|d.lease).or_else(||s.id.map(|id|id.lease))?;
    for mark in [230.,236.,240.,270.,280.,290.,370.,390.,400.] {
      if frame<=mark&&q.next>mark {
        volcano_shell::radial(ctx,lease,(q.next-mark)/(q.next-frame)*dt);
      }
    }
   }
   if matches!(k,134|136|191)&&q.next>frame {
    // 10D1C120 for M191 uses the same 15/23/27 radial Class5B26 allocator
    // each genuine original logic update over [538,560), no RNG shortcut.
    let (begin,end)=match k{134=>(300.,470.),191=>(538.,560.),_=>(238.,250.)};
    let inside=(q.next.min(end)-frame.max(begin)).max(0.);
    if inside>0.{
     // Original counters take elapsed source logic, not per-callback
     // poll count. Birth is equivalent to counting the first in-range tick.
     if s.emitter_ticks==0&&s.emit_carry==0.{s.emit_carry=1.;}
     s.emit_carry+=0.5*dt*(inside/(q.next-frame));
     while s.emit_carry>=1.&&!(q.next>=end&&(s.emit_carry-1.).abs()<=f32::EPSILON) {
      s.emit_carry-=1.;
      let lease=s.id?.lease;let elapsed=(s.emit_carry*2.).min(dt);
      if k==134 {
       if s.emitter_ticks%2==0{volcano_shell::storm(ctx,lease,&mut s.storm_rng,elapsed);}
      }else{volcano_shell::fan(ctx,lease,elapsed);}
      s.emitter_ticks=s.emitter_ticks.saturating_add(1);
     }
    }
   }
   if !s.contact.attack(ctx,k,keys,frame,q.next,dt){return None}
   if k==139&&!s.impact_attempted&&frame<=188.&&q.next>188. {
     s.impact_attempted=true;
     let floor=landing::floor(ctx,at)?;
     let elapsed=(q.next-188.)/(q.next-frame)*dt;
     // PC 112F7330 initially passes 1.0; row81 initializer 112F75C9
     // sets the final scale to 16. Only this exact floor sphere owns damage.
     let origin=[at[0],floor,at[2]];
     let spawn=if s.deck.is_some(){crate::stationary_world_network::spawn_body}else{crate::stationary_world_network::spawn};
     s.world_hit=spawn(ctx,&WorldAttack{row:if s.deck.is_some(){61}else{17},yaw:0,
         position:origin,scale:16.,delay:0.,elapsed,damage_flags:0}).unwrap_or(0);
     // Only the 10D1FB86 volcano scene FX uses this terrain-height origin;
     // unlike the parent collision, a visual failure does not affect AI.
     if s.deck.is_none(){crate::volcano_fx::impact_35(origin);}
   }
   let natural=ended&&frame==(frames-1)as f32;
   // M188 must not skip count through an unexpected terminal/nonloop sample.
   // An actual tenth wrap queues M189 above; M189's true terminal uses the
   // existing source 2:2 flight return path (M11) below.
   if k==188&&natural{return None}
   if let Some(next)=runtime::source_air_slot(s.roll[0])
       .and_then(|slot|runtime::source_air_next(slot,k,frame,q.next,natural)){
     select(s,ctx,Leg::Combat(next),next);
   }else if natural{
     if k==173 {
       select(s,ctx,Leg::Combat(174),174);
     }else if k==46 {
       select(s,ctx,Leg::Combat(191),191);
     }else if k==179 {
       select(s,ctx,Leg::Combat(182),182);
     }else if k==182 {
       // Original abort/crash route is already excluded by live native action guard.
       if !ctx.set_flying(true){return None}
       select(s,ctx,Leg::Combat(183),183);
     }else if s.roll[0]==50&&matches!(k,53|184){
       let next=if k==53{184}else{185};select(s,ctx,Leg::Combat(next),next);
     }else if matches!(k,139|176|177) {
       // Original post-impact 3:33 -> 1:11 / M151, not first 2:2.
       // GU BC8B0 owns the ground/flying collision mode.
       if !begin_retakeoff(s,ctx,151,false){return None}
     }else{select(s,ctx,Leg::Return,11);}

   }
  }
  Leg::Retakeoff if ended&&frame==134.&&s.lifted=>{select(s,ctx,Leg::Return,11);}
  _=>{},
 }
 Some(())
}
#[cfg(feature="formal-original-deck")]
pub(super) fn pause_for_camp(ctx:&mut MonsterContext<'_>,lease:u32){
 let mut s=STATE.with(|s|*s);
 if !s.id.is_some_and(|id|id.actor==ctx.actor_address()&&id.lease==lease){return}
 close(&mut s,ctx);volcano_shell::clear(ctx,lease);
 if !matches!(s.step,Leg::Dormant|Leg::Interrupted){s.step=Leg::CampReturn;}
 save(s);
}

#[cfg(feature="formal-original-deck")]
#[inline(never)]
pub(super) fn return_checkpoint(ctx:&MonsterContext<'_>,lease:u32)->Option<crate::volcano_checkpoint::Resume>{
 let s=STATE.with(|s|*s);let id=handoff::owned_audit_scope(ctx.actor_address())?;let q=ctx.character().motion_frame();
 if s.id!=Some(id)||id.phase!=3||id.lease!=lease||s.deck.is_some()||ctx.character().packed_motion()!=s.clip||s.frame!=q.frame||q.blend>0.||!q.blend.is_finite()||
    !crate::native::same_driver(ctx.current_action(),NEUTRAL)||s.world_hit!=0||
    !crate::projectile::checkpoint_idle()||!volcano_shell::checkpoint_idle()||!crate::terrain_column::checkpoint_idle()||!crate::world_special::checkpoint_idle()||
    !crate::world_child_fx::checkpoint_idle()||!crate::original_motion_fx::checkpoint_idle()||!crate::volcano_fx::checkpoint_idle()||
    !crate::stationary_world_network::checkpoint_idle()||!crate::primary_contact_network::checkpoint_idle(){return None}
 let (leg,k,t)=match s.step{
  Leg::Return=>(0,0,[0;4]),Leg::Unbound=>(1,0,[0;4]),Leg::Selector=>(2,0,[0;4]),Leg::Arrival=>(3,0,[0;4]),
  Leg::Start48=>(4,0,[0;4]),Leg::Turn48(t)=>(5,0,t.volcano_checkpoint()?),Leg::Entry48=>(6,0,[0;4]),Leg::Cruise48=>(7,0,[0;4]),
  Leg::End48=>(8,0,[0;4]),Leg::Next49=>(9,0,[0;4]),Leg::Turn49(t)=>(10,0,t.volcano_checkpoint()?),Leg::Next50=>(11,0,[0;4]),
  Leg::Entry50=>(12,0,[0;4]),Leg::Cruise50=>(13,0,[0;4]),Leg::End50=>(14,0,[0;4]),Leg::NextReturn=>(15,0,[0;4]),
  Leg::CombatTurn(t,k)=>(16,k,t.volcano_checkpoint()?),Leg::ReverseTurn(t)=>(17,0,t.volcano_checkpoint()?),
  // Actual beam/breath state has its own active episode and cannot be
  // inferred from this source movement state, even if the handle retired.
  Leg::Combat(k) if !matches!(k,135|186|190|191)=>(18,k,[0;4]),Leg::Retakeoff=>(19,0,[0;4]),_=>return None
 };
 if s.status==0||s.status!=unsafe{rd::<u32>(ctx.actor_address()+0x1428)}||s.bank!=unsafe{rd::<u32>(ctx.actor_address()+0xf04)}{return None}
 let mode=unsafe{rd::<u8>(s.status+442)};if mode>1{return None}
 let contact=s.contact.checkpoint_for(ctx)?;
 let (flight_frames,flight_cursor)=crate::flight_fx::checkpoint(ctx.actor_address(),lease)?;
 let (entry,epoch)=crate::body_network::accepted_entry(ctx)?;let visual=crate::source_visual_clock::checkpoint()?;let(hp,max)=ctx.health();
 let motion_fx=crate::original_motion_fx::checkpoint_for(ctx,lease,2)?;let primary_voice=crate::volcano_voice::formation_checkpoint(ctx,lease)?;
 let mut state=[0u32;18];state[..13].copy_from_slice(&[
    s.forward.to_bits(),u32::from(s.inside_inner)|(u32::from(s.impact_attempted)<<1)|(u32::from(s.lifted)<<2)|(u32::from(s.keys)<<8)|(u32::from(s.loops)<<16)|(u32::from(contact)<<24),
    s.drop_rate.to_bits(),s.takeoff_origin[0].to_bits(),s.takeoff_origin[1].to_bits(),s.takeoff_origin[2].to_bits(),
    u32::from(s.takeoff_yaw)|(u32::from(s.authored_yaw)<<16),s.steer_ticks.to_bits(),u32::from(s.emitter_ticks),s.emit_carry.to_bits(),
    s.storm_rng,u32::from(s.roll[0])|(u32::from(s.roll[1])<<8)|(u32::from(s.roll[2])<<16),u32::from(k)]);
 state[13..17].copy_from_slice(&t);
 Some(crate::volcano_checkpoint::Resume{frame:s.frame,voice:s.voice_until,seed:s.seed,fx:s.fx_rng,visual,level:s.original_level,percent:s.source_body_percent,
 storm:s.storm_armed,leg,mode,clip:s.clip,flight_frames,flight_cursor,hp,max,episode:u32::from(entry)|(u32::from(epoch)<<16),
 state,motion_fx,primary_voice})
}
#[cfg(feature="formal-original-deck")]
#[inline(never)]
pub(super) fn resume_return(ctx:&MonsterContext<'_>,lease:u32,r:crate::volcano_checkpoint::Resume)->bool{
 if !crate::volcano_checkpoint::native_matches(ctx,r)||crate::private_host::extreme_level(ctx.actor_address())!=Some(r.level){return false}
 let Some(id)=handoff::owned_audit_scope(ctx.actor_address())else{return false};if id.phase!=3||id.lease!=lease{return false}
 let st=unsafe{rd::<u32>(ctx.actor_address()+0x1428)};let bank=unsafe{rd::<u32>(ctx.actor_address()+0xf04)};
 if st==0||bank==0||!runtime::volcano_opening_bank(bank){return false}
 let w=r.state;let k=w[12]as u16;let clip=r.clip;
 let turn=||Turn::volcano_restore(w[13..17].try_into().unwrap()).filter(|t|t.clip==clip);
 let step=match r.leg{
  0 if clip==11=>Leg::Return,1 if clip==11=>Leg::Unbound,2 if clip==11=>Leg::Selector,3 if clip==53=>Leg::Arrival,
  4 if clip==11=>Leg::Start48,5=>{let Some(t)=turn()else{return false};Leg::Turn48(t)},6 if clip==105=>Leg::Entry48,
  7 if clip==106=>Leg::Cruise48,8 if clip==107=>Leg::End48,9 if clip==107=>Leg::Next49,
  10=>{let Some(t)=turn()else{return false};Leg::Turn49(t)},11 if matches!(clip,49|50|56)=>Leg::Next50,
  12 if clip==165=>Leg::Entry50,13 if clip==166=>Leg::Cruise50,14 if clip==171=>Leg::End50,15 if clip==171=>Leg::NextReturn,
  16=>{let Some(t)=turn()else{return false};if !runtime::class77_assets(ctx.actor_address(),k)&&k!=48{return false}Leg::CombatTurn(t,k)},
  17=>{let Some(t)=turn()else{return false};Leg::ReverseTurn(t)},18 if clip==k&&!matches!(k,135|186|190|191)&&runtime::class77_pattern(k).is_some()=>Leg::Combat(k),
  19 if clip==151=>Leg::Retakeoff,_=>return false,
 };
 let forward=f32::from_bits(w[0]);let drop_rate=f32::from_bits(w[2]);let origin=[w[3],w[4],w[5]].map(f32::from_bits);let steer=f32::from_bits(w[7]);let carry=f32::from_bits(w[9]);
 if w[1]&0xf8!=0||w[8]>>16!=0||w[11]>>24!=0||w[12]>>16!=0||w[17]!=0||!forward.is_finite()||!drop_rate.is_finite()||!origin.into_iter().all(f32::is_finite)||
    !steer.is_finite()||steer<0.||!carry.is_finite()||carry<0.{return false}
 if !crate::flight_fx::resume_checkpoint(ctx.actor_address(),lease,r.flight_frames,r.flight_cursor)||!crate::original_motion_fx::resume_for(ctx,lease,2,r.motion_fx)||
    !crate::volcano_voice::formation_resume(ctx,lease,r.primary_voice){return false}
 save(State{id:Some(id),status:st,bank,clip,frame:r.frame,step,seed:r.seed,fx_rng:r.fx,original_level:r.level,
 source_body_percent:r.percent,storm_armed:r.storm,voice_until:r.voice,forward,inside_inner:w[1]&1!=0,impact_attempted:w[1]&2!=0,lifted:w[1]&4!=0,
 keys:(w[1]>>8)as u8,loops:(w[1]>>16)as u8,contact:Contact::restore_bits((w[1]>>24)as u8),drop_rate,takeoff_origin:origin,takeoff_yaw:w[6]as u16,
 authored_yaw:(w[6]>>16)as u16,steer_ticks:steer,emitter_ticks:w[8]as u16,emit_carry:carry,storm_rng:w[10],roll:[w[11]as u8,(w[11]>>8)as u8,(w[11]>>16)as u8],..EMPTY});true
}
pub(super) fn tick(ctx:&mut MonsterContext<'_>,action:ActionId,lease:u32){
 let actor=ctx.actor_address();
 let Some(id)=handoff::owned_audit_scope(actor)else{reset(actor);return};
 if id.phase!=3||id.lease!=lease||ctx.character().area()!=2||!ctx.in_active_area()||
    ctx.roster_slot().is_none()||!ctx.locally_owned(){reset(actor);return}
 if !crate::final_live::arrival(ctx,id){return}
 let _=crate::native::select_live_hunter(ctx);
 let mut s=STATE.with(|s|*s);
 if s.id!=Some(id){s=State{id:Some(id),..EMPTY}}
 volcano_shell::scene(ctx,lease);
 let st=unsafe{rd::<u32>(actor+0x1428)};let bank=unsafe{rd::<u32>(actor+0xf04)};
 if st==0||bank==0||crate::native::source_phase(actor,lease,st)!=Some(3){return}
 if matches!(s.step,Leg::Dormant){
   #[cfg(feature="formal-original-deck")]
   let Some(original_level)=crate::private_host::extreme_level(actor)else{return};
   #[cfg(not(feature="formal-original-deck"))]
   let original_level=crate::private_host::extreme_level(actor).unwrap_or(1);
   let Some([seed,fx_rng])=crate::final_live::adopted_residue(actor,lease).or_else(||midphase_live::source_spawn_residue(actor,lease))else{return};
   if action.group>=10||!runtime::volcano_opening_bank(bank){return}
   if !ctx.request_action(NEUTRAL,TransitionMode::Interrupt)||ctx.current_action()!=NEUTRAL||!ctx.set_flying(true){return}
   ctx.set_motion_position(ARRIVAL);ctx.set_yaw(Angle::from_units(0));

   // The GU private host has a fresh entropy seed rather than a live FZ
   // global. Use its already-owned residue once with the exact original
   // 10D2286F recurrence and 100..125 bounded C86 distribution; no extra
   // native draw, no changes to the original AI weights or hunter scaling.
   let mut physical_seed=seed;
   let source_body_percent=100+(midphase_core::selection_step(&mut physical_seed)%26)as u8;
   s=State{status:st,bank,seed,fx_rng,original_level,source_body_percent,..s};
   if select(&mut s,ctx,Leg::Arrival,53){
     #[cfg(feature="formal-original-deck")] crate::collapse_network::revoke_arrived(ctx);
     forge::log::prelude::info!("T156 volcano_start actor={} lease={} hp={}",actor,lease,ctx.health().0);
   }
 }else if cfg!(feature="formal-original-deck")&&s.status==st&&s.bank==bank&&action.group==10&&
    !matches!(s.step,Leg::Interrupted){
   // Native update supplied an accepted damage reaction. Retire only the
   // action-owned contacts; launched projectiles retain their own lease.
   if !matches!(s.step,Leg::RecoveringNative){close(&mut s,ctx);s.step=Leg::RecoveringNative;}
   #[cfg(feature="formal-original-deck")]
   crate::native::finish_flinch(ctx,action);
 }else if matches!(s.step,Leg::RecoveringNative|Leg::CampReturn){
   if s.status!=st||s.bank!=bank{s.step=Leg::Interrupted}
   else if crate::native::same_driver(action,NEUTRAL)&&ctx.current_action()==action{
     match unsafe{rd::<u8>(st+442)} {
       0=>if runtime::source_final_ground_takeoff(s.original_level)
              .is_none_or(|clip|!begin_retakeoff(&mut s,ctx,clip,true)){s.step=Leg::Interrupted},
       1=>{select(&mut s,ctx,Leg::Return,11);},
       _=>{s.step=Leg::Interrupted},
     }
   }
 }else if cfg!(feature="formal-original-deck")&&matches!(s.step,Leg::Interrupted)&&
   s.status==st&&s.bank==bank&&crate::native::same_driver(action,NEUTRAL)&&
   ctx.current_action()==action&&ctx.character().motion_ended()&&ctx.hunters_in_area().iter().any(Option::is_some){
    // Release a spent pose only after the original action has actually ended.
    s.step=Leg::RecoveringNative;
 }else if !cfg!(feature="formal-original-deck")&&s.status==st&&s.bank==bank&&matches!(s.step,Leg::Interrupted)&&
    action==NEUTRAL&&ctx.current_action()==NEUTRAL&&unsafe{rd::<u8>(st+442)}==1{
    select(&mut s,ctx,Leg::Return,11);
 }else if !matches!(s.step,Leg::Interrupted)&&(cfg!(feature="formal-original-deck")||!matches!(s.step,Leg::Unbound))&&
   (s.status!=st||s.bank!=bank||update(&mut s,ctx,action).is_none()){
    forge::log::prelude::info!("T156 R47 volcano interrupted action={}:{} clip={} actual={} frame={}",action.group,action.slot,s.clip,ctx.character().packed_motion(),ctx.character().motion_frame().frame);
    close(&mut s,ctx);s.step=Leg::Interrupted;
 }
 save(s);
}
#[unsafe(no_mangle)]
pub extern "C" fn shantien_volcano_opening_status(abi:u32,actor:u32)->u32{
 if abi!=crate::SESSION_MAGIC||handoff::owned_audit_scope(actor).is_none_or(|x|x.phase!=3){return 0}
 STATE.with(|s|if s.id.is_none_or(|x|x.actor!=actor){0}else{
  let state=match s.step{
  Leg::Dormant=>0,Leg::Arrival=>1,Leg::Start48=>2,
  Leg::Turn48(_)|Leg::Entry48|Leg::Cruise48|Leg::End48|Leg::Next49=>48,
  Leg::Turn49(_)|Leg::Next50=>49,Leg::Entry50|Leg::Cruise50|Leg::End50|Leg::NextReturn=>50,
  Leg::Return=>3,Leg::Selector=>4,Leg::CombatTurn(_,_)|Leg::ReverseTurn(_)=>5,Leg::Combat(_)=>6,Leg::Retakeoff=>7,Leg::Unbound=>91,Leg::Interrupted=>90,Leg::RecoveringNative=>92,Leg::CampReturn=>93
  };
  state|(u32::from(s.roll[0])<<8)|(u32::from(s.roll[1])<<16)|(u32::from(s.roll[2])<<24)
 })
}


// Shared combat legs, separate lifetime. A deck request never acquires an
// arrival lease, enters the volcano selector or uses the st344 radius cap.
#[cfg(feature="formal-original-deck")]
pub(super) struct Deck(State);
#[cfg(feature="formal-original-deck")]
impl Deck{
 pub(super) fn start(ctx:&mut MonsterContext<'_>,status:u32,hunter:u32,lease:u32,m:u8,
     (k,inset,forward):(u16,f32,f32),face:u16,lead:Option<(u8,u8)>)->Option<Self>{
   let actor=ctx.actor_address();
   let bank=unsafe{rd::<u32>(actor+0xf04)};
   let deck=DeckScope{hunter,lease,action:ctx.current_action(),inset,forward};
   let mut s=State{deck:Some(deck),bank,status,roll:[m,0,0],..EMPTY};
   let turn=match (lead,m){
     (Some((2,11)),38)=>Some(face.wrapping_add(0x8000)),
     (Some((2,4)),_)=>Some(face),
     (None,51)=>Some(face.wrapping_sub(0x4000)),
     (None,_)=>None,
     _=>return None
   };
   if !combat_assets(ctx,m,k,true)||!runtime::deck_air_bank(actor,bank,k,turn.is_some()){return None}
   let at=ctx.simulation_position();
   if !at.into_iter().all(f32::is_finite){return None}
   let ok=if let Some(target)=turn{
     let t=Turn::new(target,ctx.yaw(),1.,0);
     select(&mut s,ctx,Leg::CombatTurn(t,k),t.clip)
   }else{enter_selected(&mut s,ctx,k,at)};
   ok.then_some(Self(s))
 }
 // Only source-accepted ordinary combat/turn/return, never arrival or film.
 pub(super) fn ordinary_fx_owns(&self,ctx:&MonsterContext<'_>,lease:u32)->bool{
   self.0.deck.is_some_and(|d|d.lease==lease&&d.action==ctx.current_action())
     &&self.0.status==unsafe{rd::<u32>(ctx.actor_address()+0x1428)}
     &&self.0.bank==unsafe{rd::<u32>(ctx.actor_address()+0xf04)}
     &&self.0.clip==ctx.character().packed_motion()
     &&matches!(self.0.step,Leg::Combat(_)|Leg::CombatTurn(_,_)|Leg::ReverseTurn(_)|Leg::Return)
 }
 // Clean field source: preserve the source branch, actual motion cursor and
 // consumed markers. Live native hit, world shell or beam is not reconstructed.
 #[inline(never)]
 pub(super) fn field_checkpoint(&self,ctx:&MonsterContext<'_>,lease:u32)->Option<[u32;12]>{
   let s=self.0;let d=s.deck?;let q=ctx.character().motion_frame();let rise=matches!(s.step,Leg::Retakeoff);
   if d.lease!=lease||!self.ordinary_fx_owns_relaxed(ctx,lease)||s.frame!=q.frame||
      q.blend>0.||!q.blend.is_finite()||q.ended||s.world_hit!=0||
      s.id.is_some()||s.inside_inner||s.seed!=0||s.fx_rng!=0||s.roll[1..]!=[0,0]||
      s.storm_armed||s.storm_rng!=0||s.original_level!=1||!rise&&(s.takeoff_origin!=[0.;3]||s.takeoff_yaw!=0||s.lifted)||s.emitter_ticks!=0||s.emit_carry!=0.||s.voice_until!=0.&&s.clip!=106||
      s.loops!=0||!crate::volcano_fx::checkpoint_idle()||!crate::original_motion_fx::checkpoint_idle(){return None}
   let (leg,k,turn)=match s.step{
     Leg::CombatTurn(t,k)=>(1,k,t.formation_checkpoint()?),
     Leg::Entry48=>(2,105,[0;3]),Leg::Cruise48=>(3,106,[0;3]),Leg::End48=>(4,107,[0;3]),
     Leg::Combat(k) if matches!(k,130|131|139|142|173|174|175|176|179|182|183)=>(5,k,[0;3]),
     Leg::Retakeoff if matches!(s.roll[0],35|46)&&s.clip==151=>(6,151,s.takeoff_origin.map(f32::to_bits)),
     _=>return None
   };
   let bits=s.contact.checkpoint_for(ctx)?;
   let mode=unsafe{rd::<u8>(s.status+442)};if mode>1{return None}
   let mut w=[0;12];w[0]=u32::from(s.clip)|(u32::from(k)<<16);
   w[1]=leg|(u32::from(mode)<<8)|(u32::from(s.impact_attempted)<<9)|(u32::from(s.keys)<<16)|(u32::from(bits)<<24);
   w[2]=s.forward.to_bits();w[3]=s.drop_rate.to_bits();w[4]=u32::from(s.authored_yaw)|(u32::from(s.source_body_percent)<<16);
   w[5]=s.steer_ticks.to_bits();w[6]=s.voice_until.to_bits();w[7..10].copy_from_slice(&turn);
   let a=d.action;w[10]=u32::from(a.group)|(u32::from(a.slot)<<8);
   if rise{w[11]=u32::from(s.takeoff_yaw)|(u32::from(s.lifted)<<16);}
   Some(w)
 }
 fn ordinary_fx_owns_relaxed(&self,ctx:&MonsterContext<'_>,lease:u32)->bool{
   let s=self.0;s.deck.is_some_and(|d|d.lease==lease&&d.action==ctx.current_action())&&
   s.status!=0&&s.status==unsafe{rd::<u32>(ctx.actor_address()+0x1428)}&&
   s.bank==unsafe{rd::<u32>(ctx.actor_address()+0xf04)}&&s.clip==ctx.character().packed_motion()
 }
 #[inline(never)]
 fn field_terminal_boundary(ctx:&MonsterContext<'_>,code:u32,k:u16,w:&[u32;12])->bool{
   let q=ctx.character().motion_frame();let mode=((w[1]>>8)&1)as u8;let bits=(w[1]>>24)as u8;let keys=(w[1]>>16)as u8;
   if q.frame!=q.end||q.next!=q.frame||!q.frame.is_finite()||q.frame<0.||
    q.ended&&unsafe{rd::<u8>(ctx.actor_address()+0x4b8)}&4==0||
    !crate::stationary_world_network::checkpoint_idle()||!crate::primary_contact_network::checkpoint_idle()||
    !crate::projectile::checkpoint_idle()||!volcano_shell::checkpoint_idle()||!crate::terrain_column::checkpoint_idle()||!crate::world_special::checkpoint_idle(){return false}
   match code{
    2=>k==105&&q.frame==106.&&keys==0&&bits==0,
    4=>k==107&&q.frame==252.&&keys==0&&bits==0,
    6=>k==151&&q.frame==134.&&w[11]>>16==1&&mode==1&&keys==0&&bits==0,
    5=>{
     let Some((frames,events))=runtime::class77_pattern(k)else{return false};
     let mask=((1u16<<events.len())-1)as u8;
     if q.frame!=(frames-1)as f32||bits!=mask||!events.iter().all(|(f,_)|q.frame>=*f){return false}
     match k{
      130|131|142=>keys==0,
      139=>keys==0&&w[1]&0x200!=0,
      173=>keys==1&&mode==0,
      174=>keys==0&&mode==1,
      176=>keys==3&&mode==0,
      179=>keys==1&&mode==0,
      182=>keys==0&&mode==0,
      183=>keys==0&&mode==1,
      _=>false,
     }
    },
    _=>false,
   }
 }
 #[inline(never)]
 pub(super) fn field_restore(ctx:&MonsterContext<'_>,lease:u32,hunter:u32,m:u8,rule:(u16,f32,f32),lead:Option<(u8,u8)>,w:[u32;12])->Option<Self>{
   let actor=ctx.actor_address();let bank=unsafe{rd::<u32>(actor+0xf04)};let status=unsafe{rd::<u32>(actor+0x1428)};
   let clip=w[0]as u16;let k=(w[0]>>16)as u16;let code=w[1]&255;let mode=((w[1]>>8)&1)as u8;
   let q=ctx.character().motion_frame();let a=ctx.current_action();
   if status==0||mode!=unsafe{rd::<u8>(status+442)}||bank==0||ctx.character().packed_motion()!=clip||
      w[10]!=(u32::from(a.group)|(u32::from(a.slot)<<8))||code!=6&&w[11]!=0||w[1]&0xfc00!=0||w[4]>>24!=0||
      !q.frame.is_finite()||q.frame<0.||q.frame>q.end||(q.ended||q.frame==q.end)&&!Self::field_terminal_boundary(ctx,code,k,&w)||!q.blend.is_finite()||q.blend>0.||
      !combat_assets(ctx,m,rule.0,true)||!runtime::deck_air_bank(actor,bank,rule.0,code==1)||
      Contact::owned_serial(actor,status).is_some(){return None}
   let actual_family=match (rule.0,k){(105,105..=107)|(139,139|151)|(142,142)|(173,173|174)|(175,175|176|151)|(130,130)|(131,131)|(179,179|182|183)|(186,186)|(190,190)=>true,_=>false};
   if !actual_family{return None}
   let step=match code {
     1 if rule.0==k&&(matches!(lead,Some((2,4))|Some((2,11)))||m==51&&lead.is_none())=>{
       let turn=Turn::formation_restore(w[7..10].try_into().ok()?)?;if turn.clip!=clip{return None}Leg::CombatTurn(turn,k)
     },
     2 if k==105&&clip==k=>Leg::Entry48,3 if k==106&&clip==k=>Leg::Cruise48,4 if k==107&&clip==k=>Leg::End48,
     5 if clip==k&&matches!(k,130|131|139|142|173|174|175|176|179|182|183)&&runtime::class77_assets(actor,k)=>Leg::Combat(k),
     6 if clip==151&&k==151&&matches!(rule.0,139|175)&&runtime::midphase_pose(bank,151)=>Leg::Retakeoff,
     _=>return None
   };
   if !matches!(code,1|6)&&w[7..10]!=[0;3]{return None}
   let (origin,lift_yaw,lifted)=if code==6{
     let at=[w[7],w[8],w[9]].map(f32::from_bits);let yaw=w[11]as u16;let lifted=w[11]>>16!=0;
     if w[11]>>16>1||lifted!=(q.frame>=74.)||mode!=u8::from(lifted)||ctx.yaw()!=yaw||
       w[1]&0xffff0000!=0||midphase_core::recorded_151_root(at,yaw,q.frame,false)?!=ctx.simulation_position(){return None}
     (at,yaw,lifted)
   }else{([0.;3],0,false)};
   let [forward,drop,steer,voice]=[w[2],w[3],w[5],w[6]].map(f32::from_bits);
   let percent=(w[4]>>16)as u8;if ![forward,drop,steer,voice].into_iter().all(f32::is_finite)||steer<0.||voice<0.||
     (matches!(rule.0,105|175)&&code!=1&&!(100..=125).contains(&percent))||
     (!matches!(rule.0,105|175)||code==1)&&percent!=0{return None}
   let d=DeckScope{hunter,lease,action:a,inset:rule.1,forward:rule.2};
   Some(Self(State{deck:Some(d),status,bank,clip,frame:q.frame,step,forward,drop_rate:drop,
     authored_yaw:w[4]as u16,source_body_percent:percent,steer_ticks:steer,voice_until:voice,
     keys:(w[1]>>16)as u8,contact:Contact::restore_bits((w[1]>>24)as u8),
     impact_attempted:w[1]&0x200!=0,takeoff_origin:origin,takeoff_yaw:lift_yaw,lifted,roll:[m,0,0],..EMPTY}))
 }
 pub(super) fn tick(&mut self,actor:u32)->Option<bool>{
   let mut ctx=unsafe{MonsterContext::from_raw(actor)}?;
   let action=ctx.current_action();
   if unsafe{rd::<u32>(actor+0xf04)}!=self.0.bank{return None}
   update(&mut self.0,&mut ctx,action)?;
   if matches!(self.0.step,Leg::Interrupted){return None}
   Some(matches!(self.0.step,Leg::Return)&&ctx.character().packed_motion()==11)
 }
 pub(super) fn close(&mut self,actor:u32){
   if let Some(mut ctx)=unsafe{MonsterContext::from_raw(actor)}{close(&mut self.0,&mut ctx)}
 }
}


#[cfg(feature="formal-original-deck")]
pub(super) fn primary_voice_reserved(actor:u32,lease:u32,clip:u16)->bool{
 // The actual volcano owner knows when a counted loop is retiring instead
 // of replaying. Never compete with it, including stop/interruption windows.
 STATE.with(|s|s.id.is_some_and(|id|id.actor==actor&&id.lease==lease)
   &&s.deck.is_none()&&s.clip==clip&&!matches!(s.step,Leg::Dormant))
}


#[cfg(feature="formal-original-deck")]
pub(super) fn ordinary_fx_owns(ctx:&MonsterContext<'_>,lease:u32)->bool{
 let actor=ctx.actor_address();STATE.with(|s|s.id.is_some_and(|id|id.actor==actor&&id.lease==lease)
   &&s.deck.is_none()&&s.status==unsafe{rd::<u32>(actor+0x1428)}
   &&s.bank==unsafe{rd::<u32>(actor+0xf04)}&&s.clip==ctx.character().packed_motion()
   &&matches!(s.step,Leg::Combat(_)|Leg::CombatTurn(_,_)|Leg::ReverseTurn(_)|Leg::Return))
}
