//! NSO585 scene-graph owned dynamic cannon presentation. No gameplay ownership.
use core::{mem::transmute,sync::atomic::{AtomicU32,Ordering}};
use mhgu_sdk::{service::on_game_thread,sync::Shared};
use crate::{binder,formal_deck,rd,runtime::entry};
const RAW:&[u8]=include_bytes!("rotor_slot_exact.sdl");
const MODELPATH:&[u8]=b"stage\\shantien_nso585_review\\nso585\0";
const LMTPATH:&[u8]=b"stage\\shantien_nso585_review\\nso585_mot\0";
const STAGEPATH:&[u8]=b"stage\\m71d\\m71a01d\\m71a01d\0";
#[derive(Clone,Copy,PartialEq,Eq)] struct Owner{actor:u32,lease:u32}
#[derive(Clone,Copy,PartialEq,Eq)] struct Graph{stage:u32,terrain:u32,scheduler:u32,resource:u32,models:[u32;3],motion:u32}
#[derive(Clone,Copy)] struct Bound{graph:Graph,index:usize,bank:u16,requested:f32,shown:bool,yaw:u16}
static OWNER:Shared<Option<Owner>>=Shared::new(None);
static CHECKED:Shared<Option<Graph>>=Shared::new(None);
static ACTIVE:Shared<[Option<Bound>;3]>=Shared::new([None;3]);
// One first failure per guard per deck visit, no per-frame log flood.
static REJECTED:AtomicU32=AtomicU32::new(0);
fn reject<T>(code:u32,detail:[u32;3])->Option<T>{
 let bit=1u32<<code;
 if REJECTED.fetch_or(bit,Ordering::AcqRel)&bit==0{
   forge::log::prelude::warn!("T156 R62 cannon graph guard={} detail={:x?}",code,detail);
 }
 None
}

fn ready(p:u32)->bool{p!=0&&p%4==0&&unsafe{AtomicU32::from_ptr((p+80)as *mut u32)}.load(Ordering::Acquire)&0x51==1}
fn word(p:u32)->u32{unsafe{rd::<u32>(p)}}
fn bytes(p:u32,w:&[u8])->bool{p!=0&&unsafe{core::slice::from_raw_parts(p as *const u8,w.len())}==w}
fn named(p:u32,n:&[u8])->bool{ready(p)&&bytes(p+8,n)}
fn resource_type(p:u32)->u32{let vt=word(p); if vt==0{return 0}let f=word(vt+20);if f==0{return 0}let get:extern "C" fn(u32)->u32=unsafe{transmute(f)};get(p)}
fn dti(hash:u32)->u32{let f:extern "C" fn(u32)->u32=unsafe{transmute(entry(0x7aef68))};f(hash)}
fn graph()->Option<Graph>{
 if !on_game_thread(){return reject(0,[0;3])}
 let stage=word(entry(0x18977a0));let scene=word(entry(0x188ca48));
 if stage==0||scene==0||word(stage)!=entry(0x176a6a8)||unsafe{rd::<[u8;2]>(scene+72)}!=[2,1]||
    unsafe{rd::<u16>(stage+418)}&1!=0{return reject(1,[stage,scene,0])}
 let terrain=word(stage+412);let scheduler=word(stage+0x158);
 if terrain==0||!named(word(terrain+0xf0),STAGEPATH){return reject(2,[terrain,scheduler,0])}
 if scheduler==0{return reject(3,[terrain,scheduler,0])}
 if word(scheduler)!=entry(0x178c660)||word(scheduler+0x30)!=88||unsafe{rd::<[u8;2]>(scheduler+0x40)}!=[0,1]{
  return reject(4,[word(scheduler),word(scheduler+0x30),u32::from(unsafe{rd::<u16>(scheduler+0x40)})])
 }
 let resource=word(scheduler+0x54);
 if !ready(resource){return reject(5,[resource,scheduler,0])}
 let data=word(resource+100);let live=word(scheduler+0x48);
 if data==0||live==0{return reject(6,[resource,data,live])}
 let mut models=[0;3];let mut assets=[0;3];let mut motion=0;
 for (j,r) in [55u32,66,77].into_iter().enumerate(){
  let record=live+68*r;let m=word(record+8);
  if word(record)!=data+24+32*r ||unsafe{rd::<u8>(record+4)}!=2||m==0{return reject(7,[r,word(record),m])}
  if word(m)!=entry(0x178bf48)||!matches!(word(m+12)&7,1|2){return reject(8,[r,word(m),word(m+12)])}
  if j>0&&models[..j].contains(&m){return reject(10,[r,m,0])}
  let model_values=word(data+24+32*(r+7)+28);
  if model_values==0{return reject(11,[r,0,word(m+0xf0)])}
  let asset=word(model_values);
  if !named(asset,MODELPATH)||resource_type(asset)!=dti(0x58a15856)||word(asset+0x68)!=3||word(asset+0x84)!=3{return reject(11,[r,asset,word(m+0xf0)])}
  assets[j]=asset;
  let track=data+24+32*(r+8);let vals=word(track+28);
  if vals==0{return reject(12,[r,0,0])}let lmt=word(vals);
  if !named(lmt,LMTPATH)||resource_type(lmt)!=dti(0x76820d81)||j>0&&lmt!=motion{return reject(13,[r,lmt,motion])}
  motion=lmt;models[j]=m;
 }
 let graph=Graph{stage,terrain,scheduler,resource,models,motion};
 let new_graph=CHECKED.with(|s|*s)!=Some(graph);
 if new_graph {
 if !crate::deck_scene_sdl::matches_motion(resource,RAW,9,3){return reject(14,[resource,0,0])}
 let manager=word(entry(0x18571e8));if manager==0{return reject(15,[0;3])}
 let lookup:extern "C" fn(u32,u32,u32)->u32=unsafe{transmute(entry(0x152960))};
 let release:extern "C" fn(u32)=unsafe{transmute(entry(0x887660))};
 let found=lookup(manager,0xae2e,entry(0x21254b8));
 if found==0{return reject(16,[resource,0,0])}let same=found==resource;release(found);if !same{return reject(17,[resource,found,0])}
 }
 // Native uModel binding, only on the verified scheduler owner and exact loaded rModel.
 // Its original SDL track holds the resource before the visual object is initialized.
 for (j,m) in models.into_iter().enumerate(){
  let r=55+11*j as u32;let asset=assets[j];
  if word(m+0xf0)==0&&word(m+0x490)==0&&word(m+0x494)==0 {
   if word(word(m)+0x58)!=entry(0x939da4){return reject(24,[r,word(word(m)+0x58),0])}
   if word(asset+0x210)==0 {
    let link:extern "C" fn(u32)=unsafe{transmute(entry(0xb49854))};link(asset);
   }
   let mat=word(asset+0x210);
   if !named(mat,MODELPATH)||resource_type(mat)!=dti(0x2749c8a8){return reject(24,[r,asset,mat])}
   let bind:extern "C" fn(u32,u32)->u32=unsafe{transmute(entry(0x939da4))};
   let _=bind(m,asset);
   forge::log::prelude::info!("T156 R135 native cannon SDL bind row={} asset={:x} model={:x} bones={}",r,asset,word(m+0xf0),word(m+0x490));
  }
  if word(m+0xf0)!=asset||word(m+0x490)!=3||word(m+0x494)==0||word(m+0x498)==0{return reject(9,[r,word(m+0xf0),word(m+0x490)])}
 }
 if !new_graph{return Some(graph)}
 CHECKED.with(|s|*s=Some(graph));
 forge::log::prelude::info!("T156 R62 cannon owned live SDL with 88 rows, 3 distinct model+LMT identities");
 Some(graph)
}
fn draw(m:u32,on:bool)->bool{
 let set:extern "C" fn(u32,u32)=unsafe{transmute(entry(0x8881d0))};let get:extern "C" fn(u32)->u32=unsafe{transmute(entry(0x8881c4))};
 set(m,u32::from(on));get(m)==u32::from(on)
}
fn parts(m:u32,g:u32,on:bool)->bool{
 let set:extern "C" fn(u32,u32,u32)=unsafe{transmute(entry(0x8907c0))};let get:extern "C" fn(u32,u32)->u32=unsafe{transmute(entry(0x89079c))};
 set(m,u32::from(on),g);(get(m,g)!=0)==on
}
fn restore(g:Graph,i:usize){
 let _=parts(g.terrain,500+i as u32,true);let _=draw(g.models[i],false);
}
#[repr(C,align(16))]struct Angle([f32;4]);
fn yaw(m:u32,y:u16)->bool{
 let set:extern "C" fn(u32,*const Angle)=unsafe{transmute(entry(0x8a7ce0))};
 let az=f32::from(y)*core::f32::consts::TAU/65536.;
 let a=Angle([0.,az,0.,0.]);set(m,&a);
 // 8A7DC4 only changes +50 quaternion. 8A8384 composes +70 local matrix;
 // 8A8448 composes the scene node's real parent and scale into +B0 draw matrix.
 // These stock routines have no side effects on the hunter, aim, or input.
 let local:extern "C" fn(u32)=unsafe{transmute(entry(0x8a8384))};
 let world:extern "C" fn(u32)=unsafe{transmute(entry(0x8a8448))};local(m);world(m);
 let axis=unsafe{rd::<[f32;3]>(m+0xd0)};let horizontal=libm::hypotf(axis[0],axis[2]);
 if !axis.into_iter().all(f32::is_finite)||!horizontal.is_finite()||horizontal<0.00001{return false}
 let forward=(axis[0]*libm::sinf(az)+axis[2]*libm::cosf(az))/horizontal;
 forward>=0.99999
}
core::arch::global_asm!(
 ".syntax unified",".arm",".fpu vfpv3",".text",".align 2",
 ".global t156_cannon_track",".hidden t156_cannon_track",".type t156_cannon_track,%function",
 "t156_cannon_track:","vmov s0,r3","ldr ip,[sp]","vmov s1,ip",
 "vmov.f32 s2,#1.0","mov r3,#0","ldr ip,[sp,#4]","bx ip",
 ".global t156_cannon_frame",".hidden t156_cannon_frame",".type t156_cannon_frame,%function",
 "t156_cannon_frame:","vmov s0,r1","bx r2",
);
unsafe extern "C" {
 fn t156_cannon_track(part:u32,layer:u32,packed:u32,blend:u32,frame:u32,entry:u32);
 fn t156_cannon_frame(layer:u32,frame:u32,entry:u32);
}
fn slot_bank(g:Graph,i:usize,frame:f32)->Option<u16>{
 let m=g.models[i];
 let query:extern "C" fn(u32,u32)->u32=unsafe{transmute(entry(0xb49e54))};
 let row=query(g.motion,0);
 if row==0{return reject(18,[g.motion,0,0])}
 if word(row+8)!=181||word(row+12)!=u32::MAX{return reject(18,[g.motion,word(row+8),word(row+12)])}
 let layer=word(m+0x4a4);
 if layer==0 {let resize:extern "C" fn(u32,u32)=unsafe{transmute(entry(0x957480))};resize(m,1);}
 if !(1..=8).contains(&word(m+0x4a4)){return reject(19,[m,word(m+0x4a4),0])}
 let bank=(0..16u32).find(|b|word(m+0xf04+b*4)==g.motion)
  .or_else(||(8..16u32).rev().find(|b|word(m+0xf04+b*4)==0))?;
 if word(m+0xf04+bank*4)==0{
  let put:extern "C" fn(u32,u32,u32)=unsafe{transmute(entry(0x957400))};put(m,g.motion,bank);
 }
 if word(m+0xf04+bank*4)!=g.motion{return reject(20,[m,bank,g.motion])}
 let packed=(bank<<8)as u16;
 unsafe{t156_cannon_track(m,0,u32::from(packed),0,frame.to_bits(),entry(0x954640));}
 if unsafe{rd::<u16>(m+1204)}!=packed{return reject(21,[m,u32::from(packed),u32::from(unsafe{rd::<u16>(m+1204)})])}
 Some(packed)
}
fn hold(m:u32,frame:f32){
 // Native sampled frame setter plus per-layer rate; no duplicate model update.
 unsafe{core::ptr::write_volatile((m+1292)as *mut u32,0);t156_cannon_frame(m+1200,frame.to_bits(),entry(0x950ab8));}
}
fn sample_pose(m:u32,packed:u16,frame:f32,rebind:bool){
 if rebind{unsafe{t156_cannon_track(m,0,u32::from(packed),0,frame.to_bits(),entry(0x954640));}}
 hold(m,frame);
 let calc:extern "C" fn(u32)=unsafe{transmute(entry(0x951168))};calc(m);
}
fn note_pose_failure(m:u32,bank:u16,frame:f32){
 let _=reject::<()>(22,[u32::from(unsafe{rd::<u16>(m+1204)}),u32::from(unsafe{rd::<u16>(m+1206)}),unsafe{rd::<f32>(m+1280)}.to_bits()]);
 let _=(bank,frame);
}
fn pose_ready(m:u32,packed:u16,frame:f32)->bool{
 if unsafe{rd::<u16>(m+1204)}!=packed||unsafe{rd::<u16>(m+1206)}&2!=0||
    unsafe{rd::<f32>(m+1280)}!=frame{return false}
 let map=word(m+0x498);if map==0{return false}
 let get:extern "C" fn(u32,u32)->u32=unsafe{transmute(entry(0xc1628))};
 let mut matrices=[[0.;16];2];
 for (j,mat) in matrices.iter_mut().enumerate(){
  if unsafe{rd::<u8>(map+(j+1)as u32)}>=3{return false}
  let p=get(m,(j+1)as u32);if p==0||p==m+176{return false}
  *mat=unsafe{rd::<[f32;16]>(p)};
  if !mat.iter().all(|v|v.is_finite())||mat[..3].iter().map(|v|v*v).sum::<f32>()<0.5{return false}
 }
 // No fake receipt: calculated joint matrices must have real, distinct translations.
 matrices[0]!=matrices[1]
}
pub(super) fn observe(actor:u32,lease:u32){
 if !crate::native::binder_owner_scope(actor).is_some_and(|(l,_,r)|l==lease&&r==1){return}
 OWNER.with(|o|*o=Some(Owner{actor,lease}));
}
pub(super) fn forget(actor:u32,lease:u32){ OWNER.with(|o|if o.is_some_and(|x|(x.actor,x.lease)==(actor,lease)){*o=None}); }
pub(super) fn presented(actor:u32,lease:u32,slot:u8,angle:u16,pitch:i8)->bool{
 if !(6..=8).contains(&slot)||OWNER.with(|v|*v)!=Some(Owner{actor,lease}){return false}
 let frame=((i32::from(pitch)+100).clamp(0,200)*180/200) as f32;
 ACTIVE.with(|v|v[usize::from(slot-6)].is_some_and(|b|b.shown&&b.requested==frame&&b.yaw==angle))
}
pub(super) fn operator(actor:u32,lease:u32){
 let Some(pose)=binder::mount_pose(actor,lease)else{return};
 // Called by the same genuine mounted-HCM1 receipt that feeds the renderer.
 // A detached or unrelated NPC cannot move a cannon.
 if !crate::native::binder_owner_scope(actor).is_some_and(|(l,_,r)|l==lease&&r==1){return}
 OWNER.with(|s|*s=Some(Owner{actor,lease}));sync(formal_deck::DECK,Some(pose));
}
pub(super) fn release_mount(actor:u32,lease:u32){
 if OWNER.with(|o|*o)==Some(Owner{actor,lease}){sync(formal_deck::DECK,None);}
}
pub(super) fn network_presented(slot:u8,angle:u16,pitch:i8)->bool{
 if !matches!(slot,6..=8){return false}
 let frame=((i32::from(pitch)+100).clamp(0,200)*180/200) as f32;
 ACTIVE.with(|v|v[usize::from(slot-6)].is_some_and(|b|b.shown&&b.requested==frame&&b.yaw==angle))
}
pub(super) fn step(area:u8){
 if let Some(poses)=binder::network::poses(){sync_all(area,poses);return}
 let active=OWNER.with(|o|*o).and_then(|o|binder::mount_pose(o.actor,o.lease));
 if area==formal_deck::DECK&&active.is_some(){return}
 sync(area,None)
}
fn sync(area:u8,source:Option<(u8,u16,i8)>){
 let mut poses=[None;3];
 if let Some(p)=source.filter(|p|matches!(p.0,6..=8)){poses[usize::from(p.0-6)]=Some(p)}
 sync_all(area,poses);
}
fn sync_all(area:u8,sources:[Option<(u8,u16,i8)>;3]){
 if area!=formal_deck::DECK{REJECTED.store(0,Ordering::Release);ACTIVE.with(|a|*a=[None;3]);CHECKED.with(|s|*s=None);return}
 if !on_game_thread(){return}
 let previous=ACTIVE.with(|a|*a);
 if sources.iter().all(Option::is_none)&&previous.iter().all(Option::is_none){return}
 let Some(g)=graph()else{
  // Restore only a still-identical live stage/model; never mutate a retired graph.
  for old in previous.into_iter().flatten(){
   let stage=word(entry(0x18977a0));
   if stage==old.graph.stage&&word(stage+412)==old.graph.terrain{
    let _=parts(old.graph.terrain,500+old.index as u32,true);
    let scheduler=word(stage+0x158);
    if scheduler==old.graph.scheduler&&word(scheduler+0x54)==old.graph.resource{
     let r=word(scheduler+0x48);if r!=0{
      let model=word(r+68*(55+11*old.index as u32)+8);
      if model==old.graph.models[old.index]&&word(model)==entry(0x178bf48)&&named(word(model+0xf0),MODELPATH){let _=draw(model,false);}
     }
    }
   }
  }
  ACTIVE.with(|a|*a=[None;3]);return
 };
 for(i,source)in sources.into_iter().enumerate(){
  let old=previous[i];
  if old.is_some_and(|v|v.graph!=g){ACTIVE.with(|a|a[i]=None);}
  let Some((slot,angle,pitch))=source.filter(|p|usize::from(p.0.saturating_sub(6))==i&&matches!(p.0,6..=8))else{
    if old.is_some_and(|v|v.graph==g){restore(g,i);ACTIVE.with(|a|a[i]=None);}
    continue
  };
  sync_index(g,i,slot,angle,pitch);
 }
}
fn sync_index(g:Graph,i:usize,slot:u8,angle:u16,pitch:i8){
 let m=g.models[i];
 // HD 1135A20B..224 magic 0x51eb851f >>6 is integer /200,
 // not /100. Center aim = 90; positive half must not stick to 180.
 let frame=((i32::from(pitch)+100).clamp(0,200)*180/200) as f32;
 let mut run=ACTIVE.with(|a|a[i]).filter(|x|x.graph==g&&x.index==i);
 if run.is_none(){
  restore(g,i);
  let Some(bank)=slot_bank(g,i,frame)else{return};
  // Source mesh 5 alpha is always zero in default state. Root pad remains
  // the original nonrotating static draw, not the dynamic model's yawed copy.
  if !parts(m,5,false)||!parts(m,6,false){let _=reject::<()>(23,[m,0,0]);return}
  let direction=yaw(m,angle);sample_pose(m,bank,frame,false);
  let mut shown=false;
  if direction&&pose_ready(m,bank,frame){
   shown=draw(m,true)&&parts(g.terrain,500+i as u32,false);
  }else{note_pose_failure(m,bank,frame);}
  if !shown{restore(g,i);}else{forge::log::prelude::info!("T156 R78 native cannon slot={} bank={} pose={} WORLD-YAW={} visible",slot,bank,frame,angle);}
  run=Some(Bound{graph:g,index:i,bank,requested:frame,shown,yaw:angle});
 }else if let Some(mut b)=run{
  let direction=yaw(m,angle);
  sample_pose(m,b.bank,frame,b.requested!=frame);
  if direction&&pose_ready(m,b.bank,frame)&&parts(m,5,false)&&parts(m,6,false){
   if draw(m,true)&&parts(g.terrain,500+i as u32,false){
    if !b.shown{forge::log::prelude::info!("T156 R78 native cannon slot={} bank={} pose={} WORLD-YAW={} visible",slot,b.bank,frame,angle);}
    b.shown=true;
   }else{restore(g,i);b.shown=false;}
  }else{note_pose_failure(m,b.bank,frame);restore(g,i);b.shown=false;}
  b.requested=frame;b.yaw=angle;run=Some(b);
 }
 ACTIVE.with(|a|a[i]=run);
}




// Called only after native quest lease and attached actor are retired.
pub(super) fn forget_hub(){
 OWNER.with(|s|*s=None);
 CHECKED.with(|s|*s=None);
 ACTIVE.with(|s|*s=[None;3]);
 REJECTED.store(0,Ordering::Release);
}
