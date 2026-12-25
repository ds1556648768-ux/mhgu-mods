//! Source phase-zero map-specific qualification, not an equipment or attack provider.
//! Original 816B107E -> species128 directory 82C550FC -> category1 at 8261777C
//! stage343 row at 82617784, 3 authored points; slot0 at 82617704.
//! 8171B126 computes planar distance (zero Y) then 810034CA sqrtf.
//! Only the original >1000 immediate-return path is admitted here.
//! The source <=1000 80/96 controller includes SDT24/23 reaction57, whose
//! actual native producer is not qualified; never misrepresent it as an attack.
use mhgu_sdk::monster::context::MonsterContext;
const TARGET:[f32;3]=[7963.,0.,8800.];
#[inline(never)]
pub fn source_far_return(ctx:&MonsterContext<'_>)->bool {
 if ctx.character().area()!=1 || ctx.rule_state().move_mode!=0 || ctx.ailment_frames()>0.{return false}
 let p=ctx.simulation_position();if !p.iter().all(|x|x.is_finite()){return false}
 let x=p[0]-TARGET[0];let z=p[2]-TARGET[2];
 let distance=libm::sqrtf(x*x+z*z);distance.is_finite()&&distance>1000.
}
