//! Later original st343 ground geometry. Does not affect the volcano.
use mhgu_sdk::{geometry::{Angle,world_offset},monster::context::MonsterContext,motion::MotionFrame};
use crate::{deck_charge::source_size,midphase_core::root166};
include!("deck_later_identity.rs");
include!("deck_later_curves.rs");
include!("deck_beam_curves.rs");
include!("deck_burst_identity.rs");

pub(super) fn clamped_pose(ctx:&mut MonsterContext<'_>,clip:u16,m:&MotionFrame,last:f32)->Option<()>{
    let (cx,cz,end):(&[[u32;4]],&[[u32;4]],f32)=match clip{
       133=>(&DECK_133_X,&DECK_133_Z,532.),
       144=>(&DECK_144_X,&DECK_144_Z,412.),
       _=>return None
    };
    let prev=last.max(0.);
    if m.end!=end||!(prev..=end).contains(&m.frame){return None}
    let at=ctx.simulation_position();
    if !at.into_iter().all(f32::is_finite){return None}
    let size=source_size(ctx)?;
    let d=|curve:&[[u32;4]]| (root166(curve,m.frame)-root166(curve,prev))*size;
    let mut new=world_offset(at,Angle::from_units(ctx.yaw()),[d(cx),0.,d(cz)]);
    // Original m71 retains the exact st343 X/Z limits. On the numbered
    // stock-arena trial those absolute ship coordinates would move a
    // valid actor out of the active terrain before a single source step.
    let stock_trial=cfg!(feature="native-arena-local")&&crate::private_host::arena_mode();
    if !stock_trial{
        new[0]=new[0].clamp(6708.,9237.);
        new[2]=new[2].clamp(7712.,10073.);
    }
    if new[0]!=at[0]||new[2]!=at[2]{
        // Keep relative original root travel and let the real floor in
        // the displayed arena decide whether the proposed step is usable.
        new[1]=crate::deck_ground::ground_height(ctx,new)?;
        ctx.set_motion_position(new);
    }
    Some(())
}
