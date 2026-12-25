//! Exact original NSO546 sky/sea layers, using the actual deck terrain material bank.
use core::{mem::transmute,sync::atomic::{AtomicU32,Ordering}};
use mhgu_sdk::sync::Shared;
use crate::{rd,runtime::entry};
type Scope=(u32,u32,u32);
struct Layer{mesh:u32,group:u32,mat:u32,count:u32,initial:u8,modes:[(u8,u32);3]}
include!("deck_sky_geometry.rs");
#[derive(Clone,Copy)] struct ActiveTrack{track:u8,elapsed:f32,pending:u8,wait:f32}
const NO:u8=255;
const EMPTY_TRACK:ActiveTrack=ActiveTrack{track:0,elapsed:0.,pending:NO,wait:0.};
#[derive(Clone,Copy)] struct Clock{scope:Scope,mode:u32,tracks:[ActiveTrack;10],last_model:u32,last_seen:u16,failed:u32,uv:UvClock}
const EMPTY:Clock=Clock{scope:(0,0,0),mode:0,tracks:[EMPTY_TRACK;10],last_model:0,last_seen:0,failed:0,uv:UV_EMPTY};
static CLOCK:Shared<Clock>=Shared::new(EMPTY);
fn word(p:u32)->u32{unsafe{rd::<u32>(p)}}
fn aligned(p:u32)->bool{p!=0&&p%4==0}
fn ready(p:u32)->bool{aligned(p)&&unsafe{AtomicU32::from_ptr((p+80) as *mut u32)}.load(Ordering::Acquire)&0x51==1}
fn named(p:u32,n:&[u8])->bool{ready(p)&&unsafe{core::slice::from_raw_parts((p+8)as *const u8,n.len())}==n}
// MaterialConstant uses FConstantColor at globals+208 and alpha at globals+220,
// NOT the diffuse CBMaterial first vector targeted by B0D960. The native
// B0DA88 material-buffer accessor is checked against the actual typed command.
#[derive(Clone,Copy,PartialEq,Eq)]pub(super) struct Constant{pub cb:u32,pub globals:u32}
pub(super) fn constant(material:u32)->Option<Constant>{
 if !aligned(material)||word(material)!=entry(0x17994c4)||word(entry(0x17994c4)+0x24)!=entry(0xb0d960){return None}
 let (opts,ids,commands)=(word(material+0x94),word(material+0x84),word(material+0x34));
 if !(1..=64).contains(&opts)||!aligned(ids)||!aligned(commands){return None}
 let mut cb=0;let mut globals=0;
 for i in 0..opts{
  let idx=word(ids+4*i);if idx>=64{return None}
  let cmd=commands+12*idx;let key=word(cmd+8);
  match (word(cmd)&0xfff00000,key){
   (0x21400000,0x6c801214)=>{if cb!=0{return None} cb=word(cmd+4)&!15;}
   (0x16d00000,0x7b2c216d)=>{if globals!=0{return None} globals=word(cmd+4)&!15;}
   _=>{}
  }
 }
 if !aligned(cb)||!aligned(globals)||cb==globals{return None}
 let get:extern "C" fn(u32,u32)->u32=unsafe{transmute(entry(0xb0da88))};
 if get(material,0x214)!=cb||get(material,0x16d)!=globals{return None}
 Some(Constant{cb,globals})
}
pub(super) fn tint(material:u32,k:Constant,rgba:[f32;4])->bool{
 if !rgba.iter().all(|v|v.is_finite()&&*v>=0.&&*v<=1.){return false}
 let set:extern "C" fn(u32,*const [f32;4])=unsafe{transmute(entry(0xb0d960))};
 set(material,&rgba);
 // Actual original MaterialConstant GPU-bound globals block, verified via
 // B0DA88 before this write. Only the four color uniforms are changed.
 unsafe{core::ptr::write_volatile((k.globals+208)as *mut [f32;4],rgba);}
 (unsafe{rd::<[u32;4]>(k.cb)})==rgba.map(f32::to_bits)&&(unsafe{rd::<[u32;4]>(k.globals+208)})==rgba.map(f32::to_bits)
}
// NSO546 mesh5, original event 2 opcode5: signed U period -2048 ->
// -1024 over 180 source samples. 81F53976 updates by +2 at 30Hz;
// 81F51AD2 interpolates the signed period (truncated to i16) and adds
// 2/period to U. 81F57DB6 clears the active operation on the next event.
// The GU MRL already contains the original -1 U / 2048 native scroll.
// We drive its actual animation frame, not a second UV matrix writer.
#[derive(Clone,Copy)]
struct UvClock{period:i16,elapsed:u16,active:bool,engaged:bool,sub:f32,frame:Option<f32>,before_bind:f32}
const UV_EMPTY:UvClock=UvClock{period:-2048,elapsed:0,active:false,engaged:false,sub:0.,frame:None,before_bind:0.};
impl UvClock{
 fn event(&mut self,mode:u32){
  match mode{
   2=>{self.active=true;self.engaged=true;self.elapsed=0;}
   3=>{self.active=false;self.elapsed=0;}
   _=>{}
  }
 }
 fn advance(&mut self,dt:f32){
  if !self.engaged{return}
  self.sub+=dt;
  while self.sub>=2.{
   self.sub-=2.;
   let period=if self.active{
    self.elapsed=(self.elapsed+2).min(180);
    if self.elapsed==180{self.active=false;self.period=-1024;self.period}
    else{let t=f32::from(self.elapsed)/180.;(-1024.*t+f32::from(self.period)*(1.-t))as i16}
   }else{self.period};
   let native_frames=((1./f32::from(period))*2.)*-2048.;
   if let Some(f)=self.frame{self.frame=Some(libm::fmodf(f+native_frames,2048.))}
   else{self.before_bind=libm::fmodf(self.before_bind+native_frames-2.,2048.);}
  }
 }
 fn finish_missed_event(&mut self,mode:u32){
  // The same preceding-mode completion convention as the color tracks.
  self.event(mode);
  if mode==2{self.active=false;self.period=-1024;self.elapsed=180;}
 }
}
#[unsafe(naked)]
unsafe extern "C" fn evaluate_native_uv(_material:u32,_dt_bits:u32,_entry:usize){
 core::arch::naked_asm!("vmov s0, r1","bx r2");
}
fn native_uv_frame(material:u32)->Option<u32>{
 // B0CA04/B0CAC8 initialize four animation slots; B0EA4C uses
 // slot +80/+84, holder +116, table +16, row +16 track pointer.
 // Verify the loaded, relocated one-track mesh5 MRL against the
 // packaged exact source keyframes. No unverified animation slot writes.
 if word(entry(0x17994c4)+0x20)!=entry(0xb0ffc4)||word(entry(0x17994c4)+0x5c)!=entry(0xb12948){return None}
 let holder=word(material+116);if !aligned(holder){return None}
 let tab=word(holder+16);if !aligned(tab)||word(tab)!=1{return None}
 let row=word(tab+4);
 if !aligned(row)||word(row)!=2048||word(row+4)!=0x00040007||word(row+12)!=0xf05cf980{return None}
 let ids=word(row+8);let track=word(row+16);
 if !aligned(ids)||word(ids)!=0x6c801214||!aligned(track){return None}
 if unsafe{rd::<[u32;15]>(track)}!=[
  0x6c801214,0x216,0x85008d01,
  0,0,0,1f32.to_bits(),1f32.to_bits(),0,
  2048,(-1f32).to_bits(),0,1f32.to_bits(),1f32.to_bits(),0
 ]{return None}
 if word(material+80)!=0||(1..=3).any(|i|word(material+80+8*i)&0x8000==0){return None}
 let f=f32::from_bits(word(material+84));
 if !f.is_finite()||!(0. ..=2048.).contains(&f){return None}
 Some(material+84)
}
fn apply_uv(material:u32,clock:&mut UvClock)->bool{
 if !clock.engaged{return true}
 let Some(addr)=native_uv_frame(material)else{return false};
 let f=*clock.frame.get_or_insert_with(||libm::fmodf(f32::from_bits(word(addr))+clock.before_bind,2048.));
 if !f.is_finite()||!(0. ..2048.).contains(&f){return false}
 unsafe{
  core::ptr::write_volatile(addr as *mut f32,f);
  // B0EA4C is the true material evaluator: hard-float s0=delta.
  // Zero delta evaluates exactly the chosen frame, keeps the one native
  // animator and never advances an animation a second time.
  evaluate_native_uv(material,0,entry(0xb0ffc4) as usize);
 }
 word(addr)==f.to_bits()
}
fn sample(id:u8,t:f32)->[f32;4]{
 let keys=track(id);
 if keys.is_empty(){return [0.;4]}
 let cv=|v:[u8;4]|v.map(|x|f32::from(x)/255.);
 for pair in keys.windows(2){
  let [(a,ca),(b,cb)]=[pair[0],pair[1]];
  if t<=b {let f=((t-a)/(b-a)).clamp(0.,1.);let x=cv(ca);let y=cv(cb);return core::array::from_fn(|i|x[i]+(y[i]-x[i])*f)}
 }
 cv(keys[keys.len()-1].1)
}
fn advance(track:&mut ActiveTrack,dt:f32){
 if track.pending==NO{track.elapsed=(track.elapsed+dt).min(4096.);return}
 if dt<track.wait {track.wait-=dt;track.elapsed=(track.elapsed+dt).min(4096.);return}
 *track=ActiveTrack{track:track.pending,elapsed:(dt-track.wait).max(0.),pending:NO,wait:0.};
}
fn event(track:&mut ActiveTrack,id:u8,delay:u32){
 if id==NO{return}
 if delay==0{*track=ActiveTrack{track:id,elapsed:0.,pending:NO,wait:0.}}else{track.pending=id;track.wait=delay as f32}
}
fn visibility(model:u32,group:u32,on:bool)->bool{
 if group>=512{return false}
 let set:extern "C" fn(u32,u32,u32)=unsafe{transmute(entry(0x8907c0))};
 let get:extern "C" fn(u32,u32)->u32=unsafe{transmute(entry(0x89079c))};
 if (get(model,group)!=0)!=on{set(model,u32::from(on),group);}
 (get(model,group)!=0)==on
}
// GU-side exposure adaptation only for NSO546 sea meshes 11--13.
 // Half a stop less linear RGB; original alpha, t015/t016, phase keyframes and clocks are unchanged.
const SEA_GAIN:f32=0.70710677;
#[inline(never)]
fn sea_output(mesh:u32,mut rgba:[f32;4])->[f32;4]{
 if matches!(mesh,11..=13){rgba[0]*=SEA_GAIN;rgba[1]*=SEA_GAIN;rgba[2]*=SEA_GAIN;}
 rgba
}
pub(super) fn clear(){CLOCK.with(|c|*c=EMPTY);}
pub(super) fn step(scope:Scope,mode:u32,dt:f32,area:u8,stage:u32){
 let mut c=CLOCK.with(|v|*v);
 if c.scope!=scope{
  c=Clock{scope,..EMPTY};
  for (i,l) in SKY.iter().enumerate(){c.tracks[i].track=l.initial;}
 }
 if c.mode!=mode&&mode<=3{
  // A late join receives the completed predecessors only if their earlier
  // events were never observed; ordinary scope tracks keep their own clocks.
  if mode>c.mode+1{
   for phase in (c.mode+1)..mode{
    c.uv.finish_missed_event(phase);
    for (i,l) in SKY.iter().enumerate(){let (id,delay)=l.modes[(phase-1)as usize];event(&mut c.tracks[i],id,delay);advance(&mut c.tracks[i],4096.);}
   }
  }
  if mode>0{c.uv.event(mode);for (i,l) in SKY.iter().enumerate(){let(id,delay)=l.modes[(mode-1)as usize];event(&mut c.tracks[i],id,delay);}}
  c.mode=mode;
 }
 if area==1&&crate::formal_deck::actual_hunt(Some(1))&&stage!=0&&
   word(stage)==entry(0x176a6a8)&&unsafe{rd::<u16>(stage+0x1a2)}&1==0{
  let model=word(stage+412);
  if model!=c.last_model{c.last_model=model;c.last_seen=0;c.failed=0;}
  // Exact R62 ARC admission checks the combined model/MRL bytes, this
  // additional guard checks the currently displayed original deck instance.
  if aligned(model)&&named(word(model+0xf0),b"stage\\m71d\\m71a01d\\m71a01d\0")&&word(model+0xfc)==EXPECTED_MATERIALS{
   let bank=word(model+0xf8);
   if aligned(bank){
    let mut seen=0u16;
    for (i,l) in SKY.iter().enumerate(){
     let rgba=sea_output(l.mesh,sample(c.tracks[i].track,c.tracks[i].elapsed));
     let sea=matches!(l.mesh,11..=13);
     let mut ok=true;
     for j in 0..l.count{
      let material=word(bank+4*(l.mat+j));
      // The bank entries are separate in the offline ARC; never dim a material
      // instance that GU has unexpectedly shared with another sky/terrain slot.
      if sea&&(!aligned(material)||(0..EXPECTED_MATERIALS).any(|n|n!=l.mat+j&&word(bank+n*4)==material)){ok=false;break}
      let Some(k)=constant(material)else{ok=false;break};
      // A matching sample need not be re-written; native renderer reads this
      // same Constant buffer, original stage texture and source geometry.
      let wanted=rgba.map(f32::to_bits);
      if (unsafe{rd::<[u32;4]>(k.globals+208)}!=wanted||(sea&&unsafe{rd::<[u32;4]>(k.cb)}!=wanted))&&!tint(material,k,rgba){ok=false;break}
     }
     let failed_bit=1u32<<(8+i);
     if sea&&!ok&&c.failed&failed_bit==0{
      c.failed|=failed_bit;
      forge::log::prelude::warn!("T156 sea material refused mesh={} group={} mat={}; retained baked exposure",l.mesh,l.group,l.mat);
     }
     if l.mesh==5&&c.uv.engaged{
      let material=word(bank+4*l.mat);
      let unique=(0..EXPECTED_MATERIALS).all(|j|j==l.mat||word(bank+4*j)!=material);
      let uv_ok=ok&&unique&&apply_uv(material,&mut c.uv);
      if uv_ok&&c.failed&2==0{
       c.failed|=2;
       forge::log::prelude::info!("T156 R65 native mesh5 UV period={} opcode5 elapsed={} source frame={:?}",c.uv.period,c.uv.elapsed,c.uv.frame);
      }else if !uv_ok&&c.failed&4==0{
       c.failed|=4;
       forge::log::prelude::warn!("T156 R65 mesh5 UV native track identity refused; original 2048 native scroll retained");
      }
     }
     if ok&&visibility(model,l.group,rgba[3]>0.){
      seen|=1u16<<i;
      if c.last_seen&(1u16<<i)==0{
       if sea{forge::log::prelude::info!("T156 sea output mesh={} mat={} phase={} rgba={:?} verified",l.mesh,l.mat,c.mode,rgba);}
       forge::log::prelude::info!("T156 R62 original sky mesh={} group={} phase={} alpha={} material_ready",l.mesh,l.group,c.mode,rgba[3]);
      }
     }
    }
    c.last_seen=seen;
   }
  }else if c.failed&1==0{
   c.failed|=1;
   forge::log::prelude::warn!("T156 R62 original sky dynamic bank unavailable; baked original initial sky retained");
  }
 }else{c.last_model=0;c.last_seen=0;c.failed=0;}
 if dt.is_finite()&&dt>0.&&dt<=32.{for track in &mut c.tracks{advance(track,dt);} c.uv.advance(dt);}
 CLOCK.with(|v|*v=c);
}
