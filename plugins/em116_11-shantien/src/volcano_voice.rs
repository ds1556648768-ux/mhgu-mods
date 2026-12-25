//! Source motion audio, separate from AI, camera, draw and hit state.
use core::sync::atomic::{AtomicBool,Ordering::{Acquire,Release}};
use mhgu_sdk::{archive,monster::context::MonsterContext,motion::MotionFrame,sound::Bank};
static BASE:Bank=Bank::new(cr"sound\shantien_volcano_voice\voice");
static PLUS:Bank=Bank::new(cr"sound\shantien_volcano_voice\voice_plus");
static AVAILABLE:AtomicBool=AtomicBool::new(false);
const ROWS:&[[u8;8]]=include_bytes!("volcano_voice_rows.bin").as_chunks::<8>().0;
#[inline] fn half(d:&[u8;8],at:usize)->u16{u16::from_le_bytes([d[at],d[at+1]])}
pub(super) fn prepare(){
 let bound=archive::bind(archive::Route{namespace:c"shantien_volcano_voice",
   archive:cr"arc\sound\shantien_volcano_voice",dependency:None});
 if bound&&!AVAILABLE.load(Acquire){
   unsafe{BASE.preload();PLUS.preload();}
   AVAILABLE.store(true,Release);
 }
}
/// Only the caller owns the accepted action/clip and its exact restart.
/// Each consumed half-open source interval submits once. No held-pose catch-up.
#[cfg(feature="formal-original-deck")]
fn global_primary_clip(clip:u16)->bool{matches!(clip,1|10|63|64|101|103|151|152|153)}
pub(super) fn tick(ctx:&MonsterContext<'_>,clip:u16,pose:&MotionFrame,until:&mut f32){
 #[cfg(feature="formal-original-deck")]
 if global_primary_clip(clip){return} // exactly one actor-wide owner for these nine nonlooping clips
 if !pose.frame.is_finite()||!pose.next.is_finite()||!pose.end.is_finite()||
    !pose.blend.is_finite()||pose.blend>0.||pose.frame<0.||pose.next>pose.end+1.{return}
 let from=pose.frame.max(*until);
 let to=pose.next;
 if to<=from{return}
 *until=to;
 emit_range(ctx,clip,from,to);
}
fn emit_range(ctx:&MonsterContext<'_>,clip:u16,from:f32,to:f32){
 if !AVAILABLE.load(Acquire){return}
 let c=ctx.character();
 let start=ROWS.partition_point(|r|half(r,0)<clip);
 for r in ROWS[start..].iter().take_while(|r|half(r,0)==clip){
    let frame=f32::from(half(r,2));
    if frame<from||frame>=to{continue}
    // Preserve this port's FSKL tag map (as in R29), not the root
    // or the source skeleton's storage ordinal.
    let Some(at)=c.joint_position(u16::from(r[6]))else{continue};
    if !at.into_iter().all(f32::is_finite){continue}
    let bank=if r[7]==0{&BASE}else{&PLUS};
    bank.play_monster_cue_at(ctx,half(r,4),at);
 }
}

// Formal quest fallback for genuine primary animation windows that have no
// specialist owner. This does not play/select a motion, add a hit or expose a
// missing AI condition. Program sounds / distance-private calls remain separate.
#[cfg(feature="formal-original-deck")]
const SHAPES:&[[u8;6]]=include_bytes!("primary_voice_shape.bin").as_chunks::<6>().0;
#[cfg(feature="formal-original-deck")]
type Key=(u32,u32,u32,u16); // actor, spawn lease, actual bound LMT, active clip
#[cfg(feature="formal-original-deck")]
#[derive(Clone,Copy)]
pub(super) struct AudioProbe{key:Key,driver:(u8,u8),frame:f32,next:f32,end:f32,ended:bool,restart:u16,samples:u16,tracks:u16}
#[cfg(feature="formal-original-deck")]
#[derive(Clone,Copy)]
struct Primary{key:Key,driver:(u8,u8),until:f32,last:f32,ended:bool,wrap:bool}
#[cfg(feature="formal-original-deck")]
static PRIMARY:mhgu_sdk::sync::Shared<Option<Primary>>=mhgu_sdk::sync::Shared::new(None);
#[cfg(feature="formal-original-deck")]
static FIRST:AtomicBool=AtomicBool::new(false);
#[cfg(feature="formal-original-deck")]
fn driver(a:mhgu_sdk::monster::ActionId)->(u8,u8){
 // CommonLarge can alternate both neutral action IDs without changing the pose.
 (a.group,if a.group==0&&a.slot<=1{0}else{a.slot})
}
#[cfg(feature="formal-original-deck")]
fn private_owner(key:Key)->bool{
 let (actor,lease,_,clip)=key;
 !global_primary_clip(clip)&&(crate::runtime::deck_private_voice_owns(actor,lease,clip)
   ||crate::volcano_opening::primary_voice_reserved(actor,lease,clip)
   ||crate::final_live::primary_voice_reserved(actor,lease,clip))
}
#[cfg(feature="formal-original-deck")]
pub(super) fn capture(ctx:&MonsterContext<'_>,lease:u32,action:mhgu_sdk::monster::ActionId)->Option<AudioProbe>{
 let ch=ctx.character();let clip=ch.packed_motion();let actor=ctx.actor_address();
 let bank=unsafe{crate::rd::<u32>(actor+0xf04)};
 let key=(actor,lease,bank,clip);
 if lease==0||bank==0||!AVAILABLE.load(Acquire)||!ctx.locally_owned()||!ctx.in_active_area()
   ||private_owner(key){PRIMARY.with(|v|*v=None);return None}
 let shape=SHAPES.get(usize::from(clip))?;
 let nt=u16::from_le_bytes([shape[0],shape[1]]);
 let n=u16::from_le_bytes([shape[2],shape[3]]);
 let restart=u16::from_le_bytes([shape[4],shape[5]]);
 let index=ROWS.partition_point(|r|half(r,0)<clip);
 if n==0||ROWS.get(index).is_none_or(|r|half(r,0)!=clip){PRIMARY.with(|v|*v=None);return None}
 let dt=ch.scene_frames();let q=ch.motion_frame();let d=driver(action);
 if !dt.is_finite()||dt<=0.||!q.frame.is_finite()||!q.next.is_finite()
   ||!q.end.is_finite()||!q.blend.is_finite()||q.blend>0.||q.frame<0.||q.next<0.
   ||q.next>q.end+1.||q.frame>=f32::from(n)||q.next>f32::from(n)||driver(ctx.current_action())!=d{return None}
 if q.next<q.frame&&(restart==u16::MAX||q.restart!=f32::from(restart)||q.next<q.restart){return None}
 if PRIMARY.with(|v|v.is_none_or(|old|old.key!=key))
   &&!crate::runtime::primary_voice_shape(bank,clip,nt,n,restart){return None}
 Some(AudioProbe{key,driver:d,frame:q.frame,next:q.next,end:q.end,ended:q.ended,restart,samples:n,tracks:nt})
}
#[cfg(feature="formal-original-deck")]
pub(super) fn consume(ctx:&MonsterContext<'_>,p:AudioProbe){
 let ch=ctx.character();let q=ch.motion_frame();let (actor,_,bank,clip)=p.key;
 // Phase code may have accepted another motion or retired its owner. Never
 // catch up the outgoing pose across that boundary or double-submit private audio.
 if ctx.actor_address()!=actor||!ctx.locally_owned()||!ctx.in_active_area()
    ||ch.packed_motion()!=clip||unsafe{crate::rd::<u32>(actor+0xf04)}!=bank
    ||driver(ctx.current_action())!=p.driver||private_owner(p.key)||q.frame!=p.frame||q.next!=p.next
    ||q.end!=p.end||q.ended!=p.ended||!q.blend.is_finite()||q.blend>0.{return}
 let window=PRIMARY.with(|s|{
    if s.is_none_or(|v|v.key!=p.key){
       *s=Some(Primary{key:p.key,driver:p.driver,until:p.frame,last:p.frame,ended:false,wrap:false});
       if global_primary_clip(clip){forge::log::prelude::info!("T156 R75 original primary source clip={} exact native bank owner={}",clip,actor);}
       if !FIRST.swap(true,core::sync::atomic::Ordering::Relaxed){forge::log::prelude::info!("T156 R76 source audio confirmed live LMT clip={} tracks={} rows=1505",clip,p.tracks);}
    }
    let v=s.as_mut()?;
    if p.frame<v.last{
       // Only a real GU seam, or a real terminal/new-driver start at zero.
       if (v.wrap&&p.restart!=u16::MAX&&p.frame>=f32::from(p.restart))||
         ((v.ended||v.driver!=p.driver)&&p.frame==0.){
          v.until=p.frame;
       }else{return None}
    }
    v.last=p.frame;v.ended=p.ended;v.driver=p.driver;v.wrap=p.next<p.frame;
    // A forward interval has the native half-open end; on a source-authored
    // wrap consume only the outgoing tail, then await the actual wrapped pose.
    let to=if v.wrap{(p.end+1.).min(f32::from(p.samples))}else{p.next};
    let from=p.frame.max(v.until);if to<=from{return None}
    v.until=to;Some((from,to))
 });
 if let Some((from,to))=window{emit_range(ctx,clip,from,to)}
}


#[cfg(feature="formal-original-deck")]
pub(super) fn formation_checkpoint(ctx:&MonsterContext<'_>,lease:u32)->Option<[u32;3]>{
 let actor=ctx.actor_address();let key=(actor,lease,unsafe{crate::rd::<u32>(actor+0xf04)},ctx.character().packed_motion());
 PRIMARY.with(|s|if let Some(c)=s.as_ref().filter(|c|c.key==key){
   (c.until.is_finite()&&c.last.is_finite()).then_some([1|u32::from(c.ended)<<1|u32::from(c.wrap)<<2,c.until.to_bits(),c.last.to_bits()])
 }else{Some([0;3])})
}
#[cfg(feature="formal-original-deck")]
pub(super) fn formation_resume(ctx:&MonsterContext<'_>,lease:u32,w:[u32;3])->bool{
 let actor=ctx.actor_address();let key=(actor,lease,unsafe{crate::rd::<u32>(actor+0xf04)},ctx.character().packed_motion());
 let [until,last]=[w[1],w[2]].map(f32::from_bits);
 if w[0]&!7!=0||!until.is_finite()||!last.is_finite()||until<0.||last<0.{return false}
 PRIMARY.with(|s|*s=(w[0]&1!=0).then_some(Primary{key,driver:driver(ctx.current_action()),until,last,ended:w[0]&2!=0,wrap:w[0]&4!=0}));true
}
