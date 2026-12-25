//! Original type7 ordinary red strip uses effect.bin bank4 raw0 and team SBT renderer.
use mhgu_sdk::{monster::context::MonsterContext,particle::{self,Anchor,Bank},sync::Shared};
use mhfz_sdk::trail::{self,Blade,Sample,Curve};
use core::sync::atomic::{AtomicU32,Ordering};
include!("eye_strip_curve.rs");
pub(super) static BANK:Bank=Bank::new(c"effect\\frontier_eyestrip\\particles",&[0,0,1,0,1,0,1,0]);
static BOUND:AtomicU32=AtomicU32::new(0);
static UNITS:[AtomicU32;2]=[AtomicU32::new(0),AtomicU32::new(0)];
static OWNER:AtomicU32=AtomicU32::new(0);
static SERIAL:AtomicU32=AtomicU32::new(1);
static SAMPLES:Shared<Option<(u32,u32,[Sample;2])>>=Shared::new(None);
extern "C" fn released(unit:u32){for slot in &UNITS{let _=slot.compare_exchange(unit,0,Ordering::AcqRel,Ordering::Acquire);}}
unsafe extern "C" fn snapshot<const E:usize>(out:*mut Sample)->u32 {
    SAMPLES.try_with(|s|{if let Some((_,ver,items))=s.as_ref(){unsafe{out.write(items[E]);}*ver}else{0}}).unwrap_or(0)
}
fn bind()->bool{
    let mut b=BOUND.load(Ordering::Acquire);
    if b&1==0&&unsafe{trail::bind_curve(c"effect\\frontier_eyestrip\\m500",snapshot::<0>,&CURVE)}{b|=1;}
    if b&2==0&&unsafe{trail::bind_curve(c"effect\\frontier_eyestrip\\m501",snapshot::<1>,&CURVE)}{b|=2;}
    BOUND.store(b,Ordering::Release);b==3
}
pub(super) fn retire(owner:u32){
    SAMPLES.with(|s|{if s.as_ref().is_some_and(|x|x.0==owner){*s=None;}});
    if OWNER.compare_exchange(owner,0,Ordering::AcqRel,Ordering::Acquire).is_ok(){for slot in &UNITS{let u=slot.swap(0,Ordering::AcqRel);if u!=0{unsafe{particle::stop_unit(u)}}}}
}
// The authored span is taken from the original team-converted raw0, not a guessed width.
const SPAN:f32=f32::from_bits(0x4340aaf4);
pub(super) fn samples(history:&[[[[f32;4];4];14];2],current:&[[[f32;4];4];2],profile:u8)->Option<[Sample;2]>{
    let xyz=|v:[f32;4]|[v[0],v[1],v[2]];
    let result:[Sample;2]=core::array::from_fn(|eye|{
        // 11412fe0–13012: current attachment column2 length times raw profile width.
        let pose:[f32;16]=core::array::from_fn(|i|current[eye][i/4][i%4]);
        let width=Blade::from_pose(&pose,0.,if profile==3{0.1}else{0.06}).map_or(0.,|b|b.length);
        // 11413130–13657: interpolated X and swapped-Z columns, normalized cross
        // forms each of the original 24 matrices. Team skin reuses their same strip
        // layout and normalizes this cross-product before authored span is applied.
        let poses:[Blade;6]=core::array::from_fn(|i|{let m=history[eye][i];Blade{base:xyz(m[3]),x:xyz(m[0]),y:xyz(m[2]),length:SPAN*width}});
        Sample{poses,tint:[255,0,0,255]}
    });
    result.iter().all(|s|s.poses.iter().all(|p|p.length.is_finite()&&p.length>0.)).then_some(result)
}
pub(super) fn publish(ctx:&MonsterContext<'_>,samples:[Sample;2]){
    let owner=ctx.actor_address();
    if !bind()||!particle::observe_release(released){retire(owner);return;}
    let old=OWNER.load(Ordering::Acquire);if old!=owner&&OWNER.compare_exchange(0,owner,Ordering::AcqRel,Ordering::Acquire).is_err(){return;}
    let serial=SERIAL.fetch_add(1,Ordering::Relaxed).wrapping_add(1).max(1);
    SAMPLES.with(|s|*s=Some((owner,serial,samples)));
    let origin=ctx.character().position();let yaw=0;
    for (i,slot) in UNITS.iter().enumerate(){if slot.load(Ordering::Acquire)==0{unsafe{BANK.emit_tracked(i,Anchor::World(origin,yaw),|u|slot.store(u,Ordering::Release));}}let u=slot.load(Ordering::Acquire);if u!=0{unsafe{particle::move_world_unit(u,origin);}}}
}
