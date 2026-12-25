//! Original 11413D70 type7/11412880 red model trail. No substitute emitter.
use core::sync::atomic::{AtomicU32,Ordering};
use mhgu_sdk::{monster::context::MonsterContext,particle::{self,Anchor,Bank}};
use mhfz_sdk::effects::world_batch::{self,Batch,DrawSample};
use crate::{with_state,port};
include!("eye_trail_weights.rs");
type Pose=[[f32;4];4];
const PATH:[u8;40]={let mut a=[0;40];let b=b"effect\\frontier_trail\\m32852";let mut i=0;while i<b.len(){a[i]=b[i];i+=1;}a};
pub(super) static BANK:Bank=Bank::new(c"effect\\frontier_trail\\particles",&[0,0,1,0]);
static UNIT:AtomicU32=AtomicU32::new(0);
static OWNER:AtomicU32=AtomicU32::new(0);
extern "C" fn released(unit:u32){let _=UNIT.compare_exchange(unit,0,Ordering::AcqRel,Ordering::Acquire);}
pub(super) fn retire(owner:u32){world_batch::retire(owner);if OWNER.compare_exchange(owner,0,Ordering::AcqRel,Ordering::Acquire).is_ok(){let unit=UNIT.swap(0,Ordering::AcqRel);if unit!=0{unsafe{particle::stop_unit(unit)}}}}
#[derive(Default)]
pub(super) struct History {poses:Option<[[Pose;14];2]>,current:Option<[Pose;2]>,fractional:f32,profile:u8}
impl History {
 fn advance(&mut self,head:[f32;16],frames:f32,special:bool){
   let profile=self.profile; let x=if profile==3{30.}else{25.};let z=if profile==3{110.}else{100.};
   let new:[Pose;2]=core::array::from_fn(|eye|{
     // 11411140: source offset [±25,10,100] before YZ-column swap.
     let p=particle::transform_offset(&head,[if eye==0{x}else{-x},10.,z]);
     let mut m=*head.as_chunks::<4>().0.first_chunk::<4>().unwrap();m.swap(1,2);m[3][..3].copy_from_slice(&p);m
   });
   self.current=Some(new);
   let Some(hist)=&mut self.poses else{self.poses=Some([[new[0];14],[new[1];14]]);self.profile=if special{3}else{0};return};
   self.fractional+=frames*0.5;let steps=self.fractional as u32;self.fractional-=steps as f32;
   // 1141210C copies old newer orientation, averages old neighbouring translations.
   for _ in 0..steps {for eye in 0..2 {for i in (1..14).rev(){let old=hist[eye][i];let mut m=hist[eye][i-1];for k in 0..3{m[3][k]=(m[3][k]+old[3][k])*0.5;}hist[eye][i]=m;}hist[eye][0]=new[eye];}}
   if steps>0 {self.profile=if special{3}else{0};}
 }
 fn batch(&self,owner:u32)->Option<Batch>{let hist=self.poses.as_ref()?;let current=self.current.as_ref()?;let mut result=Batch::new(PATH,owner);
   for eye in 0..2 {let mut scale=0.6f32;for segment in 0..3 {let a=hist[eye][segment][3];let b=hist[eye][segment+1][3];let c=hist[eye][segment+2][3];for (i,w) in WEIGHTS.iter().enumerate(){let mut matrix=current[eye];for basis in &mut matrix[..3]{for v in &mut basis[..3]{*v*=scale;}}
     for k in 0..3{matrix[3][k]=((a[k]+b[k])*0.5)*w[0]+b[k]*w[1]+((b[k]+c[k])*0.5)*w[2];}
     let alpha=255-(60*segment+2*i) as u32;result.items[result.count as usize]=DrawSample{matrix,rgba:(alpha<<24)|0xff};result.count+=1;scale*=0.98;
   }}}
   Some(result)
 }
}
pub(super) fn observe(ctx:&MonsterContext<'_>,frames:f32){let actor=ctx.actor_address();if ctx.health().0==0||!crate::battle_visible(ctx){retire(actor);crate::eye_strip::retire(actor);return;}
 // Source current joint mapping; no root fallback or stale pose is accepted.
 let Some(head)=ctx.character().joint_transform(port::JOINT_34 as u16).filter(|m|m.iter().all(|x|x.is_finite())) else{retire(actor);crate::eye_strip::retire(actor);return;};
 if !frames.is_finite()||frames<=0.{return;}
 with_state(ctx,|s|{let special=s.phase>=5&&s.dark_glide.trail_gate(s.source)&&(ctx.character().packed_motion()&0xff)!=195;s.eye_trail.advance(head,frames,special);});
 // Carrier depends on a subsequently confirmed clip gate, never a previous motion.
 world_batch::retire(actor);
 ordinary(ctx);
}
pub(super) fn publish(ctx:&MonsterContext<'_>,clip:Option<u16>,sample:f32){let actor=ctx.actor_address();let enabled=ctx.health().0>0&&crate::battle_visible(ctx)&&sample.is_finite()&&clip.is_some()&&clip!=Some(195)&&!(clip==Some(190)&&sample>=576.)&&!(clip==Some(191)&&sample<30.)&&with_state(ctx,|s|s.dark_glide.trail_gate(s.source));
 if !enabled{retire(actor);ordinary(ctx);return;}
 crate::eye_strip::retire(actor);
 let Some(batch)=with_state(ctx,|s|s.eye_trail.batch(actor))else{return;};
 if !world_batch::update(&batch){retire(actor);return;}
 let owner=OWNER.load(Ordering::Acquire);if owner!=actor&&OWNER.compare_exchange(0,actor,Ordering::AcqRel,Ordering::Acquire).is_err(){world_batch::retire(actor);return;}
 if UNIT.load(Ordering::Acquire)==0&&particle::observe_release(released){unsafe{BANK.emit_tracked(0,Anchor::World(ctx.character().position(),ctx.yaw()),|unit|UNIT.store(unit,Ordering::Release));}}
 let unit=UNIT.load(Ordering::Acquire);if unit!=0{unsafe{particle::move_world_unit(unit,ctx.character().position());}}else{world_batch::retire(actor);}
}




fn ordinary(ctx:&MonsterContext<'_>){
 let actor=ctx.actor_address();
 let clip=ctx.character().packed_motion()&0xff;
 let sample=ctx.character().motion_sample();
 let (phase,special,samples)=with_state(ctx,|s|{let h=&s.eye_trail;let samples=h.poses.as_ref().zip(h.current.as_ref()).and_then(|(history,current)|crate::eye_strip::samples(history,current,h.profile));(s.phase,s.dark_glide.trail_gate(s.source),samples)});
 if ctx.health().0==0||!crate::battle_visible(ctx)||phase<5||!sample.is_finite()||(clip==190&&sample>=576.)||(clip==191&&sample<30.)||(special&&clip!=195){crate::eye_strip::retire(actor);return;}
 if let Some(samples)=samples{crate::eye_strip::publish(ctx,samples);}else{crate::eye_strip::retire(actor);}
}
