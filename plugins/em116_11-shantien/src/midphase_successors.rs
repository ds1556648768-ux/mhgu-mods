//! Source phase-2 followups (ground/volcano shared paths not implied).
//! These helpers dispatch no clip or hit by themselves. Preserve distinct
//! native timing predicates and real attack binding before authorizing use.
#![allow(dead_code)]

/// Original 10D12D52 seeds the per-3:52 route generator from actor B64.
/// 10D12A70 generates two 15-bit samples per point (range and arc angle).
#[derive(Clone,Copy)]
pub(super) struct Patrol52 { seed:u32, legs:u8 }
pub(super) enum PatrolArrival { More, Orbit, Wait }
impl Patrol52 {
    pub(super) fn new(original_b64:u16)->Self{Self{seed:u32::from(original_b64),legs:6}}
    pub(super) fn next_target(&mut self)->[f32;3]{
        let random=|s:&mut u32|{
            *s=s.wrapping_mul(0x343fd).wrapping_add(0x269ec3);
            ((*s>>16)&0x7fff) as u16
        };
        let radius=9000.-f32::from(random(&mut self.seed)%1000);
        let units=(f32::from(random(&mut self.seed)%180)*65536.*f32::from_bits(0x3b360b61)+0.5) as u16;
        // PC source performs these multiplications on x87 before rounding
        // its sine/cosine outputs, then applies the single precision origin.
        let theta=f64::from(units)*f64::from(f32::from_bits(0x40c90fdb))*f64::from(f32::from_bits(0x37800000));
        [f32::from_bits(0x45ff8cf2)+radius*libm::cos(theta) as f32,-96.,
         f32::from_bits(0x460c3055)-radius*libm::sin(theta) as f32]
    }
    /// 3:52 consumes a leg on equality, unlike 3:40 and 3:54.
    pub(super) fn distance_consumed(&mut self, remaining:f32)->PatrolArrival{
        if !remaining.is_finite() || remaining>0. || self.legs==0 {return PatrolArrival::Wait}
        self.legs-=1;
        if self.legs==0 {PatrolArrival::Orbit} else {PatrolArrival::More}
    }
}
/// 10D12C10 uses FFFF-diff on one side (not ordinary signed ABS).
pub(super) fn patrol_turn_error(target:u16,current:u16)->u16{
    let d=current.wrapping_sub(target);
    if d>=0x8000 {0xffff-d} else {d}
}
pub(super) const FIRST_TURN_52:u16=0x1555;
pub(super) const BETWEEN_LEGS_TURN_52:u16=0x4000;
pub(super) const REVERSE_FRAMES_52:[f32;2]=[22.,48.];
pub(super) const REVERSE_STEP_52:u16=0x9d8;
pub(super) const ORBIT_FRAMES:[f32;2]=[40.,80.];
pub(super) const ORBIT_STEP:u16=0x666;
// 3:54 two source aim points, including its specific second vector;
// do not substitute player following or the prior 3:40 fixed vector.
pub(super) const SOURCE_SWEEP_POINTS:[[f32;3];2]=[[7985.,0.,0.],[7985.,0.,9000.]];
pub(super) const SWEEP_CUE_CLIPS:[u16;4]=[105,106,107,53];
pub(super) fn sweep_forward_consumed(remaining:f32)->bool{
    remaining.is_finite()&&remaining<0.
}

/// Original shared 3:40..43 path enters dispatch at 10D11C20. Different
/// target geometry does not justify replaying the animation or rewriting
/// the desk target once a flight leg has started.
pub(super) fn orbit_40_to_43_target(slot:u8,original_b64:u16,source_aim_mode:u8,
                                     actor:[f32;3],selected:[f32;3])->Option<[f32;3]> {
    let pi=f32::from_bits(0x40490fdb);
    let theta=match slot {
        40|42=>pi,41=>0.,
        43 if source_aim_mode==1=>{
            if !actor.into_iter().chain(selected).all(f32::is_finite){return None}
            let x=selected[0]-actor[0];let z=selected[2]-actor[2];
            let d=libm::sqrt(f64::from(x)*f64::from(x)+f64::from(z)*f64::from(z));
            if !d.is_finite()||d>=i32::MAX as f64{return None}
            if d==0.{return Some(actor)}
            let n=1./d as f32;let m=d as i32 as f32*2.;
            return Some([actor[0]+x*n*m,actor[1],actor[2]+z*n*m]);
        }
        43=>{
            let units=(f32::from(original_b64%180)*65536.*f32::from_bits(0x3b360b61)+0.5) as u16;
            f32::from(units)*f32::from_bits(0x40c90fdb)*f32::from_bits(0x37800000)
        }
        _=>return None,
    };
    // 10006880 rotates (9000,0,0) in the source coordinate convention.
    let theta=f64::from(theta);
    let x=(9000.*libm::cos(theta)) as f32;
    let z=(-9000.*libm::sin(theta)) as f32;
    Some([7985.+x,0.,9000.+z])
}
/// An already authenticated source owner may emit proximity 16 and one
/// selected secondary source event below 1600. The ids are source ids only
/// until proper resource and callback binding; this function does
/// not grant an attack or visual callback. Slots 41..43 also have a separate
/// eight-tick visual/effect path which must not be substituted by this cue.
pub(super) fn orbit_proximity_cues(distance:f32,already_emitted:bool,previous:&mut u8,state:&mut u16)->Option<[u8;2]> {
    if already_emitted||!distance.is_finite()||!(0. ..1600.).contains(&distance){return None}
    let mut index=(crate::midphase_core::selection_step(state)%6) as u8;
    if index==*previous{index=(index+1)%6;}
    *previous=index;
    Some([16,[30,36,39,40,43,50][usize::from(index)]])
}


#[cfg(feature="formal-original-deck")]
impl Patrol52{
 pub(super) fn checkpoint(self)->[u32;2]{[self.seed,u32::from(self.legs)]}
 pub(super) fn restore(w:[u32;2])->Option<Self>{(w[1]<=6).then_some(Self{seed:w[0],legs:w[1]as u8})}
}
