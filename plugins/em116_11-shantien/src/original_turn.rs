//! Original turn math shared by low-air 2:4 / 3:40 and the verified ground 1:8 default.
//! 1085E860 chooses the clip; 1085EC90 handles the unsigned ring and angle step.
/// Frontier logic advances on one tick per two 60 Hz action samples.
/// Count the exact crossed source samples; an unchanged or fractional native
/// frame cannot consume a second turn. The end of each window is exclusive.
pub(super) fn source_window_ticks(previous:f32,now:f32,first:f32,last:f32)->u16 {
    if !previous.is_finite()||!now.is_finite()||now<=previous||last<=first{return 0}
    let a=(libm::floorf(previous*0.5) as i32+1).max(libm::ceilf(first*0.5) as i32);
    let b=(libm::floorf(now*0.5) as i32).min(libm::ceilf(last*0.5) as i32-1);
    (b-a+1).max(0).min(u16::MAX as i32) as u16
}
#[derive(Clone, Copy)]
pub(super) struct Turn {
    pub target: u16,
    pub clip: u16,
    pub progress: f32,
    pub ready: bool,
    // Native B20 and B71 are independent fields; callers supply the proven pair.
    speed: f32,
    bonus: u8,
    ground: bool,
}
impl Turn {
    pub(super) const EMPTY: Self = Self {target:0,clip:0,progress:0.,ready:false,speed:0.,bonus:0,ground:false};
    pub(super) fn new(target:u16, yaw:u16, speed:f32, bonus:u8) -> Self {
        Self {target,clip:select(target.wrapping_sub(yaw),false),speed,bonus,..Self::EMPTY}
    }
    #[cfg(feature="original-collapse-development")]
    pub(super) fn default_deck(target:u16,yaw:u16)->Self{
        // All ten native em116 rage-tuning pointers are null. Its
        // dispatcher always retains B20=1, and 1:8 clears B71 to zero.
        Self{target,clip:select(target.wrapping_sub(yaw),true),speed:1.,bonus:0,ground:true,..Self::EMPTY}
    }
    fn step_units(self) -> u16 {
        // Source uses x87 extended precision / trunc to integer. The current
        // known SH normal branch (1,0) is away from a rounding boundary.
        // FDIVP at 1085ED55 divides the original angle by ((end-start)*0.5).
        let base=if self.ground {23666_f64/((50.-10.)*0.5)} else {32768_f64/(30.*0.5)};
        (base * f64::from(self.speed) *
            f64::from(100 + u16::from(self.bonus)) * (0.01_f32 as f64)) as u16
    }
    pub(super) fn step(&mut self, yaw:u16, frame:f32, ended:bool) -> Delta {
        let weight = self.step_units();
        if weight == 0 {return Delta::Reject;}
        let left = self.target.wrapping_sub(yaw);
        let closes = u32::from(left.wrapping_add(weight)) < 2*u32::from(weight);
        if ended {
            if closes {self.ready=true; return Delta::Complete}
            self.clip=select(left,self.ground);self.progress=0.;
            return Delta::Play(self.clip)
        }
        // FZ does not rotate at frame 40 itself; do not double-apply the same
        // published interval if another native callback exposes that frame.
        let last=if self.ground{50.}else{40.};
        let ticks=source_window_ticks(self.progress,frame,10.,last);
        self.progress=frame;
        if ticks==0{return Delta::Wait}
        let mut heading=yaw;
        for _ in 0..ticks{
            let d=self.target.wrapping_sub(heading);
            let snap=u32::from(d.wrapping_add(weight))<2*u32::from(weight);
            heading=if snap{self.target}else if d<0x8000{
                heading.wrapping_add(weight)
            }else{heading.wrapping_sub(weight)};
        }
        Delta::Facing(heading)
    }
}
fn select(left:u16,ground:bool)->u16{
    let clips=if ground{[22,25,24]}else{[56,50,49]};
    if left<=10923||u32::from(left)>=65536-10923 {clips[0]}
    else if left>=0x8000 {clips[1]}
    else {clips[2]}
}
pub(super) enum Delta {Wait, Facing(u16), Play(u16), Complete, Reject}

#[cfg(feature="formal-original-deck")]
impl Turn{
 pub(super) fn formation_checkpoint(self)->Option<[u32;3]>{
  (self.speed==1.&&self.bonus==0&&!self.ground&&matches!(self.clip,49|50|56)&&self.progress.is_finite()&&self.progress>=0.)
  .then_some([u32::from(self.target)|(u32::from(self.clip)<<16),self.progress.to_bits(),u32::from(self.ready)])
 }
 pub(super) fn formation_restore(w:[u32;3])->Option<Self>{
  let clip=(w[0]>>16)as u16;let progress=f32::from_bits(w[1]);
  (matches!(clip,49|50|56)&&progress.is_finite()&&progress>=0.&&w[2]<=1).then_some(Self{target:w[0]as u16,clip,progress,ready:w[2]==1,speed:1.,bonus:0,ground:false})
 }
}


#[cfg(all(feature="formal-original-deck",feature="original-collapse-development"))]
impl Turn{
 pub(super) fn volcano_checkpoint(self)->Option<[u32;4]>{
  (!self.ground&&matches!(self.speed,1.|1.5)&&self.bonus==0&&matches!(self.clip,49|50|56)&&self.progress.is_finite()&&self.progress>=0.)
    .then_some([u32::from(self.target)|(u32::from(self.clip)<<16),self.progress.to_bits(),u32::from(self.ready),self.speed.to_bits()])
 }
 pub(super) fn volcano_restore(w:[u32;4])->Option<Self>{
  let clip=(w[0]>>16)as u16;let progress=f32::from_bits(w[1]);let speed=f32::from_bits(w[3]);
  (matches!(clip,49|50|56)&&progress.is_finite()&&progress>=0.&&w[2]<=1&&matches!(speed,1.|1.5))
    .then_some(Self{target:w[0]as u16,clip,progress,ready:w[2]==1,speed,bonus:0,ground:false})
 }
}

#[cfg(feature="formal-original-deck")]
impl Turn{
 pub(super) fn ground_checkpoint(self)->Option<[u32;3]>{
  (self.ground&&self.speed==1.&&self.bonus==0&&matches!(self.clip,22|24|25)&&self.progress.is_finite()&&self.progress>=0.)
  .then_some([u32::from(self.target)|(u32::from(self.clip)<<16),self.progress.to_bits(),u32::from(self.ready)])
 }
 pub(super) fn ground_restore(w:[u32;3])->Option<Self>{
  let clip=(w[0]>>16)as u16;let progress=f32::from_bits(w[1]);
  (matches!(clip,22|24|25)&&progress.is_finite()&&progress>=0.&&w[2]<=1)
  .then_some(Self{target:w[0]as u16,clip,progress,ready:w[2]==1,speed:1.,bonus:0,ground:true})
 }
}
