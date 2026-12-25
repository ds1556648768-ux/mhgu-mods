//! The isolated deck and st344 actor's independently-authored FZ world-contact families.
//! Neither the body attack channel nor other weapon/monster contacts own them.
use mhgu_sdk::{geometry::Angle,monster::{context::MonsterContext,world::WorldAttack},sync::Shared};
use crate::{landing,runtime,volcano_fx};
#[derive(Clone,Copy)]
enum Family {Storm,Fan,Radial,VolcanoDrop,SkyRise,SkyFall}
impl Family{
 fn rows(self)->(u16,u16){match self{Self::Storm=>(22,23),Self::Fan=>(24,25),Self::Radial=>(26,27),Self::VolcanoDrop=>(38,39),Self::SkyRise=>(40,0),Self::SkyFall=>(41,0)}}
 fn speed(self)->f32{match self{Self::Storm=>120.,Self::Fan=>200.,Self::Radial=>180.,Self::VolcanoDrop=>0.,Self::SkyRise=>240.,Self::SkyFall=>140.}}
 fn lifetime(self)->u8{match self{Self::Storm=>49,Self::Fan=>15,Self::Radial=>49,Self::VolcanoDrop=>98,Self::SkyRise=>30,Self::SkyFall=>127}}
 fn child_scale(self)->f32{match self{Self::Radial=>6.,Self::VolcanoDrop=>1.,_=>3.5}}
 fn child_duration(self)->f32{match self{Self::Storm=>10.,Self::Fan=>4.,Self::Radial=>6.,Self::VolcanoDrop=>20.,Self::SkyRise|Self::SkyFall=>0.}}
}
#[derive(Clone,Copy)]
struct Shot {
 native:u32,p:[f32;3],v:[f32;3],family:Family,age:u8,carry:f32,
 ended:u8,child:bool,cleanup:f32,fx:u32,cue:u8,
}
const EMPTY_SHOT:Shot=Shot{native:0,p:[0.;3],v:[0.;3],family:Family::Storm,age:0,carry:0.,ended:0,child:false,cleanup:0.,fx:0,cue:0};
#[derive(Clone,Copy)]
struct Wind{point:[f32;3],age:u8,carry:f32}
const NO_WIND:Wind=Wind{point:[0.;3],age:31,carry:0.};
struct State{actor:u32,lease:u32,slots:[Shot;64],wind:[Wind;12]}
const EMPTY:State=State{actor:0,lease:0,slots:[EMPTY_SHOT;64],wind:[NO_WIND;12]};
static STATE:Shared<State>=Shared::new(EMPTY);
pub(super) fn assets(ctx:&MonsterContext<'_>,k:u16)->bool {
 let a=ctx.actor_address();match k{
  131=>[26,27].into_iter().all(|r|runtime::flight_hit_asset(a,r))&&
       ctx.character().joint_position(27).is_some(),
  134=>[22,23].into_iter().all(|r|runtime::flight_hit_asset(a,r))&&
       ctx.character().joint_position(3).is_some(),
  135=>[29,30].into_iter().all(|r|runtime::flight_hit_asset(a,r))&&
       ctx.character().joint_transform(55).is_some(),
  173=>[38,39].into_iter().all(|r|runtime::flight_hit_asset(a,r))&&ctx.character().joint_position(55).is_some(),
  190=>runtime::flight_hit_asset(a,44)&&ctx.character().joint_position(55).is_some(),
  177=>runtime::flight_hit_asset(a,28),
  178=>[40,41].into_iter().all(|r|runtime::flight_hit_asset(a,r))&&ctx.character().joint_position(55).is_some(),
  191=>[24,25,45].into_iter().all(|r|runtime::flight_hit_asset(a,r))&&
        [15,23,27,55].into_iter().all(|j|ctx.character().joint_position(j).is_some()),
  136=>[24,25].into_iter().all(|r|runtime::flight_hit_asset(a,r))&&
       [15,23,27].into_iter().all(|j|ctx.character().joint_position(j).is_some()),
  _=>true
 }
}
fn birth(ctx:&mut MonsterContext<'_>,lease:u32,f:Family,p:[f32;3],yaw:u16,pitch:u16,elapsed:f32) {
 if lease==0||!p.into_iter().all(f32::is_finite)||!elapsed.is_finite()||elapsed<0.{return}
 let (row,_)=f.rows();
 let (sy,cy)=Angle::from_units(yaw).sin_cos();let (sp,cp)=Angle::from_units(pitch).sin_cos();
 let speed=f.speed();
 let v=[sy*cp*speed,-sp*speed,cy*cp*speed];
 let actor=ctx.actor_address();
 let mut s=STATE.with(|s|core::mem::replace(s,EMPTY));
 if s.actor==0{s.actor=actor;s.lease=lease;}
 if (s.actor,s.lease)==(actor,lease)&&let Some(slot)=s.slots.iter_mut().find(|slot|slot.native==0)
     &&let Some(id)=crate::stationary_world_network::moving_spawn(ctx,&WorldAttack{row,yaw,position:p,scale:1.,delay:0.,elapsed,damage_flags:0}){
   let fx=match f{Family::SkyRise=>volcano_fx::moving(0,p,pitch,yaw),
       Family::SkyFall=>volcano_fx::moving(1,p,pitch,yaw),
       Family::VolcanoDrop=>volcano_fx::moving(4,p,0,0),
       Family::Radial=>volcano_fx::moving_recovered(67,p,pitch,yaw),
       Family::Storm if ctx.character().area()==2=>volcano_fx::moving_stage(12,p,pitch,yaw),
       Family::Fan if ctx.character().area()==2=>volcano_fx::moving_stage(18,p,pitch,yaw),_=>0};
   *slot=Shot{native:id,p,v,family:f,carry:elapsed*0.5,fx,..EMPTY_SHOT};
 }
 STATE.with(|x|*x=s);
}
fn jitter(seed:&mut u32)->f32 {
 // PC 10A93290 is not the independent 10B703D0 effect RNG.
 *seed=seed.wrapping_mul(0x343fd).wrapping_add(0x269ec3);
 (((( *seed>>16)&0x7fff)%1000)as i32-500)as f32 * 0.002*3000.
}
pub(super) fn storm(ctx:&mut MonsterContext<'_>,lease:u32,seed:&mut u32,elapsed:f32) {
 let Some(mut p)=ctx.character().joint_position(3)else{return};
 p[0]+=jitter(seed);p[2]+=jitter(seed);
 birth(ctx,lease,Family::Storm,p,ctx.yaw(),0x4000,elapsed);
}
pub(super) fn fan(ctx:&mut MonsterContext<'_>,lease:u32,elapsed:f32) {
 let at=ctx.simulation_position();
 // PC 10D1B2B0 consumes these three exact joints independently, with
 // zero pitch and a yaw radial from the actor center through each joint.
 for j in [15,23,27] {
  let Some(p)=ctx.character().joint_position(j)else{continue};
  birth(ctx,lease,Family::Fan,p,runtime::heading(p[0]-at[0],p[2]-at[2]),0,elapsed);
 }
}
pub(super) fn radial(ctx:&mut MonsterContext<'_>,lease:u32,elapsed:f32) {
 let at=ctx.simulation_position();
 let Some(p)=ctx.character().joint_position(27)else{return};
 // 10D1F321 emits the same original radial class19 on nine real keys.
 // Slot 27 is the source initial joint and pitch is exactly 0x2000.
 birth(ctx,lease,Family::Radial,p,runtime::heading(p[0]-at[0],p[2]-at[2]),0x2000,elapsed);
}
pub(super) fn original_274(ctx:&mut MonsterContext<'_>,lease:u32,elapsed:f32) {
 let Some(mut p)=ctx.character().joint_position(55)else{return};
 let scale=ctx.character().scale()[1];
 if !scale.is_finite()||scale<=0. {return}
 // PC M173 F304 samples joint 55 and adds physical size * 500 to Y.
 p[1]+=500.*scale;
 birth(ctx,lease,Family::VolcanoDrop,p,ctx.yaw(),0,elapsed);
}
pub(super) fn rise_277(ctx:&mut MonsterContext<'_>,lease:u32,elapsed:f32) {
 let Some(p)=ctx.character().joint_position(55)else{return};
 birth(ctx,lease,Family::SkyRise,p,ctx.yaw(),0xc001,elapsed);
}
pub(super) fn fall_278(ctx:&mut MonsterContext<'_>,lease:u32,p:[f32;3],elapsed:f32){
 birth(ctx,lease,Family::SkyFall,p,ctx.yaw(),0x4000,elapsed);
}
pub(super) fn anchored_276(ctx:&mut MonsterContext<'_>,lease:u32,p:[f32;3],elapsed:f32) {
 let actor=ctx.actor_address();
 let mut s=STATE.with(|s|core::mem::replace(s,EMPTY));
 if s.actor==0{s.actor=actor;s.lease=lease;}
 if (s.actor,s.lease)==(actor,lease)&&let Some(slot)=s.slots.iter_mut().find(|slot|slot.native==0)
     &&let Some(id)=crate::stationary_world_network::spawn(ctx,&WorldAttack{row:28,yaw:0,position:p,scale:1.,
          delay:0.,elapsed,damage_flags:0}){
   // Native HDE owns the 120 scene-unit delay plus 180 active units.
   // It is a fixed st344 world sphere, not an attached or falling shell.
   // Class62 row276 original 1129FF6D birth selects 2001:24;
   // 1070:12 belongs to independent row269, not this owner.
   volcano_fx::at_recovered(68,p);
   *slot=Shot{native:id,p,child:true,cue:2,cleanup:300.+ctx.character().scene_frames(),..EMPTY_SHOT};
 }
 STATE.with(|x|*x=s);
}
fn cancel(ctx:&MonsterContext<'_>,q:&mut Shot){
 if q.native!=0{if q.child{crate::ds_sdk::world::cancel_world_attack(ctx,q.native);}else{crate::stationary_world_network::moving_close(ctx,q.native);}}
 volcano_fx::stop(q.fx);*q=EMPTY_SHOT;
}
// FZ Class62 279: world visual at contact. Raw source power and radius
// are both zero, so this branch never registers a GU damage volume.
fn wind_birth(slots:&mut [Wind;12],p:[f32;3],carry:f32){
 // Raw original delay60 and active2 become 30+1 source updates (10A936C4/7).
 if let Some(slot)=slots.iter_mut().find(|w|w.age>=31){
   volcano_fx::at(2,p,0);volcano_fx::at(3,p,0);
   *slot=Wind{point:p,age:0,carry};
 }
}
fn clear_slots(ctx:&MonsterContext<'_>,s:&mut State) {
 for q in &mut s.slots{if q.native!=0{cancel(ctx,q);}}
}
pub(super) fn clear(ctx:&MonsterContext<'_>,lease:u32) {
 #[cfg(feature="formal-original-deck")]
 crate::terrain_column::clear(ctx,lease);
 let mut s=STATE.with(|s|if (s.actor,s.lease)==(ctx.actor_address(),lease){core::mem::replace(s,EMPTY)}else{EMPTY});
 clear_slots(ctx,&mut s);
}
pub(super) fn scene(ctx:&mut MonsterContext<'_>,lease:u32){
 #[cfg(feature="formal-original-deck")]
 crate::terrain_column::tick(ctx,lease);
 let dt=ctx.character().scene_frames();if !dt.is_finite()||dt<=0.{return}
 let actor=ctx.actor_address();let mut s=STATE.with(|s|core::mem::replace(s,EMPTY));
 if s.actor==0{return}
 if (s.actor,s.lease)!=(actor,lease){
   if s.actor==actor{clear_slots(ctx,&mut s);}
   return
 }
 for w in &mut s.wind{
   if w.age>=31{continue}
   w.carry+=dt*0.5;
   while w.carry>=1.&&w.age<31 {
     w.carry-=1.;w.age+=1;
     // Original type2 112AE817: 42e:24 every four source updates.
     if w.age%4==0{volcano_fx::at(3,w.point,0);}
   }
 }
 for q in &mut s.slots{
  if q.native==0{continue}
  if q.child{
    q.cleanup-=dt;
    if q.cue==2&&q.cleanup<=180.+dt{q.cue=0;volcano_fx::at(7,q.p,0);}
    if q.cleanup<=0.{cancel(ctx,q);}
    continue
  }
  // An original flight contact never yields a terrain child after a hit.
  if (!matches!(q.family,Family::VolcanoDrop)&&crate::stationary_world_network::moving_hit(ctx,q.native))||q.ended==2{
    cancel(ctx,q);continue
  }
  if matches!(q.family,Family::VolcanoDrop)&&q.v[1]==0.&&q.ended==0{
    let pose=ctx.character();let motion=pose.motion_frame();
    // Original Class62 274 +0xb is set precisely at 1174/F228,
    // with +204==0; age zero alone is NOT a held-state acknowledgement.
    match pose.packed_motion(){
     173=>{crate::stationary_world_network::moving_hold(ctx,q.native,q.p);continue},
     174=>{
        if !motion.frame.is_finite()||!motion.next.is_finite()||
           !motion.blend.is_finite()||motion.blend>0.{
          crate::stationary_world_network::moving_hold(ctx,q.native,q.p);continue
        }
        if motion.frame<=220.&&motion.next>220.&&q.cue==0{
          q.cue=1;volcano_fx::at(5,q.p,0);
        }
        if motion.frame<228.{
          crate::stationary_world_network::moving_hold(ctx,q.native,q.p);continue
        }
        q.v[1]=-20.;
     },
     _=>{
       // Exact original 112A45FD..4648 independent world route1070:45
       // before source state+8=2. Same-area live, still-held owner only.
       if ctx.in_active_area()&&ctx.health().0>0&&ctx.locally_owned(){
          volcano_fx::at_recovered(74,q.p);
       }
       cancel(ctx,q);continue
     },
    }
  }
  q.carry+=dt*0.5;
  while q.carry>=1. {
   q.carry-=1.;
   if q.ended==1{
     if matches!(q.family,Family::SkyFall){
       wind_birth(&mut s.wind,q.p,q.carry);cancel(ctx,q);break;
     }
     if matches!(q.family,Family::SkyRise){cancel(ctx,q);break}
     crate::stationary_world_network::moving_close(ctx,q.native);volcano_fx::stop(q.fx);q.fx=0;
     if matches!(q.family,Family::VolcanoDrop){volcano_fx::at(8,q.p,0);}
     // 112F55C8 / 112F55BB create new Class5B rows 25/27 at
     // the old-step terrain crossing. 112F5622 calls 10D0DD60
     // with zero inset on the impact point before class19 creates 20.
     if matches!(q.family,Family::Radial)&&ctx.character().area()==1&&!landing::in_box(q.p){
       *q=EMPTY_SHOT;break
     }
     let (_,row)=q.family.rows();
     if let Some(id)=crate::stationary_world_network::spawn(ctx,&WorldAttack{row,yaw:0,position:q.p,
            scale:q.family.child_scale(),delay:0.,elapsed:q.carry*2.,damage_flags:0}){
       q.native=id;q.child=true;q.cleanup=q.family.child_duration()+dt;
       // Original type2 row20/27 emit independent world FX only on
       // successful same-area source descendant construction. The HDE is
       // still the original ground child; FX does not create another hit.
       if ctx.in_active_area(){
         match q.family{
           Family::Radial=>volcano_fx::at_recovered(70,q.p),
           Family::Fan=>volcano_fx::at_recovered(69,q.p),
           Family::Storm if ctx.character().area()==2=>volcano_fx::at_stage(17,q.p),
           _=>{}
         }
       }
     }else{*q=EMPTY_SHOT;}
     break
   }
   // Type3 112A46BA writes a fixed -20 Y each source tick; row274 gravity is 0.
   let mut end=core::array::from_fn(|i|q.p[i]+q.v[i]);
   // 112F526E tests the terrain under the old position and writes
   // its surface into the new position on impact.
   if !matches!(q.family,Family::SkyRise)&&let Some(y)=landing::floor(ctx,q.p)&&end[1]<=y{
     end[1]=y;q.ended=1;
   }
   if !crate::stationary_world_network::moving_segment(ctx,q.native,q.p,end,f32::from(q.age),if matches!(q.family,Family::VolcanoDrop){f32::from(u8::MAX)+1.}else{f32::from(q.family.lifetime())}){
     cancel(ctx,q);break
   }
   q.p=end;volcano_fx::follow(q.fx,end);q.age=q.age.saturating_add(1);
   if q.ended==1{
     // Class62 274 creates 275 in the exact same source update at ground
     // contact. Previous Class5B shells retain their existing one-step handoff.
     if matches!(q.family,Family::VolcanoDrop){q.carry+=1.;continue}
     break
   }
   if !matches!(q.family,Family::VolcanoDrop)&&q.age>=q.family.lifetime(){q.ended=2;break}
  }
 }
 STATE.with(|x|*x=s);
}

pub(super) fn checkpoint_idle()->bool{STATE.with(|s|s.slots.iter().all(|q|q.native==0&&q.fx==0&&!q.child)&&s.wind.iter().all(|q|q.age>=31))}
