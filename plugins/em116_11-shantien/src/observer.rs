// Host contract: game-thread, once after motion selection, before the native
// motion clock advances; only for the known single-player body lease.
#[derive(Clone,Copy)]
struct Edge {owner:u32, cookie:u32, slot:u32, room:u32, status:u32, bank:u32, last:f32, serial:u32, armed:bool}
const EDGE_EMPTY:Edge=Edge{owner:0,cookie:0,slot:4,room:255,status:0,bank:0,last:0.,serial:0,armed:false};
static mut EDGE:Edge=EDGE_EMPTY;


pub(crate) unsafe extern "C" fn shantien_observed_cancel(a:u32,cookie:u32)->u32{
 let p=&raw mut EDGE;let e=unsafe{read_volatile(p)};if e.owner!=a||e.cookie!=cookie{return 0}
 unsafe{write_volatile(p,Edge{armed:false,..e})};1
}


pub(crate) unsafe extern "C" fn shantien_observed_step(a:u32,cookie:u32,slot:u32)->u32{
 let q=unsafe{CURRENT};
 if q.is_null()||a==0||cookie==0||slot>=10{return 0}
 let s=unsafe{&*q};
 if s.owner!=a||s.state_cookie!=cookie{return 0}
 let ptr=&raw mut EDGE;
 let mut e=unsafe{read_volatile(ptr)};
 if (e.owner,e.cookie)!=(a,cookie){e=Edge{owner:a,cookie,..EDGE_EMPTY}}
 let roster=unsafe{rd::<u32>(entry(0x1851fe0))};
 if roster==0||unsafe{stock2(0x5ceb4,roster,slot)}!=a{
   e.armed=false;unsafe{write_volatile(ptr,e);recovery::shantien_recovery_exit(a,cookie,1)};return 0
 }
 let st=unsafe{rd::<u32>(a+STATUS)};
 let bank=unsafe{rd::<u32>(a+0xf04)};
 let room=u32::from(unsafe{rd::<u8>(a+ACTOR_AREA)});
 if st==0||bank==0||unsafe{rd::<u8>(a+AUTHORITY)}==0||!unsafe{area_valid(room)}||s.phase!=0||unsafe{recovery::busy()}{
   e.armed=false;unsafe{write_volatile(ptr,e)};return 0
 }
 let mode=unsafe{rd::<u8>(st+ST_MOVE)};
 let clip=unsafe{rd::<u16>(a+CLIP)};
 let now=unsafe{rd::<f32>(a+0x4fc)};
 let same=e.armed&&(e.room,e.status,e.bank,e.slot)==(room,st,bank,slot);
 if clip==152&&mode==1&&now.is_finite()&&(0. ..=104.).contains(&now)&&unsafe{recovery::clip_shape(bank,152,58,105)}{
   // May arm before the last airborne frame; require a genuinely observed
   // last published sample. R25 ordinary descent publishes 83 then
   // switches at 84; 83 alone NEVER causes a mode/clip change.
   e.armed=now>=83.&&(!same||now>=e.last);e.last=now;e.room=room;e.bank=bank;e.status=st;e.slot=slot;
   unsafe{write_volatile(ptr,e)};return 0
 }
 // A synchronous native ground acknowledgment can precede the
 // accepted M153 request. Keep the genuine prior M152 observation only
 // during the exact owner's real-source-touch transaction; never arm
 // an unrelated clip or a merely-grounded monster.
 if same&&clip==152&&mode==0&&now.is_finite()&&(84. ..=104.).contains(&now)
    &&crate::landing::awaiting_ground_commit(a,cookie){
   e.last=now;unsafe{write_volatile(ptr,e)};return 0
 }
 e.armed=false;
 if same&&clip==153&&mode==0&&now==0. {
   let serial=e.serial.wrapping_add(1).max(1);e.serial=serial;unsafe{write_volatile(ptr,e)};
   return unsafe{recovery::enter(a,cookie,slot,serial,true)}
 }
 unsafe{write_volatile(ptr,e)};0
}
