//! Original Frontier st343 event films, submitted via stock GU viewport refresh.
//! No persistent camera object replacement, no ownership of gameplay timing.
use crate::{binder_pull,rd,runtime::entry};
use core::sync::atomic::{AtomicBool,Ordering};
use mhgu_sdk::{hunter::Hunter,service::on_game_thread};

const SCAMERA:u32=0x2126504;
const PRIMARY:u32=84;
const QUEST_CAMERA:u32=0x1730d0c;
const CAMERA_HUNTER:u32=2140;
#[cfg(not(feature="formal-original-deck"))]
const REFRESH:u32=0xb8af04;
#[cfg(feature="original-collapse-development")]
const PHASE1:&[u8;8040]=include_bytes!("evcam0008-1.bin");
const COLLAPSE:&[u8;20040]=include_bytes!("evcam0008-3.bin");
const TRACK_BYTES:&[u8;21920]=include_bytes!("evcam0008-5-6-7.bin");
const STRIDE:usize=40;
type Pose=[u32;10];
const FIELD_OFFSETS:[u32;10]=[64,68,72,96,100,104,80,84,88,60];
static INSTALLED:AtomicBool=AtomicBool::new(false);

fn film_pose(film:usize,frame:usize)->Option<Pose>{
 let clip=match film {#[cfg(feature="original-collapse-development")] 1=>(0,201),3=>(0,501),5=>(0,176),6=>(176,181),7=>(357,191),_=>return None};
 if frame>=clip.1{return None}
 let at=(clip.0+frame)*STRIDE;
 let data:&[u8]=match film {
  #[cfg(feature="original-collapse-development")] 1=>PHASE1,
  3=>COLLAPSE,_=>TRACK_BYTES,
 };
 // File stores exact world coordinates and rolled up vector as read from
 // HD's native evcam. GU expects the same world coordinates and FOV degrees.
 Some(core::array::from_fn(|i|{
  let j=at+i*4;
  u32::from_le_bytes([data[j],data[j+1],data[j+2],data[j+3]])
 }))
}

#[cfg(feature="original-collapse-development")]
pub(super) fn ordinary_deck_view(hunter:&Hunter)->bool{
 let observer=hunter.actor_address();
 let manager=unsafe{rd::<u32>(entry(SCAMERA))};
 if manager==0||!hunter.is_quest()||!unsafe{hunter.is_alive()}{return false}
 let camera=unsafe{rd::<u32>(manager+PRIMARY)};
 camera!=0&&unsafe{rd::<u32>(camera)}==entry(QUEST_CAMERA)&&
    matches!(unsafe{rd::<u32>(camera+12)}&7,1|2)&&
    !(1..8).any(|i|unsafe{rd::<u32>(manager+PRIMARY+0x1b0*i)}==camera)&&
    unsafe{rd::<u32>(camera+CAMERA_HUNTER)}==observer&&
    binder_pull::camera_sample_for(observer).is_none()&&
    crate::final_live::camera_sample(observer).is_none()&&crate::phase::camera_sample(observer).is_none()&&crate::collapse_movie::camera_sample(observer).is_none()
}
unsafe fn scoped_pose(manager:u32)->Option<(u32,Pose,usize,usize)>{
 if manager==0||unsafe{rd::<u32>(entry(SCAMERA))}!=manager{return None}
 let camera=unsafe{rd::<u32>(manager+PRIMARY)};
 if camera==0||unsafe{rd::<u32>(camera)}!=entry(QUEST_CAMERA)||
    !matches!(unsafe{rd::<u32>(camera+12)}&7,1|2)||
    (1..8).any(|i|unsafe{rd::<u32>(manager+PRIMARY+0x1b0*i)}==camera){return None}
 let observer=unsafe{Hunter::local()}?;
 if !observer.is_quest()||!unsafe{observer.is_alive()}||
    unsafe{rd::<u32>(camera+CAMERA_HUNTER)}!=observer.actor_address(){return None}
 let sample=binder_pull::camera_sample_for(observer.actor_address())
   .or_else(||crate::final_live::camera_sample(observer.actor_address()));
 #[cfg(feature="original-collapse-development")]
 let sample=sample.or_else(||crate::phase::camera_sample(observer.actor_address()));
 #[cfg(feature="formal-original-deck")]
 let sample=sample.or_else(||crate::collapse_movie::camera_sample(observer.actor_address()));
 let (film,frame)=sample?;
 Some((camera,film_pose(film,frame)?,film,frame))
}

// Compare actual native view/projection after the ORIGINAL refresh. This is
// observational only; a camera input write is not proof of a rendered film.
#[cfg(feature="formal-original-deck")]
static FILM_READBACK:core::sync::atomic::AtomicU32=core::sync::atomic::AtomicU32::new(0);
#[cfg(feature="formal-original-deck")]
fn mul(m:&[f32;16],v:[f32;4])->[f32;4]{
 core::array::from_fn(|i|m[i]*v[0]+m[i+4]*v[1]+m[i+8]*v[2]+m[i+12]*v[3])
}
#[cfg(feature="formal-original-deck")]
fn film_readback(manager:u32,camera:u32,pose:Pose,film:usize,frame:usize){
 if !matches!(film,3|5..=7){return}
 let rect=unsafe{rd::<[i32;4]>(manager+104)};
 let (width,height)=(rect[2].saturating_sub(rect[0]),rect[3].saturating_sub(rect[1]));
 if width<=0||height<=0{return}
 let view=unsafe{rd::<[f32;16]>(manager+224)};
 let projection=unsafe{rd::<[f32;16]>(manager+288)};
 let p:[f32;10]=pose.map(f32::from_bits);
 let eye=mul(&view,[p[0],p[1],p[2],1.]);
 let look=mul(&projection,mul(&view,[p[3],p[4],p[5],1.]));
 let accepted=unsafe{rd::<u32>(manager+PRIMARY)}==camera&&
   eye.iter().chain(look.iter()).all(|x|x.is_finite())&&eye[..3].iter().all(|v|v.abs()<=0.05)&&
   look[3]>0.&& (look[0]/look[3]).abs()<=2./width as f32&&(look[1]/look[3]).abs()<=2./height as f32;
 if accepted{binder_pull::observed_view(film,frame);}
 let index=match film{3=>0,5=>1,6=>2,7=>3,_=>return};let bit=1u32<<(index+if accepted{0}else{4});
 if FILM_READBACK.fetch_or(bit,Ordering::AcqRel)&bit==0 {
  forge::log::prelude::info!("T156 R78 actual primary film={} rendered_matrices={} fov={}",film,accepted,p[9]);
 }
}

unsafe fn replace_pose(camera:u32,pose:Pose)->Pose{
 core::array::from_fn(|i|{
  let p=(camera+FIELD_OFFSETS[i]) as *mut u32;
  let old=unsafe{p.read_volatile()};
  unsafe{p.write_volatile(pose[i])};
  old
 })
}

// GU B8AF04 commits the camera's true view and projection matrices into
// primary viewport +224 and +288 (camera vtable +76: 1C33C -> 7C5E4C;
// +80: 1C358 -> 7C617C), before building the actual frustum.
// A receipt contains the exact four native viewport edge rays used by this HUD.
#[cfg(feature="formal-original-deck")]
fn native_sight(manager:u32,camera:u32,origin:[f32;3],forward:[f32;3])->Option<crate::binder::sight::Sight>{
 if unsafe{rd::<u32>(manager+PRIMARY)}!=camera||unsafe{rd::<u32>(camera)}!=entry(QUEST_CAMERA)||
    unsafe{rd::<u32>(entry(QUEST_CAMERA)+76)}!=entry(0x1c33c)||
    unsafe{rd::<u32>(entry(QUEST_CAMERA)+80)}!=entry(0x1c358){return None}
 let rect=unsafe{rd::<[i32;4]>(manager+104)};
 crate::binder::sight::certify(origin,forward,unsafe{rd::<[f32;16]>(manager+224)},unsafe{rd::<[f32;16]>(manager+288)},
   [rect[2].saturating_sub(rect[0]),rect[3].saturating_sub(rect[1])])
}

// This manager refresh builds the stock view/projection/frusta via the active
// camera vtable. Limit override to its real primary quest object, on game
// thread, and put back exactly the previous native inputs upon return.
// The next unscoped refresh uses the ordinary quest camera without a reset.
#[forge::hook(offset=0xb8af04)]
unsafe fn view_refresh(manager:u32)->u32{
 if !on_game_thread(){return original!(manager)}
 if let Some((camera,pose,film,frame))=(unsafe{scoped_pose(manager)}){
   #[cfg(feature="formal-original-deck")]
   if let Some(h)=unsafe{Hunter::local()}{crate::binder::view_rejected(h.actor_address());}
   let before=unsafe{replace_pose(camera,pose)};
   let result=original!(manager);
   #[cfg(feature="formal-original-deck")] film_readback(manager,camera,pose,film,frame);
   unsafe{replace_pose(camera,before);}
   return result
 }
 #[cfg(feature="formal-original-deck")]
 {
  let Some(h)= (unsafe{Hunter::local()}) else{return original!(manager)};
  if manager==0||unsafe{rd::<u32>(entry(SCAMERA))}!=manager||!ordinary_deck_view(&h){
   crate::binder::view_rejected(h.actor_address());return original!(manager)
  }
  let camera=unsafe{rd::<u32>(manager+PRIMARY)};
  if let Some((slot,yaw,pitch,origin,velocity))=crate::binder::mount_view(h.actor_address()){
   // Source pose uses the actual aligned, mounted hunter root and facing.
   // Native movement::set_facing writes both model and target headings.
   if h.character().model_yaw()!=yaw{crate::binder::view_rejected(h.actor_address());return original!(manager)}
   let Some((eye,target,forward))=crate::binder::sight::source_pose(h.character().position(),yaw,pitch)else{crate::binder::view_rejected(h.actor_address());return original!(manager)};
   let pose=[eye[0].to_bits(),eye[1].to_bits(),eye[2].to_bits(),target[0].to_bits(),target[1].to_bits(),target[2].to_bits(),0,1f32.to_bits(),0,crate::binder::sight::SOURCE_FOV.to_bits()];
   let before=unsafe{replace_pose(camera,pose)};
   let result=original!(manager);
   let accepted=native_sight(manager,camera,eye,forward);
   unsafe{replace_pose(camera,before);}
   if let Some(sight)=accepted{crate::binder::view_accepted(h.actor_address(),slot,yaw,pitch,origin,velocity,sight);}
   else{crate::binder::view_rejected(h.actor_address());}
   return result
  }
  crate::binder::view_rejected(h.actor_address());
 }
 original!(manager)

}

// HD 10B86D2B skips original local hunter rendering when the scope
// flag is set. GU uPlayerQuest +0x30 -> 29CDC4 -> 27C44C ->303C0C ->539DA4;
// 539DA4 submits the attached child (+1114) and the actor model (93B124).
// Suppress this draw call only with real, current mounted camera receipt;
// never mutate draw bits, equipment, materials or scene state.
#[cfg(feature="formal-original-deck")]
#[forge::hook(offset=0x539da4)]
unsafe fn mounted_hunter_render(actor:u32,renderer:u32){
 if on_game_thread(){
  if let Some(h)=unsafe{Hunter::local()}{
   let local=h.actor_address();
   let own_weapon=h.primary_weapon_part().is_some_and(|p|p.actor_address()==actor&&unsafe{rd::<u32>(actor+48)}==local);
   if (actor==local||own_weapon)&&ordinary_deck_view(&h)&&crate::binder::aiming(local){
    return
   }
  }
 }
 original!(actor,renderer)
}
pub(super) fn installed()->bool{INSTALLED.load(Ordering::Acquire)}
pub(super) fn install(){
 let base=entry(0);
 if INSTALLED.load(Ordering::Acquire){return}
 #[cfg(not(feature="formal-original-deck"))]
 if unsafe{rd::<[u32;2]>(base+REFRESH)}!=[0xe92d4ff0,0xe28db01c]{return}
 if !INSTALLED.swap(true,Ordering::AcqRel){forge::install_hook!(base,view_refresh);
  #[cfg(feature="formal-original-deck")]
  if unsafe{rd::<[u32;2]>(base+0x539da4)}==[0xe92d4830,0xe1a05000]{forge::install_hook!(base,mounted_hunter_render);}
 }
}
