// Original 8168C4CC and 81694CF4 use opposite argument order; do not use one unsigned delta twice.
// Called from actual em155 (3:41 / 3:55), not from a diagnostic or a new hit hook.
use super::*;
include!("back19_profile.rs");
#[inline(never)]
pub(super) fn back_mode(c:&MonsterContext<'_>,p:HunterPointReceipt)->Option<u16>{
    let (quadrant,reverse)=crate::directional::original_plane(c,p)?;
    let yaw=c.yaw();
    let q=quadrant.wrapping_sub(0x4000).wrapping_sub(yaw);
    if q<=0x6000||q>0xa000{return Some(0)}
    let d=reverse.wrapping_sub(0x4000).wrapping_sub(yaw);
    Some(if d.min(d.wrapping_neg())<0x1c72 {182}else{91})
}
#[inline(never)]
pub(super) fn back_turn(c:&mut MonsterContext<'_>,point:HunterPointReceipt,cap:u16){
    // For #55917 (NOT #53232), no flag2 / live-hunter retarget: actual +B24, flag16, zero translation.
    // The original ignores its helper's return when no target/health window is valid.
    if cap==0{return} let Some((_,target))=crate::directional::original_plane(c,point)else{return};
    let yaw=c.yaw();let d=target.wrapping_sub(yaw);
    let step=if d<=0x8000{i32::from(d.min(cap))}else{-i32::from(d.wrapping_neg().min(cap))};
    c.set_yaw(Angle::from_units(yaw).offset(step));
}
#[inline(never)]
pub(super) fn active(c:&mut MonsterContext<'_>,attempt:NonZeroU64,mask:&mut u8,first:f32,
 iv:(f32,f32,f32),dt:f32,slots:&mut [Option<crate::OwnedBodyContact>;8],world:&mut crate::world_contact::Lane){
    let (from,to,end)=iv;let hi=to.min(end);
    if to<=from||hi<=from||!dt.is_finite()||dt<=0.{return}
    for (ix,f) in [first,124.].into_iter().enumerate(){
        let key=1u8<<ix;
        if *mask&key==0 && from<=f && hi>f{
            *mask|=key;let late=(to-f)/(to-from)*dt;
            if ix==0{commit_attached_sdt(c,attempt,57,late,slots);}
            else if let Some(id)=crate::pair_spawn_host::opening::verified_rows(c){world.emit_ground83(c,id,late);}
        }
    }
    // F134 is the distinct power0, original reaction26. No generic damage/knockback is substituted.
}
