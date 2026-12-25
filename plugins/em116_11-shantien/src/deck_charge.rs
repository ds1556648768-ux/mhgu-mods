//! Source em116 3:4 charge on the exact private deck. Native EMD excludes type2.
use mhgu_sdk::{
    geometry::{Angle,world_offset},monster::context::MonsterContext,motion::MotionFrame,
};
use crate::{deck_ground::ground_height,deck_later::{DECK_89_X,DECK_89_Z},midphase_core::root166,rd,runtime};
include!("deck_charge_identity.rs");
include!("deck_charge_curves.rs");

#[derive(Clone,Copy)]
pub(super) struct Charge{
    pub(super) remaining:f32,
    size:f32,
    steps:f32,
}

pub(super) fn source_size(ctx:&MonsterContext<'_>)->Option<f32>{
    let c=ctx.character();
    if !c.has_model(){return None}
    let [x,y,z]=c.scale();
    if ![x,y,z].into_iter().all(f32::is_finite)||!(1. ..=1.25).contains(&x)
        ||(x-y).abs()>0.000002||(x-z).abs()>0.000002{return None}
    // Original 10D228C2 writes an integer 100..125 size per body.
    // Use the actual loaded GU individual, not a fixed size or a second
    // RNG draw; non-source scales/temporary visual distortions fail closed.
    let pct=libm::roundf(x*100.);
    let size=pct*0.01f32;
    ((size-x).abs()<=0.000002).then_some(size)
}
impl Charge{
    pub(super) fn from_live(ctx:&MonsterContext<'_>,hunter:u32)->Option<Self>{
        if hunter==0{return None}
        let size=source_size(ctx)?;
        let p=ctx.simulation_position();
        let t=unsafe{rd::<[f32;3]>(hunter+0x40)};
        if !p.into_iter().chain(t).all(f32::is_finite){return None}
        let range=libm::hypotf(t[0]-p[0],t[2]-p[2]);
        if !range.is_finite(){return None}
        // PC 10D220CA→10D2217A; selected real hunter C9F=1, CA0=0.
        // Source mhfemd[0..4][em116].types are all 1,4,4,4,4,5,0,0,0.
        // 1086FF90(2) cannot match any timer on this species even while
        // damaged. Never infer this branch from a GU ailment or hit flag.
        Some(Self{remaining:(range-size*500.).max(0.),size,steps:0.})
    }

    pub(super) fn pose(&mut self,ctx:&mut MonsterContext<'_>,hunter:u32,clip:u16,
        m:&MotionFrame,last:f32,dt:f32)->Option<()>
    {
        let (cx,cz,end,restart):(&[[u32;4]],&[[u32;4]],f32,Option<f32>)=match clip{
            83=>(&DECK_83_X,&DECK_83_Z,104.,None),
            84=>(&DECK_84_X,&DECK_84_Z,30.,Some(0.)),
            85=>(&DECK_85_X,&DECK_85_Z,194.,None),
            89=>(&DECK_89_X,&DECK_89_Z,94.,Some(56.)),
            _=>return None
        };
        if m.end!=end||!(0. ..=end).contains(&m.frame){return None}
        let last=last.max(0.);
        let wrap=m.frame<last&&!m.ended&&restart.is_some_and(|f|m.restart==f&&m.frame>=f&&last>=f);
        if m.frame<last&&!wrap{return None}
        if m.frame==last{return Some(())}
        let was=ctx.simulation_position();
        if !was.into_iter().all(f32::is_finite){return None}
        if matches!(clip,84|89)||clip==83&&m.frame>=78. {
            let t=unsafe{rd::<[f32;3]>(hunter+0x40)};
            if !t.into_iter().all(f32::is_finite){return None}
            self.steps+=dt*0.5;
            let whole=libm::floorf(self.steps);
            self.steps-=whole;
            if whole>0.{
                let old=ctx.yaw();
                let x=t[0]-was[0];let z=t[2]-was[2];
                if x!=0.||z!=0.{
                    let want=runtime::heading(x,z);
                    let error=want.wrapping_sub(old);
                    // M83 authored >=78 cap128; original M84 invokes
                    // 1085E380(flag=0,cap64), both directions are permitted.
                    let cap=(whole*(if clip==83{128.}else{64.})).min(32768.)as u16;
                    let next=if error<=0x8000{old.wrapping_add(error.min(cap))}
                        else{old.wrapping_sub(error.wrapping_neg().min(cap))};
                    ctx.set_yaw(Angle::from_units(next));
                }
            }
        }
        let d=|keys:&[[u32;4]]| (root166(keys,m.frame)-root166(keys,last)
            +if wrap{root166(keys,end)-root166(keys,restart.unwrap_or(0.))}else{0.})*self.size;
        let local=[d(cx),0.,d(cz)];
        if !local.into_iter().all(f32::is_finite){return None}
        if local[0]!=0.||local[2]!=0.{
            let mut at=world_offset(was,Angle::from_units(ctx.yaw()),local);
            at[1]=ground_height(ctx,at)?;
            ctx.set_motion_position(at);
        }
        // Decrement only the authored local forward carrier (10850E50),
        // not elapsed time, target distance, world displacement, or dash length.
        if matches!(clip,84|89){self.remaining-=local[2];}
        Some(())
    }
}


#[cfg(feature="formal-original-deck")]
impl Charge{
 pub(super) fn checkpoint(self,ctx:&MonsterContext<'_>)->Option<[u32;3]>{
  (self.remaining.is_finite()&&self.steps.is_finite()&&(0. ..1.).contains(&self.steps)&&source_size(ctx)==Some(self.size))
  .then_some([self.remaining.to_bits(),self.size.to_bits(),self.steps.to_bits()])
 }
 pub(super) fn restore(ctx:&MonsterContext<'_>,w:[u32;3])->Option<Self>{
  let [remaining,size,steps]=w.map(f32::from_bits);let v=Self{remaining,size,steps};v.checkpoint(ctx).map(|_|v)
 }
}
