//! Frontier class 62 #233 flight, separate #234 ground impact. Scope: the
//! already-bound native single-player actor. Neither modded motion nor
//! timeline activation can conjure a missing original animation.
use mhgu_sdk::{geometry::Angle,monster::{context::MonsterContext,world::WorldAttack},sync::Shared};
const FLY:u16=6;
const IMPACT:u16=7;
const SOURCE_LIFETIME:u8=49;
#[derive(Clone,Copy)]
struct Shot {id:u32,child:u32,p:[f32;3],v:[f32;3],age:u8,frac:f32,cleanup:f32,ending:u8}
const ZERO:Shot=Shot{id:0,child:0,p:[0.;3],v:[0.;3],age:0,frac:0.,cleanup:0.,ending:0};
struct State{actor:u32,lease:u32,room:u8,shots:[Shot;4]}
const EMPTY:State=State{actor:0,lease:0,room:255,shots:[ZERO;4]};
static S:Shared<State>=Shared::new(EMPTY);

pub(super) fn start(ctx:&mut MonsterContext<'_>,lease:u32,overlap:f32)->bool {
 let c=ctx.character();
 let room=c.area();let actor=ctx.actor_address();
 if !crate::landing::profile_scope(room,lease)||!ctx.locally_owned()||
    !overlap.is_finite()||overlap<0. {return false}
 let Some(origin)=c.joint_position(55) else{return false};
 let yaw=ctx.yaw();let (sy,cy)=Angle::from_units(yaw).sin_cos();
 let (sp,cp)=Angle::from_units(0x2000).sin_cos();
 // Vita 81E5D32C captures pitch=0x2000 and yaw=actor+0, then
 // 81E680FA..131 rotates original (0,0,120) in X then Y.
 let v=[sy*cp*120.,-sp*120.,cy*cp*120.];
 let mut state=S.with(|s|core::mem::replace(s,EMPTY));
 if state.actor==0 {state=State{actor,lease,room,..EMPTY}}
 let used=if (state.actor,state.lease,state.room)==(actor,lease,room) {
   if let Some(s)=state.shots.iter_mut().find(|s|s.id==0&&s.child==0) {
     if let Some(id)=crate::stationary_world_network::moving_spawn(ctx,&WorldAttack{row:FLY,yaw,position:origin,
          scale:1.,delay:0.,elapsed:0.,damage_flags:0}) {
       // A frame event occurring inside this GU step advances only the
       // already-elapsed fraction of that step on the next source clock.
       *s=Shot{id,p:origin,v,frac:overlap*0.5,..ZERO};true
     }else{false}
   }else{false}
 }else{false};
 S.with(|s|*s=state);
 used
}

pub(super) fn scene(ctx:&mut MonsterContext<'_>,lease:u32){
 let d=ctx.character().scene_frames();if !d.is_finite()||d<=0.{return}
 let mut state=S.with(|s|core::mem::replace(s,EMPTY));
 if state.actor==0{return}
 if (state.actor,state.lease,state.room)!=(ctx.actor_address(),lease,ctx.character().area()){
   // The runtime retires owner contacts on area exit even if the actor
   // object already changed. Only cancel handles for this same owner.
   if state.actor==ctx.actor_address(){for s in state.shots{cancel(ctx,s);}}
   return
 }
 for s in &mut state.shots {
   if s.id==0&&s.child==0{continue}
   if s.child!=0 {
      // Native child HDE clocks the actual hit for 6 GU samples; ownership
      // persists until the final submitted collision pass has returned.
      s.cleanup-=d;if s.cleanup<=0.{cancel(ctx,*s);*s=ZERO}
      continue
   }
   // Original 81E65444 case3 enters the 233 recoil/release branch, which
   // does not create 234. GU's completed contact receipt is native-owned.
   if crate::stationary_world_network::moving_hit(ctx,s.id) {
      cancel(ctx,*s);*s=ZERO;continue
   }
   if s.ending==2 {cancel(ctx,*s);*s=ZERO;continue}
   s.frac+=d*0.5;
   while s.frac>=1.{
      s.frac-=1.;
      if s.ending==1{
        // 81E65444 inserts #234 on the terrain step; its initializer runs
        // next source traversal. Don't reuse the projectile's native serial.
        crate::stationary_world_network::moving_close(ctx,s.id);s.id=0;
        s.child=crate::stationary_world_network::spawn(ctx,&WorldAttack{row:IMPACT,yaw:0,position:s.p,
            scale:1.,delay:0.,elapsed:0.,damage_flags:0}).unwrap_or(0);
        s.cleanup=6.+d;break
      }
      // 8183EBFE integrates one source tick, velocity then position.
      // 81E68138/82774564[233] loads zero vertical acceleration; an
      // unrelated #233 float in the nearby table is not this input.
      let mut end=core::array::from_fn(|k|s.p[k]+s.v[k]);
      // Original copies old center to +44 before integration, then 65E96
      // queries floor there. It uses the result at the updated X/Z child
      // spawn. No support is not a fallback plane at Y=0.
      if let Some(y)=crate::landing::floor(ctx,s.p) {
        if end[1]<=y {end[1]=y;s.ending=1;}
      }
      if !crate::stationary_world_network::moving_segment(ctx,s.id,s.p,end,f32::from(s.age),f32::from(SOURCE_LIFETIME)){cancel(ctx,*s);*s=ZERO;break}
      s.p=end;s.age+=1;
      if s.ending==1 {break}
      if s.age>=SOURCE_LIFETIME {s.ending=2;break}
   }
 }
 S.with(|s|*s=state)
}

fn cancel(ctx:&MonsterContext<'_>,s:Shot){
 if s.id!=0{crate::stationary_world_network::moving_close(ctx,s.id);}
 if s.child!=0{crate::ds_sdk::world::cancel_world_attack(ctx,s.child);}
}
pub(super) fn clear(ctx:&MonsterContext<'_>,lease:u32){
 let state=S.with(|s|if (s.actor,s.lease)==(ctx.actor_address(),lease){core::mem::replace(s,EMPTY)}else{EMPTY});
 for s in state.shots{cancel(ctx,s);}
}
pub(super) fn clear_owner(actor:u32,lease:u32){
 if let Some(ctx)=unsafe{MonsterContext::from_raw(actor)} {clear(&ctx,lease);}
 else {S.with(|s|if (s.actor,s.lease)==(actor,lease){*s=EMPTY});}
}


#[cfg(feature="formal-original-deck")]
pub(super) fn checkpoint_idle()->bool{S.with(|s|s.shots.iter().all(|q|q.id==0&&q.child==0))}
