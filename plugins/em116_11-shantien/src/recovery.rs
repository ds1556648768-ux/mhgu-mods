pub(crate) mod recovery {
 use super::{CURRENT,rd,stock1,stock2,clip0,area_valid, STATUS, AUTHORITY, ACTOR_AREA, ST_MOVE, ST_YAW, CLIP};
 use core::{mem::transmute,ptr::{read_volatile,write_volatile}};
 const ROSTER:u32=0x1851fe0;
 const ACTION:u32=29664;
 const RESOURCE:u32=0xf04;
 const NOW:u32=0x4fc;
 const PREV:u32=0x500;
 const OLD_FLAGS:u32=0x4b8;
 const DELTA:u32=0x1c;
 const RECOVER:u16=153;
 const NEXT:u16=63;
 const LAST:f32=206.;
 // Strictly an adaptor for the existing owner-bound, single-player body
 // replay. Stock rMotionList, SDK, quests and save runtime are not altered.
 #[derive(Clone,Copy)]
 struct State {owner:u32,cookie:u32,slot:u32,room:u32,status:u32,bank:u32,serial:u32,
    action:u16,yaw:u16,life:u8,reason:u8,last:f32,steps:u32,end_writes:u32}
 static mut S:State=State {owner:0,cookie:0,slot:0,room:0,status:0,bank:0,serial:0,
    action:0,yaw:0,life:0,reason:0,last:0.,steps:0,end_writes:0};
 const ACTIVE:u8=1;
 const HOLD_LAST:u8=2;
 const FINISH:u8=3;
 const FOLLOW:u8=11;
 const BAD_OWNER:u8=4;
 const BAD_STATE:u8=5;
 const CHANGE:u8=6;
 const CANCEL:u8=7;
 const REACTION:u8=8;
 const EXIT:u8=9;
 const BAD_CLIP:u8=10;
 #[inline] unsafe fn get()->State {unsafe{read_volatile(&raw const S)}}
 #[inline] unsafe fn set(s:State) {unsafe{write_volatile(&raw mut S,s)}}
 #[inline] unsafe fn retire(s:&mut State,e:u8) {s.life=0;s.reason=e;unsafe{set(*s);}}
 #[inline] fn rolling(s:State)->bool {s.life==ACTIVE||s.life==HOLD_LAST||s.life==FOLLOW}
 pub(crate) unsafe fn clip_shape(bank:u32, clip:u32, tracks:u32, frames:u32)->bool{
  if bank==0{return false}
  let c=unsafe{stock2(0xb49e54,bank,clip)};
  c!=0&&unsafe{rd::<u32>(c)!=0&&rd::<u32>(c+4)==tracks&&rd::<u32>(c+8)==frames&&rd::<u32>(c+12)==u32::MAX}
 }
 pub(super) unsafe fn busy()->bool {rolling(unsafe{get()})}
 fn looks_live(state:State,a:u32,cookie:u32)->bool{rolling(state)&&state.owner==a&&state.cookie==cookie}
 unsafe fn member(a:u32,slot:u32)->bool {
   let r=unsafe{rd::<u32>(super::entry(ROSTER))};
   r!=0 && slot<10 && unsafe{stock2(0x5ceb4,r,slot)}==a
 }
 // Source HD 10008E87 -> 10004120 -> 10004820 clamps past the last
 // I16Quad key: t>=206 returns key206 with next=NULL; no additional
 // displacement exists. Preserve all 207 original positions/poses,
 // carrier first (native B0EB0) and zero local root. No fake 208th pose.
 pub(super) unsafe fn accepts_153(bank:u32)->bool{
  if bank==0{return false}
  let c=unsafe{stock2(0xb49e54,bank,RECOVER as u32)};
  if c==0{return false}
  let (p,n,frames,loop_at)=unsafe{(rd::<u32>(c),rd::<u32>(c+4),rd::<u32>(c+8),rd::<u32>(c+12))};
  if p==0||n!=58||frames!=207||loop_at!=u32::MAX{return false}
  if unsafe{rd::<u32>(p)}!=0xff000404||unsafe{rd::<u32>(p+8)}!=1656 {return false}
  let Some(l)= (1..n).find(|i| unsafe{rd::<u32>(p+36*i)}==0x01000101) else{return false};
  let a=p+36*l;
  unsafe{rd::<[u32;3]>(a+16)==[0;3]}
 }

 pub(crate) unsafe extern "C" fn shantien_recovery_enter(a:u32,cookie:u32,slot:u32,serial:u32)->u32 {
   unsafe{enter(a,cookie,slot,serial,false)}
 }
 pub(super) unsafe fn enter(a:u32,cookie:u32,slot:u32,serial:u32,already_started:bool)->u32{
   let q=unsafe{CURRENT};
   if q.is_null()||a==0||cookie==0||serial==0||unsafe{busy()} {return 0}
   let prior=unsafe{get()};
   if prior.owner==a && prior.cookie==cookie && prior.serial!=0 {
      let age=serial.wrapping_sub(prior.serial);
      if age==0||age>=0x8000_0000{return 0}
   }
   let this=unsafe{&*q};
   if this.owner!=a||this.state_cookie!=cookie||this.phase!=0||!unsafe{member(a,slot)} {return 0}
   let st=unsafe{rd::<u32>(a+STATUS)};
   if st==0||unsafe{rd::<u8>(a+AUTHORITY)}==0||unsafe{rd::<u8>(st+ST_MOVE)}!=0{return 0}
   let room=u32::from(unsafe{rd::<u8>(a+ACTOR_AREA)});
   if !unsafe{area_valid(room)}{return 0}
   let action=unsafe{rd::<u16>(a+ACTION)};
   if action&255>=10 {return 0} // do not start inside the already accepted reaction.
   let bank=unsafe{rd::<u32>(a+RESOURCE)};
   if !unsafe{accepts_153(bank)} {return 0}
   if !already_started {unsafe{clip0(a,RECOVER as u32)};}
   if unsafe{rd::<u16>(a+CLIP)}!=RECOVER||unsafe{rd::<f32>(a+NOW)}!=0. {return 0}
   let s=State{owner:a,cookie,slot,room,status:st,bank,serial,action,
     yaw:unsafe{rd::<u16>(st+ST_YAW)}, life:ACTIVE,reason:0,last:0.,steps:0,end_writes:0};
   unsafe{set(s)};
   1
 }
 #[inline] unsafe fn coords(a:u32, f0:f32,f1:f32,yaw:u16) {
   // Root-only, synchronous ABI. The real pose clock is restored bit for
   // bit (no 208th pose frame/event). No direct actor position write here.
   let p=(a+NOW)as *mut [f32;2];
   let old=unsafe{read_volatile(p)};
   unsafe{write_volatile(p,[f1,f0])};
   let axis=[1.,0.,1.,0.]; // original vertical motion belongs to terrain.
   let move_:extern "C" fn(u32,u32,u32,*const f32)=unsafe{transmute(super::entry(0xb0eb0))};
   move_(a,RECOVER as u32,u32::from(yaw),axis.as_ptr());
   unsafe{write_volatile(p,old)};
 }
 pub(super) unsafe fn tick(a:u32,cookie:u32)->Option<u32> {
   let mut s=unsafe{get()};
   if !looks_live(s,a,cookie){return None}
   if !unsafe{member(a,s.slot)}{unsafe{retire(&mut s,BAD_OWNER)};return Some(0)}
   let st=unsafe{rd::<u32>(a+STATUS)};
   let room=u32::from(unsafe{rd::<u8>(a+ACTOR_AREA)});
   if st!=s.status||st==0||unsafe{rd::<u8>(a+AUTHORITY)}==0||room!=s.room||
      !unsafe{area_valid(room)}||unsafe{rd::<u8>(st+ST_MOVE)}!=0||
      unsafe{rd::<u16>(st+ST_YAW)}!=s.yaw||unsafe{rd::<u32>(a+RESOURCE)}!=s.bank{
     unsafe{retire(&mut s,BAD_STATE)};return Some(0)
   }
   let actual=unsafe{rd::<u16>(a+ACTION)};
   if actual!=s.action&&!(cfg!(feature="formal-original-deck")&&matches!(actual,0|256)&&matches!(s.action,0|256)){
     unsafe{retire(&mut s,REACTION)};return Some(0)
   }
   if s.life==FOLLOW{
     let now=unsafe{rd::<f32>(a+NOW)};
     let delta=unsafe{rd::<f32>(a+DELTA)};
     if unsafe{rd::<u16>(a+CLIP)}!=NEXT||!now.is_finite()||now<s.last||now>122.||!delta.is_finite()||delta<0. {
       unsafe{retire(&mut s,CHANGE)};return Some(0);
     }
     if delta==0.{return Some(0)}
     s.last=now;
     if unsafe{stock1(0xb0a84,a)}==1{
       if now!=122.||!unsafe{clip_shape(s.bank,64,57,279)}{unsafe{retire(&mut s,BAD_CLIP)};return Some(0)}
       unsafe{retire(&mut s,FINISH);clip0(a,64)};
       return Some(if unsafe{rd::<u16>(a+CLIP)}==64{8}else{0});
     }
     unsafe{set(s)};return Some(0)
   }
   if unsafe{rd::<u16>(a+CLIP)}!=RECOVER{
     unsafe{retire(&mut s,CHANGE)};return Some(0)
   }
   let now=unsafe{rd::<f32>(a+NOW)};
   let prev=unsafe{rd::<f32>(a+PREV)};
   let delta=unsafe{rd::<f32>(a+DELTA)};
   if !now.is_finite()||!prev.is_finite()||!delta.is_finite()||now<s.last||now>LAST||prev<0.||prev>now||delta<0.{
     unsafe{retire(&mut s,BAD_STATE)};return Some(0)
   }
   if delta==0. {return Some(0)}
   let ended=unsafe{stock1(0xb0a84,a)}==1;
   if ended&&now!=LAST{unsafe{retire(&mut s,BAD_CLIP)};return Some(0)}
   if now>s.last {
    unsafe{coords(a,s.last,now,s.yaw)};
    s.last=now;s.steps+=1;
   }
   if ended{
    let prior_ended=(unsafe{rd::<u8>(a+OLD_FLAGS)}&4)!=0;
    // Every eligible callback must see that GU itself has advanced once
    // beyond the final visible sample. Repeated callbacks on the frame-206
    // first-end latch cannot eat the last root interval.
    if s.life==HOLD_LAST&&prev==LAST&&prior_ended{
      // Confirm recovery successor before touching the last root interval.
      let c=unsafe{stock2(0xb49e54,s.bank,NEXT as u32)};
      if c==0||!unsafe{clip_shape(s.bank,NEXT as u32,57,123)} {
        unsafe{retire(&mut s,BAD_CLIP)};return Some(0)
      }
      // The original sampler holds the last key after its authored
      // terminal. The terminal displacement is zero (not a fabricated
      // extra track entry or out-of-range GU read). Preserve the actual
      // previous-end latch before playing the source successor.
      s.end_writes+=1;
      s.life=FOLLOW;s.last=0.;unsafe{set(s);clip0(a,NEXT as u32)};
      if unsafe{rd::<u16>(a+CLIP)}!=NEXT{unsafe{retire(&mut s,BAD_CLIP)};return Some(0)}
      return Some(7)
    }
    s.life=HOLD_LAST;
   }
   unsafe{set(s)};
   Some(0)
 }
 // GU CommonLarge slot 10:7 can receive genuine damage while retaining M63.
 // Park only a monotonically advancing, UNCHANGED original 4:23 follow pose.
 // A bank/actor/motion/room change falls back to ordinary interruption.
 pub(crate) unsafe fn observe_ground_follow(a:u32,cookie:u32)->bool{
   let mut s=unsafe{get()};
   if s.life!=FOLLOW||s.owner!=a||s.cookie!=cookie||!unsafe{member(a,s.slot)}||
     unsafe{rd::<u32>(a+STATUS)}!=s.status||unsafe{rd::<u8>(a+AUTHORITY)}==0||
     unsafe{rd::<u8>(s.status+ST_MOVE)}!=0||u32::from(unsafe{rd::<u8>(a+ACTOR_AREA)})!=s.room||
     unsafe{rd::<u32>(a+RESOURCE)}!=s.bank||unsafe{rd::<u16>(a+CLIP)}!=NEXT||
     unsafe{rd::<u16>(s.status+ST_YAW)}!=s.yaw{return false}
   let now=unsafe{rd::<f32>(a+NOW)};
   if !now.is_finite()||now<s.last||now>122.{return false}
   s.last=now;unsafe{set(s)};true
 }
 pub(super) unsafe fn interrupt(a:u32,cookie:u32)->u32{
   let mut s=unsafe{get()};
   if !looks_live(s,a,cookie){return 0}
   unsafe{retire(&mut s,REACTION)};1
 }

 pub(crate) unsafe extern "C" fn shantien_recovery_exit(a:u32,cookie:u32,leave:u32)->u32{
   let mut s=unsafe{get()};
   if !looks_live(s,a,cookie)||leave>1{return 0}
   unsafe{retire(&mut s,if leave==1 {EXIT} else {CANCEL})};1
 }

 pub(crate) unsafe extern "C" fn shantien_recovery_read(a:u32,cookie:u32,report:*mut [u32;5])->u32{
   let s=unsafe{get()};
   if a!=s.owner||cookie!=s.cookie||report.is_null(){return 0}
   unsafe{write_volatile(report,[s.life as u32,s.reason as u32,s.last.to_bits(),s.steps,s.end_writes])};1
 }
}
