//! Execute exported flow without copying source weights or inventing fallback actions.
use mhgu_sdk::monster::context::MonsterContext;
pub enum Op<T>{
    Request(T,u16), Jump(u16), Tail(u8), Branch(bool,u16,u16), AdvanceRoll(u16), Wait, Return,
}
pub enum Exit<T>{ Requested(T), Waiting, Returned }
/// Leave PC and roll untouched on missing observations. The source adapter
/// decides whether a new roll occurs on request or only on admission.
pub fn execute<T>(id:&mut u8,pc:&mut u16,roll:&mut u8,mut step:impl FnMut(u8,u16,u8)->Op<T>)->Exit<T>{
    loop {
        match step(*id,*pc,*roll){
            Op::Request(ticket,next)=>{*pc=next;return Exit::Requested(ticket)}
            Op::Jump(next)=>*pc=next,
            Op::Tail(next)=>{*id=next;*pc=0}
            Op::Branch(pass,yes,no)=>*pc=if pass{yes}else{no},
            Op::AdvanceRoll(next)=>{*roll=roll.wrapping_add(1)&31;*pc=next}
            Op::Wait=>return Exit::Waiting,
            Op::Return=>return Exit::Returned,
        }
    }
}
pub fn band(distance_squared:f32,limits:&[f32])->usize{
    limits.partition_point(|&d|distance_squared>d*d)
}
pub fn sector(relative:u16,start:u8,end:u8)->bool{
    let n=(relative>>8) as u8;
    if start<=end{(start..=end).contains(&n)}else{n>=start || n<=end}
}
/// Consume before callbacks, which may change the action or re-enter the actor.
pub fn dispatch(ctx:&mut MonsterContext<'_>,clip:u16,sample:f32,handoff:u32,rows:&[u32],
    mut take:impl FnMut(&MonsterContext<'_>,&[u32],f32)->Option<u32>,
    mut notify:impl FnMut(&mut MonsterContext<'_>,u16,u32,f32)){
    if !sample.is_finite(){return}
    let limit=sample.min(handoff as f32);
    let action=ctx.current_action();
    while let Some(stamp)=take(ctx,rows,limit){
        notify(ctx,clip,stamp,limit);
        if ctx.current_action()!=action{break}
    }
}
pub fn next_marker(index:&mut usize,rows:&[u32],limit:f32)->Option<u32>{
    let &stamp=rows.get(*index)?;
    if stamp as f32>limit{return None}
    *index+=1;
    Some(stamp)
}
