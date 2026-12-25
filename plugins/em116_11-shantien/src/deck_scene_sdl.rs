//! Verify native rSDL after B4F0B0 relocates the on-disk fields.
//! All raw layouts are byte-exact generated artifacts shipped with this plugin.
use core::{mem::transmute, sync::atomic::{AtomicU32, Ordering}};
use crate::{rd,runtime::entry};

fn word(data:&[u8],off:usize)->Option<u32>{
 Some(u32::from_le_bytes(data.get(off..off.checked_add(4)?)?.try_into().ok()?))
}
fn live_word(addr:u32,at:usize)->Option<u32>{
 let p=addr.checked_add(u32::try_from(at).ok()?)?;
 if p==0 || p%4!=0{return None}
 Some(unsafe{rd::<u32>(p)})
}
fn bytes(p:u32,want:&[u8])->bool {
 p!=0 && unsafe{core::slice::from_raw_parts(p as *const u8,want.len())}==want
}
fn dti_for(hash:u32)->u32 {
 let f:extern "C" fn(u32)->u32=unsafe{transmute(entry(0x7aef68))}; f(hash)
}
fn native_type(obj:u32)->Option<u32>{
 let vt=live_word(obj,0)?;
 let f=live_word(vt,20)?;
 if vt==0||f==0{return None}
 let get:extern "C" fn(u32)->u32=unsafe{transmute(f)}; Some(get(obj))
}
fn ready(obj:u32)->bool{
 obj!=0&&obj%4==0&&unsafe{AtomicU32::from_ptr((obj+80)as *mut u32)}.load(Ordering::Acquire)&0x51==1
}
fn reloc(base:u32,val:u32)->Option<u32>{if val==0{Some(0)}else{base.checked_add(val)}}

/// Caller holds the native resource via the owning scene slot and verified key.
/// No model requests, asset writes or extra retains are made.
pub(super) fn matches(resource:u32,raw:&[u8],expected_models:usize)->bool {
 verify(resource,raw,expected_models,0)==Some(())
}
pub(super) fn matches_motion(resource:u32,raw:&[u8],models:usize,motions:usize)->bool { verify(resource,raw,models,motions)==Some(()) }
fn verify(resource:u32,raw:&[u8],expected_models:usize,expected_motions:usize)->Option<()>{
 if raw.get(..6)?!=b"SDL\0\x16\0"||!ready(resource)||native_type(resource)?!=entry(0x21254b8){return None}
 let data=live_word(resource,100)?;
 let strings=word(raw,20)?;
 let strbase=data.checked_add(strings)?;
 if data==0||!bytes(data,raw.get(..20)?)||live_word(data,20)?!=strbase{return None}
 // Strings are not moved in the serialized image; only pointers to them change.
 if !bytes(strbase,raw.get(strings as usize..)?){return None}
 let rows=u16::from_le_bytes(raw.get(6..8)?.try_into().ok()?) as usize;
 if 24+32*rows>strings as usize{return None}
 let mut models=0usize; let mut motions=0usize;
 for i in 0..rows {
  let row=24+i*32; let kind=*raw.get(row)?;
  let count=u16::from_le_bytes(raw.get(row+2..row+4)?.try_into().ok()?)as usize;
  for off in [0,4,8,12,16,20,24,28]{
   let want=word(raw,row+off)?;
   let accept=match (kind,off){
    (1|2|3|5|6..=16,8)=>reloc(strbase,want)?,
    (2|3,12)=>dti_for(want),
    (6..=16,24|28)=>reloc(data,want)?,
    _=>want,
   };
   if live_word(data,row+off)?!=accept{return None}
  }
  if count==0 {continue}
  let times=word(raw,row+24)? as usize;
  let values=word(raw,row+28)? as usize;
  if times<24+32*rows||values<24+32*rows||times%4!=0||values%4!=0{return None}
  if !bytes(data.checked_add(times as u32)?,raw.get(times..times.checked_add(4*count)?)?){return None}
  if kind==13 {
   for j in 0..count{
    let pos=word(raw,values+4*j)? as usize;
    let model=live_word(data,values+4*j)?;
    if pos==0 {if model!=0{return None}continue}
    let loc=(strings as usize).checked_add(pos)?;
    let class=word(raw,loc)?;
    let name=raw.get(loc+4..)?;
    let len=name.iter().position(|b|*b==0)?+1;
    if len>64||!matches!(class,0x58a15856|0x76820d81)||!ready(model)||native_type(model)?!=dti_for(class)||
       !bytes(model+8,name.get(..len)?){return None}
    if class==0x58a15856 {models+=1;} else {motions+=1;}
   }
  }else{
   let stride=match kind{6|7|9|10|12|15=>4,8=>16,11=>1,16=>64,_=>return None};
   if !bytes(data.checked_add(values as u32)?,raw.get(values..values.checked_add(stride*count)?)?){return None}
  }
 }
 (models==expected_models && motions==expected_motions).then_some(())
}


/// Read the verified serialized type13 model reference at child row+7.
/// Never infer an rModel from the scheduler's similarly numbered row alone.
pub(super) fn model_reference(raw:&[u8],row:u32)->Option<(u32,&[u8])>{
 let count=u16::from_le_bytes(raw.get(6..8)?.try_into().ok()?) as u32;
 let strings=word(raw,20)? as usize;
 for i in row.checked_add(1)?..count{
  let at=24usize.checked_add(32usize.checked_mul(i as usize)?)?;
  let kind=*raw.get(at)?;if matches!(kind,1|2|3){break}
  if kind!=13||raw.get(at+2..at+4)?!=[1,0]{continue}
  let prop=strings.checked_add(word(raw,at+8)? as usize)?;
  if raw.get(prop..prop+8)!=Some(b"mpModel\0"){continue}
  let off=word(raw,at+28)? as usize;
  let loc=strings.checked_add(word(raw,off)? as usize)?;
  if word(raw,loc)?!=0x58a15856{return None}
  let name=raw.get(loc+4..)?;let end=name.iter().position(|b|*b==0)?+1;
  return (end<=64).then(||(i,&name[..end]))
 }
 None
}
/// The caller has already matched the complete live SDL and row identity.
/// Same native scene model bind proven for R135 cannon: no synthetic unit,
/// retains the scheduler's existing resource ownership and draw lifetime.
pub(super) fn bind_scene_model(model:u32,asset:u32,path:&[u8],mats:u32)->bool{
 if !mhgu_sdk::service::on_game_thread()||live_word(model,0)!=Some(entry(0x178bf48))||
    !matches!(live_word(model,12).map(|v|v&7),Some(1|2))||!ready(asset)||
    native_type(asset)!=Some(dti_for(0x58a15856))||!bytes(asset+8,path)||
    live_word(asset,0x84)!=Some(mats)||mats==0{return false}
 let old=live_word(model,0xf0).unwrap_or(0);
 if old==0&&live_word(model,0x490)==Some(0)&&live_word(model,0x494)==Some(0)&&
    live_word(model,0x498)==Some(0){
   if live_word(entry(0x178bf48),0x58)!=Some(entry(0x939da4)){return false}
   if live_word(asset,0x210)==Some(0){let link:extern "C" fn(u32)=unsafe{transmute(entry(0xb49854))};link(asset);}
   let mat=live_word(asset,0x210).unwrap_or(0);
   if !ready(mat)||native_type(mat)!=Some(dti_for(0x2749c8a8))||!bytes(mat+8,path){return false}
   let bind:extern "C" fn(u32,u32)->u32=unsafe{transmute(entry(0x939da4))};let _=bind(model,asset);
   let accepted=live_word(model,0xf0)==Some(asset)&&live_word(model,0xfc)==Some(mats);
   forge::log::prelude::info!("T156 R140 original SDL visual bind resource={:x} node={:x} mats={} accepted={}",asset,model,mats,accepted);
   return accepted
 }
 old==asset&&live_word(model,0xfc)==Some(mats)
}
