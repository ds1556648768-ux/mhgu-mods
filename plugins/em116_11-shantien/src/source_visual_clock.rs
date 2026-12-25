//! Shared source visual stream1, original PC 108FCEE0/10B703D0.
//! GU native scene RNG only seeds this separate port stream, not battle
//! selection RNG 0x496F0. Different engine seed and unrelated native
//! particle consumers cannot be bit-identical to the original engine.
use mhgu_sdk::{scene,sync::Shared};
use crate::{rd,runtime::entry};
#[derive(Clone,Copy)]struct Stream{stamp:Option<(u32,u16)>,seed:u16}
static STREAM:Shared<Stream>=Shared::new(Stream{stamp:None,seed:0});
/// Actual sGameControl logic serial/fraction, same as R77 storm clock.
pub(super) fn native_clock()->Option<(u32,u16)>{
 let p=unsafe{rd::<u32>(entry(0x188ca48))};if p==0||p%4!=0{return None}
 let serial=unsafe{rd::<u32>(p+64)};let seconds=unsafe{rd::<u32>(p+52)};let fraction=unsafe{rd::<f32>(p+56)};
 if seconds>=35_999_999||!fraction.is_finite()||!(0.0..60.).contains(&fraction){return None}
 Some((serial,(seconds.wrapping_mul(30).wrapping_add((fraction*0.5)as u32)) as u16))
}
fn step(s:&mut u16)->u16{*s=((176*u32::from((*s).max(1)))%0xff53)as u16;*s}
fn advance(seed:&mut u16,count:u16){
 // Equivalent to exactly count original global RNG steps; bounded even
 // over a camp/room pause or wrapping original u16 world timer.
 if count==0{return}
 let mut n=u32::from(count);let mut a=176u32;let mut x=u32::from((*seed).max(1));
 while n!=0{if n&1!=0{x=((u64::from(x)*u64::from(a))%0xff53)as u32;}
    a=((u64::from(a)*u64::from(a))%0xff53)as u32;n>>=1;}
 *seed=x as u16;
}
#[inline(never)] pub(super) fn synchronise(stamp:(u32,u16)){
 STREAM.with(|s|{match s.stamp {
  None=>{s.seed=(unsafe{scene::random_u32()}%0xff53)as u16;step(&mut s.seed);}
  Some((old_serial,_)) if stamp.0<old_serial=>{s.seed=(unsafe{scene::random_u32()}%0xff53)as u16;step(&mut s.seed);}
  Some((_,old))=>advance(&mut s.seed,stamp.1.wrapping_sub(old)),
 };s.stamp=Some(stamp);});
}
/// Actual original consumer count: one call per requested value.
#[inline(never)] pub(super) fn draw<const N:usize>()->Option<[u16;N]>{
 STREAM.with(|s|s.stamp.map(|_|core::array::from_fn(|_|step(&mut s.seed))))
}

pub(super) fn checkpoint()->Option<u16>{STREAM.with(|s|s.stamp.map(|_|s.seed).filter(|v|*v>0&&*v<0xff53))}
pub(super) fn resume_checkpoint(seed:u16)->bool{
 let Some(stamp)=native_clock()else{return false};if seed==0||seed>=0xff53{return false}
 STREAM.with(|s|*s=Stream{stamp:Some(stamp),seed});true
}
