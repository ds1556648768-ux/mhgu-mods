use alloc::{collections::BTreeMap,ffi::CString,format,string::String,vec::Vec};
use serde::{Deserialize,Serialize};
use forge::fs::savedata;
use mhgu_sdk::quest::is_valid_custom_quest_id;
use crate::{classification::Source,save_fs as fs};

const LIMIT:usize=1024*1024;
const MAX:usize=16384;
struct Mount;
impl Mount {
 fn open()->Result<Self,String>{
  if !fs::supported(){return Err("save ABI unsupported".into())}
  if savedata::mount(){Ok(Self)}else{Err("mount savedata failed".into())}
 }
}
impl Drop for Mount{fn drop(&mut self){savedata::unmount()}}
#[derive(Clone,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry{quest_id:u32,source:Source}
#[derive(Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
struct Payload{version:u32,generation:u64,quests:Vec<Entry>}
#[derive(Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
struct Envelope{payload:Payload,checksum:u32}
fn checksum(bytes:&[u8])->u32{
 let mut crc=0xffffffffu32;
 for &b in bytes{crc^=b as u32;for _ in 0..8{crc=(crc>>1)^((0u32.wrapping_sub(crc&1))&0xedb88320)}}
 !crc
}
fn path(i:usize)->CString{CString::new(format!("{}:/gu-quest-manager-categories.{i}.json",savedata::mount_point())).unwrap()}
#[derive(Clone,Default)]
pub(super) struct Choices{pub map:BTreeMap<u32,usize>,generation:u64,slot:Option<usize>}
fn decode(bytes:&[u8],slot:usize)->Result<Choices,String>{
 let e:Envelope=serde_json::from_slice(bytes).map_err(|x|format!("decode: {x}"))?;
 let p=e.payload;
 if p.version!=1||p.generation==0||p.quests.len()>MAX{return Err("unsupported category save version/size".into())}
 let canonical=serde_json::to_vec(&p).map_err(|x|format!("encode: {x}"))?;
 if checksum(&canonical)!=e.checksum{return Err("category save checksum".into())}
 let mut map=BTreeMap::new();
 for q in p.quests{if !is_valid_custom_quest_id(q.quest_id)||map.insert(q.quest_id,q.source.row()).is_some(){return Err("invalid category save quest".into())}}
 Ok(Choices{map,generation:p.generation,slot:Some(slot)})
}
fn load_mounted()->Result<Choices,String>{
 let mut valid=Vec::new();let mut bad=0;
 for i in 0..2{
  if let Some(bytes)=fs::read(&path(i),LIMIT)?{
   match decode(&bytes,i){Ok(v)=>valid.push(v),Err(e)=>{bad+=1;forge::log::prelude::warn!("Quest category generation {i}: {e}")}}
  }
 }
 if valid.is_empty(){return if bad==0{Ok(Choices::default())}else{Err("no valid saved category generation; preserve files".into())}}
 if valid.len()==2 && valid[0].generation==valid[1].generation && valid[0].map!=valid[1].map{return Err("conflicting category save generations".into())}
 Ok(valid.into_iter().max_by_key(|v|v.generation).unwrap())
}
impl Choices{
 pub fn load()->Result<Self,String>{let _mount=Mount::open()?;load_mounted()}
 pub fn put(&mut self,id:u32,row:Option<usize>)->Result<(),String>{
  if !is_valid_custom_quest_id(id){return Err("invalid custom quest id".into())}
  let _mount=Mount::open()?;
  // Re-read persisted choices on the game thread to avoid overwriting a newer generation.
  let mut old=load_mounted()?;
  match row{Some(r) if Source::from_row(r).is_some()=>{old.map.insert(id,r);},None=>{old.map.remove(&id);},_=>return Err("invalid category".into())}
  if old.map.len()>MAX{return Err("too many category choices".into())}
  let generation=old.generation.checked_add(1).ok_or("category save generation overflow")?;
  let quests=old.map.iter().map(|(&quest_id,&row)|Entry{quest_id,source:Source::from_row(row).unwrap()}).collect();
  let payload=Payload{version:1,generation,quests};
  let canonical=serde_json::to_vec(&payload).map_err(|e|format!("encode: {e}"))?;
  let bytes=serde_json::to_vec(&Envelope{payload,checksum:checksum(&canonical)}).map_err(|e|format!("encode: {e}"))?;
  if bytes.len()>LIMIT{return Err("category save too large".into())}
  let slot=old.slot.map_or(0,|i|1-i);
  let dest=path(slot);
  let mount=CString::new(savedata::mount_point()).map_err(|_|"bad save mount")?;
  let result=(||{
   fs::write_in_place(&dest,&bytes)?;
   if fs::read(&dest,LIMIT)?.as_deref()!=Some(&bytes){return Err("category save readback mismatch".into())}
   fs::commit(&mount)
  })();
  if let Err(e)=result{
   // The old active generation is untouched. Remove the failed inactive write
   // so a failed commit cannot be mistaken for a newer successful generation.
   if let Err(rollback)=fs::remove(&dest).and_then(|_|fs::commit(&mount)){
      forge::log::prelude::warn!("Quest category inactive generation rollback failed: {rollback}");
   }
   return Err(e)
  }
  *self=Choices{map:old.map,generation,slot:Some(slot)};
  Ok(())
 }
}
