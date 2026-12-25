//! Stage policies and damage thresholds belong to each source profile.
use mhgu_sdk::monster::context::MonsterContext;
pub fn entry_threshold(hp:u32,max:u32,numerator:u32,denominator:core::num::NonZeroU32)->u32{
    let d=u64::from(denominator.get());
    ((u64::from(hp)*d).saturating_sub(u64::from(max)*u64::from(numerator))/d) as u32
}
pub fn choose_unvisited(visited:u8,candidates:u8,final_form:u8,draw:impl FnOnce()->u32)->u8{
    let mut available=candidates & !visited;
    if available==0{return final_form}
    let ordinal=draw()%available.count_ones();
    for _ in 0..ordinal{available&=available-1}
    available.trailing_zeros() as u8
}
pub fn breaks(ctx:&MonsterContext<'_>,rules:&[(u8,u8,u8)])->u16{
    rules.iter().fold(0,|bits,&(part,threshold,bit)|{
        let count=ctx.part_break_state(part);
        if bit<16 && count!=u8::MAX && count>=threshold{bits|(1u16<<bit)}else{bits}
    })
}
pub fn groups(ctx:&mut MonsterContext<'_>,forms:u8,flags:u16,rows:&[(u16,u8,u16,u16)],
              permit:impl Fn(u16,u16,u16)->bool){
    for &(group,active,required,forbidden) in rows{
        let visible=active&forms!=0 && flags&required==required && flags&forbidden==0
            && permit(group,required,forbidden);
        if ctx.character().draw_group_visible(group)!=visible{ctx.set_draw_group_visible(group,visible)}
    }
}
/// GU owns the detached actor. Retry a missing joint, never duplicate a detached tail.
pub fn detach(ctx:&mut MonsterContext<'_>,eligible:bool,part:u8,joint:u8)->bool{
    if !eligible || !ctx.locally_owned() || ctx.tail_detached()
        || !ctx.part_break_stage(part).is_some_and(|n|n>0){return false}
    let Some(at)=ctx.character().joint_position(joint.into()) else{return false};
    at.iter().all(|v|v.is_finite()) && ctx.detach_tail(joint,at)
}

pub fn threshold(hp:u32,max:u32,limit:u32,source_max:u32)->bool{
    max!=0 && source_max!=0 && u64::from(hp)*u64::from(source_max)<=u64::from(max)*u64::from(limit)
}
