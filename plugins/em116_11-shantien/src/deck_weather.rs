//! NSO546 storm billboards. Presentation only; no attack, sound or game RNG side effects.
use core::{mem::transmute,sync::atomic::{AtomicU32,Ordering}};
use mhgu_sdk::sync::Shared;
use crate::{deck_sky::{self,Constant},rd,runtime::entry};
type Scope=(u32,u32,u32);
struct Spec{row:u32,group:usize,track:u8,path:&'static[u8]}
struct Program{delay:i32,length:i32,position:[f32;6],scale:[f32;6]}
include!("deck_weather_source.rs");
#[derive(Clone,Copy,PartialEq,Eq)]
struct Graph{stage:u32,slot:u32,res:u32,data:u32,rows:u32,terrain:u32}
#[derive(Clone,Copy,PartialEq,Eq)]
struct Node{model:u32,material:u32,k:Constant}
const NONE:Node=Node{model:0,material:0,k:Constant{cb:0,globals:0}};
#[derive(Clone,Copy)]
struct Group{clock:i32,pos:[f32;3],scale:[f32;3]}
const IDLE:Group=Group{clock:0,pos:[0.;3],scale:[1.;3]};
struct State{scope:Scope,mode:u32,running:bool,residue:f32,rng:u16,groups:[Group;8],graph:Option<Graph>,nodes:[Node;32],shown:u32,reported:bool}
const EMPTY:State=State{scope:(0,0,0),mode:0,running:false,residue:0.,rng:1,groups:[IDLE;8],graph:None,nodes:[NONE;32],shown:0,reported:false};
static STATE:Shared<State>=Shared::new(EMPTY);
fn word(p:u32)->u32{unsafe{rd::<u32>(p)}}
fn aligned(p:u32)->bool{p!=0&&p%4==0}
fn ready(p:u32)->bool{aligned(p)&&unsafe{AtomicU32::from_ptr((p+80)as *mut u32)}.load(Ordering::Acquire)&0x51==1}
fn named(p:u32,path:&[u8])->bool{ready(p)&&unsafe{core::slice::from_raw_parts((p+8)as*const u8,path.len())}==path}
fn graph()->Option<Graph>{
 let stage=word(entry(0x18977a0));let scene=word(entry(0x188ca48));
 if !aligned(stage)||!aligned(scene)||word(stage)!=entry(0x176a6a8)||unsafe{rd::<[u8;2]>(scene+72)}!=[2,1]||unsafe{rd::<u16>(stage+418)}&1!=0{return None}
 let terrain=word(stage+412);if !aligned(terrain)||!named(word(terrain+0xf0),b"stage\\m71d\\m71a01d\\m71a01d\0"){return None}
 let slot=word(stage+0x15c);if !aligned(slot)||word(slot)!=entry(0x178c660)||word(slot+0x30)!=ROWS||unsafe{rd::<[u8;2]>(slot+0x40)}!=[0,1]{return None}
 let res=word(slot+0x54);if !ready(res){return None}
 let data=word(res+100);let rows=word(slot+0x48);
 (aligned(data)&&aligned(rows)).then_some(Graph{stage,slot,res,data,rows,terrain})
}
fn original_slot(g:Graph)->bool{
 let manager=word(entry(0x18571e8));if !aligned(manager){return false}
 let lookup:extern "C" fn(u32,u32,u32)->u32=unsafe{transmute(entry(0x152960))};
 let release:extern "C" fn(u32)=unsafe{transmute(entry(0x887660))};
 let found=lookup(manager,0xae2f,entry(0x21254b8));if found==0{return false}
 let right=found==g.res;release(found);right&&crate::deck_scene_sdl::matches(g.res,RAW,33)
}
fn prepare_model(g:Graph,row:u32,path:&[u8])->bool{
 let rec=g.rows+68*row;let m=word(rec+8);
 if word(rec)!=g.data+24+32*row||unsafe{rd::<u8>(rec+4)}!=2||!aligned(m)||word(m)!=entry(0x178bf48){return false}
 let Some((property,exact))=crate::deck_scene_sdl::model_reference(RAW,row)else{return false};
 let value=word(g.data+24+32*property+28);
 if !aligned(value)||exact!=path{return false}
 crate::deck_scene_sdl::bind_scene_model(m,word(value),path,1)
}
fn live(g:Graph,sp:&Spec)->Option<(u32,u32)>{
 let rec=g.rows+68*sp.row;let m=word(rec+8);
 if word(rec)!=g.data+24+32*sp.row||unsafe{rd::<u8>(rec+4)}!=2||!aligned(m)||word(m)!=entry(0x178bf48)||!matches!(word(m+12)&7,1|2){return None}
 let res=word(m+0xf0);let value=word(g.data+24+32*(sp.row+7)+28);
 if !aligned(value)||word(value)!=res||!named(res,sp.path)||word(m+0xfc)!=1{return None}
 let bank=word(m+0xf8);if !aligned(bank){return None}
 let mat=word(bank);(aligned(mat)&&word(mat)==entry(0x17994c4)).then_some((m,mat))
}
fn draw(model:u32,on:bool){
 let set:extern "C" fn(u32,u32)=unsafe{transmute(entry(0x8881d0))};
 let get:extern "C" fn(u32)->u32=unsafe{transmute(entry(0x8881c4))};
 if (get(model)!=0)!=on{set(model,u32::from(on));}
}
fn release(s:&mut State){
 if s.shown!=0{if let Some(g)=graph().filter(|v|Some(*v)==s.graph){
  for(i,sp)in SPECS.iter().enumerate(){if s.shown&(1<<i)!=0{if let Some((m,_))=live(g,sp).filter(|x|x.0==s.nodes[i].model){draw(m,false);}}}
 }}
 s.graph=None;s.shown=0;s.nodes=[NONE;32];
}
pub(super) fn clear(){STATE.with(|s|{release(s);*s=EMPTY;});}
pub(super) fn detach(){STATE.with(|s|release(s));}
fn assign(s:&mut State,g:Graph)->bool{
 if !original_slot(g){return false}
 let mut all=[NONE;32];
 // Prepare the real SDL-owned models only after original_slot verified
 // the complete authored scene resource. No guessed replacement models.
 let Some((_,base_path))=crate::deck_scene_sdl::model_reference(RAW,1)else{return false};
 if !prepare_model(g,1,base_path){return false}
 let base_rec=g.rows+68;let base=word(base_rec+8);
 if word(base_rec)!=g.data+24+32||!aligned(base)||word(base)!=entry(0x178bf48)||word(base+0xfc)!=1{return false}
 let basebank=word(base+0xf8);if !aligned(basebank){return false}
 let cm=word(basebank);let Some(ck)=deck_sky::constant(cm)else{return false};
 for(i,sp)in SPECS.iter().enumerate(){
  if !prepare_model(g,sp.row,sp.path){return false}
  let Some((model,material))=live(g,sp)else{return false};let Some(k)=deck_sky::constant(material)else{return false};
  let distinct=|n:&Node|n.model!=model&&n.material!=material&&n.k.cb!=k.cb&&n.k.globals!=k.globals;
  if !distinct(&Node{model:base,material:cm,k:ck})||!all[..i].iter().all(distinct){return false}
  all[i]=Node{model,material,k};
 }
 s.nodes=all;s.graph=Some(g);
 if !s.reported{forge::log::prelude::info!("T156 R77 st343 N546 event6:1 storm: 8 original groups / 32 owned billboards");s.reported=true;}
 true
}
fn random(seed:&mut u16)->f32{
 // Source RNG 818FE0BE, visual-only stream instead of consuming GU gameplay RNG.
 *seed=((176*u32::from((*seed).max(1)))%0xff53)as u16;f32::from(*seed)/65535.
}
fn sampled(seed:&mut u16,b:[f32;6],uniform:bool)->[f32;3]{
 let _=random(seed); // the original chooses a matching C3 record even when only one exists
 let x=random(seed);let(y,z)=if uniform{(x,x)}else{(random(seed),random(seed))};
 [b[1]+b[0]*(x-0.5),b[2]+if b[5]>0.1{b[5]*y}else{b[0]*(y-0.5)},b[3]+b[0]*(z-0.5)]
}
fn tick(s:&mut State){
 for(i,p)in GROUPS.iter().enumerate(){let g=&mut s.groups[i];g.clock+=2;
  if g.clock>=p.length{g.clock=-p.delay;g.pos=sampled(&mut s.rng,p.position,false);g.scale=sampled(&mut s.rng,p.scale,true);}
 }
}
fn color(track:u8,t:i32)->[f32;4]{
 if t<0{return [0.;4]}
 let keys=curve(track);
 for p in keys.windows(2){let (lo,a)=p[0];let (hi,b)=p[1];
  if t<=i32::from(hi){let f=((t-i32::from(lo))as f32/f32::from(hi-lo)).clamp(0.,1.);
   return core::array::from_fn(|j|(f32::from(a[j])+(f32::from(b[j])-f32::from(a[j]))*f)/255.);}
 }
 keys.last().map_or([0.;4],|x|x.1.map(|n|f32::from(n)/255.))
}
#[repr(C,align(16))]struct Angle([f32;4]);
fn pose(model:u32,g:Group,eye:[f32;3])->bool{
 let dx=eye[0]-g.pos[0];let dz=eye[2]-g.pos[2];
 if !dx.is_finite()||!dz.is_finite()||(dx==0.&&dz==0.){return false}
 let p=[g.pos[0],g.pos[1],g.pos[2],0.];let scale=[g.scale[0],g.scale[1],g.scale[2],0.];
 // mPos and mScale are direct reflected vectors, mAngle calls the native setter.
 let set:extern "C" fn(u32,*const Angle)=unsafe{transmute(entry(0x8a7ce0))};
 unsafe{core::ptr::write_volatile((model+0x40)as*mut[f32;4],p);core::ptr::write_volatile((model+0x60)as*mut[f32;4],scale);}
 set(model,&Angle([0.,libm::atan2f(dx,dz),0.,0.]));
 // Same stock scene-node matrix commit as R135 cannon. Do not assume
 // a pos/scale write immediately reached the evaluated world draw matrix.
 let local:extern "C" fn(u32)=unsafe{transmute(entry(0x8a8384))};let world:extern "C" fn(u32)=unsafe{transmute(entry(0x8a8448))};local(model);world(model);
 let m=unsafe{rd::<[f32;16]>(model+0xb0)};
 m.into_iter().all(f32::is_finite)&&m[15]>0.&&m[..3].iter().map(|x|x*x).sum::<f32>()>0.
}
pub(super) fn step(scope:Scope,mode:u32,dt:f32,area:u8,stage:u32){
 STATE.with(|s|{
  if s.scope!=scope{release(s);*s=State{scope,rng:(scope.2 as u16).max(1),..EMPTY};}
  if mode!=s.mode{
   if mode==1{s.running=true;s.residue=0.;for(i,g)in s.groups.iter_mut().enumerate(){let p=&GROUPS[i];*g=Group{clock:-p.delay,pos:sampled(&mut s.rng,p.position,false),scale:sampled(&mut s.rng,p.scale,true)};}}
   if mode==0{release(s);s.running=false;}
   // NSO546 meshes18..25 have no rows for event2/3. The original dispatcher
   // leaves the running event cursor alone, not a new timer on every stage.
   s.mode=mode;
  }
  if !s.running{return}
  if dt.is_finite()&&dt>0.&&dt<=32.{s.residue+=dt;while s.residue>=2.{s.residue-=2.;tick(s);}}
  if area!=1||!crate::formal_deck::actual_hunt(Some(1)){release(s);return}
  let Some(g)=graph().filter(|g|g.stage==stage)else{release(s);return};
  if s.graph!=Some(g){release(s);if !assign(s,g){return}}
  let eye=unsafe{mhgu_sdk::scene::camera::center_ray()}.map(|c|c.0);
  for(i,sp)in SPECS.iter().enumerate(){
   let bit=1u32<<i;let was=s.shown&bit!=0;let group=s.groups[sp.group];let rgba=color(sp.track,group.clock);
   let on=rgba[3]>0.&&eye.is_some();
   if !on&&!was{continue}
   let n=s.nodes[i];
   if live(g,sp)!=Some((n.model,n.material)){release(s);return}
   if on&&deck_sky::constant(n.material)==Some(n.k)&&pose(n.model,group,eye.unwrap())&&deck_sky::tint(n.material,n.k,rgba){
    draw(n.model,true);s.shown|=bit;
   }else{draw(n.model,false);s.shown&=!bit;}
  }
 });
}

// Hub return has no live stage graph. Do not dereference or restore old nodes.
pub(super) fn forget_hub(){STATE.with(|s|*s=EMPTY);}
