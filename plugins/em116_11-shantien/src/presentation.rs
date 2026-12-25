//! Original Shantien voice and the single verified 1103 / 1043:3 route.
#[cfg(feature="formal-original-deck")]
extern crate alloc;
use core::sync::atomic::{AtomicU32, Ordering::{Acquire, AcqRel}};
use mhfz_sdk::effects::MotionClock;
use mhgu_sdk::{archive,geometry::Angle,monster::{ActionId,context::MonsterContext},
 particle::{self,Anchor,Bank as ParticleBank},sound::Bank as VoiceBank,sync::Shared};

include!("presentation_data.rs");
static VOICE:VoiceBank=VoiceBank::new(VOICE_PATH);
static AIR_VOICE:VoiceBank=VoiceBank::new(cr"sound\shantien_air_private\air");
static FX:ParticleBank=ParticleBank::new(FX_PATH,&[0,0,6,0]);
const BUNDLE:&core::ffi::CStr=c"effect\\frontier_z2716_00\\shantien_r29_presentation";
static HANDLES:[AtomicU32;60]=[const{AtomicU32::new(0)};60];
extern "C" fn released(u:u32){
    for cell in &HANDLES{let _=cell.compare_exchange(u,0,AcqRel,Acquire);}
}
struct Runtime{voice:bool,air_voice:bool,visual:bool,pose:MotionClock,key:Option<(u32,u16,u8,u8)>, last_frame:f32 }
static PRESENT:Shared<Runtime>=Shared::new(Runtime{voice:false,air_voice:false,visual:false,pose:MotionClock::new(),key:None,last_frame:0.});

pub(super) fn prepare(){
    // Formal mode reuses the recovered exact bank; older lab mode retains its original resources.
    #[cfg(not(feature="formal-original-deck"))]
    let present=true;
    // Formal deck uses the canonical original primary bank (including the
    // nine legacy presentation clips) from one actor-wide owner instead.
    #[cfg(feature="formal-original-deck")]
    let voice=false;
    #[cfg(not(feature="formal-original-deck"))]
    let voice=present&&archive::bind(archive::Route{namespace:c"z2716aud",archive:BUNDLE,dependency:None});
    // Observe native slot retirement before retaining any owner effect pointer.
    #[cfg(feature="formal-original-deck")]
    let visual=crate::volcano_fx::prepare_recovered()&&crate::ds_sdk::media::observe_release(released);
    #[cfg(not(feature="formal-original-deck"))]
    let visual=present&&archive::bind(archive::Route{namespace:c"frontier_z2716_00",archive:BUNDLE,dependency:None})
        && crate::ds_sdk::media::observe_release(released);
    let air_voice=archive::bind(archive::Route{
      namespace:c"shantien_air_private",archive:cr"arc\sound\shantien_air_private",dependency:None});
    PRESENT.with(|p| {p.voice=voice;p.air_voice=air_voice;p.visual=visual;p.key=None;});
    unsafe{if voice{VOICE.preload()}#[cfg(not(feature="formal-original-deck"))] if visual{FX.preload()}if air_voice{AIR_VOICE.preload()}}
}

pub(super) fn release(releasemodel:bool){
    PRESENT.with(|p|{p.key=None;p.pose=MotionClock::new();});
    if releasemodel{
      // Lifetimes within a scene are native. On losing the owned scene, cancel
      // only our live or queued world units; retain no dangling actor reference.
      for cell in &HANDLES {
        let u=cell.swap(0,AcqRel);
        if u!=0 {unsafe{crate::ds_sdk::media::stop_unit(u)}}
      }
    }
}
fn place(ctx:&MonsterContext<'_>)->Option<Anchor>{
    let p=ctx.character().joint_transform(50)?;
    let pos=[p[12],p[13],p[14]];
    let [x,y,z]=[p[8],p[9],p[10]];
    if !pos.into_iter().all(f32::is_finite)||![x,y,z].into_iter().all(f32::is_finite){return None}
    let flat=libm::hypotf(x,z);
    if flat<=f32::EPSILON&&y.abs()<=f32::EPSILON{return None}
    // Frontier HD 13CD260: pitch and yaw from the world bone's +Z; zero
    // roll. Flag 0x21 with zero local displacement, no floor query or follow.
    let a=[libm::atan2f(-y,flat),libm::atan2f(x,z),0.].map(|r|Angle::from_radians(r).units());
    Some(Anchor::RotatedWorld(pos,a))
}
pub(super) fn tick(ctx:&MonsterContext<'_>,lease:u32,action:ActionId,known_103:bool){
    let ch=ctx.character();
    let pack=ch.packed_motion();
    let s=ch.motion_frame();
    let clip=pack&0xff;
    if pack!=clip||!s.frame.is_finite()||!s.next.is_finite()||!s.end.is_finite()||!s.blend.is_finite()
        ||s.frame<0.||s.next<s.frame||s.next>s.end+1.||!ch.scene_frames().is_finite()||ch.scene_frames()<=0.{return}
    let (voice,visual,range)=PRESENT.with(|p|{
       let key=(lease,pack,action.group,action.slot);
       if p.key!=Some(key){
           p.pose.seek(clip,s.frame);
           p.key=Some(key);
           p.last_frame=s.frame;
       }else if s.frame<p.last_frame{
           // Every enabled slot is non-looping. An apparent rewind without
           // a different native action/clip/lease cannot replay old cues.
           return (false,false,0. ..0.);
       }
       p.last_frame=s.frame;
       (p.voice,p.visual,p.pose.window(clip,s))
    });
    if voice {
        for &(fr,cue,joint) in audio(clip) {
            if range.contains(&f32::from(fr)) && let Some(pos)=ch.joint_position(joint) {
                // No fallback to monster origin if the real FSKL anchor is unavailable.
                if pos.into_iter().all(f32::is_finite) {VOICE.play_monster_at(ctx,cue,pos);}
            }
        }
    }
    if visual && pack==103 && known_103 {
        for f in FX_FRAMES {
            if !range.contains(&f32::from(f)){continue}
            if let Some(anchor)=place(ctx) {
                unsafe{emit_103(anchor,|u|{
                    if u!=0&&!HANDLES.iter().any(|cell|cell.compare_exchange(0,u,AcqRel,Acquire).is_ok()){
                       // A full local tracker never keeps an untracked handle.
                       crate::ds_sdk::media::stop_unit(u);
                    }
                })}
            }
        }
    }
}

#[cfg(feature="formal-original-deck")]
unsafe fn emit_103(anchor:Anchor,accepted:impl FnMut(u32)){unsafe{crate::volcano_fx::emit_m103(anchor,accepted)}}
#[cfg(not(feature="formal-original-deck"))]
unsafe fn emit_103(anchor:Anchor,accepted:impl FnMut(u32)){unsafe{FX.emit_tracked(0,anchor,accepted)}}

pub(super) fn ready_flags()->u32{
  PRESENT.with(|p|((p.voice as u32)<<3)|((p.visual as u32)<<4))
}


/// Exact positional requests from original 10B43A70. Pair order matters:
/// 40..43 use 16 then the genuine non-repeating RNG cue; 52 calls only 16.
pub(super) fn airborne_near(ctx:&MonsterContext<'_>,cue:[u8;2]){
 if !PRESENT.with(|p|p.air_voice)||cue[0]!=16||
    !matches!(cue[1],0|30|36|39|40|43|50){return}
 let world=ctx.simulation_position();
 if !world.into_iter().all(f32::is_finite){return}
 AIR_VOICE.play_monster_at(ctx,16,world);
 if cue[1]!=0 {AIR_VOICE.play_monster_at(ctx,cue[1],world);}
}
