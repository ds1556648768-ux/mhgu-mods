//! Class77 rows from the exact original motion dispatcher. Use the team's
//! scheduled native attack channel, scoped by actor/collision serial/clip.
use mhgu_sdk::monster::context::{AttackChannel,MonsterContext};
use crate::{rd,runtime};
#[derive(Clone,Copy)]
pub(super) struct Contact { written:u8, slot:Option<(u32,u16)> }
impl Contact {
 pub(super) const EMPTY:Self=Self{written:0,slot:None};
 pub(super) fn close(&mut self,ctx:&mut MonsterContext<'_>){
  self.release(ctx);
  self.written=0;
 }
 // A temporary camp visit releases collision ownership without replaying
 // a consumed F56/F40 marker when the same flight sequence resumes.
 pub(super) fn release(&mut self,ctx:&mut MonsterContext<'_>){
  let status=unsafe{rd::<u32>(ctx.actor_address()+0x1428)};
  if let Some((ptr,serial))=self.slot.take(){
   if ptr==status&&Self::owned_serial(ctx.actor_address(),status)==Some(serial){
    ctx.close_attack_channel(AttackChannel::Primary);
   }
  }
 }
 pub(super) fn owned_serial(actor:u32,st:u32)->Option<u16>{
  if actor==0||st==0||unsafe{rd::<u32>(actor+0x1428)}!=st{return None}
  let c=unsafe{mhgu_sdk::combat::collision::Contact::from_raw(st+2456)}?;
  (c.enabled()&&c.owner_address()==actor).then(||unsafe{rd::<u16>(st+2508)})
 }
 pub(super) fn sample(&mut self,ctx:&mut MonsterContext<'_>,clip:u16,cur:f32,next:f32,dt:f32){
   let (f,row)=match clip{105=>(56.,0),165=>(40.,10),_=>return};
   self.row(ctx,0,f,row,cur,next,dt);
 }
 #[cfg(feature="original-collapse-development")]
 pub(super) fn attack(&mut self,ctx:&mut MonsterContext<'_>,clip:u16,rows:&[(f32,u16)],cur:f32,next:f32,dt:f32)->bool{
   runtime::dispatch_hits(ctx,clip,next,rows,|ctx,n,f,r|{
     self.row(ctx,n,f,r,cur,next,dt);true
   })
 }
 fn row(&mut self,ctx:&mut MonsterContext<'_>,index:usize,f:f32,row:u16,cur:f32,next:f32,dt:f32){
   if index>=8||!dt.is_finite()||dt<=0.||next<=cur{return}
   let bit=1u8<<index;
   if self.written&bit!=0||cur>f||next<=f{return}
   self.written|=bit;
   let actor=ctx.actor_address();let st=unsafe{rd::<u32>(actor+0x1428)};
   if st==0{return}
   if self.slot.is_some(){self.release(ctx);}
   if unsafe{rd::<u8>(st+2461)}!=0||!runtime::flight_hit_asset(actor,row){return}
   let elapsed=((next-f)/(next-cur)).clamp(0.,1.)*dt;
   #[cfg(not(feature="formal-original-deck"))]
    ctx.open_attack_channel_scene_clock(AttackChannel::Primary,row,0,elapsed);
    #[cfg(feature="formal-original-deck")]
    crate::primary_contact_network::open(ctx,row,elapsed);
   self.slot=Self::owned_serial(actor,st).map(|serial|(st,serial));
 }
}


#[cfg(feature="formal-original-deck")]
impl Contact{
 pub(super) fn checkpoint(self)->Option<u8>{self.slot.is_none().then_some(self.written)}
 pub(super) fn restore(w:u8)->Option<Self>{(w<=1).then_some(Self{written:w,slot:None})}
}


#[cfg(feature="formal-original-deck")]
impl Contact{pub(super) fn restore_bits(w:u8)->Self{Self{written:w,slot:None}}}

#[cfg(feature="formal-original-deck")]
impl Contact{
 pub(super) fn checkpoint_for(self,ctx:&MonsterContext<'_>)->Option<u8>{
  let actor=ctx.actor_address();let status=unsafe{rd::<u32>(actor+0x1428)};
  if status==0{return None}
  if let Some((old,serial))=self.slot{if old==status&&Self::owned_serial(actor,status)==Some(serial){return None}}
  // Actual currently active native primary is independent of our stale saved slot.
  if Self::owned_serial(actor,status).is_some(){return None}Some(self.written)
 }
}
