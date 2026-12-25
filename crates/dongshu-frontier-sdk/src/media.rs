//! The client retains its own list of unit IDs. FRT1 validates ownership and release.
extern crate alloc;
use self::alloc::vec::Vec;
use super::runtime::get;
use core::sync::atomic::AtomicU8;
fn client()->u32{
    static NAMESPACE:AtomicU8=AtomicU8::new(0);
    core::ptr::addr_of!(NAMESPACE) as u32
}
pub fn observe_release(cb:mhgu_sdk::particle::OnRelease)->bool{
    get().is_some_and(|a|(a.watch)(cb))
}
/// # Safety
/// Supply a live native handle owned by this action.
pub unsafe fn stop_unit(u:u32){if let Some(a)=get(){unsafe{(a.stop)(u)}}}
/// # Safety
/// Supply a live native handle owned by this action.
pub unsafe fn pose_world_unit(u:u32,p:[f32;3],r:[u16;3]){
    if let Some(a)=get(){unsafe{(a.pose)(u,&p,&r)}}
}
pub struct Units{units:Vec<u32>,id:u32}
impl Units{
    /// # Safety
    /// Only report units created by this emitter.
    pub unsafe fn track(emit:impl FnOnce(&mut dyn FnMut(u32)))->Option<Self>{
        unsafe{Self::track_for(0,emit)}
    }
    /// # Safety
    /// Only report units created by this emitter. Retire on owner destruction.
    pub unsafe fn track_for(owner:u32,emit:impl FnOnce(&mut dyn FnMut(u32)))->Option<Self>{
        let a=get()?;
        let id=(a.fx_begin)();
        if id==0{return None}
        let mut units=Vec::new();
        emit(&mut |u|if u!=0{unsafe{(a.fx_claim)(u,client(),owner,id)};units.push(u)});
        (!units.is_empty()).then_some(Self{units,id})
    }
    pub fn live(&self)->bool{get().is_some_and(|a|self.units.iter().any(|&u|(a.fx_alive)(u,self.id)))}
    pub fn move_to(&self,p:[f32;3],angles:[u16;3]){
        if let Some(a)=get(){for &u in &self.units{(a.fx_pose)(u,self.id,&p,&angles)}}
    }
}
impl Drop for Units{
    fn drop(&mut self){if let Some(a)=get(){for &u in &self.units{(a.fx_drop)(u,self.id)}}}
}
pub fn retire(owner:u32){if owner!=0 && let Some(a)=get(){(a.fx_retire)(client(),owner)}}
pub fn shutdown(){if let Some(a)=get(){(a.fx_retire)(client(),0)}}
pub fn audio<T:'static>(area:u8,clip:u16,playing:u16,frame:f32,end:u32,last:&mut f32,
    sample:impl FnOnce(f32)->&'static [T],mut play:impl FnMut(&T,f32)){
    let Some(a)=get() else{return};
    let mode=(a.audio_window)(area,clip,playing,frame,end,last);
    if mode==0{return}
    let due=sample(frame);
    if mode==2{for event in due{play(event,frame)}}
}
